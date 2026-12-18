//! Zahra's look inside the Studio, drawn with plain egui shapes (no extra render pass): her small
//! glass orb (the desktop orb of `bubble.rs` in miniature: a soft aura with three moons, seven round
//! petals with a feathered edge, a deeper fold, her pointer in the heart and a sheen), her own pointer
//! with its fine glowing trail (`cursor.rs`, `glow_trail`), the halo she draws around what she points
//! at, the press ripple, sparkles, a quick shine across the thing, and her caption chip.
//! The behaviour lives in `guide.rs`; this file only paints.

use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

// ------------------------------------------------------------------ easing and colour

/// Smooth start and end (the desktop cursor's flight).
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// Fast start, gentle landing.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Gentle start, fast end.
pub fn ease_in(t: f32) -> f32 {
    t.clamp(0.0, 1.0).powi(3)
}

/// Overshoots a little and settles: a pop.
pub fn back_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    let (c1, c3) = (1.70158, 2.70158);
    1.0 + c3 * t * t * t + c1 * t * t
}

/// The share of the way to a target covered in `dt` seconds at `rate` (exponential approach).
pub fn smooth(dt: f32, rate: f32) -> f32 {
    1.0 - (-dt.max(0.0) * rate).exp()
}

/// `c` (opaque) with alpha `a` (0..1).
pub fn fade(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Blend two opaque colours.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    crate::fx::blend(a, b, t.clamp(0.0, 1.0))
}

fn tone(v: [f32; 3], a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(v[0] as u8, v[1] as u8, v[2] as u8, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn turn(v: Vec2, sin: f32, cos: f32) -> Vec2 {
    vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

/// The orb's liquid: its surface and its depth (the desktop orb's state colours).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Liquid {
    pub top: [f32; 3],
    pub deep: [f32; 3],
}

impl Liquid {
    /// Her calm blue.
    pub const CALM: Liquid = Liquid { top: [120.0, 190.0, 255.0], deep: [30.0, 70.0, 190.0] };
    /// Amber, as while she waits for your answer.
    pub const WARM: Liquid = Liquid { top: [255.0, 205.0, 130.0], deep: [190.0, 110.0, 40.0] };
    /// Green, done.
    pub const GLAD: Liquid = Liquid { top: [155.0, 240.0, 190.0], deep: [30.0, 140.0, 90.0] };
    /// Red, a problem.
    pub const SORE: Liquid = Liquid { top: [255.0, 150.0, 150.0], deep: [175.0, 40.0, 55.0] };
}

/// The local brain's aura colours (violet and cyan), as on the desktop orb.
const AURA_A: [f32; 3] = [125.0, 95.0, 255.0];
const AURA_B: [f32; 3] = [110.0, 225.0, 255.0];

// ------------------------------------------------------------------ the orb

/// How the orb looks this frame.
pub struct OrbLook {
    /// seconds, for the slow motion of the aura
    pub t: f32,
    /// the petals' turn
    pub turn: f32,
    /// 0 (still) to 1 (lively)
    pub live: f32,
    pub liquid: Liquid,
    /// fades all of it
    pub alpha: f32,
    /// the pointer in her heart (it dims while her pointer is out)
    pub heart: f32,
    pub light: bool,
}

/// A filled outline with one colour at the centre and another at the edge.
fn fan(p: &Painter, c: Pos2, pts: &[Pos2], mid: Color32, edge: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, mid);
    for q in pts {
        m.colored_vertex(*q, edge);
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(m));
}

/// Where the tip of the pointer in her heart sits, for an orb at `c` with radius `r`.
pub fn heart_tip(c: Pos2, r: f32) -> Pos2 {
    let h = heart_height(r);
    c - vec2(ARROW_MID.x, ARROW_MID.y) * h + vec2(r * 0.04, 0.0)
}

/// The height of the pointer in her heart.
pub fn heart_height(r: f32) -> f32 {
    r * 0.72
}

/// Zahra's small orb at `c` with radius `r`.
pub fn orb(p: &Painter, c: Pos2, r: f32, o: &OrbLook) {
    if r < 0.5 || o.alpha <= 0.01 {
        return;
    }
    let a = o.alpha.clamp(0.0, 1.0);
    let k = r / 12.0;
    // the aura: a soft glow just outside the body
    let aura = (0.55 + 0.35 * o.live) * a * if o.light { 0.75 } else { 1.0 };
    for (grow, al) in [(6.0, 0.05), (4.0, 0.08), (2.2, 0.12)] {
        p.circle_filled(c, r + grow * k, tone(AURA_A, al * aura));
    }
    // three small moons on an orbit, with short tails
    let orbit = r + 4.2 * k;
    p.circle_stroke(c, orbit, Stroke::new(0.7, tone(AURA_A, 0.30 * aura)));
    for m in 0..3 {
        let a0 = o.t * 0.9 + m as f32 * TAU / 3.0;
        for j in 0..6 {
            let ang = a0 - j as f32 * 0.08;
            let f = 1.0 - j as f32 / 6.0;
            p.circle_filled(c + Vec2::angled(ang) * orbit, (1.25 * f + 0.3) * k, tone(lerp3(AURA_B, AURA_A, j as f32 / 6.0), aura * f));
        }
    }
    // the body: a soft, flower-shaped blob (seven round petals)
    let petal = 0.075 + 0.05 * o.live;
    let shape = |scale: f32, grow: f32| -> Vec<Pos2> {
        (0..72)
            .map(|n| {
                let ang = n as f32 / 72.0 * TAU;
                let lobe = (3.5 * (ang + o.turn)).cos().abs() - 0.64;
                let wob = o.live * 0.03 * (2.0 * ang - o.t * 1.7).sin();
                c + Vec2::angled(ang) * (r * scale * (1.0 + petal * lobe + wob) + grow)
            })
            .collect()
    };
    let (top, deep) = (o.liquid.top, o.liquid.deep);
    // a feathered edge: the outline fades out instead of a hard rim
    for (grow, al) in [(2.6, 0.10), (1.8, 0.18), (1.0, 0.32), (0.4, 0.55)] {
        fan(p, c, &shape(1.0, grow * k), tone(deep, al * a), tone(deep, 0.0));
    }
    let body = shape(1.0, 0.0);
    let lit = lerp3(top, [255.0, 255.0, 255.0], 0.25);
    fan(p, c + vec2(-r * 0.18, -r * 0.22), &body, tone(lit, a), tone(deep, a));
    // a deeper, slowly turning petal inside, like a fold of the same colour
    let (sn, cs) = (0.6 + o.turn * 1.4).sin_cos();
    let inner: Vec<Pos2> = shape(0.55, 0.0).iter().map(|q| c + turn(*q - c, sn, cs) + vec2(r * 0.06, r * 0.05)).collect();
    fan(p, c + vec2(r * 0.05, r * 0.05), &inner, tone(deep, 0.55 * a), tone(lerp3(deep, top, 0.4), 0.15 * a));
    // the heart: her pointer, with a soft shadow under it
    let h = heart_height(r);
    p.circle_filled(c + vec2(r * 0.03, r * 0.06), h * 0.36, Color32::from_black_alpha((45.0 * a * o.heart) as u8));
    pointer(p, heart_tip(c, r), h, 0.0, 1.0, a * o.heart.clamp(0.0, 1.0));
    // a soft sheen, top left
    p.add(Shape::ellipse_filled(c + vec2(-r * 0.36, -r * 0.42), vec2(r * 0.30, r * 0.16), Color32::from_white_alpha((55.0 * a) as u8)));
}

/// A soft wake behind the orb while she flies (recent centres, newest last).
pub fn orb_trail(p: &Painter, pts: &VecDeque<(Pos2, f64)>, now: f64, life: f32, r: f32, alpha: f32) {
    let n = pts.len();
    for (i, (q, at)) in pts.iter().enumerate() {
        let age = (((now - at) as f32) / life).clamp(0.0, 1.0);
        let f = (1.0 - age) * (i as f32 + 1.0) / n as f32;
        if f > 0.02 {
            p.circle_filled(*q, r * (0.35 + 0.45 * f), tone(lerp3(AURA_B, AURA_A, 1.0 - f), 0.16 * f * alpha));
        }
    }
}

// ------------------------------------------------------------------ the pointer

/// The pointer's corners (tip, bottom left, bottom, right) and how round each is, 23.2 units tall,
/// as `cursor.rs` draws it: the owner's rounded, tail-less arrow (like Vision Cursor Black).
const ARROW: [(f32, f32, f32); 4] = [(0.0, 0.0, 1.2), (-0.3, 20.6, 2.6), (8.8, 23.2, 2.6), (16.4, 12.8, 2.4)];
const ARROW_H: f32 = 23.2;
/// The middle of the arrow, as a share of its height, measured from the tip.
const ARROW_MID: Vec2 = vec2(0.268, 0.61);

/// The arrow's outline with rounded corners, tip at (0, 0), one unit tall.
fn arrow() -> &'static [Vec2] {
    static PTS: OnceLock<Vec<Vec2>> = OnceLock::new();
    PTS.get_or_init(|| {
        let n = ARROW.len();
        let mut out = Vec::new();
        for i in 0..n {
            let (px, py, _) = ARROW[(i + n - 1) % n];
            let (cx, cy, r) = ARROW[i];
            let (nx, ny, _) = ARROW[(i + 1) % n];
            let corner = vec2(cx, cy);
            let toward = |x: f32, y: f32| corner + (vec2(x, y) - corner).normalized() * r;
            let (a, b) = (toward(px, py), toward(nx, ny));
            for s in 0..=4 {
                let t = s as f32 / 4.0;
                let q = a * (1.0 - t) * (1.0 - t) + corner * 2.0 * t * (1.0 - t) + b * t * t;
                out.push(q / ARROW_H);
            }
        }
        out
    })
}

/// The angle that turns the pointer so its tip points along `dir`.
pub fn aim(dir: Vec2) -> f32 {
    let natural = (-ARROW_MID).angle();
    dir.angle() - natural
}

/// The pointer, its tip at `tip`, `h` points tall, turned by `angle` (radians, clockwise) and
/// squeezed by `squash` (1 = none): a white rim, a navy body, a thin gloss, and the small
/// violet-cyan mark that tells it from your own pointer.
pub fn pointer(p: &Painter, tip: Pos2, h: f32, angle: f32, squash: f32, alpha: f32) {
    if alpha <= 0.01 || h < 1.0 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let (sn, cs) = angle.sin_cos();
    let (sx, sy) = (h * (2.0 - squash).min(1.15), h * squash);
    let place = |v: Vec2| tip + turn(vec2(v.x * sx, v.y * sy), sn, cs);
    let pts: Vec<Pos2> = arrow().iter().map(|v| place(*v)).collect();
    // soft shadow, straight down a little
    let shadow: Vec<Pos2> = pts.iter().map(|q| *q + vec2(0.04 * h, 0.09 * h)).collect();
    p.add(Shape::convex_polygon(shadow, Color32::from_black_alpha((55.0 * a) as u8), Stroke::new(0.14 * h, Color32::from_black_alpha((28.0 * a) as u8))));
    // the white rim, rounded, then the dark navy body set inside it
    let rim = (0.115 * h).max(1.1);
    let white = Color32::from_white_alpha((255.0 * a) as u8);
    p.add(Shape::convex_polygon(pts.clone(), white, Stroke::new(rim * 2.0, white)));
    p.add(Shape::convex_polygon(pts, Color32::from_rgba_unmultiplied(15, 28, 52, (255.0 * a) as u8), Stroke::NONE));
    if h >= 11.0 {
        // a thin gloss along the left edge
        p.line_segment([place(vec2(0.056, 0.17)), place(vec2(0.047, 0.69))], Stroke::new(0.05 * h, Color32::from_rgba_unmultiplied(160, 200, 255, (90.0 * a) as u8)));
        // the mark that tells it from yours
        let m = place(vec2(0.37, 0.66));
        p.circle_filled(m, 0.19 * h, Color32::from_rgba_unmultiplied(120, 200, 255, (56.0 * a) as u8));
        p.circle_filled(m, 0.10 * h, Color32::from_rgba_unmultiplied(150, 120, 255, (255.0 * a) as u8));
        p.circle_stroke(m, 0.10 * h, Stroke::new(0.04 * h, Color32::from_rgba_unmultiplied(220, 245, 255, (230.0 * a) as u8)));
    }
}

/// The fine glowing line that follows her pointer (recent tips, newest last), as on the desktop.
pub fn trail(p: &Painter, pts: &VecDeque<(Pos2, f64)>, now: f64, life: f32, light: bool) {
    let n = pts.len();
    for (i, (a, b)) in pts.iter().zip(pts.iter().skip(1)).enumerate() {
        let age = (((now - a.1) as f32) / life).clamp(0.0, 1.0);
        let f = (1.0 - age) * (0.35 + 0.65 * i as f32 / n as f32);
        let c = if light {
            Color32::from_rgba_unmultiplied(40, 110 + (60.0 * f) as u8, 230, (255.0 * 0.7 * f) as u8)
        } else {
            Color32::from_rgba_unmultiplied(130 + (110.0 * f) as u8, 200, 255, (255.0 * 0.6 * f) as u8)
        };
        p.line_segment([a.0, b.0], Stroke::new(1.7 * (0.4 + 0.6 * f), c));
    }
}

// ------------------------------------------------------------------ the halo

/// A rounded-rectangle outline measured by length (so light travels round it at an even pace),
/// clockwise from the top edge's right end.
pub struct Track {
    pts: Vec<Pos2>,
    acc: Vec<f32>,
}

impl Track {
    pub fn new(rect: Rect, radius: f32) -> Self {
        let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
        let corners = [
            (pos2(rect.right() - r, rect.top() + r), -PI / 2.0),
            (pos2(rect.right() - r, rect.bottom() - r), 0.0),
            (pos2(rect.left() + r, rect.bottom() - r), PI / 2.0),
            (pos2(rect.left() + r, rect.top() + r), PI),
        ];
        let mut pts = Vec::with_capacity(41);
        for (c, a0) in corners {
            for k in 0..=9 {
                pts.push(c + Vec2::angled(a0 + PI / 2.0 * k as f32 / 9.0) * r);
            }
        }
        pts.push(pts[0]);
        let mut acc = Vec::with_capacity(pts.len());
        let mut s = 0.0;
        for i in 0..pts.len() {
            if i > 0 {
                s += (pts[i] - pts[i - 1]).length();
            }
            acc.push(s);
        }
        Self { pts, acc }
    }

    pub fn len(&self) -> f32 {
        self.acc.last().copied().unwrap_or(0.0)
    }

    /// The point `s` along the outline (any `s`: it wraps).
    pub fn at(&self, s: f32) -> Pos2 {
        let len = self.len();
        if len <= 0.0 || !s.is_finite() {
            return self.pts[0];
        }
        let s = s.rem_euclid(len);
        let i = self.acc.partition_point(|&a| a <= s).clamp(1, self.pts.len() - 1);
        let (a, b) = (self.acc[i - 1], self.acc[i]);
        let t = if b > a { (s - a) / (b - a) } else { 0.0 };
        self.pts[i - 1] + (self.pts[i] - self.pts[i - 1]) * t
    }

    /// How far along the outline its point nearest to `q` is.
    pub fn nearest(&self, q: Pos2) -> f32 {
        let mut best = (f32::MAX, 0.0);
        for i in 1..self.pts.len() {
            let (a, b) = (self.pts[i - 1], self.pts[i]);
            let ab = b - a;
            let l2 = ab.length_sq();
            let t = if l2 > 0.0 { ((q - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let d = (q - (a + ab * t)).length_sq();
            if d < best.0 {
                best = (d, self.acc[i - 1] + (self.acc[i] - self.acc[i - 1]) * t);
            }
        }
        best.1
    }

    /// Points from `a` to `b` along the outline, about `step` apart.
    pub fn span(&self, a: f32, b: f32, step: f32) -> Vec<Pos2> {
        let n = (((b - a).abs() / step.max(0.5)).ceil() as usize).clamp(1, 2000);
        (0..=n).map(|k| self.at(a + (b - a) * k as f32 / n as f32)).collect()
    }

    /// The whole closed outline.
    pub fn outline(&self) -> Vec<Pos2> {
        self.pts[..self.pts.len() - 1].to_vec()
    }
}

/// The halo round what she points at. It grows both ways round from where she pressed (`from`,
/// `grow` 0..1), with bright heads while it draws itself; once closed, a comet of light runs round
/// it (`run`: how far, in points).
#[allow(clippy::too_many_arguments)]
pub fn halo(p: &Painter, track: &Track, from: f32, grow: f32, run: f32, ink: Color32, a: f32, light: bool) {
    let len = track.len();
    let half = len * 0.5 * grow.clamp(0.0, 1.0);
    if half < 1.0 || a <= 0.01 {
        return;
    }
    let closed = grow >= 0.999;
    let pts = if closed { track.outline() } else { track.span(from - half, from + half, 3.0) };
    let line = |w: f32, c: Color32| if closed { Shape::closed_line(pts.clone(), Stroke::new(w, c)) } else { Shape::line(pts.clone(), Stroke::new(w, c)) };
    let (core, glow) = if light { (mix(ink, Color32::BLACK, 0.15), (0.08, 0.18)) } else { (mix(ink, Color32::WHITE, 0.35), (0.10, 0.22)) };
    let head = if light { mix(ink, Color32::BLACK, 0.3) } else { Color32::WHITE };
    p.add(line(10.0, fade(ink, glow.0 * a)));
    p.add(line(4.6, fade(ink, glow.1 * a)));
    p.add(line(1.8, fade(core, 0.95 * a)));
    if !closed {
        for s in [from - half, from + half] {
            let q = track.at(s);
            p.circle_filled(q, 5.0, fade(ink, 0.28 * a));
            p.circle_filled(q, 2.1, fade(head, 0.95 * a));
        }
        return;
    }
    for k in 0..26 {
        let f = 1.0 - k as f32 / 26.0;
        p.circle_filled(track.at(from + run - k as f32 * 4.0), 1.6 * f + 0.45, fade(mix(ink, head, 0.65), 0.85 * f * a));
    }
}

/// A four-point star that twinkles (`v` 0..1 sets its size and light).
pub fn sparkle(p: &Painter, c: Pos2, size: f32, v: f32, spin: f32, ink: Color32, light: bool) {
    if v <= 0.02 {
        return;
    }
    let (l, w) = (size * v, size * v * 0.2);
    let (sn, cs) = spin.sin_cos();
    let star = if light { mix(ink, Color32::BLACK, 0.3) } else { Color32::WHITE };
    p.circle_filled(c, l * 0.9, fade(ink, 0.20 * v));
    for (x, y) in [(0.0, 1.0), (1.0, 0.0)] {
        let long = turn(vec2(x, y) * l, sn, cs);
        let wide = turn(vec2(y, -x) * w, sn, cs);
        p.add(Shape::convex_polygon(vec![c - long, c + wide, c + long, c - wide], fade(star, 0.95 * v), Stroke::NONE));
    }
}

/// The press: a ring spreading from where her pointer tapped (`k` 0..1 over its life).
pub fn ripple(p: &Painter, c: Pos2, k: f32, ink: Color32) {
    if !(0.0..1.0).contains(&k) {
        return;
    }
    let (e, life) = (ease_out(k), 1.0 - k);
    let r = 5.0 + 24.0 * e;
    p.circle_filled(c, r, fade(ink, 0.10 * life));
    p.circle_stroke(c, r, Stroke::new(2.2 * life + 0.6, fade(ink, 0.85 * life)));
}

/// A quick shine that sweeps once across the thing (`k` 0..1), clipped to it.
pub fn sweep(p: &Painter, rect: Rect, k: f32, ink: Color32, light: bool) {
    if !(0.0..1.0).contains(&k) || !rect.is_positive() {
        return;
    }
    let q = p.with_clip_rect(rect);
    let (w, skew) = (34.0, rect.height() * 0.45);
    let x = rect.left() - w - skew + (rect.width() + 2.0 * (w + skew)) * ease_in_out(k);
    let a = (k * PI).sin() * if light { 0.16 } else { 0.14 };
    let c = fade(mix(ink, Color32::WHITE, 0.7), a);
    let (t, b) = (rect.top(), rect.bottom());
    let mut m = Mesh::default();
    for (dx, col) in [(-w, Color32::TRANSPARENT), (0.0, c), (w, Color32::TRANSPARENT)] {
        m.colored_vertex(pos2(x + dx + skew, t), col);
        m.colored_vertex(pos2(x + dx, b), col);
    }
    for i in 0..2u32 {
        let s = i * 2;
        m.add_triangle(s, s + 1, s + 2);
        m.add_triangle(s + 1, s + 3, s + 2);
    }
    q.add(Shape::mesh(m));
}

// ------------------------------------------------------------------ the caption chip

/// Her caption, laid out: an icon, a few words, and an arrow when the thing is off screen.
pub struct Words {
    icon: Arc<Galley>,
    text: Arc<Galley>,
    arrow: Option<Arc<Galley>>,
    pub size: Vec2,
}

pub fn words(p: &Painter, glyph: &str, text: &str, arrow: Option<&str>) -> Words {
    let icon = p.layout_no_wrap(glyph.to_string(), FontId::new(12.5, theme::icons()), Color32::WHITE);
    let text = p.layout_no_wrap(text.to_string(), FontId::new(12.5, theme::bold()), Color32::WHITE);
    let arrow = arrow.map(|a| p.layout_no_wrap(a.to_string(), FontId::new(10.5, theme::icons()), Color32::WHITE));
    let w = 10.0 + icon.size().x + 6.0 + text.size().x + arrow.as_ref().map_or(0.0, |a| 7.0 + a.size().x) + 11.0;
    Words { icon, text, arrow, size: vec2(w.round(), 24.0) }
}

/// The chip: a small glassy pill in her colour. `a` fades it in (it rises a little as it does),
/// `hot` lights it while the pointer is on her.
pub fn chip(p: &Painter, rect: Rect, w: &Words, ink: Color32, a: f32, hot: f32, light: bool) {
    if a <= 0.01 {
        return;
    }
    let mut q = p.clone();
    q.multiply_opacity(a.clamp(0.0, 1.0));
    let r = rect.translate(vec2(0.0, (1.0 - a) * 5.0));
    let round = CornerRadius::same((r.height() / 2.0) as u8);
    q.rect_filled(r.translate(vec2(0.0, 3.0)), round, Color32::from_black_alpha(if light { 26 } else { 90 }));
    let fill = if light { Color32::from_rgba_unmultiplied(255, 255, 255, 246) } else { Color32::from_rgba_unmultiplied(0x16, 0x14, 0x2A, 242) };
    q.rect_filled(r, round, fill);
    q.rect_filled(r, round, fade(ink, 0.08 + 0.10 * hot));
    q.rect_stroke(r, round, Stroke::new(1.0, fade(ink, 0.55 + 0.4 * hot)), egui::StrokeKind::Inside);
    let ink_text = if light { Color32::from_rgb(0x1E, 0x22, 0x2C) } else { theme::text() };
    let cy = r.center().y;
    let mut x = r.left() + 10.0;
    q.galley_with_override_text_color(pos2(x, cy - w.icon.size().y / 2.0), w.icon.clone(), ink);
    x += w.icon.size().x + 6.0;
    q.galley_with_override_text_color(pos2(x, cy - w.text.size().y / 2.0), w.text.clone(), ink_text);
    x += w.text.size().x + 7.0;
    if let Some(ar) = &w.arrow {
        q.galley_with_override_text_color(pos2(x, cy - ar.size().y / 2.0), ar.clone(), ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_start_at_zero_and_end_at_one() {
        for f in [ease_in_out, ease_out, ease_in, back_out] {
            assert!(f(0.0).abs() < 1e-5);
            assert!((f(1.0) - 1.0).abs() < 1e-5);
        }
        assert!(back_out(0.7) > 1.0, "the pop overshoots");
    }

    #[test]
    fn track_wraps_and_finds_the_nearest_point() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 80.0));
        let t = Track::new(r, 14.0);
        let len = t.len();
        // a rounded rectangle is a bit shorter than its box
        assert!(len < 2.0 * (200.0 + 80.0) && len > 2.0 * (200.0 + 80.0) - 30.0, "{len}");
        assert!((t.at(0.0) - t.at(len)).length() < 1e-3);
        assert!((t.at(-5.0) - t.at(len - 5.0)).length() < 1e-3);
        for s in [3.0, 90.0, 260.0, 400.0] {
            let q = t.at(s);
            assert!((t.nearest(q) - s).abs() < 0.5, "{s}");
        }
        // a point left of the box lands on the left edge
        let s = t.nearest(pos2(-50.0, 60.0));
        assert!((t.at(s).x - 10.0).abs() < 0.5);
    }

    #[test]
    fn aim_turns_the_tip_where_asked() {
        // the tip of the arrow sits up and to the left of its middle
        for dir in [vec2(0.0, -1.0), vec2(0.0, 1.0), vec2(1.0, 0.0)] {
            let a = aim(dir);
            let (sn, cs) = a.sin_cos();
            let back = turn(-ARROW_MID, sn, cs).normalized();
            assert!((back - dir).length() < 1e-3, "{dir:?} -> {back:?}");
        }
    }
}
