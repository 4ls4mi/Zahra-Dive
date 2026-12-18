//! The effort slider: a thick pill whose fill is a coloured liquid that keeps flowing (waves on
//! its surface, a sheen sliding along, small bubbles drifting) at every level. At the highest
//! level the liquid turns from the theme's colour to a hot orange and pink.

use crate::fx;
use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, Mesh, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// The liquid's two colours (left, right) at a level.
pub fn colors(idx: usize, n: usize) -> (Color32, Color32) {
    // soft violet that deepens with the effort; max is a richer violet, no cyan or orange
    let _ = (theme::accent(), fx::blend(Color32::BLACK, Color32::WHITE, 0.0));
    if n > 1 && idx + 1 == n {
        (Color32::from_rgb(0x6D, 0x4A, 0xE8), Color32::from_rgb(0xB0, 0x7C, 0xFF))
    } else {
        (Color32::from_rgb(0x7A, 0x72, 0xD8), Color32::from_rgb(0xA9, 0xA2, 0xF0))
    }
}

/// Paints the liquid inside `well` (a pill), filled up to `frac` (0..1) of its width.
pub fn paint(p: &egui::Painter, ctx: &egui::Context, well: Rect, frac: f32, idx: usize, n: usize, t: f32, glow: bool) {
    let r = well.height() / 2.0;
    // the empty well: sunk into the surface
    p.add(fx::gradient_rect(ctx, well, r, vec2(0.0, 1.0), theme::shade(if theme::is_light() { 40 } else { 120 }), theme::hair(10)));
    p.rect_stroke(well, CornerRadius::same(r as u8), Stroke::new(1.0, theme::hair(22)), egui::StrokeKind::Inside);
    let fw = (well.width() * frac.clamp(0.0, 1.0)).max(well.height());
    let fill = Rect::from_min_size(well.min, vec2(fw, well.height())).shrink(2.0);
    let fr = fill.height() / 2.0;
    let (a, b) = colors(idx, n);
    if glow {
        let halo = egui::epaint::Shadow { offset: [0, 0], blur: 16, spread: 1, color: Color32::from_rgba_unmultiplied(b.r(), b.g(), b.b(), 120) };
        p.add(Shape::Rect(halo.as_shape(fill, CornerRadius::same(fr as u8))));
    }
    p.add(fx::gradient_rect(ctx, fill, fr, vec2(1.0, 0.0), a, b));
    // the flowing surface: a lighter wave across the top half, moving to the right
    let liquid = |amp: f32, len: f32, speed: f32, level: f32, alpha: u8| {
        let mut mesh = Mesh::default();
        let steps = ((fill.width() / 3.0).ceil() as usize).max(2);
        let light = Color32::from_white_alpha(alpha);
        for i in 0..=steps {
            let x = fill.left() + fill.width() * i as f32 / steps as f32;
            // fade the wave into the rounded ends, so it never spills past them
            let edge = ((x - fill.left()).min(fill.right() - x) / fr).clamp(0.0, 1.0);
            let y = fill.top() + fill.height() * level + amp * ((x - fill.left()) / len * std::f32::consts::TAU - t * speed).sin();
            let top = fill.top() + fr * (1.0 - edge.powf(0.5)) + 1.0;
            mesh.colored_vertex(pos2(x, top.min(y)), light.gamma_multiply(edge));
            mesh.colored_vertex(pos2(x, y), Color32::TRANSPARENT);
        }
        for i in 0..steps as u32 {
            let s = i * 2;
            mesh.add_triangle(s, s + 1, s + 3);
            mesh.add_triangle(s, s + 3, s + 2);
        }
        p.add(Shape::mesh(mesh));
    };
    liquid(fill.height() * 0.12, 46.0, 3.2, 0.46, 70);
    liquid(fill.height() * 0.08, 29.0, -2.1, 0.32, 40);
    // a sheen sliding along the liquid
    let span = fill.width() + 80.0;
    let sx = fill.left() - 40.0 + (t * 70.0).rem_euclid(span);
    let sheen = Rect::from_center_size(pos2(sx, fill.center().y), vec2(36.0, fill.height()));
    let sheen = sheen.intersect(fill.shrink2(vec2(fr * 0.6, 0.0)));
    if sheen.width() > 1.0 {
        let mut m = Mesh::default();
        let w = Color32::from_white_alpha(60);
        m.colored_vertex(sheen.left_top(), Color32::TRANSPARENT);
        m.colored_vertex(pos2(sheen.center().x, sheen.top()), w);
        m.colored_vertex(sheen.right_top(), Color32::TRANSPARENT);
        m.colored_vertex(sheen.left_bottom(), Color32::TRANSPARENT);
        m.colored_vertex(pos2(sheen.center().x, sheen.bottom()), w.gamma_multiply(0.3));
        m.colored_vertex(sheen.right_bottom(), Color32::TRANSPARENT);
        m.add_triangle(0, 1, 4);
        m.add_triangle(0, 4, 3);
        m.add_triangle(1, 2, 5);
        m.add_triangle(1, 5, 4);
        p.add(Shape::mesh(m));
    }
    // bubbles drifting with the flow
    for k in 0..6 {
        let seed = k as f32 * 1.618;
        let speed = 18.0 + 9.0 * (seed * 3.1).sin().abs();
        let x = fill.left() + fr + ((t * speed + seed * 97.0).rem_euclid((fill.width() - 2.0 * fr).max(1.0)));
        let y = fill.center().y + fill.height() * 0.22 * (t * 1.7 + seed * 5.0).sin();
        let rad = 1.2 + 1.1 * (seed * 7.3).sin().abs();
        let near_end = ((x - fill.left()).min(fill.right() - x) / fr).clamp(0.0, 1.0);
        p.circle_filled(Pos2::new(x, y), rad, Color32::from_white_alpha((90.0 * near_end) as u8));
    }
    // the glass lip over the whole pill
    let lip = Rect::from_min_max(well.min + vec2(r * 0.6, 1.5), pos2(well.right() - r * 0.6, well.top() + well.height() * 0.38));
    p.add(fx::gradient_rect(ctx, lip, (lip.height() / 2.0).min(r), vec2(0.0, 1.0), Color32::from_white_alpha(34), Color32::TRANSPARENT));
}

/// The effort slider: returns the new level when you click or drag it.
pub fn slider(ui: &mut egui::Ui, id: egui::Id, idx: usize, labels: &[String], width: f32) -> Option<usize> {
    let n = labels.len();
    if n == 0 {
        return None;
    }
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), egui::Sense::click_and_drag());
    let last = (n - 1).max(1) as f32;
    let mut pick = None;
    if let Some(q) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
        let f = ((q.x - rect.left() - 17.0) / (rect.width() - 34.0)).clamp(0.0, 1.0);
        let ni = (f * last).round() as usize;
        if ni != idx {
            pick = Some(ni);
        }
    }
    // arrow keys when focused
    if resp.has_focus() {
        let (l, r) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if l && idx > 0 {
            pick = Some(idx - 1);
        }
        if r && idx + 1 < n {
            pick = Some(idx + 1);
        }
    }
    let shown = pick.unwrap_or(idx);
    // the fill glides to its new level
    let target = if n == 1 { 1.0 } else { (17.0 + (rect.width() - 34.0) * shown as f32 / last + 17.0) / rect.width() };
    let frac = ui.ctx().animate_value_with_time(id, target, 0.22);
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    paint(p, ui.ctx(), rect, frac, shown, n, t, shown + 1 == n && n > 1);
    // the level notches
    for i in 0..n {
        let x = rect.left() + 17.0 + (rect.width() - 34.0) * i as f32 / last;
        if x > rect.left() + rect.width() * frac - 6.0 {
            p.circle_filled(pos2(x, rect.center().y), 2.2, theme::hair(60));
        }
    }
    // the knob at the liquid's edge
    let kx = rect.left() + rect.width() * frac - 17.0;
    let knob = pos2(kx, rect.center().y);
    let (_, b) = colors(shown, n);
    p.add(Shape::Rect(egui::epaint::Shadow { offset: [0, 3], blur: 8, spread: 0, color: theme::shade(130) }.as_shape(Rect::from_center_size(knob, vec2(26.0, 26.0)), CornerRadius::same(13))));
    p.circle(knob, 13.0, fx::blend(Color32::WHITE, b, 0.12), Stroke::new(2.0, b));
    p.circle_filled(knob, 4.0, b);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    let resp = resp.on_hover_text(labels[shown].as_str());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    pick
}

/// A small liquid pill for the model chip: how much effort, flowing.
pub fn mini(ui: &egui::Ui, rect: Rect, idx: usize, n: usize) {
    if n == 0 {
        return;
    }
    let t = ui.input(|i| i.time) as f32;
    let frac = (idx + 1) as f32 / n as f32;
    paint(ui.painter(), ui.ctx(), rect, frac, idx, n, t, false);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}
