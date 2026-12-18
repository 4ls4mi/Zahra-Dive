//! Zahra inside the Studio: her pointer points out what matters in the chat. It flies to the thing,
//! taps it, draws a glowing halo round it with a few words, and leaves. The Studio does this itself:
//! the Zahra app does not need to be open, and nothing is spoken.
//!
//! - The chat view calls `note` for what it draws (new images, videos, links, file paths, questions,
//!   errors, changed files, a finished answer): fresh things get one visit each.
//! - Buttons and rows register as `anchor`s by name; `point_at` sends her to one (fix-it hints,
//!   a chat that finished in another tab, what is new after an update).
//! - `flash` is a quick tap for a copy.
//! - While the window is in the background she waits; when you come back she shows what happened.
//!
//! `paint` runs last every frame (from `Studio::draw`).

use crate::guide_art as art;
use crate::theme::{self, ic};
use eframe::egui::{self, Color32, Pos2, Rect, pos2, vec2};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

/// What she is pointing at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    Image,
    Video,
    Link,
    Path,
    Question,
    /// the answer that finished while you were away
    Answer,
    /// a file the chat changed
    Changed,
    Error,
    /// something to fix before it can work (engine, model)
    Fix,
    Copied,
    /// a new feature, after an update
    New,
    /// a chat in another tab finished
    Finished,
}

impl Spot {
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Spot::Image => (ic::SPARK, "New image"),
            Spot::Video => (ic::PLAY, "New video"),
            Spot::Link => (ic::SEARCH, "Link"),
            Spot::Path => (ic::FOLDER, "File \u{2014} click to open"),
            Spot::Question => (ic::INFO, "Waiting for your answer"),
            Spot::Answer => (ic::CHECK, "Here\u{2019}s the answer"),
            Spot::Changed => (ic::SAVE, "Changed"),
            Spot::Error => (ic::WARN, "Something went wrong"),
            Spot::Fix => (ic::SETTINGS, "Fix this first"),
            Spot::Copied => (ic::COPY, "Copied"),
            Spot::New => (ic::SPARK, "New"),
            Spot::Finished => (ic::CHECK, "Finished"),
        }
    }

    fn ink(self) -> Color32 {
        match self {
            Spot::Image | Spot::Video | Spot::New => theme::PINK,
            Spot::Link | Spot::Copied | Spot::Answer | Spot::Finished => theme::accent2(),
            Spot::Path | Spot::Changed => theme::accent(),
            Spot::Question | Spot::Fix => theme::WARN,
            Spot::Error => theme::DANGER,
        }
    }

    /// Seconds she stays once there (a copy is just a quick tap).
    fn stay(self) -> f64 {
        match self {
            Spot::Copied => 0.55,
            Spot::Changed => 1.6,
            Spot::Fix | Spot::New => 3.4,
            _ => 2.6,
        }
    }

    fn fly(self) -> f64 {
        if self == Spot::Copied { 0.3 } else { 0.65 }
    }

    /// The image or video kind of a file, by its extension.
    pub fn of_file(path: &str) -> Spot {
        let ext = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
        if ["mp4", "webm", "mov", "mkv", "avi", "gif"].contains(&ext.as_str()) { Spot::Video } else { Spot::Image }
    }
}

const TAP: f64 = 0.2;
const LEAVE: f64 = 0.5;
/// At most this many waiting visits; older ones are dropped so she never nags.
const MAX_QUEUE: usize = 6;
/// The same hint (fix-it, finished tab) at most this often, in seconds.
const HINT_GAP: f64 = 20.0;

/// Features to show once after an update: (anchor, words). Add a line when a feature ships.
const WHATS_NEW: &[(&str, &str)] = &[
    ("zahra-switch", "New: turn Zahra on or off here"),
    ("run-pill", "New: right-click to load or unload the local model"),
];

struct Target {
    id: egui::Id,
    spot: Spot,
    label: Option<String>,
    /// a registered anchor it follows (point_at), else the rect the chat view reports
    anchor: Option<String>,
    rect: Rect,
    clip: Rect,
    /// the frame it was last drawn in (gone from screen once it stops being drawn)
    frame: u64,
    queued_at: f64,
}

struct Visit {
    target: Target,
    start: f64,
    from: Pos2,
}

#[derive(Default)]
struct Guide {
    on: Option<bool>,
    seen: HashSet<egui::Id>,
    queue: VecDeque<Target>,
    visit: Option<Visit>,
    trail: VecDeque<(Pos2, f64)>,
    last_tip: Option<Pos2>,
    /// name → (rect, clip, frame)
    anchors: HashMap<String, (Rect, Rect, u64)>,
    hinted: HashMap<String, f64>,
    hints: u64,
    news_checked: bool,
    /// the window was in the background since this time
    away_since: Option<f64>,
}

static GUIDE: Mutex<Option<Guide>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Guide) -> R) -> R {
    let mut g = GUIDE.lock().unwrap();
    f(g.get_or_insert_with(Guide::default))
}

/// Turn the pointer on or off (Settings); on by default.
pub fn set_enabled(on: bool) {
    with(|g| {
        if g.on == Some(on) {
            return;
        }
        g.on = Some(on);
        if !on {
            g.queue.clear();
            g.visit = None;
        }
    });
}

fn enabled(g: &Guide) -> bool {
    g.on.unwrap_or(true)
}

fn push(g: &mut Guide, t: Target, front: bool) {
    if front {
        g.queue.push_front(t);
    } else {
        g.queue.push_back(t);
    }
    while g.queue.len() > MAX_QUEUE {
        g.queue.pop_front();
    }
}

/// The chat view drew something she can point at. `fresh`: it is new since the chat was opened
/// (only fresh things get a visit, once each).
pub fn note(ui: &egui::Ui, id: egui::Id, spot: Spot, rect: Rect, fresh: bool) {
    note_label(ui, id, spot, rect, fresh, None);
}

/// `note` with her own words (e.g. "Changed main.rs").
pub fn note_label(ui: &egui::Ui, id: egui::Id, spot: Spot, rect: Rect, fresh: bool, label: Option<String>) {
    let frame = ui.ctx().cumulative_frame_nr();
    let now = ui.input(|i| i.time);
    let clip = ui.clip_rect();
    with(|g| {
        if let Some(v) = g.visit.as_mut().filter(|v| v.target.id == id) {
            v.target.rect = rect;
            v.target.clip = clip;
            v.target.frame = frame;
        }
        if let Some(t) = g.queue.iter_mut().find(|t| t.id == id) {
            t.rect = rect;
            t.clip = clip;
            t.frame = frame;
            return;
        }
        if !g.seen.insert(id) || !fresh || !enabled(g) {
            return;
        }
        // a finished answer comes first when she catches you up
        let front = spot == Spot::Answer;
        push(g, Target { id, spot, label, anchor: None, rect, clip, frame, queued_at: now }, front);
    });
}

/// A button or row she can be sent to by name (call it every frame the thing is drawn).
pub fn anchor(ui: &egui::Ui, name: &str, rect: Rect) {
    let frame = ui.ctx().cumulative_frame_nr();
    let clip = ui.clip_rect();
    with(|g| {
        g.anchors.insert(name.to_string(), (rect, clip, frame));
    });
}

/// Send her to the anchor `name` with these words (at most once every 20 s for the same name).
pub fn point_at(ctx: &egui::Context, name: &str, spot: Spot, label: &str) {
    let now = ctx.input(|i| i.time);
    with(|g| {
        if !enabled(g) || g.hinted.get(name).is_some_and(|t| now - t < HINT_GAP) {
            return;
        }
        g.hinted.insert(name.to_string(), now);
        g.hints += 1;
        let id = egui::Id::new(("hint", name, g.hints));
        let (rect, clip, frame) = g.anchors.get(name).copied().unwrap_or((Rect::NOTHING, Rect::NOTHING, 0));
        push(g, Target { id, spot, label: Some(label.to_string()), anchor: Some(name.to_string()), rect, clip, frame, queued_at: now }, spot == Spot::Fix);
    });
    ctx.request_repaint();
}

/// A quick tap on what you just copied.
pub fn flash(ui: &egui::Ui, rect: Rect) {
    let frame = ui.ctx().cumulative_frame_nr();
    let now = ui.input(|i| i.time);
    let clip = ui.clip_rect();
    with(|g| {
        if !enabled(g) {
            return;
        }
        g.hints += 1;
        let id = egui::Id::new(("copied", g.hints));
        push(g, Target { id, spot: Spot::Copied, label: None, anchor: None, rect, clip, frame, queued_at: now }, true);
        // a copy is an answer to your own click: it does not wait behind other visits
        if g.visit.as_ref().is_some_and(|v| v.target.spot != Spot::Copied) {
            g.visit = None;
        }
    });
    ui.ctx().request_repaint();
}

fn shown(t: &Target, frame: u64) -> bool {
    frame.saturating_sub(t.frame) <= 1 && t.clip.intersects(t.rect) && t.clip.contains(t.rect.center())
}

/// The file that remembers which new features were already shown.
fn news_file() -> Option<std::path::PathBuf> {
    if std::env::var_os("STUDIO_GUIDE_DEMO").is_some() || std::env::var_os("STUDIO_RTL_DEMO").is_some() {
        return Some(std::env::temp_dir().join("alsami-guide-demo-seen.txt"));
    }
    std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("CodeStudio").join("zahra-shown-features.txt"))
}

/// After an update: point once at each feature on the list not shown before.
fn whats_new(ctx: &egui::Context) {
    let Some(path) = news_file() else { return };
    let seen = std::fs::read_to_string(&path).unwrap_or_default();
    let mut all: Vec<&str> = seen.lines().collect();
    for (name, words) in WHATS_NEW {
        if !all.contains(name) {
            point_at(ctx, name, Spot::New, words);
            all.push(name);
        }
    }
    if all.len() != seen.lines().count() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, all.join("\n"));
    }
}

/// True once the window came back after being in the background for a while (`secs` or more):
/// the chat view uses it to catch you up.
pub fn back_after(ctx: &egui::Context, secs: f64) -> bool {
    let now = ctx.input(|i| i.time);
    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    with(|g| {
        if !focused {
            g.away_since.get_or_insert(now);
            return false;
        }
        g.away_since.take().is_some_and(|t| now - t >= secs)
    })
}

/// Draw her above everything (called once per frame, last).
pub fn paint(ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let screen = ctx.content_rect();
    let light = theme::is_light();
    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    let check_news = with(|g| {
        let first = !g.news_checked && frame > 90 && enabled(g);
        if first {
            g.news_checked = true;
        }
        first
    });
    if check_news {
        whats_new(ctx);
    }
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("zahra-guide")));
    let busy = with(|g| {
        // targets that follow an anchor take its latest place
        let anchors = &g.anchors;
        for t in g.queue.iter_mut().chain(g.visit.as_mut().map(|v| &mut v.target)) {
            if let Some((rect, clip, f)) = t.anchor.as_ref().and_then(|a| anchors.get(a)) {
                (t.rect, t.clip, t.frame) = (*rect, *clip, *f);
            }
        }
        // in the background she waits (and nothing expires), so she can catch you up
        if !focused {
            for t in g.queue.iter_mut() {
                t.queued_at = now;
            }
            return false;
        }
        // start the next visit: the first waiting thing that is on screen now
        if g.visit.is_none() {
            g.queue.retain(|t| now - t.queued_at < 15.0);
            if let Some(i) = g.queue.iter().position(|t| shown(t, frame)) {
                let target = g.queue.remove(i).unwrap();
                let from = g.last_tip.filter(|q| screen.contains(*q)).unwrap_or(pos2(screen.right() - 60.0, screen.bottom() - 40.0));
                g.trail.clear();
                g.visit = Some(Visit { target, start: now, from });
            }
        }
        let Some(v) = g.visit.as_ref() else {
            g.trail.clear();
            return !g.queue.is_empty();
        };
        let spot = v.target.spot;
        let (fly_t, stay) = (spot.fly(), spot.stay());
        let total = fly_t + TAP + stay + LEAVE;
        let e = now - v.start;
        // it scrolled away or its chat closed: leave early
        if e >= total || (!shown(&v.target, frame) && e > 0.1) {
            g.visit = None;
            return true;
        }
        let r = v.target.rect;
        let ink = spot.ink();
        let tap = pos2(r.left() + (r.width() * 0.18).clamp(8.0, 40.0), r.center().y);
        // her pointer: fly in, tap, rest beside it, then drift off and fade
        let fly = art::ease_in_out((e / fly_t) as f32);
        let rest = tap + vec2(10.0, 12.0);
        let mut tip = v.from + (tap - v.from) * fly;
        let mut alpha = 1.0;
        let mut squash = 1.0;
        if e > fly_t {
            let k = ((e - fly_t) / TAP) as f32;
            squash = 1.0 - 0.18 * (k.min(1.0) * std::f32::consts::PI).sin();
            tip = tap + (rest - tap) * art::ease_out(((e - fly_t - TAP) / 0.35).clamp(0.0, 1.0) as f32);
        }
        let leave = ((e - (fly_t + TAP + stay)) / LEAVE).clamp(0.0, 1.0) as f32;
        if leave > 0.0 {
            tip += vec2(18.0, 26.0) * art::ease_in(leave);
            alpha = 1.0 - leave;
        }
        // halo, shine, sparkles and her words round the thing
        if e > fly_t {
            let since = (e - fly_t) as f32;
            let track = art::Track::new(r.expand(5.0), 10.0);
            let from = track.nearest(tap);
            let grow = art::ease_out(since / 0.55);
            art::halo(&p, &track, from, grow, since.max(0.0) * 170.0, ink, alpha, light);
            art::ripple(&p, tap, (since / 0.6).min(1.0), ink);
            if since < 0.9 {
                art::sweep(&p, r, ((since - 0.15) / 0.6).clamp(0.0, 1.0), ink, light);
            }
            for (k, c) in [(0.0, r.right_top()), (0.35, r.left_bottom()), (0.7, r.right_bottom())] {
                let v = ((since - 0.25 - k) / 0.7).clamp(0.0, 1.0);
                if v > 0.0 && v < 1.0 {
                    art::sparkle(&p, c, 7.0, (v * std::f32::consts::PI).sin(), since * 2.0, ink, light);
                }
            }
            let (glyph, words) = spot.words();
            let text = v.target.label.as_deref().unwrap_or(words);
            let w = art::words(&p, glyph, text, None);
            let mut at = pos2(r.left(), r.top() - w.size.y - 8.0);
            if at.y < v.target.clip.top().max(screen.top()) {
                at.y = r.bottom() + 8.0;
            }
            at.x = at.x.clamp(screen.left() + 4.0, (screen.right() - w.size.x - 4.0).max(screen.left() + 4.0));
            let a = art::ease_out(since / 0.4) * alpha;
            art::chip(&p, Rect::from_min_size(at, w.size), &w, ink, a, 0.0, light);
        }
        let from = v.from;
        if e < fly_t + TAP + 0.4 {
            g.trail.push_back((tip, now));
        }
        while g.trail.front().is_some_and(|(_, t)| now - t > 0.45) {
            g.trail.pop_front();
        }
        art::trail(&p, &g.trail, now, 0.45, light);
        let dir = if e < fly_t { tap - from } else { vec2(-0.4, -1.0) };
        art::pointer(&p, tip, 22.0, art::aim(dir), squash, alpha);
        g.last_tip = Some(tip);
        true
    });
    if busy {
        ctx.request_repaint();
    }
}

/// The file a Write or Edit tool changes, from its input (JSON, possibly still streaming).
pub fn changed_file(name: &str, input: &str) -> Option<String> {
    if !matches!(name, "Write" | "Edit" | "MultiEdit" | "NotebookEdit") {
        return None;
    }
    let key = if name == "NotebookEdit" { "\"notebook_path\"" } else { "\"file_path\"" };
    let rest = &input[input.find(key)? + key.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    let path = rest[..end].replace("\\\\", "\\");
    let file = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
    (!file.is_empty()).then_some(file)
}

#[cfg(test)]
mod tests {
    use super::{Spot, changed_file};

    #[test]
    fn media_kind_by_extension() {
        assert_eq!(Spot::of_file(r"C:\out\clip.MP4"), Spot::Video);
        assert_eq!(Spot::of_file("render.png"), Spot::Image);
        assert_eq!(Spot::of_file("no-extension"), Spot::Image);
    }

    #[test]
    fn changed_file_from_tool_input() {
        assert_eq!(changed_file("Edit", r#"{"file_path": "C:\\src\\main.rs", "old_string": "a"}"#).as_deref(), Some("main.rs"));
        assert_eq!(changed_file("Write", r#"{"file_path":"/home/a/notes.md","content":"x"}"#).as_deref(), Some("notes.md"));
        assert_eq!(changed_file("Write", r#"{"file_pa"#), None);
        assert_eq!(changed_file("Bash", r#"{"file_path":"x.rs"}"#), None);
    }
}
