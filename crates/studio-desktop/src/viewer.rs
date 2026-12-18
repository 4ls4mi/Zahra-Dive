//! The media viewer: an image, a video or a sound from the chat, opened large above the Studio
//! (zoom, pan, play, copy, save, open). The chat calls `open`; `show` runs every frame from
//! `Studio::draw` and draws the viewer while one is open.
//!
//! Pictures are decoded with the `image` crate (animated GIFs keep moving). Sound plays through
//! Windows' MediaPlayer on its own thread; the pictures of a video are decoded by FFmpeg (Studio's
//! `tools\ffmpeg`, else one on PATH) as raw RGBA frames and kept in step with the sound's clock.
use crate::fx;
use crate::theme::{self, ic};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const PICTURES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];
const CLIPS: &[&str] = &["mp4", "webm", "mov", "m4v", "avi", "wmv", "mkv"];
const SOUNDS: &[&str] = &["mp3", "wav", "m4a", "wma", "flac", "ogg", "aac"];

const PHOTO: &str = "\u{E91B}";
const VIDEO: &str = "\u{E714}";
const MUSIC: &str = "\u{E8D6}";
const OPEN_OUT: &str = "\u{E8A7}";
const FOLDER_OPEN: &str = "\u{E838}";
const LINK: &str = "\u{E71B}";
const REPEAT: &str = "\u{E8EE}";
const SPEAKER: &str = "\u{E767}";
const MUTED: &str = "\u{E74F}";

const ICE: Color32 = Color32::from_rgb(0xB5, 0xBF, 0xFF);
const MINT: Color32 = Color32::from_rgb(0x79, 0xE6, 0xCC);

static STATE: Mutex<Option<Viewer>> = parking_lot::const_mutex(None);
/// A short note from a background job (copy, save) for the header line: text, is it an error.
static NOTE: Mutex<Option<(String, bool)>> = parking_lot::const_mutex(None);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Picture,
    Clip,
    Sound,
}

fn kind_of(source: &str) -> Option<Kind> {
    let clean = source.split(['?', '#']).next().unwrap_or(source);
    let ext = Path::new(clean).extension()?.to_string_lossy().to_lowercase();
    let ext = ext.as_str();
    if PICTURES.contains(&ext) {
        Some(Kind::Picture)
    } else if CLIPS.contains(&ext) {
        Some(Kind::Clip)
    } else if SOUNDS.contains(&ext) {
        Some(Kind::Sound)
    } else {
        None
    }
}

fn is_web(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

/// `file:///C:/a%20b.png` and plain paths both become a local path; web addresses stay as they are.
fn local_path(source: &str) -> String {
    let Some(rest) = source.strip_prefix("file:///").or_else(|| source.strip_prefix("file://")) else {
        return source.to_string();
    };
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&rest[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).replace('/', "\\")
}

/// A local path as a `file:///` address for MediaPlayer.
fn file_url(path: &str) -> String {
    if is_web(path) {
        return path.to_string();
    }
    let mut url = String::from("file:///");
    for b in path.replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GB", bytes as f64 / 1073741824.0)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / 1048576.0)
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

fn clock_text(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn now(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.time)
}

fn show_in_folder(path: &str) {
    let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
}

fn open_outside(path: &str) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

// ------------------------------------------------------------------ state

struct Viewer {
    source: String,
    name: String,
    kind: Kind,
    bytes: Option<u64>,
    born: f64,
    error: Option<String>,
    flash: Option<(String, bool, f64)>,
    keys: Vec<KeyAct>,
    // pictures
    loading: Option<Arc<Mutex<Option<Result<Decoded, String>>>>>,
    pic: Option<Picture>,
    zoom: f32,
    pan: Vec2,
    // video and sound
    media: Option<Media>,
}

#[derive(Clone, Copy)]
enum KeyAct {
    Close,
    PlayPause,
    Jump(f64),
    Mute,
    Copy,
}

/// Open a file path or URL (image, video or audio) in the viewer.
pub fn open(ctx: &egui::Context, source: &str) {
    hooks(ctx);
    let source = local_path(source.trim().trim_matches('"'));
    let Some(kind) = kind_of(&source) else {
        // not something the viewer shows: hand it to Windows as before
        open_outside(&source);
        return;
    };
    let web = is_web(&source);
    let name = source.rsplit(['\\', '/']).next().unwrap_or(&source).split(['?', '#']).next().unwrap_or("").to_string();
    let mut error = None;
    let mut bytes = None;
    if !web {
        match std::fs::metadata(&source) {
            Ok(m) => bytes = Some(m.len()),
            Err(e) => error = Some(if e.kind() == std::io::ErrorKind::NotFound { "This file is no longer there.".to_string() } else { e.to_string() }),
        }
    }
    let mut v = Viewer {
        source: source.clone(),
        name,
        kind,
        bytes,
        born: now(ctx),
        error,
        flash: None,
        keys: Vec::new(),
        loading: None,
        pic: None,
        zoom: 1.0,
        pan: Vec2::ZERO,
        media: None,
    };
    if v.error.is_none() {
        match kind {
            Kind::Picture => {
                let slot = Arc::new(Mutex::new(None));
                let (out, c, src) = (slot.clone(), ctx.clone(), source.clone());
                let max_side = ctx.input(|i| i.max_texture_side).clamp(1024, 16384) as u32;
                let _ = std::thread::Builder::new().name("viewer-decode".into()).spawn(move || {
                    let r = decode(&src, max_side);
                    *out.lock() = Some(r);
                    c.request_repaint();
                });
                v.loading = Some(slot);
            }
            Kind::Clip | Kind::Sound => v.media = Some(Media::start(ctx, &source, kind)),
        }
    }
    // the chat's text box must not take Space, arrows or Esc while the viewer is up
    if let Some(f) = ctx.memory(|m| m.focused()) {
        ctx.memory_mut(|m| m.surrender_focus(f));
    }
    *STATE.lock() = Some(v);
    ctx.request_repaint();
}

/// Is a picture, video or sound open in the viewer?
pub fn is_open() -> bool {
    STATE.lock().is_some()
}

/// Keys are taken at the very start of each pass, before the Studio's own shortcuts (Esc would
/// otherwise also stop a running answer) and before the chat's text box sees Space or arrows.
fn hooks(ctx: &egui::Context) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| ctx.on_begin_pass("viewer-keys", Arc::new(|ui: &mut egui::Ui| take_keys(ui.ctx()))));
}

fn take_keys(ctx: &egui::Context) {
    use egui::{Key, Modifiers};
    if ctx.viewport_id() != egui::ViewportId::ROOT {
        return;
    }
    let mut g = STATE.lock();
    let Some(v) = g.as_mut() else { return };
    if let Some(f) = ctx.memory(|m| m.focused()) {
        ctx.memory_mut(|m| m.surrender_focus(f));
    }
    let media = v.kind != Kind::Picture;
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            v.keys.push(KeyAct::Close);
        }
        if i.consume_key(Modifiers::COMMAND, Key::C) {
            v.keys.push(KeyAct::Copy);
        }
        let n = i.events.len();
        i.events.retain(|e| !matches!(e, egui::Event::Copy));
        if i.events.len() != n {
            v.keys.push(KeyAct::Copy);
        }
        if media {
            if i.consume_key(Modifiers::NONE, Key::Space) {
                v.keys.push(KeyAct::PlayPause);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                v.keys.push(KeyAct::Jump(-5.0));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                v.keys.push(KeyAct::Jump(5.0));
            }
            if i.consume_key(Modifiers::NONE, Key::M) {
                v.keys.push(KeyAct::Mute);
            }
        }
    });
}

// ------------------------------------------------------------------ pictures

struct Decoded {
    full: [u32; 2],
    frames: Vec<(egui::ColorImage, f32)>,
}

struct Picture {
    frames: Vec<(egui::TextureHandle, f32)>,
    total: f32,
    size: Vec2,
    full: [u32; 2],
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        let r = reqwest::get(url).await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("The server answered {}.", r.status()));
        }
        r.bytes().await.map(|b| b.to_vec()).map_err(|e| e.to_string())
    })
}

/// Read a picture. Huge posters are scaled to about 16 million pixels (and to what the GPU takes),
/// which keeps plenty for zooming; copy and save always use the untouched original file.
fn decode(source: &str, max_side: u32) -> Result<Decoded, String> {
    let bytes = if is_web(source) { fetch(source)? } else { std::fs::read(source).map_err(|e| e.to_string())? };
    if image::guess_format(&bytes).ok() == Some(image::ImageFormat::Gif)
        && let Some(d) = gif_frames(&bytes, max_side)
    {
        return Ok(d);
    }
    let im = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let (w, h) = (im.width().max(1), im.height().max(1));
    let mut k = 1.0f64;
    let px = w as f64 * h as f64;
    if px > 16_000_000.0 {
        k = (16_000_000.0 / px).sqrt();
    }
    k = k.min(max_side as f64 / w.max(h) as f64);
    let im = if k < 1.0 {
        im.resize(((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        im
    };
    let rgba = im.to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Ok(Decoded { full: [w, h], frames: vec![(ci, 0.0)] })
}

/// Every frame of an animated GIF (None for a still one, or one too big to keep in memory).
fn gif_frames(bytes: &[u8], max_side: u32) -> Option<Decoded> {
    use image::AnimationDecoder;
    let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let mut frames = Vec::new();
    let mut budget: usize = 150_000_000; // pixels kept for all frames together
    let mut full = [0, 0];
    for f in dec.into_frames() {
        let f = f.ok()?;
        let (n, d) = f.delay().numer_denom_ms();
        let ms = n as f32 / d.max(1) as f32;
        let delay = if ms <= 10.0 { 0.1 } else { ms / 1000.0 }; // as browsers do
        let buf = f.into_buffer();
        let (w, h) = (buf.width(), buf.height());
        if w > max_side || h > max_side {
            return None;
        }
        full = [w, h];
        let px = (w * h) as usize;
        if px > budget {
            break;
        }
        budget -= px;
        frames.push((egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], buf.as_raw()), delay));
    }
    (frames.len() > 1).then_some(Decoded { full, frames })
}

fn copy_picture(path: String) {
    std::thread::spawn(move || {
        let r = (|| -> Result<(), String> {
            let bytes = if is_web(&path) { fetch(&path)? } else { std::fs::read(&path).map_err(|e| e.to_string())? };
            let im = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgba8();
            let data = arboard::ImageData { width: im.width() as usize, height: im.height() as usize, bytes: std::borrow::Cow::Owned(im.into_raw()) };
            arboard::Clipboard::new().and_then(|mut c| c.set_image(data)).map_err(|e| e.to_string())
        })();
        *NOTE.lock() = Some(match r {
            Ok(()) => ("Picture copied".into(), false),
            Err(e) => (format!("Could not copy the picture: {e}"), true),
        });
    });
}

fn copy_file(path: &str) {
    let r = arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&[PathBuf::from(path)]));
    *NOTE.lock() = Some(match r {
        Ok(()) => ("File copied. Paste it in a folder or another app.".into(), false),
        Err(e) => (format!("Could not copy the file: {e}"), true),
    });
}

fn save_copy(path: String, name: String) {
    std::thread::spawn(move || {
        let ext = Path::new(&name).extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        let mut d = rfd::FileDialog::new().set_title("Save a copy as").set_file_name(&name);
        if !ext.is_empty() {
            d = d.add_filter("Same type", &[ext.as_str()]);
        }
        let Some(to) = d.add_filter("All files", &["*"]).save_file() else { return };
        let r = if is_web(&path) { fetch(&path).and_then(|b| std::fs::write(&to, b).map_err(|e| e.to_string())) } else { std::fs::copy(&path, &to).map(|_| ()).map_err(|e| e.to_string()) };
        *NOTE.lock() = Some(match r {
            Ok(()) => (format!("Saved to {}", to.display()), false),
            Err(e) => (format!("Could not save: {e}"), true),
        });
    });
}

// ------------------------------------------------------------------ sound: Windows MediaPlayer

enum Cmd {
    Play,
    Pause,
    Seek(f64),
    Volume(f64),
    Mute(bool),
    Loop(bool),
}

#[derive(Default)]
struct Status {
    failed: Option<String>,
    duration: f64,
    pos: f64,
    at: Option<Instant>,
    playing: bool,
    ended: u32,
    video: [u32; 2],
}

impl Status {
    /// Where the sound is now, carried forward from the last report while it plays.
    fn now(&self) -> f64 {
        let ahead = if self.playing { self.at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0) } else { 0.0 };
        let p = self.pos + ahead.min(0.5);
        if self.duration > 0.0 { p.min(self.duration) } else { p }
    }
}

struct Player {
    tx: mpsc::Sender<Cmd>,
    status: Arc<Mutex<Status>>,
}

impl Player {
    fn start(ctx: &egui::Context, source: &str, volume: f64, looping: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let (st, c, url) = (status.clone(), ctx.clone(), file_url(source));
        let _ = std::thread::Builder::new().name("viewer-player".into()).spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            if let Err(e) = play_thread(&url, volume, looping, rx, st.clone(), c.clone()) {
                st.lock().failed = Some(e.message().trim().to_string());
                c.request_repaint();
            }
        });
        Self { tx, status }
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}

fn play_thread(url: &str, volume: f64, looping: bool, rx: mpsc::Receiver<Cmd>, st: Arc<Mutex<Status>>, ctx: egui::Context) -> windows::core::Result<()> {
    use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::{MediaPlaybackState, MediaPlayer, MediaPlayerFailedEventArgs};
    let player = MediaPlayer::new()?;
    player.SetVolume(volume)?;
    player.SetIsLoopingEnabled(looping)?;
    let (s1, c1) = (st.clone(), ctx.clone());
    player.MediaFailed(&TypedEventHandler::<MediaPlayer, MediaPlayerFailedEventArgs>::new(move |_, args| {
        let msg = args.as_ref().and_then(|a| a.ErrorMessage().ok()).map(|m| m.to_string()).filter(|m| !m.trim().is_empty());
        s1.lock().failed = Some(msg.unwrap_or_else(|| "Windows cannot play this format.".into()));
        c1.request_repaint();
        Ok(())
    }))?;
    let (s2, c2) = (st.clone(), ctx.clone());
    player.MediaEnded(&TypedEventHandler::<MediaPlayer, windows::core::IInspectable>::new(move |_, _| {
        s2.lock().ended += 1;
        c2.request_repaint();
        Ok(())
    }))?;
    let src = MediaSource::CreateFromUri(&Uri::CreateUri(&windows::core::HSTRING::from(url))?)?;
    player.SetSource(&src)?;
    player.Play()?;
    let session = player.PlaybackSession()?;
    let ticks = |s: f64| TimeSpan { Duration: (s.max(0.0) * 1e7) as i64 };
    loop {
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(cmd) => {
                let _ = match cmd {
                    Cmd::Play => player.Play(),
                    Cmd::Pause => player.Pause(),
                    Cmd::Seek(s) => session.SetPosition(ticks(s)),
                    Cmd::Volume(v) => player.SetVolume(v),
                    Cmd::Mute(m) => player.SetIsMuted(m),
                    Cmd::Loop(l) => player.SetIsLoopingEnabled(l),
                };
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let duration = session.NaturalDuration().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
        let pos = session.Position().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
        let playing = session.PlaybackState().map(|s| s == MediaPlaybackState::Playing).unwrap_or(false);
        let video = [session.NaturalVideoWidth().unwrap_or(0), session.NaturalVideoHeight().unwrap_or(0)];
        let mut s = st.lock();
        let changed = s.playing != playing || (s.duration - duration).abs() > 0.01 || s.video != video;
        s.duration = duration;
        s.pos = pos;
        s.at = Some(Instant::now());
        s.playing = playing;
        s.video = video;
        drop(s);
        if changed {
            ctx.request_repaint();
        }
    }
    let _ = player.Pause();
    let _ = player.Close();
    Ok(())
}

// ------------------------------------------------------------------ video pictures: FFmpeg

/// Studio's own FFmpeg (`tools\ffmpeg\...\bin`, as the old app and the engine find it), else one on
/// PATH. Both ffmpeg.exe and ffprobe.exe are needed.
fn ffmpeg() -> Option<&'static (PathBuf, PathBuf)> {
    static FOUND: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            fn pair(dir: &Path) -> Option<(PathBuf, PathBuf)> {
                let (a, b) = (dir.join("ffmpeg.exe"), dir.join("ffprobe.exe"));
                (a.is_file() && b.is_file()).then_some((a, b))
            }
            fn walk(dir: &Path, depth: u32) -> Option<(PathBuf, PathBuf)> {
                if let Some(p) = pair(dir) {
                    return Some(p);
                }
                if depth == 0 {
                    return None;
                }
                let mut subs: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
                subs.sort();
                subs.iter().find_map(|d| walk(d, depth - 1))
            }
            let roots = studio_core::Paths::discover().map(|p| p.root).into_iter().chain(studio_core::Paths::studio_root());
            for root in roots {
                if let Some(p) = walk(&root.join("tools").join("ffmpeg"), 4) {
                    return Some(p);
                }
            }
            let path = std::env::var_os("PATH")?;
            std::env::split_paths(&path).find_map(|d| pair(&d))
        })
        .as_ref()
}

fn quiet(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

struct Probe {
    w: u32,
    h: u32,
    fps: f64,
    duration: f64,
}

fn probe(ffprobe: &Path, source: &str) -> Result<Probe, String> {
    let out = quiet(&mut std::process::Command::new(ffprobe))
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,avg_frame_rate,r_frame_rate:stream_tags=rotate:stream_side_data=rotation:format=duration", "-of", "default=nw=1"])
        .arg(source)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (mut w, mut h, mut fps, mut duration, mut rot) = (0u32, 0u32, 0.0f64, 0.0f64, 0i64);
    let rate = |v: &str| -> f64 {
        let mut it = v.split('/');
        let n: f64 = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0.0);
        let d: f64 = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(1.0);
        if d > 0.0 { n / d } else { 0.0 }
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "width" => w = v.trim().parse().unwrap_or(0),
            "height" => h = v.trim().parse().unwrap_or(0),
            "avg_frame_rate" => {
                let r = rate(v);
                if r > 0.0 {
                    fps = r;
                }
            }
            "r_frame_rate" if fps <= 0.0 => fps = rate(v),
            "duration" => duration = v.trim().parse().unwrap_or(0.0),
            "rotation" | "TAG:rotate" => rot = v.trim().parse::<f64>().unwrap_or(0.0) as i64,
            _ => {}
        }
    }
    if w == 0 || h == 0 {
        let why = String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("").trim().to_string();
        return Err(if why.is_empty() { "No pictures found in this file.".into() } else { why });
    }
    if rot.rem_euclid(180) == 90 {
        std::mem::swap(&mut w, &mut h);
    }
    // keep the pipe light: at most 1280 on the long side, even sizes for the scaler
    let k = (1280.0 / w.max(h) as f64).min(1.0);
    let even = |x: f64| ((x as u32).max(2) / 2) * 2;
    Ok(Probe { w: even(w as f64 * k), h: even(h as f64 * k), fps: if fps.is_finite() && fps > 0.0 { fps.clamp(1.0, 60.0) } else { 30.0 }, duration })
}

type Frame = (f64, Vec<u8>);

struct Video {
    ff: PathBuf,
    source: String,
    probing: Option<Arc<Mutex<Option<Result<Probe, String>>>>>,
    info: Option<Probe>,
    tex: Option<egui::TextureHandle>,
    rx: Option<mpsc::Receiver<Frame>>,
    pending: Option<Frame>,
    done: bool,
    start: f64,
    shown: f64,
    restarted: Instant,
}

impl Video {
    fn new(ctx: &egui::Context, ff: &(PathBuf, PathBuf), source: &str) -> Self {
        let slot = Arc::new(Mutex::new(None));
        let (out, c, probe_exe, src) = (slot.clone(), ctx.clone(), ff.1.clone(), source.to_string());
        let _ = std::thread::Builder::new().name("viewer-probe".into()).spawn(move || {
            *out.lock() = Some(probe(&probe_exe, &src));
            c.request_repaint();
        });
        Self { ff: ff.0.clone(), source: source.to_string(), probing: Some(slot), info: None, tex: None, rx: None, pending: None, done: false, start: 0.0, shown: -1.0, restarted: Instant::now() }
    }

    /// Start FFmpeg at `at` seconds; the old decoder stops when its channel goes away.
    fn restart(&mut self, ctx: &egui::Context, at: f64) {
        let Some(p) = &self.info else { return };
        let (tx, rx) = mpsc::sync_channel::<Frame>(3);
        let (ff, src, c, fps, w, h) = (self.ff.clone(), self.source.clone(), ctx.clone(), p.fps, p.w, p.h);
        let at = at.max(0.0);
        let _ = std::thread::Builder::new().name("viewer-ffmpeg".into()).spawn(move || {
            use std::io::Read;
            let child = quiet(&mut std::process::Command::new(&ff))
                .args(["-v", "error", "-nostdin", "-ss", &format!("{at:.3}"), "-i"])
                .arg(&src)
                .args(["-an", "-sn", "-dn", "-vf", &format!("fps={fps:.4},scale={w}:{h}:flags=bilinear"), "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn();
            let Ok(mut child) = child else { return };
            if let Some(mut out) = child.stdout.take() {
                let n = w as usize * h as usize * 4;
                let mut i = 0u64;
                loop {
                    let mut buf = vec![0u8; n];
                    if out.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let pts = at + i as f64 / fps;
                    i += 1;
                    if tx.send((pts, buf)).is_err() {
                        break;
                    }
                    c.request_repaint();
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        self.rx = Some(rx);
        self.pending = None;
        self.done = false;
        self.start = at;
        self.shown = -1.0; // the last picture stays up until the first new one arrives
        self.restarted = Instant::now();
    }

    /// Show the newest frame due at `pos`. Restarts the decoder after a jump or when it fell behind.
    fn step(&mut self, ctx: &egui::Context, pos: f64) {
        if let Some(slot) = &self.probing {
            let r = slot.lock().take();
            if let Some(r) = r {
                self.probing = None;
                if let Ok(p) = r {
                    self.info = Some(p);
                    self.restart(ctx, pos);
                }
            }
        }
        let Some(p) = &self.info else { return };
        let (fps, w, h) = (p.fps, p.w as usize, p.h as usize);
        let mut latest = None;
        if let Some(rx) = &self.rx {
            loop {
                if self.pending.is_none() {
                    match rx.try_recv() {
                        Ok(f) => self.pending = Some(f),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.done = true;
                            break;
                        }
                    }
                }
                if self.pending.as_ref().is_some_and(|f| f.0 <= pos + 0.5 / fps) {
                    latest = self.pending.take();
                } else {
                    break;
                }
            }
        }
        if let Some((pts, bytes)) = latest {
            let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &bytes);
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("viewer-video", img, egui::TextureOptions::LINEAR)),
            }
            self.shown = pts;
        }
        let behind = self.shown >= 0.0 && self.shown < pos - 1.0 && self.pending.is_none() && !self.done && self.restarted.elapsed() > Duration::from_secs(2);
        // a jump back (loop or seek); a moment after a restart the sound may still report the old time
        let settled = self.restarted.elapsed() > Duration::from_millis(500);
        let back = settled && (pos < self.start - 0.05 || (self.shown > pos + 1.0 && self.pending.is_none()));
        if behind || back {
            self.restart(ctx, pos);
        }
    }
}

// ------------------------------------------------------------------ playback

struct Media {
    player: Player,
    video: Option<Video>,
    note: Option<String>,
    kind: Kind,
    playing: bool,
    looping: bool,
    muted: bool,
    volume: f32,
    ended_seen: u32,
    /// Our own clock, used when Windows cannot play the sound of a file (the pictures still run).
    clock: f64,
    since: Option<Instant>,
    scrub: Option<f32>,
}

impl Media {
    fn start(ctx: &egui::Context, source: &str, kind: Kind) -> Self {
        let (volume, looping) = (0.8f32, true);
        let player = Player::start(ctx, source, volume as f64, looping);
        let (video, note) = if kind == Kind::Clip {
            match ffmpeg() {
                Some(ff) => (Some(Video::new(ctx, ff, source)), None),
                None => (None, Some("Only the sound plays here: FFmpeg was not found, so the pictures cannot be shown. Use Open with the Windows app to watch it.".to_string())),
            }
        } else {
            (None, None)
        };
        Self { player, video, note, kind, playing: true, looping, muted: false, volume, ended_seen: 0, clock: 0.0, since: Some(Instant::now()), scrub: None }
    }

    fn sound_ok(&self) -> bool {
        self.player.status.lock().failed.is_none()
    }

    fn duration(&self) -> f64 {
        let d = self.player.status.lock().duration;
        if d > 0.0 { d } else { self.video.as_ref().and_then(|v| v.info.as_ref()).map(|p| p.duration).unwrap_or(0.0) }
    }

    fn pos(&self) -> f64 {
        if self.sound_ok() {
            return self.player.status.lock().now();
        }
        let p = self.clock + self.since.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
        let d = self.duration();
        if d > 0.0 { p.min(d) } else { p }
    }

    fn seek(&mut self, ctx: &egui::Context, to: f64) {
        let d = self.duration();
        let to = if d > 0.0 { to.clamp(0.0, d) } else { to.max(0.0) };
        self.player.send(Cmd::Seek(to));
        {
            let mut s = self.player.status.lock();
            s.pos = to;
            s.at = Some(Instant::now());
        }
        self.clock = to;
        if self.since.is_some() {
            self.since = Some(Instant::now());
        }
        if let Some(v) = &mut self.video {
            v.restart(ctx, to);
        }
    }

    fn set_playing(&mut self, ctx: &egui::Context, on: bool) {
        if on && !self.playing {
            let d = self.duration();
            if d > 0.0 && self.pos() >= d - 0.05 {
                self.seek(ctx, 0.0);
            }
        }
        self.playing = on;
        self.player.send(if on { Cmd::Play } else { Cmd::Pause });
        if on {
            self.since = Some(Instant::now());
        } else if let Some(t) = self.since.take() {
            self.clock += t.elapsed().as_secs_f64();
        }
    }

    /// Per frame: follow the end of the file, keep the pictures in step, and ask for the next frame.
    fn tick(&mut self, ctx: &egui::Context) {
        let ended = self.player.status.lock().ended;
        if ended != self.ended_seen {
            self.ended_seen = ended;
            if !self.looping {
                self.set_playing(ctx, false);
            }
        }
        if !self.sound_ok() {
            let d = self.duration();
            if d > 0.0 && self.pos() >= d {
                if self.looping {
                    self.clock = 0.0;
                    self.since = self.since.map(|_| Instant::now());
                } else {
                    self.set_playing(ctx, false);
                    self.clock = d;
                }
            }
        }
        let pos = self.pos();
        if let Some(v) = &mut self.video {
            v.step(ctx, pos);
        }
        if self.playing {
            let fps = self.video.as_ref().and_then(|v| v.info.as_ref()).map(|p| p.fps).unwrap_or(4.0);
            ctx.request_repaint_after(Duration::from_secs_f64((1.0 / fps).clamp(0.008, 0.25)));
        } else if self.video.as_ref().is_some_and(|v| v.tex.is_none() || v.pending.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn size(&self) -> Option<[u32; 2]> {
        if let Some(p) = self.video.as_ref().and_then(|v| v.info.as_ref()) {
            return Some([p.w, p.h]);
        }
        let s = self.player.status.lock().video;
        (s[0] > 0 && s[1] > 0).then_some(s)
    }
}

// ------------------------------------------------------------------ drawing

enum Act {
    Close,
    Copy,
    CopyFile,
    CopyPath,
    Save,
    Outside,
    Folder,
    PlayPause,
}

/// Draw the viewer when one is open (called every frame).
pub fn show(ctx: &egui::Context) {
    let Some(mut v) = STATE.lock().take() else { return };
    hooks(ctx);
    let mut acts: Vec<Act> = Vec::new();
    for k in std::mem::take(&mut v.keys) {
        match k {
            KeyAct::Close => acts.push(Act::Close),
            KeyAct::Copy => acts.push(Act::Copy),
            KeyAct::PlayPause => acts.push(Act::PlayPause),
            KeyAct::Jump(s) => {
                if let Some(m) = &mut v.media {
                    let to = m.pos() + s;
                    m.seek(ctx, to);
                }
            }
            KeyAct::Mute => {
                if let Some(m) = &mut v.media {
                    m.muted = !m.muted;
                    m.player.send(Cmd::Mute(m.muted));
                }
            }
        }
    }
    if let Some((text, err)) = NOTE.lock().take() {
        v.flash = Some((text, err, now(ctx)));
    }
    draw(ctx, &mut v, &mut acts);

    let mut keep = true;
    for a in acts {
        match a {
            Act::Close => keep = false,
            Act::Copy => {
                if v.kind == Kind::Picture {
                    *NOTE.lock() = Some(("Copying the picture\u{2026}".into(), false));
                    copy_picture(v.source.clone());
                } else if !is_web(&v.source) {
                    copy_file(&v.source);
                }
            }
            Act::CopyFile => copy_file(&v.source),
            Act::CopyPath => {
                ctx.copy_text(v.source.clone());
                *NOTE.lock() = Some(("Path copied".into(), false));
            }
            Act::Save => save_copy(v.source.clone(), v.name.clone()),
            Act::Outside => {
                keep = false;
                open_outside(&v.source);
            }
            Act::Folder => show_in_folder(&v.source),
            Act::PlayPause => {
                if let Some(m) = &mut v.media {
                    let on = !m.playing;
                    m.set_playing(ctx, on);
                }
            }
        }
    }
    if keep {
        let mut g = STATE.lock();
        if g.is_none() {
            *g = Some(v);
        }
    }
}

fn draw(ctx: &egui::Context, v: &mut Viewer, acts: &mut Vec<Act>) {
    let t = now(ctx);
    let screen = ctx.content_rect();
    let appear = egui::emath::easing::cubic_out(((t - v.born) / 0.16).clamp(0.0, 1.0) as f32);
    if appear < 1.0 {
        ctx.request_repaint();
    }

    // finish loading a picture
    if let Some(slot) = &v.loading {
        let r = slot.lock().take();
        if let Some(r) = r {
            v.loading = None;
            match r {
                Ok(d) => {
                    let first = d.frames.first().map(|f| vec2(f.0.resolution()[0] as f32, f.0.resolution()[1] as f32)).unwrap_or(Vec2::splat(1.0));
                    let frames: Vec<_> = d.frames.into_iter().enumerate().map(|(i, (img, delay))| (ctx.load_texture(format!("viewer-pic-{i}"), img, egui::TextureOptions::LINEAR), delay)).collect();
                    let total = frames.iter().map(|f| f.1).sum();
                    v.pic = Some(Picture { frames, total, size: first, full: d.full });
                }
                Err(e) => v.error = Some(format!("Cannot preview this picture. {e}")),
            }
        }
    }
    if let Some(m) = &mut v.media {
        m.tick(ctx);
    }

    // ---- sizes
    let avail = vec2((screen.width() * 0.86 - 48.0).max(320.0), (screen.height() * 0.84 - if v.kind == Kind::Picture { 90.0 } else { 150.0 }).max(240.0));
    let stage = match v.kind {
        _ if v.error.is_some() => vec2(avail.x.min(440.0), 120.0),
        Kind::Picture => match &v.pic {
            Some(p) => {
                p.size * (avail.x / p.size.x).min(avail.y / p.size.y).min(4.0)
            }
            None => vec2(avail.x.min(440.0), 240.0f32.min(avail.y)),
        },
        Kind::Clip => match v.media.as_ref().and_then(|m| m.size()) {
            Some([w, h]) => {
                let (w, h) = (w as f32, h as f32);
                let k = (avail.x / w).min(avail.y / h).min(3.0);
                vec2(w * k, h * k)
            }
            None => {
                let w = avail.x.min(960.0).min(avail.y * 16.0 / 9.0);
                vec2(w, w * 9.0 / 16.0)
            }
        },
        Kind::Sound => vec2(avail.x.min(420.0), avail.y.min(212.0)),
    };
    let media = v.media.is_some() && v.error.is_none();
    let (pad_x, pad_top, pad_bottom, head_h, gap) = (18.0, 16.0, 18.0, 44.0, 16.0);
    let bar_h = if media { 16.0 + 38.0 } else { 0.0 };
    let min_w = if v.kind == Kind::Picture { 475.0 } else { 620.0 };
    let card_size = vec2((stage.x + pad_x * 2.0).max(min_w).min(screen.width() - 16.0), pad_top + head_h + gap + stage.y + bar_h + pad_bottom);
    let card = Rect::from_center_size(screen.center(), card_size * (0.98 + 0.02 * appear));

    egui::Area::new(egui::Id::unique("media-viewer"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let p = ui.painter().clone();
            // backdrop: click to close
            let back = ui.interact(screen, egui::Id::unique("viewer-backdrop"), Sense::click());
            p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 7, 12, (0xDB as f32 * appear) as u8));
            if back.clicked() {
                acts.push(Act::Close);
            }
            // the card swallows clicks so they don't close it
            let card_hit = ui.interact(card, egui::Id::unique("viewer-card"), Sense::click());
            p.add(fx::raised(ui.ctx(), card, 16.0, theme::raised()));
            p.rect_stroke(card, CornerRadius::same(16), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xB5, 0xBF, 0xFF, 0x55)), egui::StrokeKind::Inside);
            let fade = |c: Color32| c.gamma_multiply(appear);

            // ---- header: kind, name and details, then open elsewhere / show in folder / close
            let head = Rect::from_min_size(card.min + vec2(pad_x, pad_top), vec2(card.width() - pad_x * 2.0, head_h));
            let glyph = match v.kind {
                Kind::Picture => PHOTO,
                Kind::Clip => VIDEO,
                Kind::Sound => MUSIC,
            };
            p.text(pos2(head.left() + 2.0, head.center().y), egui::Align2::LEFT_CENTER, glyph, egui::FontId::new(16.0, theme::icons()), fade(theme::accent2()));
            let mut x = head.right();
            let mut head_btn = |ui: &mut egui::Ui, glyph: &str, color: Color32, tip: &str| {
                x -= 36.0;
                let r = Rect::from_min_size(pos2(x, head.center().y - 18.0), vec2(36.0, 36.0));
                x -= 6.0;
                ui.put(r, egui::Button::new(theme::icon(glyph, 15.0).color(color)).corner_radius(CornerRadius::same(8)))
                    .on_hover_text(tip)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            };
            if head_btn(ui, ic::CLOSE, fx::rgb(0xFF90AA), "Close (Esc)") {
                acts.push(Act::Close);
            }
            if !is_web(&v.source) && head_btn(ui, FOLDER_OPEN, fx::rgb(0xFFD58A), "Show in folder") {
                acts.push(Act::Folder);
            }
            if head_btn(ui, OPEN_OUT, fx::rgb(0x8DD7FF), "Open with the Windows app") {
                acts.push(Act::Outside);
            }
            let title = Rect::from_min_max(pos2(head.left() + 30.0, head.top()), pos2(x - 4.0, head.bottom()));
            let size = v.bytes.map(size_text);
            let mut meta = match (&v.error, v.kind) {
                (Some(e), _) => e.clone(),
                (None, Kind::Picture) => match &v.pic {
                    Some(pic) => {
                        let mut parts = vec![format!("{} \u{00D7} {}", pic.full[0], pic.full[1])];
                        parts.extend(size.clone());
                        parts.push("Scroll to zoom, drag to pan, double-click to fit".into());
                        parts.join("  \u{00B7}  ")
                    }
                    None => "Opening\u{2026}".into(),
                },
                (None, _) => {
                    let mut parts = Vec::new();
                    if let Some([w, h]) = v.media.as_ref().and_then(|m| m.size()) {
                        parts.push(format!("{w} \u{00D7} {h}"));
                    }
                    parts.extend(size.clone());
                    parts.join("  \u{00B7}  ")
                }
            };
            let mut meta_color = if v.error.is_some() { theme::DANGER } else { theme::muted() };
            if let Some(m) = &v.media
                && let Some(f) = m.player.status.lock().failed.clone()
            {
                if m.kind == Kind::Sound || m.video.is_none() {
                    meta = format!("Playback unavailable. {f}");
                    meta_color = theme::DANGER;
                } else {
                    meta = format!("{meta}  \u{00B7}  No sound: {f}");
                }
            }
            if let Some((text, err, at)) = &v.flash {
                if t - at < 2.2 {
                    meta = text.clone();
                    meta_color = if *err { theme::DANGER } else { MINT };
                    ui.ctx().request_repaint_after(Duration::from_millis(250));
                } else {
                    v.flash = None;
                }
            }
            let mut tu = ui.new_child(egui::UiBuilder::new().max_rect(title).layout(egui::Layout::top_down(egui::Align::Min)));
            tu.spacing_mut().item_spacing.y = 2.0;
            let name = tu.add(egui::Label::new(RichText::new(&v.name).size(16.0).family(theme::bold()).color(fade(theme::text()))).truncate().sense(Sense::click())).on_hover_text(&v.source);
            tu.add(egui::Label::new(RichText::new(&meta).size(13.0).color(fade(meta_color))).truncate()).on_hover_text(&meta);
            let head_hit = card_hit.union(name);

            // ---- the stage
            let stage_rect = Rect::from_min_size(pos2(card.center().x - stage.x / 2.0, head.bottom() + gap), stage);
            let stage_resp = if v.error.is_some() {
                p.text(stage_rect.center(), egui::Align2::CENTER_CENTER, ic::WARN, egui::FontId::new(34.0, theme::icons()), fade(theme::DANGER.gamma_multiply(0.7)));
                ui.interact(stage_rect, egui::Id::unique("viewer-stage"), Sense::click())
            } else {
                match v.kind {
                    Kind::Picture => picture_stage(ui, v, stage_rect, appear),
                    Kind::Clip => clip_stage(ui, v, stage_rect, appear, acts),
                    Kind::Sound => sound_stage(ui, v, stage_rect, t),
                }
            };

            // ---- right-click menu on the picture / video / sound and the header
            let mut menu = |ui: &mut egui::Ui| {
                let row = |ui: &mut egui::Ui, glyph: &str, color: u32, text: &str, keys: &str| {
                    ui.add(egui::Button::new((theme::icon(glyph, 13.0).color(fx::rgb(color)), RichText::new(format!("  {text}")))).shortcut_text(keys)).clicked()
                };
                let pic = v.kind == Kind::Picture;
                let web = is_web(&v.source);
                if pic && v.error.is_none() && row(ui, ic::COPY, 0x67F0DA, "Copy picture", "Ctrl+C") {
                    acts.push(Act::Copy);
                    ui.close();
                }
                if !pic && v.error.is_none() && row(ui, ic::PLAY, 0x9EE7FF, "Play / pause", "Space") {
                    acts.push(Act::PlayPause);
                    ui.close();
                }
                if !web && v.error.is_none() && row(ui, ic::COPY, 0x8FD3FF, "Copy file", if pic { "" } else { "Ctrl+C" }) {
                    acts.push(Act::CopyFile);
                    ui.close();
                }
                if row(ui, LINK, 0x93C5FD, if web { "Copy address" } else { "Copy path" }, "") {
                    acts.push(Act::CopyPath);
                    ui.close();
                }
                ui.separator();
                if v.error.is_none() && row(ui, ic::SAVE, 0xC4B5FD, "Save a copy as\u{2026}", "") {
                    acts.push(Act::Save);
                    ui.close();
                }
                if row(ui, OPEN_OUT, 0xFFD58A, "Open with the Windows app", "") {
                    acts.push(Act::Outside);
                    ui.close();
                }
                if !web && row(ui, FOLDER_OPEN, 0xFFD58A, "Show in folder", "") {
                    acts.push(Act::Folder);
                    ui.close();
                }
                ui.separator();
                if row(ui, ic::CLOSE, 0xA1A1AA, "Close", "Esc") {
                    acts.push(Act::Close);
                    ui.close();
                }
            };
            if stage_resp.context_menu(&mut menu).is_none() {
                head_hit.context_menu(&mut menu);
            }

            // ---- player controls
            if media && let Some(m) = &mut v.media {
                let bar = Rect::from_min_size(pos2(card.left() + pad_x, stage_rect.bottom() + 16.0), vec2(card.width() - pad_x * 2.0, 38.0));
                controls(ui, m, bar, acts);
            }
        });
}

fn picture_stage(ui: &mut egui::Ui, v: &mut Viewer, r: Rect, appear: f32) -> egui::Response {
    let resp = ui.interact(r, egui::Id::unique("viewer-stage"), Sense::click_and_drag());
    let Some(pic) = &v.pic else {
        crate::fx::paint_morph_dots(ui.painter(), r.center(), 14.0, ui.input(|i| i.time) as f32);
        ui.ctx().request_repaint();
        return resp;
    };
    let size = r.size();
    let clamp = |pan: Vec2, zoom: f32| -> Vec2 {
        let ex = size * (zoom - 1.0);
        vec2(pan.x.clamp(-ex.x, 0.0), pan.y.clamp(-ex.y, 0.0))
    };
    // zoom around the pointer: the point under it stays put
    if resp.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = (scroll * 0.0033).exp() * pinch;
        if (factor - 1.0).abs() > 1e-4
            && let Some(at) = resp.hover_pos()
        {
            let p = at - r.min;
            let z0 = v.zoom;
            let z = (z0 * factor).clamp(1.0, 12.0);
            let u = (p - v.pan) / z0;
            v.pan = if z <= 1.0 { Vec2::ZERO } else { clamp(p - u * z, z) };
            v.zoom = z;
        }
    }
    if resp.double_clicked() {
        v.zoom = 1.0;
        v.pan = Vec2::ZERO;
    } else if resp.dragged() && v.zoom > 1.0 {
        v.pan = clamp(v.pan + resp.drag_delta(), v.zoom);
    }
    let cursor = if v.zoom <= 1.0 {
        egui::CursorIcon::ZoomIn
    } else if resp.dragged() {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::Grab
    };
    let resp = resp.on_hover_cursor(cursor);

    // which frame (animated GIFs loop on the app's clock)
    let tex = if pic.frames.len() > 1 && pic.total > 0.0 {
        let mut at = (ui.input(|i| i.time) as f32) % pic.total;
        let mut pick = &pic.frames[0];
        for f in &pic.frames {
            pick = f;
            if at < f.1 {
                break;
            }
            at -= f.1;
        }
        ui.ctx().request_repaint_after(Duration::from_secs_f32(pick.1.min(0.1)));
        &pick.0
    } else {
        &pic.frames[0].0
    };
    let uv_min = (-v.pan / (size * v.zoom)).to_pos2();
    let uv = Rect::from_min_size(uv_min, Vec2::splat(1.0 / v.zoom));
    ui.painter().add(egui::Shape::Rect(
        egui::epaint::RectShape::filled(r, CornerRadius::same(12), Color32::WHITE.gamma_multiply(appear)).with_texture(tex.id(), uv),
    ));
    resp
}

fn clip_stage(ui: &mut egui::Ui, v: &mut Viewer, r: Rect, appear: f32, acts: &mut Vec<Act>) -> egui::Response {
    let resp = ui.interact(r, egui::Id::unique("viewer-stage"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(12), Color32::BLACK.gamma_multiply(appear));
    let Some(m) = &v.media else { return resp };
    if let Some(tex) = m.video.as_ref().and_then(|v| v.tex.as_ref()) {
        p.add(egui::Shape::Rect(
            egui::epaint::RectShape::filled(r, CornerRadius::same(12), Color32::WHITE.gamma_multiply(appear)).with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))),
        ));
    } else if let Some(note) = &m.note {
        let g = p.layout(note.clone(), egui::FontId::proportional(13.5), theme::muted(), (r.width() - 60.0).max(120.0));
        p.galley(r.center() - g.size() / 2.0, g, theme::muted());
    } else if let Some(Some(Some(e))) = m.video.as_ref().and_then(|v| v.probing.as_ref()).map(|s| s.lock().as_ref().map(|r| r.as_ref().err().cloned())) {
        p.text(r.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::proportional(13.0), theme::DANGER);
    } else {
        fx::paint_morph_dots(p, r.center(), 14.0, ui.input(|i| i.time) as f32);
    }
    if !m.playing {
        // a calm play mark while paused
        let c = r.center();
        p.circle_filled(c, 30.0, Color32::from_black_alpha(140));
        p.text(c + vec2(2.0, 0.0), egui::Align2::CENTER_CENTER, ic::PLAY, egui::FontId::new(24.0, theme::icons()), Color32::WHITE);
    }
    if resp.clicked() {
        acts.push(Act::PlayPause);
    }
    resp
}

fn sound_stage(ui: &mut egui::Ui, v: &mut Viewer, r: Rect, t: f64) -> egui::Response {
    let resp = ui.interact(r, egui::Id::unique("viewer-stage"), Sense::click());
    let playing = v.media.as_ref().is_some_and(|m| m.playing && m.sound_ok());
    const HEIGHTS: [f32; 17] = [15., 34., 56., 27., 70., 106., 52., 34., 82., 63., 43., 98., 69., 30., 45., 24., 12.];
    let pitch = 10.0;
    let x0 = r.center().x - pitch * HEIGHTS.len() as f32 / 2.0 + 2.0;
    let ctx = ui.ctx().clone();
    let p = ui.painter();
    for (i, h) in HEIGHTS.iter().enumerate() {
        // a quiet pulse only while playing, each bar a little after the one before
        let alpha = if playing {
            let ph = ((t - i as f64 * 0.049).max(0.0) / 0.64) % 2.0;
            let k = if ph < 1.0 { ph } else { 2.0 - ph } as f32;
            1.0 - 0.72 * k
        } else {
            1.0
        };
        let bar = Rect::from_center_size(pos2(x0 + i as f32 * pitch + 3.0, r.center().y), vec2(6.0, h.min(r.height())));
        p.add(fx::gradient_rect(&ctx, bar, 1.0, vec2(0.0, 1.0), ICE.gamma_multiply(alpha), MINT.gamma_multiply(alpha)));
    }
    if playing {
        ctx.request_repaint_after(Duration::from_millis(33));
    }
    resp
}

/// A slim bar in the app's colours. Returns the value while it is clicked or dragged.
fn slider(ui: &mut egui::Ui, r: Rect, id: &str, value: f32) -> (Option<f32>, bool) {
    let resp = ui.interact(r, egui::Id::unique(("viewer-bar", id)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut v = value.clamp(0.0, 1.0);
    let mut set = None;
    if (resp.clicked() || resp.dragged() || resp.drag_started())
        && let Some(at) = resp.interact_pointer_pos()
    {
        v = ((at.x - r.left()) / r.width().max(1.0)).clamp(0.0, 1.0);
        set = Some(v);
    }
    let ctx = ui.ctx().clone();
    let p = ui.painter();
    let track = Rect::from_center_size(r.center(), vec2(r.width(), 5.0));
    p.rect_filled(track, CornerRadius::same(3), theme::hover());
    p.rect_stroke(track, CornerRadius::same(3), Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
    let fill = Rect::from_min_size(track.min, vec2(track.width() * v, track.height()));
    if fill.width() >= 1.0 {
        p.add(fx::gradient_rect(&ctx, fill, 2.5, vec2(1.0, 0.0), ICE, MINT));
    }
    let knob = Rect::from_min_size(pos2(r.left() + (r.width() - 10.0).max(0.0) * v, r.center().y - 7.0), vec2(10.0, 14.0));
    p.rect_filled(knob, CornerRadius::same(2), if resp.hovered() || resp.dragged() { MINT } else { Color32::WHITE });
    p.rect_stroke(knob, CornerRadius::same(2), Stroke::new(1.0, ICE), egui::StrokeKind::Inside);
    (set, resp.dragged())
}

fn controls(ui: &mut egui::Ui, m: &mut Media, bar: Rect, acts: &mut Vec<Act>) {
    let ctx = ui.ctx().clone();
    let y = bar.center().y;
    let small = |ui: &mut egui::Ui, r: Rect, glyph: &str, color: Color32, tip: &str| -> bool {
        ui.put(r, egui::Button::new(theme::icon(glyph, 14.0).color(color)).corner_radius(CornerRadius::same(8))).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    };
    // play / pause
    let play = Rect::from_min_size(bar.min, vec2(38.0, 38.0));
    if small(ui, play, if m.playing { ic::PAUSE } else { ic::PLAY }, theme::text(), "Play / pause (Space)") {
        acts.push(Act::PlayPause);
    }
    // time
    let dur = m.duration();
    let pos = m.scrub.map(|s| s as f64 * dur).unwrap_or_else(|| m.pos());
    let time = format!("{} / {}", clock_text(pos), clock_text(dur));
    let tg = ui.painter().layout_no_wrap(time, theme::mono(13.0), theme::text());
    let tx = play.right() + 10.0;
    let tw = tg.size().x;
    ui.painter().galley(pos2(tx, y - tg.size().y / 2.0), tg, theme::text());
    // right side: repeat, mute, volume
    let vol = Rect::from_min_size(pos2(bar.right() - 90.0, y - 11.0), vec2(90.0, 22.0));
    let mute = Rect::from_min_size(pos2(vol.left() - 10.0 - 34.0, y - 17.0), vec2(34.0, 34.0));
    let lp = Rect::from_min_size(pos2(mute.left() - 4.0 - 34.0, y - 17.0), vec2(34.0, 34.0));
    if small(ui, lp, REPEAT, if m.looping { theme::accent2() } else { theme::muted() }, if m.looping { "Repeat is on" } else { "Repeat is off" }) {
        m.looping = !m.looping;
        m.player.send(Cmd::Loop(m.looping));
    }
    if small(ui, mute, if m.muted { MUTED } else { SPEAKER }, theme::text(), if m.muted { "Unmute (M)" } else { "Mute (M)" }) {
        m.muted = !m.muted;
        m.player.send(Cmd::Mute(m.muted));
    }
    if let (Some(nv), _) = slider(ui, vol, "volume", m.volume) {
        m.volume = nv;
        m.player.send(Cmd::Volume(nv as f64));
        if m.muted && nv > 0.0 {
            m.muted = false;
            m.player.send(Cmd::Mute(false));
        }
    }
    // seek
    let seek = Rect::from_min_max(pos2(tx + tw.max(96.0) + 12.0, y - 11.0), pos2(lp.left() - 8.0, y + 11.0));
    if seek.width() > 20.0 {
        let shown = if dur > 0.0 { (pos / dur) as f32 } else { 0.0 };
        let (set, dragging) = slider(ui, seek, "seek", shown);
        if dragging {
            m.scrub = set.or(m.scrub);
        } else if let Some(s) = set.or(m.scrub.take()) {
            m.scrub = None;
            if dur > 0.0 {
                m.seek(&ctx, s as f64 * dur);
            }
        }
    }
}
