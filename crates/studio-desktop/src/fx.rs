//! The Studio's light work, ported from the WPF app: the signal rims that travel around the
//! sidebar and the composer (`SignalRim.cs`), the speed line, the edge clock, the dark text
//! edge and drop shadow (`TextDepth.hlsl`), the pointer shine (`PointerLight.hlsl`), surface
//! gradients and soft shadows. Everything is plain meshes, so it costs no extra render pass.

use eframe::egui::{self, Color32, CornerRadius, LayerId, Mesh, Pos2, Rect, Shape, Vec2, pos2, vec2};
use eframe::epaint::{ClippedShape, Shadow, TextShape, tessellator::Tessellator};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RimStyle {
    Comet,
    Dashes,
    Silk,
}

impl RimStyle {
    pub fn parse(v: Option<&str>, fallback: RimStyle) -> RimStyle {
        match v {
            Some("comet") => RimStyle::Comet,
            Some("dashes") => RimStyle::Dashes,
            Some("silk") => RimStyle::Silk,
            _ => fallback,
        }
    }
}

pub fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Linear blend of two opaque colours, as `SignalRim.Blend`.
pub fn blend(a: Color32, b: Color32, f: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 * (1.0 - f) + y as f32 * f) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

// ------------------------------------------------------------------ clock and colours

/// Accumulates distance and never recomputes position from the latest rate, so a rate change
/// cannot move a highlight backwards or reset it at a corner.
#[derive(Default)]
pub struct EdgeClock {
    pub lap: f64,
    pub travel: f64,
    last: f64,
}

fn fraction(tps: f64) -> f64 {
    if tps.is_finite() { ((tps - 20.0) / 280.0).clamp(0.0, 1.0) } else { 0.0 }
}

impl EdgeClock {
    pub fn tick(&mut self, now: f64, tps: f64, animate: bool) {
        self.tick_at(now, tps, animate, 1.0);
    }

    /// `pace` speeds the lights round the edges (the chat's mood: quicker while it works).
    pub fn tick_at(&mut self, now: f64, tps: f64, animate: bool, pace: f64) {
        let dt = if animate && self.last > 0.0 { (now - self.last).clamp(0.0, 0.1) } else { 0.0 };
        self.last = if animate { now } else { 0.0 };
        self.lap = (self.lap + dt * pace / 32.0) % 1.0;
        self.travel = (self.travel + dt / (36.0 - 14.0 * fraction(tps))) % 1.0;
    }
}

/// Red at 20 tok/s through amber and teal to green at 300 tok/s.
pub fn speed_color(tps: f64) -> Color32 {
    const RAMP: [u32; 5] = [0xFF545B, 0xFF944E, 0xFFD15E, 0x3BDACE, 0x54F89B];
    if !tps.is_finite() || tps <= 0.0 {
        return rgb(0x899BB2);
    }
    let f = fraction(tps) * 4.0;
    let i = (f as usize).min(3);
    blend(rgb(RAMP[i]), rgb(RAMP[i + 1]), (f - i as f64) as f32)
}

/// Eases one colour toward another with a time constant, as the speed line does.
pub fn ease_color(cur: Color32, target: Color32, dt_ms: f64, tau_ms: f64) -> Color32 {
    let k = 1.0 - (-dt_ms / tau_ms).exp();
    let e = |c: u8, t: u8| {
        let d = t as f64 - c as f64;
        (c as f64 + d.signum() * (d.abs() * k).ceil()) as u8
    };
    Color32::from_rgb(e(cur.r(), target.r()), e(cur.g(), target.g()), e(cur.b(), target.b()))
}

/// A colour that crossfades over 260 ms with a smoothstep whenever its target changes.
#[derive(Default)]
pub struct Fade {
    from: Color32,
    to: Color32,
    at: f64,
}

impl Fade {
    pub fn get(&mut self, target: Color32, now: f64, animate: bool) -> Color32 {
        if target != self.to {
            self.from = if self.at == 0.0 { target } else { self.value(now) };
            self.to = target;
            self.at = now;
        }
        if !animate {
            return target;
        }
        self.value(now)
    }
    fn value(&self, now: f64) -> Color32 {
        let m = ((now - self.at) / 0.26).clamp(0.0, 1.0) as f32;
        blend(self.from, self.to, m * m * (3.0 - 2.0 * m))
    }
}

/// What the chat is doing right now; the edge lights take their colour and motion from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Idle,
    Thinking,
    Streaming,
    Tool,
    Waiting,
    Asking,
    Error,
    Done,
}

impl Mood {
    /// The mood's own colour (None: keep the chat's topic colour).
    pub fn color(self) -> Option<Color32> {
        match self {
            Mood::Idle => None,
            Mood::Thinking => Some(rgb(0xA394FF)),
            Mood::Streaming => Some(rgb(0x3FF4BF)),
            Mood::Tool => Some(rgb(0xF5B76B)),
            Mood::Waiting => Some(rgb(0xFFC241)),
            Mood::Asking => Some(rgb(0xFFD798)),
            Mood::Error => Some(rgb(0xFF5371)),
            Mood::Done => Some(rgb(0x7BE3A8)),
        }
    }
    /// How fast the lights run round the edges: slow at rest, quicker while it works.
    pub fn pace(self) -> f64 {
        match self {
            Mood::Idle => 1.0,
            Mood::Thinking => 1.8,
            Mood::Streaming => 3.0,
            Mood::Tool => 2.4,
            Mood::Waiting => 0.45,
            Mood::Asking => 0.8,
            Mood::Error => 0.35,
            Mood::Done => 0.7,
        }
    }
    /// The edge brightness at time `t`: a slow breath while it waits for you, a quick pulse on an
    /// error, a soft shimmer while thinking, steady otherwise.
    pub fn breath(self, t: f64) -> f32 {
        let s = |hz: f64| (0.5 + 0.5 * (t * std::f64::consts::TAU * hz).sin()) as f32;
        match self {
            Mood::Asking | Mood::Waiting => 0.45 + 0.55 * s(0.45),
            Mood::Error => 0.55 + 0.45 * s(1.6),
            Mood::Thinking => 0.75 + 0.25 * s(0.9),
            _ => 1.0,
        }
    }
}

/// The per-frame light state the screens read: rim colours, the clock, the caption.
#[derive(Default)]
pub struct Lights {
    pub clock: EdgeClock,
    draft_fade: Fade,
    pub draft: Color32,
    pub speed: Color32,
    pub hue: Color32,
    pub caption: Option<(String, Color32)>,
    pub styles: [RimStyle; 3],
    /// per light (speed line, composer, sidebar): keep its own design but hold it in place
    pub still: [bool; 3],
    pub pointer: Option<Pos2>,
    pub shine: f32,
    pub animate: bool,
    /// set by the chat screen each frame
    pub mood: Mood,
    side_fade: Fade,
    side_ink: Color32,
    /// the mood's breathing, 0..1, applied to every rim
    pub breath: f32,
    last: f64,
    owner: u64,
    had_rate: bool,
}

impl Default for RimStyle {
    fn default() -> Self {
        RimStyle::Comet
    }
}

impl Lights {
    /// `state` is the composer colour for the current signal, `rate` the visible tok/s.
    pub fn update(&mut self, now: f64, state: Color32, rate: f64, owner: u64, animate: bool) {
        self.animate = animate;
        self.draft = self.draft_fade.get(state, now, animate);
        let target = speed_color(rate);
        let dt = ((now - self.last) * 1000.0).clamp(0.0, 100.0);
        if !animate || owner != self.owner || (rate > 0.0) != self.had_rate || self.speed.a() == 0 {
            self.speed = target;
        } else if dt > 0.0 && self.speed != target {
            self.speed = ease_color(self.speed, target, dt, 155.0);
        }
        self.last = now;
        self.owner = owner;
        self.had_rate = rate > 0.0;
        // the sidebar edge takes the mood's colour (crossfaded), and everything breathes with it
        let mood_ink = self.mood.color().map(|c| blend(self.hue, c, 0.7)).unwrap_or(self.hue);
        self.side_ink = self.side_fade.get(mood_ink, now, animate);
        self.breath = if animate { self.mood.breath(now) } else { 1.0 };
        let pace = self.mood.pace() + if self.mood == Mood::Streaming { fraction(rate) * 2.0 } else { 0.0 };
        self.clock.tick_at(now, rate, animate, pace);
    }

    /// Sidebar (tab hue, tinted by the mood), composer (signal) and speed line, with their WPF
    /// phase offsets.
    /// The sidebar's light is the colour of the current chat's tab icon.
    pub fn sidebar(&self) -> Rim {
        let _ = self.side_ink;
        let ink = blend(self.hue, Color32::WHITE, 0.25);
        self.make(ink, if self.still[2] { 0.566 } else { self.clock.lap + 0.566 }, self.styles[2], self.still[2])
    }
    pub fn composer(&self) -> Rim {
        self.make(self.draft, if self.still[1] { 0.296 } else { self.clock.lap + 0.296 }, self.styles[1], self.still[1])
    }
    pub fn speed_line(&self) -> Rim {
        self.make(self.speed, if self.still[0] { 0.456 } else { self.clock.travel + 0.456 }, self.styles[0], self.still[0])
    }
    /// every light is held still: nothing on the edges needs frequent repaints
    pub fn all_still(&self) -> bool {
        self.still.iter().all(|s| *s)
    }
    fn make(&self, ink: Color32, at: f64, style: RimStyle, still: bool) -> Rim {
        // a still light keeps its design and its status colour, without travelling or breathing
        let b = if still || self.breath <= 0.0 { 1.0 } else { self.breath };
        let ink = if b < 1.0 { Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), (ink.a() as f32 * b) as u8) } else { ink };
        Rim { ink, at, style, pointer: self.pointer, shine: self.shine }
    }
}

// ------------------------------------------------------------------ ribbons

/// A feathered stroke along a polyline with one colour per point (unmultiplied in, premultiplied out).
fn ribbon(mesh: &mut Mesh, pts: &[Pos2], width: f32, color: impl Fn(usize) -> Color32, feather: f32) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    let half = width * 0.5;
    // Thin strokes keep a one-pixel core and lose opacity instead, as a renderer would.
    let (inner, outer, thin) = if width < feather {
        (0.0, feather * 0.5 + feather * 0.5, width / feather)
    } else {
        ((half - feather * 0.5).max(0.0), half + feather * 0.5, 1.0)
    };
    for i in 0..n {
        let a = pts[i.saturating_sub(1)];
        let b = pts[(i + 1).min(n - 1)];
        let d = (b - a).normalized();
        let normal = vec2(-d.y, d.x);
        let c = color(i);
        let c = if thin < 1.0 { c.gamma_multiply(thin) } else { c };
        let p = pts[i];
        mesh.colored_vertex(p - normal * outer, Color32::TRANSPARENT);
        mesh.colored_vertex(p - normal * inner, c);
        mesh.colored_vertex(p + normal * inner, c);
        mesh.colored_vertex(p + normal * outer, Color32::TRANSPARENT);
    }
    for i in 0..(n as u32 - 1) {
        let s = base + i * 4;
        for k in 0..3 {
            mesh.add_triangle(s + k, s + k + 1, s + 5 + k);
            mesh.add_triangle(s + k, s + 5 + k, s + 4 + k);
        }
    }
}

/// A soft glow along a polyline: a bell-shaped cross-section (bright in the middle, fading
/// smoothly to nothing at `half` pixels out), one colour per point, so wide glows have no edge.
fn soft_ribbon(mesh: &mut Mesh, pts: &[Pos2], half: f32, color: impl Fn(usize) -> Color32) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    // offsets across the band and the light at each (a sampled bell curve)
    // a finer gaussian: more rings, so a wide glow has no visible steps
    const AT: [f32; 11] = [-1.0, -0.76, -0.55, -0.36, -0.18, 0.0, 0.18, 0.36, 0.55, 0.76, 1.0];
    const K: [f32; 11] = [0.0, 0.04, 0.16, 0.40, 0.75, 1.0, 0.75, 0.40, 0.16, 0.04, 0.0];
    let base = mesh.vertices.len() as u32;
    for i in 0..n {
        let a = pts[i.saturating_sub(1)];
        let b = pts[(i + 1).min(n - 1)];
        let d = (b - a).normalized();
        let normal = vec2(-d.y, d.x);
        let c = color(i);
        for j in 0..11 {
            mesh.colored_vertex(pts[i] + normal * (AT[j] * half), c.gamma_multiply(K[j]));
        }
    }
    for i in 0..(n as u32 - 1) {
        let s = base + i * 11;
        for k in 0..10 {
            mesh.add_triangle(s + k, s + k + 1, s + 12 + k);
            mesh.add_triangle(s + k, s + 12 + k, s + 11 + k);
        }
    }
}

// ------------------------------------------------------------------ the track

/// A rounded rectangle (or a horizontal line) measured by arc length, starting on the top
/// tangent and running clockwise, so vertical and horizontal runs move at the same speed.
struct Track {
    w: f64,
    h: f64,
    line: bool,
    r: f64,
}

impl Track {
    fn new(w: f64, h: f64, line: bool) -> Track {
        Track { w, h, line, r: 17.4f64.min(w.min(h) / 2.0 - 0.7).max(0.0) }
    }
    fn a(&self) -> f64 {
        self.w - 1.4 - 2.0 * self.r
    }
    fn b(&self) -> f64 {
        self.h - 1.4 - 2.0 * self.r
    }
    fn k(&self) -> f64 {
        std::f64::consts::PI * self.r / 2.0
    }
    fn len(&self) -> f64 {
        if self.line { self.w } else { 2.0 * (self.a() + self.b()) + 4.0 * self.k() }
    }
    /// The point at a distance along the track, `off` pixels outward.
    fn at(&self, dist: f64, off: f64) -> (f64, f64) {
        if self.line {
            return (dist, self.h / 2.0 - off);
        }
        let (a, b, k, r) = (self.a(), self.b(), self.k(), self.r);
        let len = self.len();
        let mut s = dist % len;
        if s < 0.0 {
            s += len;
        }
        let (x, y, rad) = (0.7 + r, 0.7 + r, r + off);
        let arc = |cx: f64, cy: f64, th: f64| (cx + rad * th.cos(), cy + rad * th.sin());
        let r = r.max(1e-6);
        use std::f64::consts::PI;
        if s < a {
            return (x + s, y - rad);
        }
        s -= a;
        if s < k {
            return arc(x + a, y, s / r - PI / 2.0);
        }
        s -= k;
        if s < b {
            return (x + a + rad, y + s);
        }
        s -= b;
        if s < k {
            return arc(x + a, y + b, s / r);
        }
        s -= k;
        if s < a {
            return (x + a - s, y + b + rad);
        }
        s -= a;
        if s < k {
            return arc(x, y + b, s / r + PI / 2.0);
        }
        s -= k;
        if s < b {
            return (x - rad, y + b - s);
        }
        arc(x, y, (s - b) / r + PI)
    }
}

/// Where the light sits and how it looks.
pub struct Rim {
    pub ink: Color32,
    pub at: f64,
    pub style: RimStyle,
    pub pointer: Option<Pos2>,
    /// Pointer shine, 0..1.
    pub shine: f32,
}

/// Paints a signal rim around `rect` (or along it when `line`). Matches `SignalRim.OnRender`.
pub fn rim(painter: &egui::Painter, rect: Rect, line: bool, rim: &Rim) {
    let (w, h) = (rect.width() as f64, rect.height() as f64);
    if w < 4.0 || h < 2.0 || rim.ink.a() == 0 {
        return;
    }
    let feather = 1.0 / painter.pixels_per_point();
    let tr = Track::new(w, h, line);
    let length = tr.len();
    let pos = length * (rim.at - rim.at.floor());
    let ink = rim.ink;
    let light = blend(ink, Color32::WHITE, 0.78);
    let origin = rect.min;
    let mut mesh = Mesh::default();
    let to = |p: (f64, f64)| pos2(origin.x + p.0 as f32, origin.y + p.1 as f32);

    // A path along the track, optionally waved (silk). Sampled every few pixels.
    let path = |start: f64, end: f64, wave: f64, o: f64, span: f64| -> Vec<Pos2> {
        // fine steps, so corners and waves stay round at any size
        let step = if wave != 0.0 { 2.0 } else { 2.0 };
        let steps = (((end - start) / step).ceil() as usize).max(1);
        (0..=steps)
            .map(|i| {
                let d = start + (end - start) * i as f64 / steps as f64;
                let off = if wave != 0.0 {
                    let f = (d - o) / span;
                    let s = (std::f64::consts::PI * f).sin();
                    wave * (2.0 * std::f64::consts::PI * (f - 0.12)).sin() * s * s
                } else {
                    0.0
                };
                to(tr.at(d, off))
            })
            .collect()
    };
    // the ink's own alpha (the mood's breathing) dims the whole rim
    let k = rim.ink.a() as f32 / 255.0;
    let solid = |c: Color32, a: u8| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a as f32 * k) as u8);
    // every stroke fades in and out at its ends (no chopped edges); the closed outline does not
    let stroke = |mesh: &mut Mesh, pts: &[Pos2], width: f64, c: Color32, a: u8| {
        let n = pts.len().max(2) as f32;
        let closed = pts.len() > 2 && pts[0].distance(pts[pts.len() - 1]) < 1.0;
        let taper = move |i: usize| -> f32 {
            if closed {
                return 1.0;
            }
            let f = i as f32 / (n - 1.0);
            let e = (f.min(1.0 - f) / 0.22).clamp(0.0, 1.0);
            e * e * (3.0 - 2.0 * e)
        };
        if width > 4.0 {
            // wide strokes are glows: a soft bell instead of a flat band with hard edges; a wide
            // soft band needs far fewer points than a hairline (much less work per frame)
            let col = solid(c, (a as f32 * 1.7).min(255.0) as u8);
            let mut coarse: Vec<Pos2> = pts.iter().step_by(3).copied().collect();
            if let Some(l) = pts.last()
                && coarse.last() != Some(l)
            {
                coarse.push(*l);
            }
            let m = coarse.len().max(2) as f32;
            let taper2 = move |i: usize| -> f32 {
                if closed {
                    return 1.0;
                }
                let f = i as f32 / (m - 1.0);
                let e = (f.min(1.0 - f) / 0.22).clamp(0.0, 1.0);
                e * e * (3.0 - 2.0 * e)
            };
            let _ = &taper;
            soft_ribbon(mesh, &coarse, width as f32 * 0.75, |i| col.gamma_multiply(taper2(i)));
        } else {
            let col = solid(c, a);
            ribbon(mesh, pts, width as f32, |i| col.gamma_multiply(taper(i)), feather);
        }
    };

    // The resting outline.
    let full = path(0.0, length, 0.0, 0.0, 1.0);
    stroke(&mut mesh, &full, 1.4, ink, if line { 100 } else { 137 });

    let draw = |mesh: &mut Mesh, pos: f64| match rim.style {
        RimStyle::Dashes => {
            let count = if line { 3 } else { (length / 740.0).round() as usize + 1 };
            let step = length / (length / if line { 32.0 } else { 30.0 }).round().max(1.0);
            for n in 0..count {
                let x = pos + n as f64 * length / count as f64;
                let marks = ((length / step / count as f64) as i64 - 1).clamp(0, 9);
                for j in 0..marks {
                    let jf = j as f64;
                    let end = x - jf * step;
                    let start = end - step * (0.69 - jf * 0.04);
                    if line && (end < -7.0 || start > w + 7.0) {
                        continue;
                    }
                    let g = path(start, end, 0.0, 0.0, 1.0);
                    let q = (1.0 - jf * 0.1).powf(1.65);
                    stroke(mesh, &g, 12.0, ink, (22.0 * q) as u8);
                    stroke(mesh, &g, 6.0, ink, (59.0 * q) as u8);
                    stroke(mesh, &g, if line { 3.6 } else { 2.7 }, blend(ink, light, (q * q) as f32), (15.0 + 239.0 * q) as u8);
                }
            }
        }
        RimStyle::Silk => {
            let span = length * if line { 0.42 } else { 0.437 };
            for k in 0..2 {
                let o = pos + k as f64 * length / 2.0 - span * 0.68;
                if line && (o > w + 12.0 || o + span < -12.0) {
                    continue;
                }
                let wave = if line { 7.5 } else { 3.3 };
                for j in 0..10 {
                    let f = j as f64 * 0.1;
                    let (a, b) = (o + span * 0.585 * f, o + span * (1.0 - 0.415 * f));
                    let strand = path(a, b, wave, o, span);
                    let flat = path(a, b, 0.0, 0.0, 1.0);
                    stroke(mesh, &flat, 18.0 - 12.0 * f, ink, (6.0 + 8.0 * f) as u8);
                    stroke(mesh, &strand, (if line { 2.9 } else { 1.6 }) + 1.7 * f, ink, (36.0 + 43.0 * f) as u8);
                    let under = path(a, b, -0.85 * wave, o, span);
                    stroke(mesh, &under, 1.5, light, (15.0 + 43.0 * f) as u8);
                    if j > 2 {
                        stroke(mesh, &strand, 1.25, light, (26.0 + 43.0 * f) as u8);
                    }
                }
            }
        }
        RimStyle::Comet => {
            // one continuous comet: its light rises smoothly from the tail to a bright head,
            // then falls off fast just past it
            let size = if line { length * 0.42 } else { (length * 0.58).min(720.0) * 0.86 };
            let lead = size * 0.097;
            if line && (pos - size > w + 12.0 || pos + lead < -12.0) {
                return;
            }
            let g = path(pos - size, pos + lead, 0.0, 0.0, 1.0);
            let n = g.len().max(2);
            let glow_at = |i: usize| -> f32 {
                let d = -size + (size + lead) * i as f64 / (n - 1) as f64;
                if d <= 0.0 { (1.0 + d / size).max(0.0).powf(2.2) as f32 } else { (1.0 - d / lead).max(0.0).powf(1.4) as f32 }
            };
            let k = rim.ink.a() as f32 / 255.0;
            let tint = |c: Color32, a: f32| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * k).clamp(0.0, 255.0) as u8);
            soft_ribbon(mesh, &g, if line { 15.0 } else { 13.0 }, |i| tint(ink, 70.0 * glow_at(i)));
            soft_ribbon(mesh, &g, if line { 5.0 } else { 4.2 }, |i| tint(ink, 150.0 * glow_at(i)));
            ribbon(mesh, &g, if line { 2.4 } else { 1.9 }, |i| { let f = glow_at(i); tint(blend(ink, light, f * f), 40.0 + 215.0 * f) }, feather);
        }
    };
    draw(&mut mesh, pos);
    if line {
        draw(&mut mesh, pos - length);
        draw(&mut mesh, pos + length);
    }

    // The pointer lights the outline near it: a 105 x 88 radial falloff.
    if let Some(m) = rim.pointer
        && rim.shine > 0.0
        && rect.expand(75.0).contains(m)
    {
        let alpha: Vec<f32> = full
            .iter()
            .map(|p| {
                let (dx, dy) = ((p.x - m.x) / 105.0, (p.y - m.y) / 88.0);
                (1.0 - (dx * dx + dy * dy).sqrt()).max(0.0) * rim.shine
            })
            .collect();
        ribbon(&mut mesh, &full, 2.7, |i| with_alpha(Color32::WHITE, alpha[i]), feather);
    }

    // a line fades out at both ends instead of being cut off
    if line {
        for v in &mut mesh.vertices {
            let d = (v.pos.x - rect.left()).min(rect.right() - v.pos.x);
            let e = (d / 60.0).clamp(0.0, 1.0);
            v.color = v.color.gamma_multiply(e * e * (3.0 - 2.0 * e));
        }
    }
    let clip = if line { rect.expand2(vec2(0.0, 18.0)) } else { rect.expand(14.0) };
    painter.with_clip_rect(clip.intersect(painter.clip_rect().expand(24.0))).add(Shape::mesh(mesh));
}

// ------------------------------------------------------------------ surfaces

fn tessellator(ctx: &egui::Context) -> Tessellator {
    let ppp = ctx.pixels_per_point();
    let opts = ctx.tessellation_options(|o| *o);
    let tex = ctx.fonts(|f| f.font_image_resolution());
    Tessellator::new(ppp, opts, tex, vec![])
}

/// Recolours a tessellated white shape with a gradient along `dir` across `rect`.
fn paint_gradient(mesh: &mut Mesh, rect: Rect, dir: Vec2, a: Color32, b: Color32) {
    let span = (rect.size() * dir).x.abs() + (rect.size() * dir).y.abs();
    for v in &mut mesh.vertices {
        let d = v.pos - rect.min;
        let mut t = (d.x * dir.x + d.y * dir.y) / span.max(1.0);
        if dir.x < 0.0 || dir.y < 0.0 {
            t += 1.0;
        }
        let c = lerp_rgba(a, b, t.clamp(0.0, 1.0));
        let k = v.color.a() as f32 / 255.0;
        v.color = c.gamma_multiply(k);
    }
}

fn lerp_rgba(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// A rounded rectangle filled with a two-stop gradient; `dir` (0,1) is top to bottom.
pub fn gradient_rect(ctx: &egui::Context, rect: Rect, radius: f32, dir: Vec2, a: Color32, b: Color32) -> Shape {
    let mut mesh = Mesh::default();
    tessellator(ctx).tessellate_shape(Shape::rect_filled(rect, CornerRadius::same(radius as u8), Color32::WHITE), &mut mesh);
    paint_gradient(&mut mesh, rect, dir, a, b);
    Shape::mesh(mesh)
}

/// A soft elliptical glow fading linearly to nothing, as a two-stop WPF radial brush.
/// `center` and `radius` are fractions of `rect`.
pub fn radial_glow(rect: Rect, center: Vec2, radius: Vec2, color: Color32) -> Shape {
    let c = rect.min + rect.size() * center;
    let r = rect.size() * radius;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(c, color);
    const N: u32 = 64;
    for i in 0..N {
        let a = i as f32 / N as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(c + vec2(a.cos() * r.x, a.sin() * r.y), Color32::TRANSPARENT);
    }
    for i in 1..=N {
        mesh.add_triangle(0, i, if i == N { 1 } else { i + 1 });
    }
    Shape::mesh(mesh)
}

/// A rounded outline with a two-stop gradient.
pub fn gradient_edge(ctx: &egui::Context, rect: Rect, radius: f32, width: f32, dir: Vec2, a: Color32, b: Color32) -> Shape {
    let mut mesh = Mesh::default();
    let shape = Shape::rect_stroke(rect, CornerRadius::same(radius as u8), egui::Stroke::new(width, Color32::WHITE), egui::StrokeKind::Inside);
    tessellator(ctx).tessellate_shape(shape, &mut mesh);
    paint_gradient(&mut mesh, rect, dir, a, b);
    Shape::mesh(mesh)
}

/// The WPF drop shadow on raised keys: straight down 3.5 px, blur 8, 78 % black.
pub fn key_shadow(rect: Rect, radius: f32) -> Shape {
    let s = Shadow { offset: [0, 3], blur: 8, spread: 0, color: crate::theme::shade(199) };
    Shape::Rect(s.as_shape(rect, CornerRadius::same(radius as u8)))
}

/// A raised key: shadow, a lit top fading into the panel, and a cool edge that fades downward.
pub fn raised(ctx: &egui::Context, rect: Rect, radius: f32, panel: Color32) -> Shape {
    if crate::theme::puffy() {
        return crate::msg_style::puffy(ctx, rect, rect.height() / 2.0, panel);
    }
    let down = vec2(0.0, 1.0);
    Shape::Vec(vec![
        key_shadow(rect, radius),
        gradient_rect(ctx, rect, radius, down, blend(panel, Color32::WHITE, 0.067), panel),
        if crate::theme::is_light() {
            // daylight: a white lip on top and a soft warm edge below
            gradient_edge(ctx, rect, radius, 1.0, down, Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 230), Color32::from_rgba_unmultiplied(0x8A, 0x6E, 0x52, 60))
        } else if crate::theme::pal().id == "cream" {
            gradient_edge(ctx, rect, radius, 1.0, down, Color32::from_rgba_unmultiplied(0xFF, 0xEB, 0xD2, 96), Color32::from_rgba_unmultiplied(0xB0, 0x95, 0x7A, 30))
        } else {
            gradient_edge(ctx, rect, radius, 1.0, down, Color32::from_rgba_unmultiplied(0xDF, 0xF2, 0xFF, 109), Color32::from_rgba_unmultiplied(0x84, 0x9B, 0xC4, 33))
        },
    ])
}

// ------------------------------------------------------------------ text depth and pointer shine

/// Gives every piece of text a one-pixel dark edge and a short drop shadow (as `TextDepth.hlsl`),
/// and lights strokes near the pointer (as `PointerLight.hlsl`). Run once at the end of a frame.
pub fn deepen_text(ctx: &egui::Context, pointer: Option<Pos2>, tint: Color32, strength: f32) {
    let px = 1.0 / ctx.pixels_per_point();
    let mut layers: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    if !layers.contains(&LayerId::background()) {
        layers.insert(0, LayerId::background());
    }
    let mut tess = if pointer.is_some() && strength > 0.0 { Some(tessellator(ctx)) } else { None };
    let shine = blend(tint, Color32::WHITE, 0.9);
    let frame = ctx.cumulative_frame_nr();
    let plain: Vec<Rect> = ctx.data(|d| d.get_temp::<(u64, Vec<Rect>)>(egui::Id::new("fx-plain-text"))).filter(|p| p.0 == frame).map(|p| p.1).unwrap_or_default();
    ctx.graphics_mut(|g| {
        for id in layers {
            let Some(list) = g.get_mut(id) else { continue };
            let n = list.all_entries().len();
            for i in 0..n {
                list.mutate_shape(egui::layers::ShapeIdx(i), |cs: &mut ClippedShape| {
                    deepen(&mut cs.shape, px, pointer, shine, strength, &mut tess, &plain);
                });
            }
        }
    });
}

const EDGE: Color32 = Color32::from_rgb(0, 1, 2);

/// Keep text inside `rect` plain this frame (no dark edge, shadow or shine): for surfaces with
/// their own calm colours, such as the FCC terminal.
pub fn plain_text(ctx: &egui::Context, rect: Rect) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let e = d.get_temp_mut_or_default::<(u64, Vec<Rect>)>(egui::Id::new("fx-plain-text"));
        if e.0 != frame {
            *e = (frame, Vec::new());
        }
        e.1.push(rect);
    });
}

fn deepen(shape: &mut Shape, px: f32, pointer: Option<Pos2>, shine: Color32, strength: f32, tess: &mut Option<Tessellator>, plain: &[Rect]) {
    match shape {
        Shape::Vec(v) => {
            for s in v {
                deepen(s, px, pointer, shine, strength, tess, plain);
            }
        }
        Shape::Text(t) => {
            if t.galley.is_empty() || t.opacity_factor <= 0.0 || plain.iter().any(|r| r.contains(t.pos)) {
                return;
            }
            // Dark ink on a bright bubble needs no dark edge: it would only smear the letters.
            let ink = t.override_text_color.or_else(|| t.galley.job.sections.first().map(|s| s.format.color)).filter(|c| *c != Color32::PLACEHOLDER).unwrap_or(t.fallback_color);
            let lum = 0.3 * ink.r() as f32 + 0.59 * ink.g() as f32 + 0.11 * ink.b() as f32;
            if ink.a() > 0 && lum < 110.0 * (ink.a() as f32 / 255.0) {
                return;
            }
            // light looks: no dark edge round the letters (it muddies coloured text on cream)
            if crate::theme::is_light() {
                if let Some(mesh) = pointer.zip(tess.as_mut()).and_then(|(m, tess)| shine_text(t, m, shine, strength, tess)) {
                    *shape = Shape::Vec(vec![Shape::Text(t.clone()), mesh]);
                }
                return;
            }
            let mut out = Vec::with_capacity(12);
            let copy = |dx: f32, dy: f32, a: f32| -> Shape {
                let mut c: TextShape = t.clone();
                c.pos += vec2(dx, dy);
                c.underline = egui::Stroke::NONE;
                c.override_text_color = Some(EDGE);
                c.opacity_factor = t.opacity_factor * a;
                Shape::Text(c)
            };
            // Shadow first: two and three pixels down, then the edge on all eight sides.
            out.push(copy(0.0, 3.0 * px, 0.2));
            out.push(copy(0.0, 2.0 * px, 0.38));
            for (dx, dy, a) in [(1.0, 0.0, 1.0), (-1.0, 0.0, 1.0), (0.0, 1.0, 1.0), (0.0, -1.0, 1.0), (1.0, 1.0, 0.89), (-1.0, 1.0, 0.89), (1.0, -1.0, 0.89), (-1.0, -1.0, 0.89)] {
                out.push(copy(dx * px, dy * px, a));
            }
            let lit = pointer.zip(tess.as_mut()).and_then(|(m, tess)| shine_text(t, m, shine, strength, tess));
            out.push(Shape::Text(t.clone()));
            if let Some(mesh) = lit {
                out.push(mesh);
            }
            *shape = Shape::Vec(out);
        }
        _ => {}
    }
}

/// A brightened copy of the glyphs within 180 px of the pointer, fading with distance.
fn shine_text(t: &TextShape, m: Pos2, shine: Color32, strength: f32, tess: &mut Tessellator) -> Option<Shape> {
    const R: f32 = 180.0;
    let bounds = t.visual_bounding_rect();
    if bounds.distance_to_pos(m) > R {
        return None;
    }
    let mut mesh = Mesh::default();
    tess.tessellate_text(t, &mut mesh);
    let mut any = false;
    for v in &mut mesh.vertices {
        let d = (v.pos - m) / R;
        let reach = (1.0 - d.length_sq()).max(0.0);
        let a = reach * reach * 0.93 * strength * (v.color.a() as f32 / 255.0);
        any |= a > 0.004;
        v.color = Color32::from_rgba_unmultiplied(shine.r(), shine.g(), shine.b(), (a * 255.0) as u8);
    }
    any.then(|| Shape::mesh(mesh))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_is_continuous_and_closed() {
        let t = Track::new(300.0, 120.0, false);
        let len = t.len();
        let mut prev = t.at(0.0, 0.0);
        let mut d = 0.5;
        while d <= len {
            let p = t.at(d, 0.0);
            let step = ((p.0 - prev.0).powi(2) + (p.1 - prev.1).powi(2)).sqrt();
            assert!(step < 0.6, "jump of {step} at {d}");
            prev = p;
            d += 0.5;
        }
        let end = t.at(len, 0.0);
        let start = t.at(0.0, 0.0);
        assert!((end.0 - start.0).abs() < 1e-6 && (end.1 - start.1).abs() < 1e-6);
    }

    #[test]
    fn speed_ramp_runs_red_to_green() {
        assert_eq!(speed_color(0.0), rgb(0x899BB2));
        assert_eq!(speed_color(20.0), rgb(0xFF545B));
        assert_eq!(speed_color(300.0), rgb(0x54F89B));
    }

    #[test]
    fn clock_never_runs_backwards() {
        let mut c = EdgeClock::default();
        c.tick(1.0, 100.0, true);
        c.tick(1.04, 100.0, true);
        let a = c.travel;
        c.tick(1.08, 10.0, true);
        assert!(c.travel > a);
    }
}

/// The loading / running-task mark (from the owner's own design): a dark see-through disc with a
/// faint warm rim and coral dots that morph: one dot, a short dash, three dots, four dots, and back.
pub fn morph_dots(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    paint_morph_dots(ui.painter(), rect.center(), size / 2.0, t);
    ui.ctx().request_repaint();
    resp
}

pub fn paint_morph_dots(p: &egui::Painter, c: egui::Pos2, r: f32, t: f32) {
    use egui::{Color32, Stroke, Vec2};
    p.circle_filled(c, r, Color32::from_rgba_unmultiplied(22, 20, 24, 215));
    p.circle_stroke(c, r - 0.5, Stroke::new(1.0, Color32::from_rgba_unmultiplied(235, 140, 110, 90)));
    let coral = Color32::from_rgb(245, 128, 104);
    let dot = (r * 0.15).max(1.3);
    let gap = r * 0.36;
    let shape = |k: i32| -> [Vec2; 4] {
        match k {
            0 => [Vec2::ZERO; 4],
            1 => [Vec2::new(-gap * 0.35, 0.0), Vec2::new(-gap * 0.12, 0.0), Vec2::new(gap * 0.12, 0.0), Vec2::new(gap * 0.35, 0.0)],
            2 => [Vec2::new(-gap, 0.0), Vec2::ZERO, Vec2::ZERO, Vec2::new(gap, 0.0)],
            _ => [Vec2::new(-gap * 0.62, -gap * 0.62), Vec2::new(gap * 0.62, -gap * 0.62), Vec2::new(-gap * 0.62, gap * 0.62), Vec2::new(gap * 0.62, gap * 0.62)],
        }
    };
    let phase = (t * 1.4) % 4.0;
    let (k, f) = (phase.floor() as i32, phase.fract());
    let e = (f * 2.0 - 1.0).clamp(0.0, 1.0);
    let e = e * e * (3.0 - 2.0 * e);
    let (a, b) = (shape(k), shape((k + 1) % 4));
    for i in 0..4 {
        let q = c + a[i] + (b[i] - a[i]) * e;
        p.circle_filled(q, dot * 1.7, Color32::from_rgba_unmultiplied(245, 128, 104, 35));
        p.circle_filled(q, dot, coral);
    }
}
