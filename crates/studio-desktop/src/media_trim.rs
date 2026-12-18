//! "Trim a copy": save a part of a video (MP4) or its sound (WAV) beside the original, with
//! Studio's own FFmpeg (`tools\ffmpeg`). Ported from `MainWindow.TrimMedia.cs`. Only Studio's
//! installed tools run: no PATH search, no shell, no URL or playlist input, local files only.
use crate::page_media::{hue, later_toast, pill, trim_num};
use crate::theme::{self, ic};
use crate::Studio;
use eframe::egui::{self, Align, CornerRadius, Layout, RichText};
use parking_lot::Mutex;
use serde_json::Value;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// The FFmpeg demuxer for a clip, by its extension (None: not a clip Trim reads).
pub(crate) fn demuxer(path: &str) -> Option<String> {
    let ext = Path::new(path).extension()?.to_string_lossy().to_lowercase();
    Some(
        match ext.as_str() {
            "mp4" | "m4v" | "mov" | "m4a" => "mov",
            "mkv" | "webm" => "matroska",
            "avi" => "avi",
            "wmv" | "wma" => "asf",
            "ogg" | "opus" => "ogg",
            "wav" | "aac" | "flac" | "mp3" => ext.as_str(),
            _ => return None,
        }
        .to_string(),
    )
}

pub(crate) fn can_trim(path: &str) -> bool {
    demuxer(path).is_some()
}

#[derive(Clone)]
struct Clip {
    bin: PathBuf,
    path: PathBuf,
    bytes: u64,
    stamp: Option<SystemTime>,
    length: f64,
    video: bool,
    audio: bool,
}

/// A file on a local drive, not reached through a linked folder.
fn local_file(p: &Path) -> Result<PathBuf, String> {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || s[2..].contains(':') || !p.is_absolute() {
        return Err("Choose a file on a local disk.".into());
    }
    let full = std::path::absolute(p).map_err(|e| e.to_string())?;
    use std::os::windows::fs::MetadataExt;
    for dir in full.ancestors().filter(|a| a.parent().is_some()) {
        if let Ok(m) = std::fs::symlink_metadata(dir)
            && m.file_attributes() & 0x400 != 0
        {
            return Err("Choose the original file outside linked folders.".into());
        }
    }
    Ok(full)
}

/// The file held open (others may read, not change it) while FFmpeg works on it.
fn hold(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(1).open(path)
}

enum RunErr {
    Cancelled,
    TimedOut,
    Failed(String),
}

/// Run one of Studio's tools, without a console window; `progress` gets FFmpeg's out_time_us.
fn run(bin: &Path, exe: &str, args: &[String], cancel: &AtomicBool, limit: Option<Duration>, progress: Option<&dyn Fn(i64)>) -> Result<String, RunErr> {
    if cancel.load(Ordering::Relaxed) {
        return Err(RunErr::Cancelled);
    }
    let tool = local_file(&bin.join(exe)).map_err(RunErr::Failed)?;
    let mut cmd = Command::new(tool);
    cmd.args(args).current_dir(bin).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::voice::no_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|_| RunErr::Failed("Could not start Studio\u{2019}s media tool.".into()))?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let reported = Arc::new(AtomicI64::new(-1));
    let watch = progress.is_some();
    let seen = reported.clone();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(o) = out.as_mut() {
            if watch {
                for line in std::io::BufReader::new(o).lines().map_while(Result::ok) {
                    if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<i64>().ok()) {
                        seen.store(us, Ordering::Relaxed);
                    }
                }
            } else {
                let _ = o.read_to_string(&mut text);
            }
        }
        text
    });
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut text);
        }
        text
    });
    let started = Instant::now();
    let mut last = -1;
    let status = loop {
        if let Some(cb) = progress {
            let us = reported.load(Ordering::Relaxed);
            if us != last && us >= 0 {
                last = us;
                cb(us);
            }
        }
        let stop = cancel.load(Ordering::Relaxed);
        let late = limit.is_some_and(|l| started.elapsed() > l);
        if stop || late {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            let _ = errors.join();
            return Err(if stop { RunErr::Cancelled } else { RunErr::TimedOut });
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(80)),
            Err(e) => return Err(RunErr::Failed(e.to_string())),
        }
    };
    let output = reader.join().unwrap_or_default();
    let error = errors.join().unwrap_or_default().trim().to_string();
    if cancel.load(Ordering::Relaxed) {
        return Err(RunErr::Cancelled);
    }
    if !status.success() {
        return Err(RunErr::Failed(if error.is_empty() { "The selected format could not be read.".into() } else { error.chars().take(240).collect() }));
    }
    Ok(output)
}

fn inspect(root: &Path, path: &Path, cancel: &AtomicBool) -> Result<Clip, RunErr> {
    let path = local_file(path).map_err(RunErr::Failed)?;
    let format = demuxer(&path.to_string_lossy()).ok_or_else(|| RunErr::Failed("Choose a supported audio or video clip.".into()))?;
    let tools = root.join("tools").join("ffmpeg");
    let bin = [tools.join("ffmpeg-n8.1-latest-win64-gpl-shared-8.1").join("bin"), tools.join("bin"), tools.clone()]
        .into_iter()
        .find(|d| d.join("ffmpeg.exe").is_file() && d.join("ffprobe.exe").is_file())
        .ok_or_else(|| RunErr::Failed("Studio\u{2019}s FFmpeg tools are missing. Repair the media tools and try again.".into()))?;
    let source = hold(&path).map_err(|e| RunErr::Failed(e.to_string()))?;
    let args: Vec<String> = [
        "-v", "error", "-protocol_whitelist", "file", "-f", &format,
        "-show_entries", "format=duration:stream=codec_type:stream_disposition=attached_pic", "-of", "json", "-i",
    ]
    .iter()
    .map(|s| s.to_string())
    .chain([path.to_string_lossy().to_string()])
    .collect();
    let json = run(&bin, "ffprobe.exe", &args, cancel, Some(Duration::from_secs(20)), None)?;
    let data: Value = serde_json::from_str(&json).map_err(|e| RunErr::Failed(e.to_string()))?;
    let streams = data["streams"].as_array().cloned().unwrap_or_default();
    let video = streams.iter().any(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64().unwrap_or(0) == 0);
    let audio = streams.iter().any(|s| s["codec_type"] == "audio");
    let seconds = data["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).unwrap_or(f64::NAN);
    if (!audio && !video) || !seconds.is_finite() || seconds < 0.001 {
        return Err(RunErr::Failed("This clip has no readable duration.".into()));
    }
    let meta = source.metadata().map_err(|e| RunErr::Failed(e.to_string()))?;
    Ok(Clip { bin, path, bytes: meta.len(), stamp: meta.modified().ok(), length: (seconds * 1000.0).round() / 1000.0, video, audio })
}

fn sec(v: f64) -> String {
    trim_num(v, 6)
}

fn export(clip: &Clip, start: f64, end: f64, mp4: bool, cancel: &AtomicBool, progress: &dyn Fn(i64)) -> Result<PathBuf, RunErr> {
    if !(start >= 0.0 && end > start && end <= clip.length) || !(if mp4 { clip.video } else { clip.audio }) {
        return Err(RunErr::Failed("Choose a valid range and output format.".into()));
    }
    let path = local_file(&clip.path).map_err(RunErr::Failed)?;
    let source = hold(&path).map_err(|e| RunErr::Failed(e.to_string()))?;
    let meta = source.metadata().map_err(|e| RunErr::Failed(e.to_string()))?;
    if meta.len() != clip.bytes || meta.modified().ok() != clip.stamp {
        return Err(RunErr::Failed("The original changed. Reopen Trim to read the new clip.".into()));
    }
    let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let ext = if mp4 { "mp4" } else { "wav" };
    let nonce = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) ^ ((std::process::id() as u128) << 64);
    let temp = folder.join(format!("studio-trim-{nonce:032x}.partial.{ext}"));
    let length = end - start;
    let mut args: Vec<String> = vec![
        "-v", "error", "-nostdin", "-n", "-progress", "pipe:1", "-nostats", "-abort_on", "empty_output_stream", "-protocol_whitelist", "file", "-f",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    args.push(demuxer(&path.to_string_lossy()).unwrap_or_default());
    args.extend(["-ss".into(), sec(start), "-i".into(), path.to_string_lossy().to_string(), "-t".into(), sec(length)]);
    args.extend(["-map_metadata", "-1", "-map_chapters", "-1"].map(String::from));
    if mp4 {
        args.extend(
            [
                "-map", "0:V:0", "-map", "0:a:0?", "-c:v", "libx264", "-threads", "4", "-preset", "veryfast", "-crf", "18", "-vf",
                "pad=ceil(iw/2)*2:ceil(ih/2)*2", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart",
            ]
            .map(String::from),
        );
    } else {
        args.extend(["-map", "0:a:0", "-c:a", "pcm_s24le", "-rf64", "auto"].map(String::from));
    }
    args.push(temp.to_string_lossy().to_string());
    let result = (|| {
        run(&clip.bin, "ffmpeg.exe", &args, cancel, None, Some(progress))?;
        if cancel.load(Ordering::Relaxed) {
            return Err(RunErr::Cancelled);
        }
        if std::fs::metadata(&temp).map(|m| m.len()).unwrap_or(0) <= 128 {
            return Err(RunErr::Failed("No samples in this range. Choose a longer selection.".into()));
        }
        let name = format!("{}-trim", path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        for i in 1..=999 {
            let target = folder.join(if i == 1 { format!("{name}.{ext}") } else { format!("{name}-{i}.{ext}") });
            if target.exists() {
                continue;
            }
            match std::fs::rename(&temp, &target) {
                Ok(()) => return Ok(target),
                Err(_) if target.exists() => continue,
                Err(e) => return Err(RunErr::Failed(e.to_string())),
            }
        }
        Err(RunErr::Failed("There are too many copies with that filename.".into()))
    })();
    drop(source);
    if temp.exists() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// The trim dialog's state (also written by its background work).
struct Trim {
    serial: u64,
    path: String,
    root: Option<PathBuf>,
    started: bool,
    clip: Option<Clip>,
    info: String,
    info_error: bool,
    start: String,
    end: String,
    status: Option<(String, bool)>,
    exporting: bool,
    closing: bool,
    cancel: Arc<AtomicBool>,
    focus: bool,
}

static TRIM: Mutex<Option<Trim>> = parking_lot::const_mutex(None);
static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// True while the trim dialog is open (Esc should close it, not the page).
pub(crate) fn trim_open() -> bool {
    TRIM.lock().is_some()
}

fn seconds(text: &str) -> f64 {
    let t = text.trim().replace(',', ".");
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return f64::NAN;
    }
    t.parse().unwrap_or(f64::NAN)
}

impl Studio {
    /// Open "Trim a copy" for a local video or sound file.
    pub(crate) fn open_trim(&mut self, path: &str) {
        if !self.media_local() || !can_trim(path) {
            if !can_trim(path) {
                self.toast("Trim a copy: Choose a supported audio or video clip.", true);
            }
            return;
        }
        if self.root.is_none() {
            self.toast("Trim a copy: Studio\u{2019}s media tools could not be located.", true);
            return;
        }
        if let Some(old) = TRIM.lock().as_ref() {
            old.cancel.store(true, Ordering::Relaxed);
        }
        *TRIM.lock() = Some(Trim {
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            path: path.to_string(),
            root: self.root.clone(),
            started: false,
            clip: None,
            info: "Reading the clip\u{2026}".into(),
            info_error: false,
            start: String::new(),
            end: String::new(),
            status: None,
            exporting: false,
            closing: false,
            cancel: Arc::new(AtomicBool::new(false)),
            focus: false,
        });
    }

    pub(crate) fn trim_dialog(&mut self, ctx: &egui::Context) {
        let mut guard = TRIM.lock();
        let Some(t) = guard.as_mut() else { return };
        // ------------------------------------------------- read the clip once
        if !t.started {
            t.started = true;
            let (serial, cancel, path, root, ctx2) = (t.serial, t.cancel.clone(), PathBuf::from(&t.path), t.root.clone().unwrap_or_default(), ctx.clone());
            std::thread::spawn(move || {
                let r = inspect(&root, &path, &cancel);
                let mut g = TRIM.lock();
                let Some(t) = g.as_mut().filter(|t| t.serial == serial) else { return };
                match r {
                    Ok(clip) => {
                        t.info = format!("{} s  \u{00B7}  Saves a new file beside the original.", trim_num(clip.length, 3));
                        t.start = "0".into();
                        t.end = trim_num(clip.length, 3);
                        t.clip = Some(clip);
                        t.focus = true;
                    }
                    Err(RunErr::Cancelled) => {}
                    Err(RunErr::TimedOut) => {
                        t.info = "Reading the clip took too long. Try a different file.".into();
                        t.info_error = true;
                    }
                    Err(RunErr::Failed(e)) => {
                        t.info = e;
                        t.info_error = true;
                    }
                }
                ctx2.request_repaint();
            });
        }
        let mut close = false;
        let mut save: Option<bool> = None;
        let name = Path::new(&t.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| t.path.clone());
        let (a, b) = (seconds(&t.start), seconds(&t.end));
        let length = t.clip.as_ref().map(|c| c.length).unwrap_or(0.0);
        let valid = t.clip.is_some() && a >= 0.0 && b <= length && b > a;
        egui::Modal::new(egui::Id::unique("trim-media")).show(ctx, |ui| {
            ui.set_width(476.0);
            ui.label(RichText::new("Trim a copy").size(18.0).family(theme::bold()));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(&name).size(17.0).family(theme::bold())).truncate()).on_hover_text(&t.path);
            ui.label(RichText::new(&t.info).size(13.0).color(if t.info_error { theme::DANGER } else { theme::muted() }));
            ui.add_space(14.0);
            // the selected part on the clip's timeline
            let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
            ui.painter().rect_filled(bar, CornerRadius::same(3), theme::hair(30));
            if valid && length > 0.0 {
                let x0 = bar.left() + bar.width() * (a / length) as f32;
                let x1 = bar.left() + bar.width() * (b / length) as f32;
                let seg = egui::Rect::from_min_max(egui::pos2(x0, bar.top()), egui::pos2(x1.max(x0 + 1.0), bar.bottom()));
                ui.painter().add(crate::fx::gradient_rect(ui.ctx(), seg, 3.0, egui::vec2(1.0, 0.0), hue("#78EACC"), hue("#8ACBFF")));
            }
            ui.add_space(15.0);
            let editable = t.clip.is_some() && !t.exporting;
            ui.add_enabled_ui(editable, |ui| {
                ui.columns(2, |c| {
                    c[0].label(RichText::new("Start in seconds").size(13.0).family(theme::bold()));
                    let s = c[0].add(egui::TextEdit::singleline(&mut t.start).char_limit(14).font(egui::FontId::proportional(15.0)).margin(egui::vec2(10.0, 7.0)).desired_width(f32::INFINITY));
                    if t.focus {
                        s.request_focus();
                        t.focus = false;
                    }
                    c[1].label(RichText::new("End in seconds").size(13.0).family(theme::bold()));
                    c[1].add(egui::TextEdit::singleline(&mut t.end).char_limit(14).font(egui::FontId::proportional(15.0)).margin(egui::vec2(10.0, 7.0)).desired_width(f32::INFINITY));
                });
            });
            ui.add_space(12.0);
            let status = match (&t.status, &t.clip) {
                (Some((s, e)), _) => Some((s.clone(), *e)),
                (None, Some(_)) if valid => Some((format!("Selected  \u{00B7}  {} s", trim_num(b - a, 3)), false)),
                (None, Some(c)) => Some((format!("Choose a range between 0 and {} seconds.", trim_num(c.length, 3)), true)),
                _ => None,
            };
            let (text, err) = status.unwrap_or_default();
            ui.add_sized([ui.available_width(), 22.0], egui::Label::new(RichText::new(text).size(13.0).color(if err { theme::DANGER } else { theme::accent() })).wrap());
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(c) = &t.clip {
                    if c.video && ui.add_enabled_ui(valid && !t.exporting, |ui| pill(ui, "\u{E714}", hue("#79E6CC"), "Save MP4", true)).inner.clicked() {
                        save = Some(true);
                    }
                    if c.audio && ui.add_enabled_ui(valid && !t.exporting, |ui| pill(ui, "\u{E8D6}", hue("#D9B7FF"), "Save WAV", false)).inner.clicked() {
                        save = Some(false);
                    }
                }
                if ui.add_enabled_ui(!t.closing, |ui| pill(ui, ic::CLOSE, hue("#FFB1CE"), "Cancel", false)).inner.clicked() {
                    close = true;
                }
            });
        });
        if ui_escape(ctx) {
            close = true;
        }
        if close {
            t.cancel.store(true, Ordering::Relaxed);
            if t.exporting {
                t.closing = true;
                t.status = Some(("Cancelling export\u{2026}".into(), false));
            } else {
                *guard = None;
            }
            return;
        }
        // ------------------------------------------------- export the selected range
        let (Some(mp4), Some(clip)) = (save, t.clip.clone()) else { return };
        if t.exporting || !valid {
            return;
        }
        t.exporting = true;
        t.status = Some(("Saving the selected range\u{2026}".into(), false));
        let (serial, cancel, ctx2) = (t.serial, t.cancel.clone(), ctx.clone());
        drop(guard);
        std::thread::spawn(move || {
            let pctx = ctx2.clone();
            let report = move |us: i64| {
                let pct = (us as f64 / ((b - a) * 10000.0)).clamp(0.0, 99.0) as i64;
                if let Some(t) = TRIM.lock().as_mut().filter(|t| t.serial == serial && t.exporting && !t.closing) {
                    t.status = Some((format!("Saving the selected range  \u{00B7}  {pct}%"), false));
                }
                pctx.request_repaint();
            };
            let r = export(&clip, a, b, mp4, &cancel, &report);
            let mut g = TRIM.lock();
            let mine = g.as_ref().is_some_and(|t| t.serial == serial);
            match r {
                Ok(out) => {
                    if mine {
                        *g = None;
                    }
                    drop(g);
                    let name = out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    later_toast(format!("Saved a trimmed copy: {name}"), false);
                }
                Err(RunErr::Cancelled) | Err(RunErr::TimedOut) => {
                    if mine {
                        *g = None;
                    }
                }
                Err(RunErr::Failed(e)) => {
                    if mine && g.as_ref().is_some_and(|t| t.closing) {
                        *g = None;
                    } else if let Some(t) = g.as_mut().filter(|_| mine) {
                        t.exporting = false;
                        t.status = Some((e, true));
                    }
                }
            }
            ctx2.request_repaint();
        });
    }
}

fn ui_escape(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}
