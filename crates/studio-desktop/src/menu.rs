//! Right-click menus: each row has a detailed coloured icon; the row lights up in that icon's
//! colour when hovered and deepens when pressed. Shortcut letters sit on the right (press the
//! letter while the menu is open), and a row with an arrow opens its submenu on hover.
use crate::{fx, icons, theme};
use eframe::egui::{self, Color32, CornerRadius, Id, Rect, Stroke, pos2, vec2};

/// The menu card: a lifted surface with a soft shadow.
pub fn frame() -> egui::Frame {
    let fill = if theme::is_light() { theme::raised() } else { fx::blend(theme::raised(), Color32::BLACK, 0.10) };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, fx::blend(theme::line(), theme::muted(), 0.25)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(5))
        .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 26, spread: 0, color: Color32::from_black_alpha(120) })
}

fn row(ui: &mut egui::Ui, glyph: &str, label: &str, key: &str, danger: bool, arrow: bool) -> egui::Response {
    // as wide as its words: icon, label, then the letter or arrow
    let label_w = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(13.0), Color32::WHITE).size().x;
    let need = (36.0 + label_w + 18.0 + if arrow || !key.is_empty() { 22.0 } else { 0.0 }).max(150.0);
    let w = width(ui, need);
    let (rect, r) = ui.allocate_exact_size(vec2(w, 28.0), egui::Sense::click());
    let col = if danger { theme::DANGER } else { icons::color(glyph) };
    let hover = ui.ctx().animate_bool_with_time(r.id.with("h"), r.hovered(), 0.08);
    let press = ui.ctx().animate_bool_with_time(r.id.with("p"), r.is_pointer_button_down_on(), 0.05);
    let p = ui.painter().clone();
    if hover > 0.0 || press > 0.0 {
        let rr = CornerRadius::same(8);
        p.rect_filled(rect, rr, col.gamma_multiply(0.13 * hover + 0.20 * press));
        p.rect_stroke(rect, rr, Stroke::new(1.0, col.gamma_multiply(0.38 * hover)), egui::StrokeKind::Inside);
        let bar = Rect::from_min_size(pos2(rect.left() + 1.5, rect.center().y - 7.0), vec2(2.5, 14.0));
        p.rect_filled(bar, CornerRadius::same(2), col.gamma_multiply(hover));
    }
    let shift = press * 1.0;
    let ic = Rect::from_center_size(pos2(rect.left() + 19.0, rect.center().y + shift), vec2(18.0, 18.0));
    icons::paint(ui, ic, glyph, 16.0 + hover, None);
    let tc = if danger { theme::DANGER } else { fx::blend(theme::text(), col, 0.30 * hover) };
    p.text(pos2(rect.left() + 36.0, rect.center().y + shift), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), tc);
    let right = pos2(rect.right() - 12.0, rect.center().y);
    if arrow {
        p.text(right, egui::Align2::RIGHT_CENTER, "\u{E76C}", egui::FontId::new(10.0, theme::icons()), fx::blend(theme::muted(), col, hover));
    } else if !key.is_empty() {
        p.text(right, egui::Align2::RIGHT_CENTER, key, egui::FontId::proportional(11.5), fx::blend(theme::muted(), col, 0.7 * hover));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One width for every row of a menu: its widest row (remembered from the last frame).
fn width(ui: &egui::Ui, need: f32) -> f32 {
    let key = ui.id().with("menu-width");
    let w = ui.ctx().data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0).max(need);
    ui.ctx().data_mut(|d| d.insert_temp(key, w));
    w
}

/// The letter pressed while a menu is open (no modifiers).
fn key_hit(ui: &egui::Ui, key: &str) -> bool {
    !key.is_empty() && egui::Key::from_name(key).is_some_and(|k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k)))
}

/// A menu row; true when clicked or its letter was pressed.
pub fn item(ui: &mut egui::Ui, glyph: &str, label: &str, key: &str) -> bool {
    let r = row(ui, glyph, label, key, false, false);
    let hit = r.clicked() || key_hit(ui, key);
    if hit {
        crate::sfx::play("menu", 40);
    }
    hit
}

/// A red row for what removes something.
pub fn danger(ui: &mut egui::Ui, glyph: &str, label: &str, key: &str) -> bool {
    let r = row(ui, glyph, label, key, true, false);
    let hit = r.clicked() || key_hit(ui, key);
    if hit {
        crate::sfx::play("close", 40);
    }
    hit
}

/// A row with a hover tip.
pub fn item_tip(ui: &mut egui::Ui, glyph: &str, label: &str, key: &str, tip: &str) -> bool {
    let r = row(ui, glyph, label, key, false, false).on_hover_text(tip);
    r.clicked() || key_hit(ui, key)
}

pub fn separator(ui: &mut egui::Ui) {
    let w = width(ui, 150.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 9.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range().shrink(8.0), rect.center().y, Stroke::new(1.0, fx::blend(theme::line(), theme::muted(), 0.2)));
}

/// A row with an arrow: its submenu opens beside it on hover. True when an item in it ran.
pub fn sub(ui: &mut egui::Ui, glyph: &str, label: &str, items: impl FnOnce(&mut egui::Ui) -> bool) -> bool {
    let r = row(ui, glyph, label, "", false, true);
    let id = r.id.with("sub");
    let ctx = ui.ctx().clone();
    let mut open = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let sub_rect: Option<Rect> = ctx.data(|d| d.get_temp(id.with("rect")));
    if r.hovered() || r.clicked() {
        open = true;
    } else if let Some(p) = ctx.input(|i| i.pointer.hover_pos()) {
        // the pointer went to another row of this menu: close; anywhere else (on the way over): keep
        if ui.max_rect().expand(4.0).contains(p) && !r.rect.contains(p) && !sub_rect.is_some_and(|s| s.contains(p)) {
            open = false;
        }
    }
    ctx.data_mut(|d| d.insert_temp(id, open));
    if !open {
        return false;
    }
    let shown = egui::Area::new(id.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(r.rect.right_top() + vec2(8.0, -5.0))
        .constrain(true)
        .show(&ctx, |ui| frame().show(ui, |ui| items(ui)).inner);
    let rect = shown.response.rect;
    // read the frame number first: asking egui for it inside data_mut (which holds egui's lock)
    // froze the whole window as soon as a submenu opened
    let frame_nr = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        d.insert_temp(id.with("rect"), rect);
        d.insert_temp(Id::new("menu-sub-live"), (frame_nr, rect));
    });
    shown.inner
}

/// True while any menu is open (the message box keeps its hands off the keyboard then).
pub fn any_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(Id::new("menu-open-frame"))).is_some_and(|f| f + 1 >= ctx.cumulative_frame_nr())
}

/// A right-click menu for `rect`. `items` returns true once something ran; the menu closes then,
/// on Escape, or on a press outside it (and outside its open submenu).
pub fn popup(ui: &mut egui::Ui, rect: Rect, id: Id, items: impl FnOnce(&mut egui::Ui) -> bool) {
    let ctx = ui.ctx().clone();
    let at = ctx.input(|i| i.pointer.interact_pos());
    let right = ctx.input(|i| i.pointer.secondary_clicked());
    if right && at.is_some_and(|p| rect.contains(p) && ui.clip_rect().contains(p)) {
        ctx.data_mut(|d| d.insert_temp(id, at.unwrap_or_default()));
        // the menu's letters must not land in the message box
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }
    let Some(pos) = ctx.data(|d| d.get_temp::<egui::Pos2>(id)) else { return };
    let frame_nr = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(Id::new("menu-open-frame"), frame_nr));
    let shown = egui::Area::new(id.with("menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .constrain(true)
        .show(&ctx, |ui| frame().show(ui, |ui| items(ui)).inner);
    let sub: Option<(u64, Rect)> = ctx.data(|d| d.get_temp(Id::new("menu-sub-live")));
    let sub = sub.filter(|(f, _)| *f + 1 >= frame_nr).map(|(_, r)| r);
    let inside = |p: egui::Pos2| shown.response.rect.contains(p) || sub.is_some_and(|s| s.contains(p));
    let pressed = ctx.input(|i| i.pointer.any_pressed());
    let outside = (pressed && !ctx.input(|i| i.pointer.interact_pos()).is_some_and(inside)) || ctx.input(|i| i.key_pressed(egui::Key::Escape));
    // a fresh right-click elsewhere moves the menu instead of closing it in the same frame
    let reopened = right && at.is_some_and(|p| rect.contains(p));
    if shown.inner || (outside && !reopened) {
        ctx.data_mut(|d| d.remove::<egui::Pos2>(id));
    }
}
