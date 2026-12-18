//! The Studio's sound feedback, as the WPF app had it (its own 43 sounds, copied from app/desktop/Sounds into assets/sounds so Zahra's repo builds too):
//! a soft sound for each kind of button and for hover, faint keyboard keys while the AI writes,
//! and event sounds (send, reply arriving, a tool step, done, error, permission, stop, taking the
//! suggestion, agents starting and finishing). One mixer thread plays them, overlapping; it opens
//! the audio device only while something plays. Settings: `sounds` (on/off) and `sound_volume`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

macro_rules! sounds {
    ($($n:literal),* $(,)?) => { &[$(($n, include_bytes!(concat!("../assets/sounds/", $n, ".wav")) as &[u8])),*] };
}
static FILES: &[(&str, &[u8])] = sounds!(
    "agent-done", "agent-start", "done", "error", "notify", "pause", "permission", "receive", "resume", "send", "step", "stop", "suggest", "take",
    "type1", "type2", "type3", "type4", "type5",
    "ui-close-1", "ui-close-2", "ui-close-3", "ui-hover-1", "ui-hover-2", "ui-hover-3", "ui-icon-1", "ui-icon-2", "ui-icon-3",
    "ui-menu-1", "ui-menu-2", "ui-menu-3", "ui-nav-1", "ui-nav-2", "ui-nav-3", "ui-off-1", "ui-off-2", "ui-off-3",
    "ui-on-1", "ui-on-2", "ui-on-3", "ui-primary-1", "ui-primary-2", "ui-primary-3",
);

/// Button sound roles: one of three variants each (ui-<role>-1..3).
const UI_ROLES: &[&str] = &["primary", "close", "nav", "menu", "on", "off", "icon", "hover"];
/// Typing is much fainter than the other sounds.
const TYPING_LEVEL: f32 = 0.22;
const RATE: u32 = 48_000;

static ON: AtomicBool = AtomicBool::new(true);
static VOLUME: AtomicU32 = AtomicU32::new(0x3F19_999A); // 0.6

/// From the settings, each frame.
pub fn configure(on: bool, volume: f32) {
    ON.store(on && std::env::var_os("STUDIO_NO_SOUND").is_none(), Ordering::Relaxed);
    VOLUME.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

fn volume() -> f32 {
    f32::from_bits(VOLUME.load(Ordering::Relaxed))
}

/// Decoded 48 kHz mono samples, by name.
fn bank() -> &'static HashMap<&'static str, Arc<[i16]>> {
    static B: OnceLock<HashMap<&'static str, Arc<[i16]>>> = OnceLock::new();
    B.get_or_init(|| FILES.iter().filter_map(|(n, b)| decode(b).map(|s| (*n, s))).collect())
}

/// A PCM wave file (16-bit, any rate, mono or stereo) to 48 kHz mono.
fn decode(b: &[u8]) -> Option<Arc<[i16]>> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut ch, mut rate, mut bits, mut data) = (1u16, RATE, 16u16, None);
    let mut i = 12;
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let body = b.get(i + 8..(i + 8 + n).min(b.len()))?;
        if id == b"fmt " && body.len() >= 16 {
            ch = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            data = Some(body);
        }
        i += 8 + n + (n & 1);
    }
    if bits != 16 || ch == 0 {
        return None;
    }
    let frames: Vec<f32> = data?
        .chunks_exact(2 * ch as usize)
        .map(|f| f.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32).sum::<f32>() / ch as f32)
        .collect();
    if rate == RATE {
        return Some(frames.iter().map(|&v| v as i16).collect());
    }
    // linear resampling to 48 kHz
    let out_n = (frames.len() as u64 * RATE as u64 / rate as u64) as usize;
    let step = rate as f64 / RATE as f64;
    Some(
        (0..out_n)
            .map(|k| {
                let x = k as f64 * step;
                let j = x as usize;
                let t = (x - j as f64) as f32;
                let a = frames.get(j).copied().unwrap_or(0.0);
                let b = frames.get(j + 1).copied().unwrap_or(a);
                (a + (b - a) * t) as i16
            })
            .collect(),
    )
}

struct State {
    last: HashMap<String, Instant>,
    last_any: Instant,
    next_key: Instant,
    seed: u64,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7) | 1;
        let past = Instant::now() - Duration::from_secs(10);
        Mutex::new(State { last: HashMap::new(), last_any: past, next_key: past, seed })
    })
}

fn rand(s: &mut State) -> u64 {
    s.seed ^= s.seed << 13;
    s.seed ^= s.seed >> 7;
    s.seed ^= s.seed << 17;
    s.seed
}

/// Play a sound (a file name, or a button role: primary, close, nav, menu, on, off, icon, hover).
/// The same sound at most every `gap_ms`, so fast events never turn into noise.
pub fn play(name: &str, gap_ms: u64) {
    if !ON.load(Ordering::Relaxed) || volume() <= 0.0 {
        return;
    }
    let file = {
        let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if s.last.get(name).is_some_and(|t| now.duration_since(*t) < Duration::from_millis(gap_ms)) {
            return;
        }
        s.last.insert(name.to_string(), now);
        s.last_any = now;
        if UI_ROLES.contains(&name) { format!("ui-{name}-{}", rand(&mut s) % 3 + 1) } else { name.to_string() }
    };
    if let Some(samples) = bank().get(file.as_str()) {
        send(samples.clone(), volume());
    }
}

/// A faint keyboard key while the AI writes: one key at a time at a natural, uneven pace.
pub fn typing() {
    if !ON.load(Ordering::Relaxed) || volume() <= 0.0 {
        return;
    }
    let (file, gain) = {
        let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if now < s.next_key {
            return;
        }
        let r = rand(&mut s);
        s.next_key = now + Duration::from_millis(60 + r % 76);
        (format!("type{}", r % 5 + 1), volume() * TYPING_LEVEL * (0.8 + (r >> 8) as f32 % 400.0 / 1000.0))
    };
    if let Some(samples) = bank().get(file.as_str()) {
        send(samples.clone(), gain);
    }
}

/// Did some sound play in the last `ms`? (a click that already made its own sound stays quiet)
pub fn played_within(ms: u64) -> bool {
    state().lock().unwrap_or_else(|e| e.into_inner()).last_any.elapsed() < Duration::from_millis(ms)
}

fn send(samples: Arc<[i16]>, gain: f32) {
    static TX: OnceLock<Mutex<Sender<(Arc<[i16]>, f32)>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new().name("sounds".into()).spawn(move || mixer(rx));
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send((samples, gain));
}

#[cfg(windows)]
fn mixer(rx: Receiver<(Arc<[i16]>, f32)>) {
    use windows::Win32::Media::Audio::*;
    const CHUNK: usize = 480; // 10 ms
    const BUFS: usize = 4;
    let fmt = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let hs = std::mem::size_of::<WAVEHDR>() as u32;
    // wait for a sound, open the device, play until 3 s of quiet, close, wait again
    while let Ok(first) = rx.recv() {
        let mut voices: Vec<(Arc<[i16]>, usize, f32)> = vec![(first.0, 0, first.1)];
        let mut h = HWAVEOUT::default();
        if unsafe { waveOutOpen(Some(&mut h), WAVE_MAPPER, &fmt, None, None, CALLBACK_NULL) } != 0 {
            continue;
        }
        let mut bufs: Vec<Vec<i16>> = (0..BUFS).map(|_| vec![0i16; CHUNK]).collect();
        let mut hdrs: Vec<Box<WAVEHDR>> = bufs
            .iter_mut()
            .map(|b| Box::new(WAVEHDR { lpData: windows::core::PSTR(b.as_mut_ptr() as *mut u8), dwBufferLength: (CHUNK * 2) as u32, ..Default::default() }))
            .collect();
        let mut queued = [false; BUFS];
        let mut quiet_since = Instant::now();
        loop {
            while let Ok((s, g)) = rx.try_recv() {
                voices.push((s, 0, g));
            }
            let mut wrote = false;
            for k in 0..BUFS {
                let hd = hdrs[k].as_mut();
                if queued[k] {
                    if hd.dwFlags & WHDR_DONE == 0 {
                        continue;
                    }
                    unsafe { waveOutUnprepareHeader(h, hd, hs) };
                    queued[k] = false;
                }
                if voices.is_empty() {
                    continue;
                }
                // mix the next 10 ms of every voice
                let out = &mut bufs[k];
                for (j, o) in out.iter_mut().enumerate() {
                    let mut acc = 0.0f32;
                    for (s, pos, g) in voices.iter() {
                        if let Some(v) = s.get(pos + j) {
                            acc += *v as f32 * g;
                        }
                    }
                    *o = acc.clamp(-32768.0, 32767.0) as i16;
                }
                for v in voices.iter_mut() {
                    v.1 += CHUNK;
                }
                voices.retain(|(s, pos, _)| *pos < s.len());
                let hd = hdrs[k].as_mut();
                hd.dwFlags = 0;
                unsafe {
                    waveOutPrepareHeader(h, hd, hs);
                    waveOutWrite(h, hd, hs);
                }
                queued[k] = true;
                wrote = true;
            }
            if !voices.is_empty() || wrote || queued.iter().any(|q| *q) {
                quiet_since = Instant::now();
            } else if quiet_since.elapsed() > Duration::from_secs(3) {
                break;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        unsafe {
            let _ = waveOutReset(h);
            for (k, hd) in hdrs.iter_mut().enumerate() {
                if queued[k] {
                    waveOutUnprepareHeader(h, hd.as_mut(), hs);
                }
            }
            let _ = waveOutClose(h);
        }
    }
}

#[cfg(not(windows))]
fn mixer(rx: Receiver<(Arc<[i16]>, f32)>) {
    while rx.recv().is_ok() {}
}

/// Hover and click sounds for anything clickable, read from egui's interaction state once a frame
/// (after the frame, never inside an egui closure).
pub fn ui_feedback(ctx: &eframe::egui::Context) {
    static HOVER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let (clicked, under) = ctx.viewport(|v| {
        let clicked = v.interact_widgets.clicked.and_then(|id| v.hits.click.filter(|w| w.id == id).map(|w| w.rect)).or(v.interact_widgets.clicked.map(|_| eframe::egui::Rect::NOTHING));
        (clicked, v.hits.click.filter(|w| w.enabled && w.sense.senses_click()).map(|w| w.id))
    });
    let moving = ctx.input(|i| i.pointer.is_moving());
    let id = under.map(|i| i.value()).unwrap_or(0);
    let before = HOVER.swap(id, Ordering::Relaxed);
    if id != 0 && id != before && moving {
        play("hover", 70);
    }
    if let Some(rect) = clicked {
        // a click that already made its own sound (send, take, stop, menu...) stays as it is
        if !played_within(60) {
            let small = rect.is_positive() && rect.width() <= 44.0 && rect.height() <= 44.0;
            play(if small { "icon" } else { "nav" }, 40);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_sound_decodes_at_48k() {
        for (n, b) in super::FILES {
            let s = super::decode(b).unwrap_or_else(|| panic!("{n} does not decode"));
            assert!(s.len() > 200 && s.len() < 48_000 * 4, "{n}: {} samples", s.len());
        }
    }
}
