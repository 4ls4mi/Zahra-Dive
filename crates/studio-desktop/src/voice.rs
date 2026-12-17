//! Voice: the microphone (winmm waveIn, 16 kHz mono 16-bit, as `whisper_live.py` expects),
//! Studio's live Whisper as a child process, and Windows speech (SAPI) on its own COM thread.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// One event from live Whisper.
#[derive(Debug, Clone)]
pub enum Heard {
    Ready,
    Partial(String),
    Final(String),
    Error(String),
    Closed,
}

/// Records the default microphone until dropped and hands each ~100 ms of PCM to `sink`.
pub struct Mic {
    stop: Arc<AtomicBool>,
    pub level: Arc<AtomicU32>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Mic {
    pub fn start(mut sink: impl FnMut(&[u8]) -> bool + Send + 'static) -> anyhow::Result<Self> {
        use windows::Win32::Media::Audio::*;
        let stop = Arc::new(AtomicBool::new(false));
        let level = Arc::new(AtomicU32::new(0));
        let (ok_tx, ok_rx) = mpsc::channel::<Result<(), String>>();
        let (s2, l2) = (stop.clone(), level.clone());
        let thread = std::thread::Builder::new().name("mic".into()).spawn(move || unsafe {
            const COUNT: usize = 8;
            const SIZE: usize = 3200; // 100 ms
            let fmt = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: 16000,
                nAvgBytesPerSec: 32000,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut h = HWAVEIN::default();
            let r = waveInOpen(Some(&mut h), WAVE_MAPPER, &fmt, None, None, CALLBACK_NULL);
            if r != 0 {
                let _ = ok_tx.send(Err(format!("no microphone (waveInOpen {r})")));
                return;
            }
            let mut bufs: Vec<Vec<u8>> = (0..COUNT).map(|_| vec![0u8; SIZE]).collect();
            let mut hdrs: Vec<Box<WAVEHDR>> = bufs
                .iter_mut()
                .map(|b| Box::new(WAVEHDR { lpData: windows::core::PSTR(b.as_mut_ptr()), dwBufferLength: SIZE as u32, ..Default::default() }))
                .collect();
            let hs = std::mem::size_of::<WAVEHDR>() as u32;
            for hd in hdrs.iter_mut() {
                waveInPrepareHeader(h, hd.as_mut(), hs);
                waveInAddBuffer(h, hd.as_mut(), hs);
            }
            waveInStart(h);
            let _ = ok_tx.send(Ok(()));
            let mut next = 0usize;
            'outer: while !s2.load(Ordering::SeqCst) {
                let hd = hdrs[next].as_mut();
                if hd.dwFlags & WHDR_DONE == 0 {
                    std::thread::sleep(Duration::from_millis(15));
                    continue;
                }
                let n = hd.dwBytesRecorded as usize;
                let data = std::slice::from_raw_parts(hd.lpData.0, n);
                let mut peak = 0i32;
                for s in data.chunks_exact(2) {
                    peak = peak.max(i16::from_le_bytes([s[0], s[1]]).unsigned_abs() as i32);
                }
                l2.store(peak as u32, Ordering::Relaxed);
                if n > 0 && !sink(data) {
                    break 'outer;
                }
                hd.dwFlags &= !WHDR_DONE;
                hd.dwBytesRecorded = 0;
                waveInAddBuffer(h, hd, hs);
                next = (next + 1) % COUNT;
            }
            waveInReset(h);
            for hd in hdrs.iter_mut() {
                waveInUnprepareHeader(h, hd.as_mut(), hs);
            }
            waveInClose(h);
            drop(bufs);
        })?;
        match ok_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self { stop, level, thread: Some(thread) }),
            Ok(Err(e)) => Err(anyhow::anyhow!(e)),
            Err(_) => Err(anyhow::anyhow!("the microphone did not open")),
        }
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Where Whisper lives: her own `tools\whisper-fast`, else the one ALSAMI AI Code Studio already
/// installed on this PC (nothing is downloaded twice). The script is always her own.
pub fn whisper_paths(root: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let script = root.join("app").join("whisper_live.py");
    if !script.is_file() {
        return None;
    }
    let homes = std::iter::once(root.to_path_buf()).chain(studio_core::paths::Paths::studio_root());
    for home in homes {
        let wf = home.join("tools").join("whisper-fast");
        let py = wf.join("venv").join("Scripts").join("python.exe");
        let model = wf.join("models").join("large-v3-turbo");
        if py.is_file() && model.join("model.bin").is_file() {
            return Some((py, model, script));
        }
    }
    None
}

/// Live Whisper on the default microphone: events arrive on the returned receiver.
pub struct Ear {
    child: Option<Child>,
    _mic: Option<Mic>,
    pub level: Arc<AtomicU32>,
}

impl Ear {
    pub fn start(root: &Path, wake: impl Fn() + Send + 'static) -> anyhow::Result<(Self, mpsc::Receiver<Heard>)> {
        Self::start_with(root, false, wake)
    }

    /// `fast`: short commands for the orb. A phrase ends as soon as you pause, and the running
    /// speech server transcribes it (well under a second), instead of a second model copy.
    pub fn start_with(root: &Path, fast: bool, wake: impl Fn() + Send + 'static) -> anyhow::Result<(Self, mpsc::Receiver<Heard>)> {
        let (py, model, script) = whisper_paths(root).ok_or_else(|| anyhow::anyhow!("Voice is not set up. In the Start menu, run \u{201C}Zahra - use voice and model files I already have\u{201D} if you have Whisper, or \u{201C}Zahra - set up voice\u{201D} to download it."))?;
        let mut cmd = Command::new(py);
        cmd.arg("-I").arg(script).arg(model).arg(languages());
        // the language you are speaking now comes first in this file: the recognizer sticks with it
        cmd.env("WHISPER_LANG_FILE", root.join("app-data").join("deskdive").join("speech-lang.txt"));
        if fast {
            cmd.arg("fast");
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        no_window(&mut cmd);
        let mut child = cmd.spawn()?;
        let mut stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                let text = v["text"].as_str().unwrap_or_default().trim().to_string();
                let ev = match v["type"].as_str() {
                    Some("ready") => Heard::Ready,
                    Some("partial") => Heard::Partial(text),
                    Some("final") => Heard::Final(text),
                    Some("error") => Heard::Error(text),
                    _ => continue,
                };
                if tx.send(ev).is_err() {
                    return;
                }
                wake();
            }
            let _ = tx.send(Heard::Closed);
            wake();
        });
        let mic = Mic::start(move |pcm| stdin.write_all(pcm).and_then(|_| stdin.flush()).is_ok());
        let mic = match mic {
            Ok(m) => m,
            Err(e) => {
                let _ = child.kill();
                return Err(anyhow::anyhow!("Microphone: {e}"));
            }
        };
        let level = mic.level.clone();
        Ok((Self { child: Some(child), _mic: Some(mic), level }, rx))
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        // Closing the microphone closes Whisper's stdin; it then ends by itself.
        self._mic.take();
        if let Some(mut c) = self.child.take() {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1500));
                let _ = c.kill();
                let _ = c.wait();
            });
        }
    }
}

pub fn no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
}

enum Say {
    Text(String),
    Quiet,
}

/// Which Windows voice reads her answers: the modern Microsoft voices (Windows 10/11, with
/// Egyptian Arabic "Hoda" and natural-sounding English) or the basic SAPI voices.
pub static MODERN: AtomicBool = AtomicBool::new(true);

/// The modern Microsoft voices (Windows.Media.SpeechSynthesis), played with a MediaPlayer.
struct Modern {
    synth: windows::Media::SpeechSynthesis::SpeechSynthesizer,
    player: windows::Media::Playback::MediaPlayer,
    since: Option<Instant>,
}

impl Modern {
    fn new() -> windows::core::Result<Self> {
        Ok(Self { synth: windows::Media::SpeechSynthesis::SpeechSynthesizer::new()?, player: windows::Media::Playback::MediaPlayer::new()?, since: None })
    }

    /// Arabic text gets an Arabic voice (Egyptian first), other text an English one.
    fn pick(&self, text: &str) {
        use windows::Media::SpeechSynthesis::SpeechSynthesizer;
        let arabic = text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
        let want: &[&str] = if arabic { &["ar-EG", "ar-"] } else { &["en-US", "en-GB", "en-"] };
        let Ok(all) = SpeechSynthesizer::AllVoices() else { return };
        let voices: Vec<_> = all.into_iter().collect();
        for w in want {
            if let Some(v) = voices.iter().find(|v| v.Language().map(|l| l.to_string().starts_with(w)).unwrap_or(false)) {
                let _ = self.synth.SetVoice(v);
                return;
            }
        }
    }

    fn say(&mut self, text: &str) -> windows::core::Result<()> {
        use windows::core::Interface;
        self.pick(text);
        let stream = self.synth.SynthesizeTextToStreamAsync(&windows::core::HSTRING::from(text))?.join()?;
        let kind = stream.ContentType()?;
        let ras: windows::Storage::Streams::IRandomAccessStream = stream.cast()?;
        let src = windows::Media::Core::MediaSource::CreateFromStream(&ras, &kind)?;
        self.player.SetSource(&src)?;
        self.player.Play()?;
        self.since = Some(Instant::now());
        Ok(())
    }

    fn quiet(&mut self) {
        let _ = self.player.Pause();
        self.since = None;
    }

    fn talking(&mut self) -> bool {
        use windows::Media::Playback::MediaPlaybackState;
        let Some(t) = self.since else { return false };
        let st = self.player.PlaybackSession().and_then(|s| s.PlaybackState()).unwrap_or(MediaPlaybackState::None);
        let on = st == MediaPlaybackState::Playing || st == MediaPlaybackState::Opening || st == MediaPlaybackState::Buffering || t.elapsed() < Duration::from_millis(700);
        if !on {
            self.since = None;
        }
        on
    }
}

/// Windows speech on its own thread; `speaking()` is true while it reads aloud.
#[derive(Clone)]
pub struct Voice {
    tx: mpsc::Sender<Say>,
    speaking: Arc<AtomicBool>,
}

impl Voice {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<Say>();
        let speaking = Arc::new(AtomicBool::new(false));
        let flag = speaking.clone();
        std::thread::Builder::new()
            .name("speech".into())
            .spawn(move || unsafe {
                use windows::Win32::Media::Speech::*;
                use windows::Win32::System::Com::*;
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let basic: Option<ISpVoice> = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok();
                let mut modern: Option<Modern> = None;
                let basic_quiet = |v: &ISpVoice| {
                    let empty = [0u16];
                    let _ = v.Speak(windows::core::PCWSTR(empty.as_ptr()), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None);
                };
                loop {
                    let msg = rx.recv_timeout(Duration::from_millis(150));
                    match msg {
                        Ok(Say::Text(t)) => {
                            // one voice at a time: the other one stops
                            let mut done = false;
                            if MODERN.load(Ordering::SeqCst) {
                                if let Some(b) = &basic {
                                    basic_quiet(b);
                                }
                                if modern.is_none() {
                                    modern = Modern::new().ok();
                                }
                                done = modern.as_mut().map(|m| m.say(&t).is_ok()).unwrap_or(false);
                            }
                            if !done {
                                if let Some(m) = modern.as_mut() {
                                    m.quiet();
                                }
                                if let Some(v) = &basic {
                                    let w: Vec<u16> = t.encode_utf16().chain(std::iter::once(0)).collect();
                                    let _ = v.Speak(windows::core::PCWSTR(w.as_ptr()), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32, None);
                                }
                            }
                        }
                        Ok(Say::Quiet) => {
                            if let Some(m) = modern.as_mut() {
                                m.quiet();
                            }
                            if let Some(v) = &basic {
                                basic_quiet(v);
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    let mut on = modern.as_mut().map(|m| m.talking()).unwrap_or(false);
                    if let Some(v) = &basic {
                        let mut st = SPVOICESTATUS::default();
                        on |= v.GetStatus(&mut st, std::ptr::null_mut()).is_ok() && st.dwRunningState == 2;
                    }
                    flag.store(on, Ordering::SeqCst);
                }
            })
            .ok();
        Self { tx, speaking }
    }

    pub fn say(&self, text: &str) {
        let plain = strip_markdown(text);
        if !plain.trim().is_empty() {
            self.speaking.store(true, Ordering::SeqCst);
            let _ = self.tx.send(Say::Text(plain));
        }
    }

    pub fn quiet(&self) {
        self.speaking.store(false, Ordering::SeqCst);
        let _ = self.tx.send(Say::Quiet);
    }

    pub fn speaking(&self) -> bool {
        self.speaking.load(Ordering::SeqCst)
    }
}

fn strip_markdown(text: &str) -> String {
    let link = regex::Regex::new(r"\[(.*?)\]\(.*?\)").expect("regex");
    let t = link.replace_all(text, "$1");
    let marks = regex::Regex::new(r"[#*_`>|]+").expect("regex");
    marks.replace_all(&t, "").into_owned()
}

/// The stop phrase that ends what was heard while the voice talks, or None. A word the voice is
/// saying right now never counts, so it cannot stop itself.
/// Arabic letters folded so spelling variants match: no diacritics, one alef, ه for ة, ي for ى.
/// Languages speech is heard in: "ar,en" (default: Arabic and English only) or "auto" (any).
pub static LANGS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Put the language you are speaking first ("ar,en" or "en,ar"), so the recognizer keeps to it.
pub fn prefer_language(root: &Path, arabic: bool) {
    let l = languages();
    if l == "auto" || !l.contains(',') {
        return;
    }
    let want = if arabic { "ar" } else { "en" };
    let mut parts: Vec<&str> = l.split(',').map(str::trim).filter(|x| !x.is_empty()).collect();
    if let Some(i) = parts.iter().position(|p| *p == want) {
        let w = parts.remove(i);
        parts.insert(0, w);
    }
    let _ = std::fs::write(root.join("app-data").join("deskdive").join("speech-lang.txt"), parts.join(","));
}

pub fn languages() -> String {
    let l = LANGS.lock().unwrap().clone();
    if l.is_empty() { "ar,en".into() } else { l }
}

pub fn fold_ar(w: &str) -> String {
    w.chars()
        .filter(|c| !('\u{064B}'..='\u{065F}').contains(c) && *c != '\u{0640}')
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ة' => 'ه',
            'ى' => 'ي',
            c => c,
        })
        .collect()
}

/// Words that mean "stop" wherever they come in a short phrase.
const STOP_STRONG: &[&str] = &[
    "stop", "stopp", "cancel", "halt", "abort", "freeze", "quiet", "silence", "shut", "enough", "stob", "estop",
    "وقف", "وقفي", "وقفو", "وقفوا", "اوقف", "اوقفي", "قف", "توقف", "توقفي", "بطل", "بطلي", "بطلو", "بطلوا", "كفايه", "كفاياك",
    "كفي", "اسكت", "اسكتي", "اسكتو", "ستوب", "الغي", "الغاء", "waqaf", "wa2af", "we2ef", "wa2ef", "ow2af", "batal", "battal",
    "battel", "kefaya", "kifaya", "eskot", "uskut",
];
/// Words that mean "stop" only when said on their own ("بس" is also "but", "خلاص" also "okay").
const STOP_WEAK: &[&str] = &["بس", "خلاص", "استني", "استنا", "استنى", "wait", "hold", "pause", "bas", "khalas", "khalaas", "estanna", "esta"];
/// Filler that may come with a stop word ("يا عم بطل", "stop it now please").
const FILLER: &[&str] = &[
    "it", "now", "please", "that", "this", "on", "up", "talking", "doing", "ok", "okay", "no", "hey", "be", "s", "that's", "thats",
    "يا", "عم", "بقي", "بقا", "بقى", "لا", "خلاص", "دلوقتي", "حالا", "كده", "شويه", "ده", "دا", "بليز", "please", "انت", "انتي",
];

pub fn heard_stop(text: &str, spoken_now: &str) -> Option<String> {
    let splitter = regex::Regex::new(r"[.!?,;:،؟؛…\n]+").expect("regex");
    let clean = regex::Regex::new(r"[^\w'\s]+").expect("regex");
    let last = splitter.split(text).map(|s| clean.replace_all(s, " ").trim().to_string()).filter(|s| !s.is_empty()).last()?;
    let words: Vec<String> = last.split_whitespace().map(|w| fold_ar(&w.to_lowercase())).collect();
    if words.is_empty() || words.len() > 7 {
        return None;
    }
    // "و" (and) or "ف" (so) glued to the front still counts: "وبطل", "فوقف".
    let is = |w: &str, set: &[&str]| set.contains(&w) || ((w.starts_with('و') || w.starts_with('ف')) && w.chars().count() > 2 && set.contains(&&w[w.char_indices().nth(1).map_or(0, |(i, _)| i)..]));
    let strong = words.iter().find(|w| is(w, STOP_STRONG));
    let word = match strong {
        Some(w) => w.clone(),
        None => {
            // only weak stop words and filler: "بس بس", "wait wait", "خلاص يا عم"
            let weak = words.iter().find(|w| is(w, STOP_WEAK))?;
            if !words.iter().all(|w| is(w, STOP_WEAK) || FILLER.contains(&w.as_str())) {
                return None;
            }
            weak.clone()
        }
    };
    // its own voice saying the word does not count
    let said = fold_ar(&spoken_now.to_lowercase());
    let in_voice = said.split(|c: char| !c.is_alphanumeric() && c != '\'').any(|w| w == word);
    (!in_voice).then_some(last)
}

/// Words that join two steps of one spoken request.
const JOINERS: &[&str] = &[
    "and", "then", "also", "afterwards", "next", "و", "ثم", "بعدين", "وبعدين", "بعد", "وبعد", "كده", "كمان", "وكمان", "بعدها", "وبعدها",
];

/// The next finished step of a request that is still being spoken.
///
/// Looking at `text` from byte `from`: once a joining word ("and", "then", "و", "ثم", "وبعدين"…) or a
/// comma follows at least two words, those words are a step that can start now ("open notepad" in
/// "open notepad and draw a cat"). Arabic "و" glued to a verb counts too ("افتح النوتباد وارسم").
/// Returns the step and where the rest begins.
pub fn next_step(text: &str, from: usize) -> Option<(String, usize)> {
    let rest = text.get(from..)?;
    let mut words: Vec<(usize, &str)> = Vec::new();
    let mut i = 0;
    for w in rest.split(' ') {
        if !w.trim().is_empty() {
            words.push((from + i, w));
        }
        i += w.len() + 1;
    }
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let joiner = |w: &str| JOINERS.contains(&fold_ar(&bare(w)).as_str());
    // leading joiners belong to no step
    let mut k = 0;
    while k < words.len() && joiner(words[k].1) {
        k += 1;
    }
    let mut step: Vec<&str> = Vec::new();
    for (pos, w) in &words[k..] {
        let b = fold_ar(&bare(w));
        let glued = b.starts_with("وا") && b.chars().count() >= 4;
        if step.len() >= 2 && (joiner(w) || glued) {
            // the rest starts at the joiner, or just after a glued "و"
            let end = if glued && !joiner(w) { pos + w.find('و').map_or(0, |i| i + 'و'.len_utf8()) } else { *pos };
            return Some((step.join(" ").trim_matches(|c: char| c == ',' || c == '،').to_string(), end));
        }
        step.push(w);
        if step.len() >= 2 && (w.ends_with(',') || w.ends_with('،')) {
            return Some((step.join(" ").trim_end_matches([',', '،']).to_string(), pos + w.len()));
        }
    }
    None
}

/// What is left of a finished phrase after the first `skip` words were already acted on.
pub fn rest_after(text: &str, skip: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().skip(skip).collect();
    let mut k = 0;
    while k < words.len() && JOINERS.contains(&fold_ar(&words[k].trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).as_str()) {
        k += 1;
    }
    let mut out = words[k..].join(" ");
    // a glued "و" at the very start ("وارسم قطة" → "ارسم قطة")
    if out.starts_with("وا") {
        out = out['و'.len_utf8()..].to_string();
    }
    out.trim_matches(|c: char| c == ',' || c == '،' || c.is_whitespace()).to_string()
}

#[cfg(test)]
mod step_tests {
    use super::{next_step, rest_after};

    #[test]
    fn steps_while_talking() {
        let t = "open notepad and draw a cat";
        let (s, end) = next_step(t, 0).unwrap();
        assert_eq!(s, "open notepad");
        assert!(next_step(t, end).is_none(), "the rest is not finished yet");
        assert_eq!(rest_after(t, t[..end].split_whitespace().count()), "draw a cat");
        let t = "open notepad then type hello, then save it";
        let (a, e1) = next_step(t, 0).unwrap();
        let (b, _) = next_step(t, e1).unwrap();
        assert_eq!((a.as_str(), b.as_str()), ("open notepad", "type hello"));
        // Arabic: a separate و and one glued to the verb
        let (s, end) = next_step("افتح النوت باد و ارسم قطة", 0).unwrap();
        assert_eq!(s, "افتح النوت باد");
        let t = "افتح النوتباد وارسم قطة";
        let (s, end2) = next_step(t, 0).unwrap();
        assert_eq!(s, "افتح النوتباد");
        assert_eq!(rest_after(&t[end2..], 0), "ارسم قطة");
        let _ = end;
        // one word is not a step yet, and "ورقة" (paper) is not a joiner
        assert!(next_step("open and", 0).is_none());
        assert!(next_step("هات ورقة بيضاء", 0).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::heard_stop;

    #[test]
    fn stop_phrases() {
        assert_eq!(heard_stop("blah blah. stop", "The answer is ready").as_deref(), Some("stop"));
        assert_eq!(heard_stop("please stop!", "").as_deref(), Some("please stop"));
        assert_eq!(heard_stop("خلاص", "").as_deref(), Some("خلاص"));
        assert!(heard_stop("stop the music player now and open chrome", "").is_none());
        // Arabic and Egyptian
        assert!(heard_stop("وقف", "").is_some());
        assert!(heard_stop("بطّل يا عم", "").is_some());
        assert!(heard_stop("يا عم بطل بقى", "").is_some());
        assert!(heard_stop("كفاية كده", "").is_some());
        assert!(heard_stop("اسكتي", "").is_some());
        assert!(heard_stop("بس بس", "").is_some());
        assert!(heard_stop("خلاص يا عم", "").is_some());
        assert!(heard_stop("Waqaf", "").is_some());
        // "بس" is also "but", "خلاص" also "okay": not a stop inside a request
        assert!(heard_stop("بس افتح كروم", "").is_none());
        assert!(heard_stop("خلاص افتح النوت باد", "").is_none());
        assert!(heard_stop("stop it now", "").is_some());
        // The voice itself says "stop": it does not count.
        assert!(heard_stop("stop", "Press stop to end the timer").is_none());
        assert!(heard_stop("hello there", "").is_none());
    }
}

#[cfg(test)]
mod talk_tests {
    /// The modern Microsoft voices turn Arabic and English text into audio (nothing is played).
    #[test]
    fn microsoft_voices_speak_arabic_and_english() {
        use windows::Media::SpeechSynthesis::SpeechSynthesizer;
        let Ok(all) = SpeechSynthesizer::AllVoices() else { return };
        let langs: Vec<String> = all.into_iter().filter_map(|v| v.Language().ok()).map(|l| l.to_string()).collect();
        if langs.is_empty() {
            return; // a PC without voices (a build server)
        }
        let m = super::Modern::new().expect("synthesizer");
        for text in ["تمام، بعملها دلوقتي.", "Okay, doing it now."] {
            m.pick(text);
            let lang = m.synth.Voice().and_then(|v| v.Language()).map(|l| l.to_string()).unwrap_or_default();
            if text.starts_with('O') {
                assert!(lang.starts_with("en"), "{lang}");
            } else if langs.iter().any(|l| l.starts_with("ar")) {
                assert!(lang.starts_with("ar"), "{lang}");
            }
            if !lang.starts_with(if text.starts_with('O') { "en" } else { "ar" }) {
                continue; // no voice for this language on this PC (a build server has English only)
            }
            let stream = m.synth.SynthesizeTextToStreamAsync(&windows::core::HSTRING::from(text)).unwrap().join().unwrap();
            assert!(stream.Size().unwrap() > 1000, "no audio for {text}");
        }
        println!("voices: {langs:?}");
    }
}
