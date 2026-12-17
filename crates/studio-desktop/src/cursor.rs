//! The orb's own cursor: a second pointer, separate from yours, that shows where DeskDive acts.
//!
//! Every `desktop_act` call that goes through the orb's helper is shown here before it lands:
//! the cursor glides (on a slight arc, leaning into the move, with a twirl on long trips) to the
//! spot, ripples on a click, squeezes and pulls a selection box on a drag, bounces dots while it
//! types, shows key caps for shortcuts, and chevrons for scrolling. It is drawn on its own
//! see-through, click-through window and fades out when DeskDive has been idle for a while.

use resvg::tiny_skia::{self, Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, SpreadMode, Stroke, Transform};
use serde_json::Value;
use std::f32::consts::{PI, TAU};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub enum Cmd {
    /// a `desktop_act` call's arguments
    Act(Value),
    /// a drawing appears here (screen pixels) over this many seconds: the cursor sketches it
    Draw { x: f32, y: f32, w: f32, h: f32, secs: f32 },
    /// Claude looks at the screen
    Look,
    /// DeskDive was told to stop: the cursor leaves
    Hide,
    /// a window is moved or resized: grab here, pull to there while its frame glides from one
    /// place to the other (screen pixels). `kind`: "resize", "move" or "button".
    Window { grab: (f32, f32), release: (f32, f32), from: [i32; 4], to: [i32; 4], kind: &'static str, secs: f32 },
}

pub struct Cursor {
    pub tx: Sender<Cmd>,
}

impl Cursor {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || run(rx));
        Self { tx }
    }
}

/// What the cursor does after it arrives.
#[derive(Clone, Debug)]
enum Do {
    Click { right: bool, count: u32 },
    Type { chars: usize },
    Keys { n: usize },
    Scroll { down: bool },
    Search,
    /// a quick look around: one turn in place with a scanning ring
    Look,
    /// pen down while sketching (no pause)
    Pen,
    /// press here, then pull to the second point
    Drag { to: (f32, f32) },
    /// grab a window's corner or title bar and pull it along with the window
    Grab { to: (f32, f32), secs: f32, kind: &'static str },
    Nothing,
}

/// One queued action: go to a point (or stay), then do something.
#[derive(Clone, Debug)]
struct Step {
    to: Option<(f32, f32)>,
    what: Do,
    /// a fixed travel time (sketch strokes), else from the distance
    secs: Option<f32>,
}

/// Something left behind that fades on its own: ripples, selection boxes.
struct Mark {
    at: (f32, f32),
    kind: MarkKind,
    born: Instant,
    life: f32,
}

enum MarkKind {
    Ripple { right: bool, ring: u32 },
    Select { from: (f32, f32), to: (f32, f32) },
    /// a window's outline gliding from one place to the next, after `lead` seconds
    Frame { from: [i32; 4], to: [i32; 4], lead: f32, secs: f32, resize: bool },
}

fn point(v: &Value, sw: f32, sh: f32) -> Option<(f32, f32)> {
    let p = v.get("point")?;
    Some((p["x"].as_f64()? as f32 * sw, p["y"].as_f64()? as f32 * sh))
}

/// Turn a `desktop_act` call into cursor steps.
fn steps(args: &Value, sw: f32, sh: f32) -> Vec<Step> {
    let a = args.get("action").or_else(|| args.pointer("/update/ready"));
    let Some(a) = a.and_then(Value::as_object) else {
        return if args.pointer("/update/semantic_action").is_some() { vec![Step { to: None, what: Do::Search, secs: None }] } else { vec![] };
    };
    let Some((k, v)) = a.iter().next() else { return vec![] };
    let target = |t: &Value| point(t, sw, sh);
    match k.as_str() {
        "click" => {
            let to = target(&v["target"]);
            let mut out = Vec::new();
            if to.is_none() {
                out.push(Step { to: None, what: Do::Search, secs: None });
            }
            out.push(Step { to, secs: None, what: Do::Click { right: v["button"].as_str() == Some("right"), count: v["count"].as_u64().unwrap_or(1).clamp(1, 3) as u32 } });
            out
        }
        "move" | "inspect" => vec![Step { to: target(&v["target"]), secs: None, what: if target(&v["target"]).is_none() { Do::Search } else { Do::Nothing } }],
        "drag" => match (target(&v["from"]), target(&v["to"])) {
            (Some(f), Some(t)) => vec![Step { to: Some(f), secs: None, what: Do::Drag { to: t } }],
            _ => vec![Step { to: None, what: Do::Search, secs: None }],
        },
        "scroll" => vec![Step { to: target(&v["target"]), secs: None, what: Do::Scroll { down: v["delta"].as_i64().unwrap_or(-1) < 0 } }],
        "text" => vec![Step { to: None, secs: None, what: Do::Type { chars: v.as_str().map_or(8, |s| s.chars().count()) } }],
        "key" => vec![Step { to: None, secs: None, what: Do::Keys { n: v["chord"].as_array().map_or(1, Vec::len) } }],
        _ => vec![],
    }
}

/// Strokes over a drawing's area, like an artist sketching it: loose diagonal hatching rows,
/// then a quick outline. Returns points and the time for each stroke.
fn sketch(x: f32, y: f32, w: f32, h: f32, secs: f32) -> Vec<Step> {
    let mut pts: Vec<(f32, f32)> = Vec::new();
    let rows = ((h / w.max(1.0)) * 6.0).clamp(4.0, 9.0) as usize;
    for r in 0..rows {
        let yy = y + h * (0.12 + 0.76 * r as f32 / (rows - 1).max(1) as f32);
        let (a, b) = if r % 2 == 0 { (0.12, 0.88) } else { (0.88, 0.12) };
        // each row is a few short wiggly strokes
        for k in 0..=4 {
            let t = a + (b - a) * k as f32 / 4.0;
            let wig = ((r * 5 + k) as f32 * 2.3).sin() * h * 0.035;
            pts.push((x + w * t, yy + wig));
        }
    }
    // a loose outline to finish
    for k in 0..=10 {
        let a = k as f32 / 10.0 * TAU - PI / 2.0;
        pts.push((x + w * (0.5 + 0.44 * a.cos()), y + h * (0.5 + 0.44 * a.sin())));
    }
    let each = (secs.max(0.8) / pts.len() as f32).clamp(0.06, 0.6);
    pts.into_iter().map(|p| Step { to: Some(p), what: Do::Pen, secs: Some(each) }).collect()
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// A trip from one point to another on a slight arc.
struct Flight {
    from: (f32, f32),
    to: (f32, f32),
    start: Instant,
    secs: f32,
    /// a full turn on the way (long trips)
    twirl: bool,
    bend: f32,
}

impl Flight {
    fn at(&self, now: Instant) -> ((f32, f32), f32, bool) {
        let t = ((now - self.start).as_secs_f32() / self.secs).min(1.0);
        let e = ease(t);
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let lift = (PI * e).sin() * len * self.bend;
        let (nx, ny) = (-dy / len, dx / len);
        let p = (self.from.0 + dx * e + nx * lift, self.from.1 + dy * e + ny * lift);
        let spin = if self.twirl { TAU * ease(((t - 0.15) / 0.7).clamp(0.0, 1.0)) } else { 0.0 };
        (p, spin, t >= 1.0)
    }
}

struct State {
    pos: (f32, f32),
    vel: (f32, f32),
    lean: f32,
    spin: f32,
    squash: f32,
    flight: Option<Flight>,
    /// what to do once the flight lands, and when that began
    doing: Option<(Do, Instant)>,
    queue: std::collections::VecDeque<Step>,
    trail: std::collections::VecDeque<((f32, f32), Instant)>,
    marks: Vec<Mark>,
    /// sketching: the trail stays longer, like ink
    pen: bool,
    turns: u32,
    /// your own pointer's picture and hotspot
    sprite: Option<(Pixmap, f32, f32)>,
    last_act: Instant,
    alpha: f32,
    visible: bool,
    /// holding a window: until when, and whether it is a resize (for the badge by the pointer)
    grip: Option<(Instant, bool)>,
}

/// How long each action is shown once the cursor is there.
fn hold(d: &Do) -> f32 {
    match d {
        Do::Click { count, .. } => 0.22 + 0.12 * *count as f32,
        Do::Type { chars } => (0.5 + *chars as f32 * 0.035).min(3.0),
        Do::Keys { .. } => 0.6,
        Do::Scroll { .. } => 0.7,
        Do::Search => 0.9,
        Do::Look => 0.75,
        Do::Pen => 0.0,
        Do::Drag { .. } => 0.0,
        Do::Grab { kind, .. } => if *kind == "button" { 0.35 } else { 0.0 },
        Do::Nothing => 0.05,
    }
}

fn run(rx: Receiver<Cmd>) {
    crate::winctl::real_pixels();
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let dpi = unsafe { let dc = GetDC(None); let d = GetDeviceCaps(Some(dc), LOGPIXELSX); ReleaseDC(None, dc); d } as f32 / 96.0;
    let hwnd = unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(DefWindowProcW_), hInstance: inst.into(), lpszClassName: w!("AlsamiOrbCursor"), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("AlsamiOrbCursor"),
            w!("DeskDive cursor"),
            WS_POPUP,
            0,
            0,
            8,
            8,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .ok()
    };
    let Some(hwnd) = hwnd else { return };
    let mut start = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut start);
    }
    let now = Instant::now();
    let mut s = State {
        pos: (start.x as f32 + 40.0 * dpi, start.y as f32 + 30.0 * dpi),
        vel: (0.0, 0.0),
        lean: 0.0,
        spin: 0.0,
        squash: 1.0,
        flight: None,
        doing: None,
        queue: Default::default(),
        trail: Default::default(),
        marks: Vec::new(),
        pen: false,
        turns: 0,
        // drawn as smooth shapes (sharp at any size), not a stretched copy of the system bitmap
        sprite: None,
        last_act: now,
        alpha: 0.0,
        visible: false,
        grip: None,
    };
    let mut last = now;
    loop {
        let active = s.visible || !s.queue.is_empty();
        let wait = if active { Duration::from_millis(16) } else { Duration::from_millis(400) };
        match rx.recv_timeout(wait) {
            Ok(Cmd::Act(v)) => {
                for st in steps(&v, sw as f32, sh as f32) {
                    s.queue.push_back(st);
                }
                s.last_act = Instant::now();
                s.visible = true;
            }
            Ok(Cmd::Draw { x, y, w, h, secs }) => {
                s.queue.extend(sketch(x, y, w, h, secs));
                s.last_act = Instant::now();
                s.visible = true;
            }
            Ok(Cmd::Window { grab, release, from, to, kind, secs }) => {
                let lead = crate::winctl::LEAD;
                s.queue.push_back(Step { to: Some(grab), what: Do::Grab { to: release, secs, kind }, secs: Some(lead - 0.05) });
                s.marks.push(Mark { at: grab, kind: MarkKind::Frame { from, to, lead, secs, resize: kind == "resize" }, born: Instant::now(), life: lead + secs + 0.8 });
                s.last_act = Instant::now();
                s.visible = true;
            }
            Ok(Cmd::Look) => {
                if s.queue.is_empty() && s.doing.is_none() {
                    s.queue.push_back(Step { to: None, what: Do::Look, secs: None });
                }
                s.last_act = Instant::now();
                s.visible = true;
            }
            Ok(Cmd::Hide) => {
                s.queue.clear();
                s.flight = None;
                s.doing = None;
                s.last_act = Instant::now() - Duration::from_secs(60);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if !s.visible {
            continue;
        }
        let now = Instant::now();
        let dt = (now - last).as_secs_f32().min(0.05);
        last = now;
        tick(&mut s, now, dt, dpi);
        // fade in while working, out after a few quiet seconds
        let idle = s.queue.is_empty() && s.flight.is_none() && s.doing.is_none();
        let target = if idle && s.last_act.elapsed() > Duration::from_secs(8) { 0.0 } else { 1.0 };
        s.alpha += (target - s.alpha) * (dt * 6.0).min(1.0);
        if target == 0.0 && s.alpha < 0.02 && s.marks.is_empty() {
            s.visible = false;
            s.alpha = 0.0;
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            continue;
        }
        paint(hwnd, &s, now, dpi, sw, sh);
    }
}

#[allow(non_snake_case)]
unsafe extern "system" fn DefWindowProcW_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn tick(s: &mut State, now: Instant, dt: f32, dpi: f32) {
    let before = s.pos;
    // next step
    if s.flight.is_none() && s.doing.is_none()
        && let Some(st) = s.queue.pop_front()
    {
        match st.to {
            Some(to) => {
                let d = ((to.0 - s.pos.0).powi(2) + (to.1 - s.pos.1).powi(2)).sqrt();
                let pen = matches!(st.what, Do::Pen);
                let secs = st.secs.unwrap_or(0.28 + (d / (2200.0 * dpi)).min(0.6));
                s.turns += 1;
                let twirl = !pen && d > 260.0 * dpi;
                let bend = if pen { 0.05 } else if s.turns % 2 == 0 { 0.16 } else { -0.16 };
                s.flight = Some(Flight { from: s.pos, to, start: now, secs, twirl, bend });
                s.pen = pen;
                if !pen {
                    s.queue.push_front(Step { to: None, what: st.what, secs: None });
                }
            }
            None => s.doing = Some((st.what, now)),
        }
    }
    if let Some(f) = &s.flight {
        let (p, spin, done) = f.at(now);
        s.pos = p;
        s.spin = spin;
        if done {
            s.flight = None;
            s.spin = 0.0;
        }
    }
    if let Some((what, since)) = s.doing.clone() {
        let t = since.elapsed().as_secs_f32();
        match &what {
            Do::Click { right, count } => {
                // one squeeze and one ripple per click
                let n = (t / 0.12) as u32;
                let marks = s.marks.iter().filter(|m| m.born >= since && matches!(m.kind, MarkKind::Ripple { .. })).count() as u32;
                if marks < (n + 1).min(*count) {
                    s.marks.push(Mark { at: s.pos, kind: MarkKind::Ripple { right: *right, ring: marks }, born: now, life: 0.6 });
                }
                s.squash = 1.0 - 0.18 * (1.0 - ((t % 0.12) / 0.12)).max(0.0);
            }
            Do::Look => {
                s.spin = TAU * ease(t / 0.75);
            }
            Do::Grab { to, secs, kind } => {
                if *kind == "button" {
                    // a press on the title bar's button
                    if s.marks.iter().all(|m| m.born < since || !matches!(m.kind, MarkKind::Ripple { .. })) {
                        s.marks.push(Mark { at: s.pos, kind: MarkKind::Ripple { right: false, ring: 0 }, born: now, life: 0.6 });
                    }
                    s.squash = 1.0 - 0.18 * (1.0 - (t / 0.18).min(1.0));
                } else {
                    // squeeze to grab, then pull along with the window
                    s.squash = 0.84;
                    let from = s.pos;
                    s.flight = Some(Flight { from, to: *to, start: now, secs: *secs, twirl: false, bend: 0.0 });
                    s.grip = Some((now + Duration::from_secs_f32(*secs + 0.15), *kind == "resize"));
                    s.doing = None;
                    return;
                }
            }
            Do::Drag { to } => {
                // squeeze to "press", then pull the selection box along
                s.squash = 0.84;
                let from = s.pos;
                s.flight = Some(Flight { from, to: *to, start: now, secs: 0.35 + (((to.0 - from.0).powi(2) + (to.1 - from.1).powi(2)).sqrt() / (1800.0 * dpi)).min(0.9), twirl: false, bend: 0.0 });
                s.marks.push(Mark { at: from, kind: MarkKind::Select { from, to: *to }, born: now, life: 1.2 + 1.0 });
                s.doing = None;
                return;
            }
            _ => {}
        }
        if t >= hold(&what) {
            s.doing = None;
            s.squash = 1.0;
            s.spin = 0.0;
        }
    } else if s.flight.is_none() {
        s.squash += (1.0 - s.squash) * (dt * 12.0).min(1.0);
    }
    // velocity, lean into the move, trail
    let v = ((s.pos.0 - before.0) / dt.max(1e-3), (s.pos.1 - before.1) / dt.max(1e-3));
    s.vel = (s.vel.0 + (v.0 - s.vel.0) * 0.35, s.vel.1 + (v.1 - s.vel.1) * 0.35);
    let want = (s.vel.0 / (1800.0 * dpi)).clamp(-0.45, 0.45);
    s.lean += (want - s.lean) * (dt * 10.0).min(1.0);
    if (s.pos.0 - before.0).abs() + (s.pos.1 - before.1).abs() > 0.5 {
        s.trail.push_back((s.pos, now));
    }
    let keep = if s.pen && (s.flight.is_some() || !s.queue.is_empty()) { 1400 } else { 320 };
    if s.flight.is_none() && s.queue.is_empty() {
        s.pen = false;
    }
    while s.trail.front().is_some_and(|(_, t)| now - *t > Duration::from_millis(keep)) {
        s.trail.pop_front();
    }
    s.marks.retain(|m| (now - m.born).as_secs_f32() < m.life);
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba8(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

fn paint_of(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

fn circle(pm: &mut Pixmap, x: f32, y: f32, r: f32, fill: Option<Color>, stroke: Option<(Color, f32)>) {
    let Some(path) = PathBuilder::from_circle(x, y, r.max(0.1)) else { return };
    if let Some(c) = fill {
        pm.fill_path(&path, &paint_of(c), FillRule::Winding, Transform::identity(), None);
    }
    if let Some((c, w)) = stroke {
        pm.stroke_path(&path, &paint_of(c), &Stroke { width: w, ..Default::default() }, Transform::identity(), None);
    }
}

/// Your own Windows arrow (whatever pointer scheme and size you use), as a picture with its hotspot.
fn user_arrow() -> Option<(Pixmap, f32, f32)> {
    unsafe {
        let cur = LoadCursorW(None, IDC_ARROW).ok()?;
        let mut info = ICONINFO::default();
        GetIconInfo(HICON(cur.0), &mut info).ok()?;
        let (hx, hy) = (info.xHotspot as f32, info.yHotspot as f32);
        // the size of the pointer bitmap
        let mut bm = BITMAP::default();
        let src = if !info.hbmColor.is_invalid() { info.hbmColor } else { info.hbmMask };
        GetObjectW(src.into(), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let w = bm.bmWidth.max(16);
        let h = if info.hbmColor.is_invalid() { bm.bmHeight / 2 } else { bm.bmHeight }.max(16);
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor.into());
        }
        let _ = DeleteObject(info.hbmMask.into());
        // draw it on black and on white: the difference gives its transparency
        let screen = GetDC(None);
        let grab = |bg: u8| -> Option<Vec<u8>> {
            let mem = CreateCompatibleDC(Some(screen));
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(mem, bmp.into());
            std::ptr::write_bytes(bits as *mut u8, bg, (w * h * 4) as usize);
            let _ = DrawIconEx(mem, 0, 0, HICON(cur.0), w, h, 0, None, DI_NORMAL);
            let out = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            Some(out)
        };
        let (black, white) = (grab(0), grab(255));
        ReleaseDC(None, screen);
        let (black, white) = (black?, white?);
        let mut pm = Pixmap::new(w as u32, h as u32)?;
        for (i, px) in pm.pixels_mut().iter_mut().enumerate() {
            let (b, wh) = (&black[i * 4..i * 4 + 3], &white[i * 4..i * 4 + 3]);
            let alpha = 255 - ((wh[0] as i32 - b[0] as i32 + wh[1] as i32 - b[1] as i32 + wh[2] as i32 - b[2] as i32) / 3).clamp(0, 255);
            // on black, the colour is already multiplied by its transparency
            *px = tiny_skia::PremultipliedColorU8::from_rgba(b[2].min(alpha as u8), b[1].min(alpha as u8), b[0].min(alpha as u8), alpha as u8)
                .unwrap_or(tiny_skia::PremultipliedColorU8::TRANSPARENT);
        }
        Some((pm, hx, hy))
    }
}

/// A rounded rectangle.
fn rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> Option<tiny_skia::Path> {
    let (l, r) = (l.min(r), l.max(r));
    let (t, b) = (t.min(b), t.max(b));
    let rad = rad.min((r - l) / 2.0).min((b - t) / 2.0).max(0.0);
    let mut p = PathBuilder::new();
    p.move_to(l + rad, t);
    p.line_to(r - rad, t);
    p.quad_to(r, t, r, t + rad);
    p.line_to(r, b - rad);
    p.quad_to(r, b, r - rad, b);
    p.line_to(l + rad, b);
    p.quad_to(l, b, l, b - rad);
    p.line_to(l, t + rad);
    p.quad_to(l, t, l + rad, t);
    p.close();
    p.finish()
}

/// The pointer, tip at (0, 0), about 24 units tall: the owner's rounded, tail-less arrow
/// (like Vision Cursor Black), with soft corners.
fn arrow() -> Option<tiny_skia::Path> {
    // corners (tip, bottom-left, bottom, right) and how round each is
    let pts = [(0.0f32, 0.0f32, 1.2f32), (-0.3, 20.6, 2.6), (8.8, 23.2, 2.6), (16.4, 12.8, 2.4)];
    let n = pts.len();
    let mut b = PathBuilder::new();
    for i in 0..n {
        let (px, py, _) = pts[(i + n - 1) % n];
        let (cx, cy, r) = pts[i];
        let (nx, ny, _) = pts[(i + 1) % n];
        let towards = |ax: f32, ay: f32| {
            let (dx, dy) = (ax - cx, ay - cy);
            let l = (dx * dx + dy * dy).sqrt().max(0.001);
            (cx + dx / l * r, cy + dy / l * r)
        };
        let (ix, iy) = towards(px, py);
        let (ox, oy) = towards(nx, ny);
        if i == 0 {
            b.move_to(ix, iy);
        } else {
            b.line_to(ix, iy);
        }
        b.quad_to(cx, cy, ox, oy);
    }
    b.close();
    b.finish()
}

fn paint(hwnd: HWND, s: &State, now: Instant, dpi: f32, sw: i32, sh: i32) {
    let k = 1.05 * dpi;
    let a = s.alpha;
    // the area everything covers this frame
    let mut pts: Vec<(f32, f32)> = vec![s.pos];
    pts.extend(s.trail.iter().map(|(p, _)| *p));
    for m in &s.marks {
        pts.push(m.at);
        if let MarkKind::Select { from, to } = m.kind {
            pts.push(from);
            pts.push(to);
        }
        if let MarkKind::Frame { from, to, .. } = m.kind {
            for r in [from, to] {
                pts.push((r[0] as f32, r[1] as f32));
                pts.push((r[2] as f32, r[3] as f32));
            }
        }
    }
    let pad = 90.0 * dpi;
    let x0 = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min) - pad;
    let y0 = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min) - pad;
    let x1 = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max) + pad;
    let y1 = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max) + pad;
    let (x0, y0) = (x0.max(0.0).floor(), y0.max(0.0).floor());
    let (x1, y1) = (x1.min(sw as f32).ceil(), y1.min(sh as f32).ceil());
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let Some(mut pm) = Pixmap::new((x1 - x0) as u32, (y1 - y0) as u32) else { return };
    let o = |p: (f32, f32)| (p.0 - x0, p.1 - y0);

    // selection boxes and ripples
    for m in &s.marks {
        let age = (now - m.born).as_secs_f32();
        let life = (1.0 - age / m.life).clamp(0.0, 1.0);
        match m.kind {
            MarkKind::Ripple { right, ring } => {
                let t = (age / m.life).min(1.0);
                let (r, g, b) = if right { (255, 186, 92) } else { (94, 231, 255) };
                let (cx, cy) = o(m.at);
                let rad = (6.0 + 34.0 * ease(t)) * dpi * (1.0 + 0.25 * ring as f32);
                circle(&mut pm, cx, cy, rad, Some(rgba(r, g, b, 0.10 * life * a)), Some((rgba(r, g, b, 0.85 * life * a), 2.2 * dpi * life + 0.6)));
            }
            MarkKind::Frame { from, to, lead, secs, resize } => {
                // the window's outline glides with it: a soft glow, a bright edge and corner brackets
                let p = ease(((age - lead) / secs).clamp(0.0, 1.0));
                let fade = if age > lead + secs { (1.0 - (age - lead - secs) / 0.8).clamp(0.0, 1.0) } else { (age / 0.25).min(1.0) };
                let l = |x: i32, y: i32| x as f32 + (y - x) as f32 * p;
                let (ax, ay) = o((l(from[0], to[0]), l(from[1], to[1])));
                let (bx, by) = o((l(from[2], to[2]), l(from[3], to[3])));
                if let Some(path) = rrect(ax, ay, bx, by, 9.0 * dpi) {
                    pm.fill_path(&path, &paint_of(rgba(139, 92, 246, 0.07 * fade * a)), FillRule::Winding, Transform::identity(), None);
                    for (w, al) in [(12.0, 0.08), (6.0, 0.16)] {
                        pm.stroke_path(&path, &paint_of(rgba(120, 200, 255, al * fade * a)), &Stroke { width: w * dpi, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, Transform::identity(), None);
                    }
                    let mut edge = Paint::default();
                    edge.anti_alias = true;
                    if let Some(g) = LinearGradient::new(
                        Point::from_xy(ax, ay),
                        Point::from_xy(bx, by),
                        vec![GradientStop::new(0.0, rgba(140, 240, 255, 0.95 * fade * a)), GradientStop::new(1.0, rgba(190, 140, 255, 0.95 * fade * a))],
                        SpreadMode::Pad,
                        Transform::identity(),
                    ) {
                        edge.shader = g;
                    }
                    pm.stroke_path(&path, &edge, &Stroke { width: 2.0 * dpi, ..Default::default() }, Transform::identity(), None);
                    // corner brackets: brighter while resizing
                    let arm = (22.0 * dpi).min((bx - ax).abs() / 3.0).min((by - ay).abs() / 3.0);
                    let mut b = PathBuilder::new();
                    for (cx, cy, sx, sy) in [(ax, ay, 1.0, 1.0), (bx, ay, -1.0, 1.0), (ax, by, 1.0, -1.0), (bx, by, -1.0, -1.0)] {
                        b.move_to(cx + sx * arm, cy);
                        b.line_to(cx, cy);
                        b.line_to(cx, cy + sy * arm);
                    }
                    if let Some(bp) = b.finish() {
                        let w = if resize { 4.0 } else { 3.0 };
                        pm.stroke_path(&bp, &paint_of(rgba(255, 255, 255, 0.9 * fade * a)), &Stroke { width: w * dpi, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, Transform::identity(), None);
                    }
                }
            }
            MarkKind::Select { from, .. } => {
                // the box follows the cursor while dragging, then stays a moment
                let to = if age < m.life - 1.0 { s.pos } else { if let MarkKind::Select { to, .. } = m.kind { to } else { s.pos } };
                let (ax, ay) = o(from);
                let (bx, by) = o(to);
                if let Some(rect) = tiny_skia::Rect::from_ltrb(ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)) {
                    let fade = if age < m.life - 1.0 { 1.0 } else { life * (m.life) / 1.0 }.min(1.0);
                    let path = PathBuilder::from_rect(rect);
                    pm.fill_path(&path, &paint_of(rgba(139, 92, 246, 0.16 * fade * a)), FillRule::Winding, Transform::identity(), None);
                    let dash = tiny_skia::StrokeDash::new(vec![7.0 * dpi, 5.0 * dpi], -(now.elapsed().as_secs_f32() + age) * 40.0);
                    pm.stroke_path(&path, &paint_of(rgba(180, 150, 255, 0.9 * fade * a)), &Stroke { width: 1.6 * dpi, dash, ..Default::default() }, Transform::identity(), None);
                }
            }
        }
    }

    // trail: a fine glowing line (ink while sketching)
    let n = s.trail.len();
    if n > 1 {
        let life = if s.pen { 1.4 } else { 0.32 };
        for (i, w) in s.trail.iter().zip(s.trail.iter().skip(1)).enumerate() {
            let ((p, t), (q, _)) = w;
            let age = ((now - *t).as_secs_f32() / life).clamp(0.0, 1.0);
            let f = (1.0 - age) * (0.35 + 0.65 * i as f32 / n as f32);
            let (a1, b1) = (o(*p), o(*q));
            let (wdt, al) = if s.pen { (2.4 * dpi, 0.85) } else { (1.6 * dpi, 0.5) };
            pm.stroke_path(
                &{
                    let mut pb = PathBuilder::new();
                    pb.move_to(a1.0, a1.1);
                    pb.line_to(b1.0, b1.1);
                    pb.finish().unwrap_or_else(|| PathBuilder::from_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap()))
                },
                &paint_of(rgba(130 + (110.0 * f) as u8, 200, 255, al * f * a)),
                &Stroke { width: wdt * (0.4 + 0.6 * f), line_cap: tiny_skia::LineCap::Round, ..Default::default() },
                Transform::identity(),
                None,
            );
        }
    }

    let (cx, cy) = o(s.pos);
    let tf = Transform::from_translate(cx, cy)
        .pre_rotate((s.lean + s.spin).to_degrees() - 6.0)
        .pre_scale(k * (2.0 - s.squash).min(1.2), k * s.squash);
    if let Some((spr, hx, hy)) = &s.sprite {
        // your own pointer, turning and squeezing as it works, with a small glowing mark so
        // you can tell it from yours
        let sk = dpi;
        let tf2 = Transform::from_translate(cx, cy)
            .pre_rotate((s.lean + s.spin).to_degrees())
            .pre_scale(sk * (2.0 - s.squash).min(1.2), sk * s.squash)
            .pre_translate(-hx, -hy);
        pm.draw_pixmap(0, 0, spr.as_ref(), &tiny_skia::PixmapPaint { opacity: a, quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() }, tf2, None);
        // the mark: a small cyan-violet glow by the tail
        let mut mp = Point::from_xy(spr.width() as f32 * 0.62, spr.height() as f32 * 0.62);
        tf2.map_point(&mut mp);
        let (mx, my) = (mp.x, mp.y);
        circle(&mut pm, mx, my, 5.5 * dpi, Some(rgba(120, 200, 255, 0.25 * a)), None);
        circle(&mut pm, mx, my, 3.0 * dpi, Some(rgba(150, 120, 255, 0.95 * a)), Some((rgba(255, 255, 255, 0.9 * a), 1.0)));
        if s.flight.is_some() || s.doing.is_some() {
            let ang = now.elapsed().as_secs_f32() * 7.0;
            let (sx, sy) = (cx + ang.cos() * 7.0 * dpi, cy + ang.sin() * 7.0 * dpi);
            circle(&mut pm, sx, sy, 1.4 * dpi, Some(rgba(235, 250, 255, a)), None);
        }
    } else if let Some(path) = arrow() {
        // soft shadow under it
        let sh = Transform::from_translate(cx + 1.2 * dpi, cy + 2.2 * dpi)
            .pre_rotate((s.lean + s.spin).to_degrees() - 6.0)
            .pre_scale(k * (2.0 - s.squash).min(1.2), k * s.squash);
        for (w, al) in [(11.0, 0.05), (8.4, 0.09), (6.4, 0.15)] {
            pm.stroke_path(&path, &paint_of(rgba(0, 0, 0, al * a)), &Stroke { width: w, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, sh, None);
        }
        // the white rim, rounded
        pm.stroke_path(&path, &paint_of(rgba(255, 255, 255, a)), &Stroke { width: 5.4, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, tf, None);
        pm.fill_path(&path, &paint_of(rgba(255, 255, 255, a)), FillRule::Winding, tf, None);
        // the dark navy body, a touch lighter at the top, set inside the rim
        let inner = tf;
        let mut body = Paint::default();
        body.anti_alias = true;
        if let Some(g) = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(10.0, 24.0),
            vec![GradientStop::new(0.0, rgba(36, 54, 88, a)), GradientStop::new(0.55, rgba(15, 28, 52, a)), GradientStop::new(1.0, rgba(8, 14, 30, a))],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            body.shader = g;
        }
        pm.fill_path(&path, &body, FillRule::Winding, inner, None);
        // a thin gloss along the left edge
        let mut gl = PathBuilder::new();
        gl.move_to(1.3, 4.0);
        gl.line_to(1.1, 16.0);
        if let Some(gp) = gl.finish() {
            pm.stroke_path(&gp, &paint_of(rgba(160, 200, 255, 0.35 * a)), &Stroke { width: 1.1, line_cap: tiny_skia::LineCap::Round, ..Default::default() }, inner, None);
        }
        // the mark that tells it from yours: a small violet-cyan dot on the body
        let mut mp = Point::from_xy(8.6, 15.4);
        tf.map_point(&mut mp);
        circle(&mut pm, mp.x, mp.y, 4.6 * dpi, Some(rgba(120, 200, 255, 0.22 * a)), None);
        circle(&mut pm, mp.x, mp.y, 2.4 * dpi, Some(rgba(150, 120, 255, a)), Some((rgba(220, 245, 255, 0.9 * a), 0.9 * dpi)));
        // a small spark that circles the tip while it works
        if s.flight.is_some() || s.doing.is_some() {
            let ang = now.elapsed().as_secs_f32() * 7.0;
            let (sx, sy) = (cx + ang.cos() * 7.0 * dpi, cy + ang.sin() * 7.0 * dpi);
            circle(&mut pm, sx, sy, 3.2 * dpi, Some(rgba(120, 220, 255, 0.25 * a)), None);
            circle(&mut pm, sx, sy, 1.4 * dpi, Some(rgba(235, 250, 255, a)), None);
        }
    }

    // holding a window: a small badge by the pointer (⤡ for resizing, ✥ for moving)
    if let Some((until, resize)) = s.grip
        && now < until
    {
        let (cx, cy) = o(s.pos);
        let (bx, by) = (cx + 22.0 * dpi, cy + 26.0 * dpi);
        circle(&mut pm, bx, by, 11.0 * dpi, Some(rgba(20, 22, 40, 0.92 * a)), Some((rgba(150, 210, 255, 0.95 * a), 1.4 * dpi)));
        let r = 5.5 * dpi;
        let mut p = PathBuilder::new();
        let mut arrow = |x0: f32, y0: f32, x1: f32, y1: f32| {
            p.move_to(bx + x0, by + y0);
            p.line_to(bx + x1, by + y1);
            // heads at both ends
            for (hx, hy, dx, dy) in [(x0, y0, x1 - x0, y1 - y0), (x1, y1, x0 - x1, y0 - y1)] {
                let len = (dx * dx + dy * dy).sqrt().max(0.01);
                let (ux, uy) = (dx / len, dy / len);
                let h = 3.2 * dpi;
                p.move_to(bx + hx + ux * h - uy * h * 0.8, by + hy + uy * h + ux * h * 0.8);
                p.line_to(bx + hx, by + hy);
                p.line_to(bx + hx + ux * h + uy * h * 0.8, by + hy + uy * h - ux * h * 0.8);
            }
        };
        if resize {
            arrow(-r, -r, r, r);
        } else {
            arrow(-r * 1.2, 0.0, r * 1.2, 0.0);
            arrow(0.0, -r * 1.2, 0.0, r * 1.2);
        }
        if let Some(path) = p.finish() {
            pm.stroke_path(&path, &paint_of(rgba(255, 255, 255, a)), &Stroke { width: 1.7 * dpi, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, Transform::identity(), None);
        }
    }

    // what it is doing right now
    if let Some((what, since)) = &s.doing {
        let t = since.elapsed().as_secs_f32();
        let (bx, by) = (cx + 26.0 * k, cy + 30.0 * k);
        match what {
            Do::Type { .. } => {
                for i in 0..3 {
                    let hop = ((t * 9.0 - i as f32 * 0.9).sin()).max(0.0) * 5.0 * dpi;
                    circle(&mut pm, bx + i as f32 * 9.0 * dpi, by - hop, 2.8 * dpi, Some(rgba(94, 231, 255, a)), None);
                }
                // blinking caret
                if (t * 3.0) as i32 % 2 == 0
                    && let Some(r) = tiny_skia::Rect::from_xywh(bx + 30.0 * dpi, by - 9.0 * dpi, 2.2 * dpi, 15.0 * dpi)
                {
                    pm.fill_rect(r, &paint_of(rgba(255, 255, 255, 0.9 * a)), Transform::identity(), None);
                }
            }
            Do::Keys { n } => {
                for i in 0..(*n).min(4) {
                    let pop = ease((t * 4.0 - i as f32 * 0.4).clamp(0.0, 1.0));
                    let r = tiny_skia::Rect::from_xywh(bx + i as f32 * 24.0 * dpi, by - 12.0 * dpi * pop, 20.0 * dpi, 18.0 * dpi);
                    if let Some(r) = r {
                        let mut pb = PathBuilder::new();
                        pb.push_rect(r);
                        if let Some(p) = pb.finish() {
                            pm.fill_path(&p, &paint_of(rgba(30, 30, 50, 0.75 * pop * a)), FillRule::Winding, Transform::identity(), None);
                            pm.stroke_path(&p, &paint_of(rgba(94, 231, 255, 0.9 * pop * a)), &Stroke { width: 1.4 * dpi, ..Default::default() }, Transform::identity(), None);
                        }
                    }
                }
            }
            Do::Scroll { down } => {
                for i in 0..3 {
                    let ph = ((t * 2.2 + i as f32 / 3.0) % 1.0) as f32;
                    let dir = if *down { 1.0 } else { -1.0 };
                    let y = by + dir * (ph - 0.5) * 30.0 * dpi;
                    let mut pb = PathBuilder::new();
                    pb.move_to(bx - 8.0 * dpi, y - dir * 5.0 * dpi);
                    pb.line_to(bx, y + dir * 3.0 * dpi);
                    pb.line_to(bx + 8.0 * dpi, y - dir * 5.0 * dpi);
                    if let Some(p) = pb.finish() {
                        let al = (1.0 - (ph - 0.5).abs() * 2.0) * a;
                        pm.stroke_path(&p, &paint_of(rgba(94, 231, 255, al)), &Stroke { width: 2.6 * dpi, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, Transform::identity(), None);
                    }
                }
            }
            Do::Look => {
                let rad = (8.0 + 40.0 * ease((t / 0.75).min(1.0))) * dpi;
                circle(&mut pm, cx, cy, rad, None, Some((rgba(120, 220, 255, 0.7 * (1.0 - t / 0.75).max(0.0) * a), 1.6 * dpi)));
            }
            Do::Search => {
                // a spinning arc: looking for the thing it was asked to click
                let mut pb = PathBuilder::new();
                let r = 16.0 * dpi;
                let start = t * 7.0;
                for i in 0..=24 {
                    let ang = start + i as f32 / 24.0 * PI * 1.3;
                    let (x, y) = (cx + 6.0 * k + ang.cos() * r, cy + 10.0 * k + ang.sin() * r);
                    if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
                }
                if let Some(p) = pb.finish() {
                    pm.stroke_path(&p, &paint_of(rgba(94, 231, 255, 0.9 * a)), &Stroke { width: 2.4 * dpi, line_cap: tiny_skia::LineCap::Round, ..Default::default() }, Transform::identity(), None);
                }
            }
            _ => {}
        }
    }
    blit(hwnd, &pm, x0 as i32, y0 as i32);
}

/// Put a premultiplied RGBA picture on the layered window at (x, y).
fn blit(hwnd: HWND, pm: &Pixmap, x: i32, y: i32) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let src = pm.data();
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, src.len());
            for (o, i) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                o[0] = i[2];
                o[1] = i[1];
                o[2] = i[0];
                o[3] = i[3];
            }
            let old = SelectObject(mem, bmp.into());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let (pos, size, origin) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
            let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&pos), Some(&size), Some(mem), Some(&origin), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn actions_become_cursor_steps() {
        let c = steps(&json!({"action": {"click": {"target": {"point": {"x": 0.5, "y": 0.25}}, "button": "left", "count": 2}}}), 1000.0, 800.0);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].to, Some((500.0, 200.0)));
        assert!(matches!(c[0].what, Do::Click { right: false, count: 2 }));
        let c = steps(&json!({"action": {"click": {"target": {"query": "Save button"}, "button": "right", "count": 1}}}), 1000.0, 800.0);
        assert!(matches!(c[0].what, Do::Search) && matches!(c[1].what, Do::Click { right: true, .. }));
        let c = steps(&json!({"action": {"drag": {"from": {"point": {"x": 0.1, "y": 0.1}}, "to": {"point": {"x": 0.3, "y": 0.4}}}}}), 1000.0, 1000.0);
        assert!(matches!(c[0].what, Do::Drag { to } if (to.0 - 300.0).abs() < 0.01 && (to.1 - 400.0).abs() < 0.01));
        let c = steps(&json!({"update": {"ready": {"text": "hello"}}}), 1.0, 1.0);
        assert!(matches!(c[0].what, Do::Type { chars: 5 }));
        assert!(steps(&json!({"action": {"wait": {"secs": 1, "nanos": 0}}}), 1.0, 1.0).is_empty());
    }
}

#[cfg(test)]
mod show_tests {
    use super::*;
    use serde_json::json;

    /// Plays a short tour on the real desktop for captures: `cargo test cursor_tour -- --ignored`.
    #[test]
    #[ignore]
    fn cursor_tour() {
        crate::winctl::real_pixels_process();
        let c = Cursor::start();
        let send = |v: Value| c.tx.send(Cmd::Act(v)).unwrap();
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        println!("TOUR_LOOK");
        c.tx.send(Cmd::Look).unwrap();
        wait(1000);
        println!("TOUR_SKETCH");
        c.tx.send(Cmd::Draw { x: 1300.0, y: 300.0, w: 600.0, h: 500.0, secs: 3.0 }).unwrap();
        wait(3400);
        println!("TOUR_START");
        send(json!({"action": {"click": {"target": {"point": {"x": 0.42, "y": 0.42}}, "button": "left", "count": 2}}}));
        wait(1500);
        println!("TOUR_DRAG");
        send(json!({"action": {"drag": {"from": {"point": {"x": 0.40, "y": 0.35}}, "to": {"point": {"x": 0.55, "y": 0.6}}}}}));
        wait(1500);
        println!("TOUR_TYPE");
        send(json!({"action": {"text": "hello world from the orb"}}));
        wait(1500);
        println!("TOUR_SCROLL");
        send(json!({"action": {"scroll": {"target": {"point": {"x": 0.5, "y": 0.5}}, "delta": -3}}}));
        wait(1200);
        println!("TOUR_TRIP");
        send(json!({"action": {"click": {"target": {"point": {"x": 0.15, "y": 0.2}}, "button": "right", "count": 1}}}));
        wait(5500);
    }
}

#[cfg(test)]
mod window_tests {
    /// Run with a window titled "Zahra window test" open: it grows from its corner, moves to the
    /// middle and snaps right, with the orb's cursor grabbing and pulling.
    #[test]
    #[ignore]
    fn window_tour() {
        crate::winctl::real_pixels_process();
        let c = super::Cursor::start();
        let go = |v: serde_json::Value| {
            let (said, show) = crate::winctl::arrange(&v).expect("arrange");
            println!("TOUR {said}");
            if let Some(sh) = show {
                c.tx.send(super::Cmd::Window { grab: sh.grab, release: sh.release, from: sh.from, to: sh.to, kind: sh.kind, secs: sh.secs }).unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(2600));
        };
        go(serde_json::json!({"window": "Zahra window test", "action": "scale", "factor": 1.6}));
        go(serde_json::json!({"window": "Zahra window test", "action": "center"}));
        go(serde_json::json!({"window": "Zahra window test", "action": "snap_right"}));
    }
}

#[cfg(test)]
mod sprite_tests {
    #[test]
    #[ignore]
    fn user_arrow_png() {
        let (pm, hx, hy) = super::user_arrow().expect("arrow");
        println!("arrow {}x{} hotspot {hx},{hy} opaque px {}", pm.width(), pm.height(), pm.pixels().iter().filter(|p| p.alpha() > 128).count());
        pm.save_png(std::env::var("ARROW_PNG").unwrap()).unwrap();
    }
}
