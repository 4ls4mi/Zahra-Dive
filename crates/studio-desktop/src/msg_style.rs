//! The message styles of the WPF app (`MainWindow.Messages.cs` and `MainWindow.Conversation.cs`):
//! how your messages and the replies are dressed. Each style draws its own surface, marks and
//! labels around the same selectable content.

use crate::fx;
use crate::theme;
use eframe::egui::{self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// The styles to choose from: (id, name), in the old app's order, then the theme's own puffy bubbles.
pub const STYLES: &[(&str, &str)] = &[
    ("theme", "Puffy bubbles"),
    ("violet", "Soft violet"),
    ("amber", "Amber mark"),
    ("teal", "Teal fade"),
    ("fold", "Fold"),
    ("twin", "Twin bubbles"),
    ("thread", "Thread"),
    ("command", "Command"),
    ("quotation", "Quotation"),
    ("split", "Split view"),
];

pub fn valid(id: &str) -> &'static str {
    STYLES.iter().find(|(s, _)| *s == id).map(|(s, _)| *s).unwrap_or("theme")
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn rgba(v: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied((v >> 16) as u8, (v >> 8) as u8, v as u8, a)
}

/// The accent of a style, as `LayoutConversation` picks it.
pub fn tone(layout: &str, sent: bool) -> Color32 {
    match layout {
        "fold" => rgb(0x94CAFF),
        "twin" => rgb(0xFFAC98),
        "command" => rgb(0xC7FA8B),
        "quotation" => rgb(0xF4BBDB),
        "amber" if sent => rgb(0xFFD28D),
        "teal" if sent => rgb(0x64F4DE),
        "split" if sent => rgb(0xFFD386),
        "theme" => theme::accent(),
        _ if sent => rgb(0xC4ADFF),
        _ => rgb(0x84EED6),
    }
}

/// Your message's ink and font in a style.
pub fn sent_ink(layout: &str) -> (Color32, FontId) {
    let bold = FontId::new(16.0, theme::bold());
    match layout {
        "violet" => (rgb(0xE9D9FF), bold),
        "amber" => (rgb(0xFFE0A2), bold),
        "teal" => (rgb(0xC3FFF2), bold),
        "fold" => (rgb(0x102A48), bold),
        "twin" => (rgb(0x381818), bold),
        "command" => (rgb(0xD1FC9E), FontId::new(15.5, FontFamily::Monospace)),
        "quotation" => (rgb(0xFFDBED), FontId::new(22.0, theme::quote())),
        "thread" | "split" => (rgb(0xF2F5FB), bold),
        _ => (theme::text(), bold),
    }
}

/// The colour chip a style shows in Settings: (fill, ink).
pub fn swatch(layout: &str) -> (Color32, Color32) {
    match layout {
        "violet" => (rgb(0x2E2752), rgb(0xF1EDFF)),
        "amber" => (rgb(0x3A2C17), rgb(0xFFE2B0)),
        "teal" => (rgb(0x123532), rgb(0xCFFFF5)),
        "fold" => (rgb(0xB9DBFF), rgb(0x102A48)),
        "twin" => (rgb(0xFFAF9C), rgb(0x381818)),
        "thread" => (rgb(0x372D52), rgb(0xE2D6FF)),
        "command" => (rgb(0x20291E), rgb(0xD1FC9E)),
        "quotation" => (rgb(0x3A2533), rgb(0xFFDBED)),
        "split" => (rgb(0x443626), rgb(0xFFE2B0)),
        _ => (theme::user_bubble(), theme::text()),
    }
}

/// Your messages sit on the right in these styles; the rest run down the left.
fn on_right(layout: &str) -> bool {
    matches!(layout, "theme" | "violet" | "amber" | "teal" | "fold" | "twin" | "quotation")
}

// ------------------------------------------------------------------ glyphs

/// The little line drawings of `MessageGlyph`, in a 24-unit box.
pub fn glyph(p: &egui::Painter, rect: Rect, id: &str, color: Color32) {
    let k = rect.width() / 24.0;
    let at = |x: f32, y: f32| rect.min + vec2(x * k, y * k);
    let w = if matches!(id, "chevron" | "wave") { 2.5 } else { 1.7 } * k;
    let line = |pts: &[(f32, f32)]| {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| at(x, y)).collect();
        p.add(Shape::line(pts, Stroke::new(w, color)));
    };
    match id {
        "plane" => {
            line(&[(21.6, 2.7), (3.0, 10.2), (10.4, 13.3), (13.6, 20.8), (21.6, 2.7)]);
            line(&[(10.4, 13.3), (21.0, 3.2)]);
        }
        "person" => {
            p.circle_stroke(at(12.0, 7.0), 4.0 * k, Stroke::new(w, color));
            let pts: Vec<(f32, f32)> = (0..=16).map(|i| {
                let a = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                (12.0 + 8.0 * a.cos(), 21.0 + 7.0 * a.sin())
            }).collect();
            line(&pts);
        }
        "checks" => {
            line(&[(1.0, 12.0), (6.0, 17.0), (16.0, 6.0)]);
            line(&[(11.0, 15.0), (13.0, 17.0), (23.0, 6.0)]);
        }
        "enter" => {
            line(&[(20.0, 5.0), (20.0, 15.0), (4.0, 15.0)]);
            line(&[(9.0, 10.0), (4.0, 15.0), (9.0, 20.0)]);
        }
        "chevron" => line(&[(6.0, 4.0), (14.0, 12.0), (6.0, 20.0)]),
        "wave" => {
            for (x, a, b) in [(2.0, 11.0, 13.0), (7.0, 6.0, 18.0), (12.0, 2.0, 22.0), (17.0, 7.0, 17.0), (22.0, 11.0, 13.0)] {
                line(&[(x, a), (x, b)]);
            }
        }
        _ => {
            // the sparkle: a four-point star with a small one beside it
            sparkle(p, at(11.0, 12.0), 11.0 * k, color);
            sparkle(p, at(19.0, 4.0), 4.0 * k, color);
        }
    }
}

fn sparkle(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, color);
    let tips = [vec2(0.0, -r), vec2(r, 0.0), vec2(0.0, r), vec2(-r, 0.0)];
    let n = 8;
    for q in 0..4 {
        let (a, b) = (tips[q], tips[(q + 1) % 4]);
        // a curve pulled in to the centre, as the WPF path's quadratic segments
        let ctrl = (a + b) * 0.09;
        for i in 0..n {
            let t = i as f32 / n as f32;
            let v = a * (1.0 - t) * (1.0 - t) + ctrl * 2.0 * t * (1.0 - t) + b * t * t;
            mesh.colored_vertex(c + v, color);
        }
    }
    let m = (4 * n) as u32;
    for i in 1..=m {
        mesh.add_triangle(0, i, if i == m { 1 } else { i + 1 });
    }
    p.add(Shape::mesh(mesh));
}

// ------------------------------------------------------------------ surfaces

/// A puffy, pill-soft surface: a wide soft shadow, a body lit from above, a glossy lip along
/// the top and a darker fold at the bottom, as a filled cushion would catch the light.
pub fn puffy(ctx: &egui::Context, rect: Rect, radius: f32, fill: Color32) -> Shape {
    let r = radius.min(rect.height() / 2.0).min(rect.width() / 2.0);
    let light = theme::is_light();
    let shadow = egui::epaint::Shadow { offset: [0, 8], blur: 22, spread: 0, color: theme::shade(if light { 46 } else { 150 }) };
    let contact = egui::epaint::Shadow { offset: [0, 2], blur: 4, spread: 0, color: theme::shade(if light { 30 } else { 110 }) };
    // the gloss: a soft band across the upper part, kept off the rounded ends
    let h = rect.height();
    let lip = Rect::from_min_max(pos2(rect.left() + r * 0.55, rect.top() + 2.0), pos2(rect.right() - r * 0.55, rect.top() + (h * 0.46).min(30.0)));
    // the bounce light under the belly of the cushion
    let belly = Rect::from_min_max(pos2(rect.left() + r * 0.4, rect.bottom() - (h * 0.38).min(22.0)), pos2(rect.right() - r * 0.4, rect.bottom() - 1.5));
    let gloss = fx::blend(fill, Color32::WHITE, 0.7);
    Shape::Vec(vec![
        Shape::Rect(shadow.as_shape(rect, CornerRadius::same(r as u8))),
        Shape::Rect(contact.as_shape(rect, CornerRadius::same(r as u8))),
        fx::gradient_rect(ctx, rect, r, vec2(0.0, 1.0), fx::blend(fill, Color32::WHITE, if light { 0.4 } else { 0.17 }), fx::blend(fill, Color32::BLACK, if light { 0.06 } else { 0.24 })),
        fx::gradient_rect(ctx, belly, (r * 0.7).min(belly.height() / 2.0), vec2(0.0, 1.0), Color32::TRANSPARENT, Color32::from_rgba_unmultiplied(gloss.r(), gloss.g(), gloss.b(), if light { 40 } else { 16 })),
        fx::gradient_rect(ctx, lip, (r * 0.8).min(lip.height() / 2.0), vec2(0.0, 1.0), Color32::from_rgba_unmultiplied(gloss.r(), gloss.g(), gloss.b(), if light { 150 } else { 52 }), Color32::TRANSPARENT),
        // the rim: bright on top, a dark fold below
        fx::gradient_edge(ctx, rect, r, 1.2, vec2(0.0, 1.0), Color32::from_white_alpha(if light { 220 } else { 64 }), Color32::from_black_alpha(if light { 24 } else { 110 })),
    ])
}

/// A clear glass bubble (Lens and Flow): a dark, see-through body, a bright rim on top and a
/// cool reflection below. `cut` squares the side that meets the window edge (Flow).
pub fn glass(ctx: &egui::Context, rect: Rect, radius: f32, cut: Option<bool>) -> Vec<Shape> {
    let r = radius.min(rect.height() / 2.0);
    let corners = match cut {
        Some(true) => CornerRadius { nw: r as u8, ne: 4, sw: r as u8, se: 4 },
        Some(false) => CornerRadius { nw: 4, ne: r as u8, sw: 4, se: r as u8 },
        None => CornerRadius::same(r as u8),
    };
    let shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(130) };
    let body = Shape::Rect(egui::epaint::RectShape::filled(rect, corners, Color32::from_rgba_unmultiplied(0x10, 0x19, 0x2E, 0xB0)));
    let top = Rect::from_min_max(rect.min + vec2(r * 0.5, 2.0), pos2(rect.right() - r * 0.5, rect.top() + (rect.height() * 0.4).min(24.0)));
    let edge = if cut.is_none() { fx::gradient_edge(ctx, rect, r, 1.3, vec2(0.0, 1.0), Color32::from_white_alpha(150), Color32::from_rgba_unmultiplied(0x7D, 0xB4, 0xFF, 60)) } else { Shape::Noop };
    vec![
        Shape::Rect(shadow.as_shape(rect, corners)),
        body,
        fx::gradient_rect(ctx, top, (r * 0.7).min(top.height() / 2.0), vec2(0.0, 1.0), Color32::from_rgba_unmultiplied(0xD4, 0xE6, 0xFF, 34), Color32::TRANSPARENT),
        Shape::Rect(egui::epaint::RectShape::stroke(rect, corners, Stroke::new(1.3, Color32::from_rgba_unmultiplied(0xCE, 0xE0, 0xFF, 70)), egui::StrokeKind::Inside)),
        edge,
    ]
}

fn glassy() -> bool {
    matches!(theme::pal().id, "lens" | "flow")
}

/// Runs `add` inside a frame and paints `paint(rect)` behind it.
fn behind<R>(ui: &mut egui::Ui, margin: Margin, add: impl FnOnce(&mut egui::Ui) -> R, paint: impl FnOnce(&egui::Ui, Rect) -> Vec<Shape>) -> (Rect, R) {
    let slot = ui.painter().add(Shape::Noop);
    // the inside always runs top to bottom, whatever row the message sits in
    let out = egui::Frame::new().inner_margin(margin).show(ui, |ui| ui.vertical(add).inner);
    let r = out.response.rect;
    let shapes = paint(ui, r);
    ui.painter().set(slot, Shape::Vec(shapes));
    (r, out.inner)
}

/// The tailed bubble of the twin style.
fn tailed(rect: Rect, fill: Color32, outgoing: bool) -> Vec<Shape> {
    let mut shapes = vec![Shape::rect_filled(rect, CornerRadius::same(23), fill)];
    let (w, h) = (rect.width(), rect.height());
    if w > 40.0 && h > 26.0 {
        let mut pts = vec![pos2(w - 24.0, h), pos2(w - 18.0, h - 24.0), pos2(w, h - 24.0)];
        for k in 1..=8 {
            let t = k as f32 / 8.0;
            let (a, c, b) = (vec2(w, h - 24.0), vec2(w, h - 3.0), vec2(w + 9.0, h));
            pts.push((a * (1.0 - t) * (1.0 - t) + c * 2.0 * t * (1.0 - t) + b * t * t).to_pos2());
        }
        let place = |p: Pos2| if outgoing { rect.min + p.to_vec2() } else { pos2(rect.max.x - p.x, rect.min.y + p.y) };
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(place(pos2(w - 12.0, h - 8.0)), fill);
        for p in &pts {
            mesh.colored_vertex(place(*p), fill);
        }
        let n = pts.len() as u32;
        for i in 1..=n {
            mesh.add_triangle(0, i, if i == n { 1 } else { i + 1 });
        }
        shapes.push(Shape::mesh(mesh));
    }
    shapes
}

/// The folded paper of the fold style: a blue sheet with its bottom-right corner turned up.
fn paper(rect: Rect) -> Vec<Shape> {
    let (w, h) = (rect.width(), rect.height());
    let fold = 19f32.min(w.min(h) * 0.38);
    let o = rect.min;
    // outline: rounded corners except the folded one
    let mut pts = Vec::new();
    let corner = |pts: &mut Vec<Pos2>, c: Pos2, a0: f32| {
        for i in 0..=6 {
            let a = a0 + std::f32::consts::FRAC_PI_2 * i as f32 / 6.0;
            pts.push(c + vec2(a.cos(), a.sin()) * 14.0);
        }
    };
    use std::f32::consts::PI;
    corner(&mut pts, o + vec2(14.0, 14.0), PI);
    corner(&mut pts, o + vec2(w - 14.0, 14.0), -PI / 2.0);
    pts.push(o + vec2(w, h - fold));
    pts.push(o + vec2(w - fold, h));
    corner(&mut pts, o + vec2(14.0, h - 14.0), PI / 2.0);
    let ramp = |x: f32| {
        let t = (x - o.x) / w.max(1.0);
        if t < 0.88 { fx::blend(rgb(0xD8ECFF), rgb(0x9FCCFF), t / 0.88) } else { fx::blend(rgb(0x9FCCFF), rgb(0x85B8FB), (t - 0.88) / 0.12) }
    };
    let mut mesh = egui::Mesh::default();
    let c = rect.center();
    mesh.colored_vertex(c, ramp(c.x));
    for p in &pts {
        mesh.colored_vertex(*p, ramp(p.x));
    }
    let n = pts.len() as u32;
    for i in 1..=n {
        mesh.add_triangle(0, i, if i == n { 1 } else { i + 1 });
    }
    let mut tip = egui::Mesh::default();
    tip.colored_vertex(o + vec2(w, h - fold), Color32::WHITE);
    tip.colored_vertex(o + vec2(w - fold, h - fold), rgb(0xE6F2FE));
    tip.colored_vertex(o + vec2(w - fold, h), rgb(0xC3E1FC));
    tip.add_triangle(0, 1, 2);
    vec![Shape::mesh(mesh), Shape::mesh(tip)]
}

/// A round avatar with a person or a sparkle in it.
fn avatar(ui: &mut egui::Ui, sent: bool, layout: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(33.0, 33.0), egui::Sense::hover());
    let thread = layout == "thread";
    let (bg, edge) = if !sent { (rgb(0x133C3B), rgb(0x387A72)) } else if thread { (rgb(0x372D52), rgb(0x695788)) } else { (rgb(0x443626), rgb(0x786440)) };
    let p = ui.painter();
    p.circle(rect.center(), 16.5, bg, Stroke::new(1.0, edge));
    glyph(p, Rect::from_center_size(rect.center(), vec2(17.0, 17.0)), if sent { "person" } else { "star" }, tone(layout, sent));
    rect
}

fn mark(ui: &mut egui::Ui, id: &str, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    glyph(ui.painter(), rect, id, color);
}

// ------------------------------------------------------------------ your messages

/// Dresses your message in `layout` and runs `content(ui, ink, font)` inside it. Returns the
/// message's rectangle (for its right-click menu).
pub fn sent(ui: &mut egui::Ui, layout: &str, time: &str, text: &str, wide: bool, content: impl FnOnce(&mut egui::Ui, Color32, FontId)) -> Rect {
    let (ink, font) = sent_ink(layout);
    // Georgia has no Arabic: Arabic quotes keep the bold face
    let font = if layout == "quotation" && crate::rtl::has_rtl(text) { FontId::proportional(20.0) } else { font };
    // the message keeps its own width: as wide as its longest line, at most the column
    let natural = text.lines().map(|l| ui.fonts_mut(|f| f.layout_no_wrap(l.to_string(), font.clone(), ink).size().x)).fold(0.0f32, f32::max);
    let accent = tone(layout, true);
    let full = ui.available_width();
    if on_right(layout) {
        let mut out = Rect::NOTHING;
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.add_space(if layout == "theme" && theme::pal().id == "flow" { 0.0 } else { 9.0 });
            // a quotation reads as a pull quote: a narrower column than a bubble
            let max = if layout == "quotation" { (full * 0.62).max(full.min(480.0)) - 40.0 } else { (full * 0.76).max(full.min(520.0)) - 40.0 };
            let ctx = ui.ctx().clone();
            let (margin, paint): (Margin, Box<dyn FnOnce(&egui::Ui, Rect) -> Vec<Shape>>) = match layout {
                "violet" => (Margin { left: 16, right: 16, top: 9, bottom: 10 }, Box::new(|_, r| vec![Shape::rect_filled(r, CornerRadius::same(12), rgba(0x7750B4, 0x5E))])),
                "amber" => (Margin { left: 16, right: 16, top: 9, bottom: 10 }, Box::new(move |_, r| {
                    let bar = Rect::from_min_max(pos2(r.right() - 3.0, r.top() + 7.0), pos2(r.right(), r.bottom() - 7.0));
                    vec![Shape::rect_filled(bar, CornerRadius::same(1), accent)]
                })),
                "teal" => (Margin { left: 38, right: 16, top: 9, bottom: 10 }, Box::new(move |_, r| {
                    vec![fx::gradient_rect(&ctx, r, 12.0, vec2(1.0, 0.0), rgba(0x118B80, 0), rgba(0x16AF91, 0x64))]
                })),
                "fold" => (Margin { left: 18, right: 31, top: 13, bottom: 13 }, Box::new(|_, r| paper(r))),
                "twin" => (Margin::symmetric(20, 12), Box::new(|_, r| tailed(r, rgb(0xFFAF9C), true))),
                "quotation" => (Margin::symmetric(8, 4), Box::new(|_, _| Vec::new())),
                _ if glassy() => (Margin::symmetric(25, 16), Box::new(move |_, r| glass(&ctx, r, 30.0, (theme::pal().id == "flow").then_some(true)))),
                _ => (Margin::symmetric(20, 12), Box::new(move |_, r| vec![puffy(&ctx, r, 22.0, theme::user_bubble())])),
            };
            let extra = match layout { "quotation" => 40.0, "fold" | "twin" => 28.0, _ => 0.0 };
            let mut iw = if wide { max - extra } else { (natural + 4.0).min(max - extra).max(24.0) };
            if !wide && natural + 4.0 > iw {
                // wrapped: as wide as the longest wrapped row, so the box (and the closing quote) hug the text
                let rows = text.lines().map(|l| ui.fonts_mut(|f| f.layout(l.to_string(), font.clone(), ink, iw).size().x)).fold(0.0f32, f32::max);
                iw = (rows + 6.0).clamp(24.0, iw);
            }
            // a box exactly as wide as the message, set against the right edge
            let total = iw + extra + margin.sum().x + 4.0;
            let (r, _) = ui.allocate_ui_with_layout(vec2(total, 0.0), Layout::left_to_right(Align::Min), |ui| behind(ui, margin, |ui| {
                ui.horizontal_top(|ui| {
                    match layout {
                        "fold" => mark(ui, "plane", rgb(0x245488), 20.0),
                        "quotation" => {
                            ui.label(egui::RichText::new("\u{201C}").font(FontId::new(45.0, theme::quote())).color(accent));
                        }
                        _ => {}
                    }
                    ui.vertical(|ui| {
                        ui.set_width(iw);
                        content(ui, ink, font);
                        if layout == "quotation" {
                            // the closing mark ends the quote: under its last line, on the right
                            ui.add_space(-14.0);
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                ui.label(egui::RichText::new("\u{201D}").font(FontId::new(45.0, theme::quote())).color(accent));
                            });
                            ui.add_space(-18.0);
                        }
                    });
                    if layout == "twin" {
                        mark(ui, "checks", rgb(0x8D4737), 17.0);
                    }
                });
            }, paint)).inner;
            out = r;
        });
        return out;
    }
    // down the left: thread, command and split
    let (r, _) = match layout {
        "command" => {
            let ctx = ui.ctx().clone();
            let _ = ctx;
            behind(ui, Margin { left: 12, right: 15, top: 14, bottom: 14 }, |ui| {
                ui.set_width(full - 40.0);
                ui.horizontal_top(|ui| {
                    mark(ui, "chevron", accent, 20.0);
                    ui.add_space(4.0);
                    let w = ui.available_width() - 48.0;
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        content(ui, ink, font);
                    });
                    ui.add_space(10.0);
                    let (k, _) = ui.allocate_exact_size(vec2(30.0, 24.0), egui::Sense::hover());
                    let p = ui.painter();
                    p.rect(k, CornerRadius::same(6), rgb(0x283124), Stroke::new(1.0, rgb(0x61704E)), egui::StrokeKind::Inside);
                    glyph(p, Rect::from_center_size(k.center(), vec2(16.0, 16.0)), "enter", rgb(0xCBF09C));
                });
            }, |_, r| vec![Shape::Rect(egui::epaint::RectShape::new(r, CornerRadius::same(11), rgb(0x20291E), Stroke::new(1.0, rgb(0x546444)), egui::StrokeKind::Inside))])
        }
        "split" => behind(ui, Margin::symmetric(4, 4), |ui| {
            ui.set_width((full * 0.40).clamp(200.0, full));
            ui.horizontal(|ui| {
                avatar(ui, true, layout);
                ui.label(egui::RichText::new("You").size(14.0).family(theme::bold()).color(accent));
            });
            ui.add_space(6.0);
            content(ui, ink, font);
        }, |_, _| Vec::new()),
        _ => behind(ui, Margin::symmetric(4, 4), |ui| {
            ui.set_width(full - 12.0);
            ui.horizontal_top(|ui| {
                let a = avatar(ui, true, layout);
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("thread-prompt"), a.center_bottom()));
                ui.add_space(5.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("You").size(13.0).family(theme::bold()).color(accent));
                        if !time.is_empty() {
                            ui.label(egui::RichText::new(time).size(12.0).color(rgb(0xA6AFC0)));
                        }
                    });
                    content(ui, ink, font);
                });
            });
        }, |_, _| Vec::new()),
    };
    r
}

// ------------------------------------------------------------------ replies

/// Dresses a reply in `layout`; `content(ui)` draws the Markdown. Returns its rectangle.
pub fn reply(ui: &mut egui::Ui, layout: &str, speaker: &str, content: impl FnOnce(&mut egui::Ui)) -> Rect {
    let accent = tone(layout, false);
    let full = ui.available_width();
    let ctx = ui.ctx().clone();
    let mut out = Rect::NOTHING;
    ui.horizontal_top(|ui| {
        ui.add_space(9.0);
        let w = full - 18.0;
        out = match layout {
            "twin" => behind(ui, Margin::symmetric(20, 12), |ui| {
                ui.set_width(w - 40.0);
                content(ui);
            }, |_, r| tailed(r, rgb(0x303443), false)).0,
            "theme" if glassy() => behind(ui, Margin::symmetric(25, 16), |ui| {
                ui.set_width((w * 0.81).max(w.min(500.0)) - 50.0);
                content(ui);
            }, move |_, r| glass(&ctx, r, 30.0, (theme::pal().id == "flow").then_some(false))).0,
            "theme" => behind(ui, Margin::symmetric(20, 14), |ui| {
                ui.set_width(w - 40.0);
                content(ui);
            }, move |_, r| vec![puffy(&ctx, r, 24.0, theme::reply())]).0,
            "fold" | "command" => behind(ui, Margin::symmetric(4, 3), |ui| {
                ui.set_width(w - 8.0);
                ui.horizontal_top(|ui| {
                    mark(ui, if layout == "fold" { "star" } else { "wave" }, if layout == "fold" { rgb(0x9BCEFF) } else { accent }, if layout == "fold" { 24.0 } else { 20.0 });
                    ui.add_space(4.0);
                    ui.vertical(|ui| content(ui));
                });
            }, |_, _| Vec::new()).0,
            "thread" => {
                let (r, _) = behind(ui, Margin::symmetric(0, 4), |ui| {
                    ui.set_width(w - 4.0);
                    ui.horizontal_top(|ui| {
                        let a = avatar(ui, false, layout);
                        // the thread line from your avatar down to this one
                        if let Some(top) = ui.ctx().data_mut(|d| d.remove_temp::<Pos2>(egui::Id::new("thread-prompt"))) {
                            ui.painter().line_segment([top + vec2(0.0, 4.0), a.center_top() - vec2(0.0, 4.0)], Stroke::new(1.0, rgb(0x577881)));
                        }
                        ui.add_space(5.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(speaker).size(13.0).family(theme::bold()).color(accent));
                            content(ui);
                        });
                    });
                }, |_, _| Vec::new());
                r
            }
            "split" => {
                // the reply sits in the right column, after an arrow from your prompt
                let gutter = (w * 0.40).clamp(200.0, w * 0.5);
                ui.add_space(gutter - 30.0);
                let (g, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
                let p = ui.painter();
                p.circle(g.center(), 14.0, rgb(0x222731), Stroke::new(1.0, rgb(0x586174)));
                let c = g.center();
                let s = Stroke::new(1.35, rgb(0xDCE3EF));
                p.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], s);
                p.line_segment([c + vec2(1.0, -5.0), c + vec2(6.0, 0.0)], s);
                p.line_segment([c + vec2(1.0, 5.0), c + vec2(6.0, 0.0)], s);
                ui.add_space(10.0);
                let rest = ui.available_width();
                behind(ui, Margin::symmetric(4, 0), |ui| {
                    ui.set_width(rest - 8.0);
                    ui.horizontal(|ui| {
                        avatar(ui, false, layout);
                        ui.label(egui::RichText::new(speaker).size(14.0).family(theme::bold()).color(accent));
                    });
                    ui.add_space(6.0);
                    content(ui);
                }, |_, _| Vec::new()).0
            }
            "quotation" => behind(ui, Margin::symmetric(4, 3), |ui| {
                ui.set_width(w - 8.0);
                ui.horizontal(|ui| {
                    mark(ui, "star", accent, 17.0);
                    ui.label(egui::RichText::new(speaker).size(13.0).family(theme::bold()).color(accent));
                    let (l, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
                    ui.painter().add(fx::gradient_rect(ui.ctx(), l, 0.0, vec2(1.0, 0.0), rgba(0xE49EC4, 0x75), Color32::TRANSPARENT));
                });
                ui.add_space(4.0);
                content(ui);
            }, |_, _| Vec::new()).0,
            // violet, amber and teal: the reply reads straight on the page
            _ => behind(ui, Margin::symmetric(4, 3), |ui| {
                ui.set_width(w - 8.0);
                content(ui);
            }, |_, _| Vec::new()).0,
        };
    });
    out
}

/// Whether a style puts a small time next to your name.
pub fn wants_time(layout: &str) -> bool {
    layout == "thread"
}


