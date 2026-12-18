//! The sidebar (chats, Zahra, History, Settings) and the History page.
#![allow(unused_imports)]

use crate::chat::{Item, NoteKind, Tab};
use crate::theme::{self, ic};
use crate::{Action, Page, Studio, fx, md};
use crate::ui::*;
use crate::composer::*;
use crate::chat_view::*;
use crate::settings_page::*;
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use serde_json::{Map, Value};

impl Studio {
    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let width = if self.narrow { 66.0 } else { 260.0 } + 9.0;
        let hue = self.lights.hue;
        let side = theme::side_card();
        egui::Panel::left("sidebar")
            .exact_size(width)
            .resizable(false)
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 9, right: 0, top: 9, bottom: 10 }))
            .show(ui, |ui| {
                // A floating card: a faint wash of the chat's hue at the top, a hairline edge, and the rim.
                let card = ui.available_rect_before_wrap();
                let ctx = ui.ctx().clone();
                crate::at("sidebar: card");
                ui.painter().add(fx::gradient_rect(&ctx, card, 19.0, egui::vec2(0.0, 1.0), fx::blend(side, hue, 0.055), side));
                ui.painter().rect_stroke(card, CornerRadius::same(19), Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
                let pad = if self.narrow { Margin::symmetric(9, 12) } else { Margin { left: 14, right: 14, top: 12, bottom: 14 } };
                egui::Frame::new().inner_margin(pad).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    crate::at("sidebar: body");
                    self.sidebar_body(ui, hue, side);
                });
                crate::at("sidebar: rim");
                fx::rim(ui.painter(), card.shrink(1.0), false, &self.lights.sidebar());
            });
    }

    pub(crate) fn sidebar_body(&mut self, ui: &mut egui::Ui, hue: Color32, side: Color32) {
        {
            {
                {
                    // one left column for every icon in the sidebar (centre at +20), text at +40
                    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::hover());
                    let key = egui::Rect::from_center_size(egui::pos2(if self.narrow { row.center().x } else { row.left() + 20.0 }, row.center().y), egui::vec2(32.0, 32.0));
                    let r = ui.put(key, |ui: &mut egui::Ui| theme::icon_button(ui, ic::SIDEBAR, "Narrow sidebar (Ctrl+B)"));
                    if r.clicked() {
                        self.narrow = !self.narrow;
                    }
                    if !self.narrow {
                        ui.painter().text(egui::pos2(row.left() + 40.0, row.center().y), egui::Align2::LEFT_CENTER, "Chats", egui::FontId::new(15.0, theme::bold()), theme::text());
                    }
                }
                ui.add_space(10.0);
                if self.narrow {
                    if theme::icon_button(ui, ic::ADD, "New chat (Ctrl+N)").clicked() {
                        self.actions.push(Action::NewChat);
                    }
                } else if theme::raised_button(ui, ic::ADD, "New chat", theme::accent()).on_hover_text("New chat (Ctrl+N)").clicked() {
                    self.actions.push(Action::NewChat);
                }
                ui.add_space(12.0);
                crate::at("sidebar: pins");
                let pins = pins();
                let mut order: Vec<usize> = (0..self.tabs.len()).collect();
                order.sort_by_key(|&i| !pins.contains(&pin_key(&self.tabs[i])));
                let n_pinned = order.iter().filter(|&&i| pins.contains(&pin_key(&self.tabs[i]))).count();
                crate::at("sidebar: ages");
                let ages: Vec<String> = self.tabs.iter().map(|t| age_of(&self.history, t)).collect();
                let narrow = self.narrow;
                let bottom_h = 168.0;
                let list_h = (ui.available_height() - bottom_h).max(60.0);
                egui::ScrollArea::vertical().id_salt("tabs").max_height(list_h).auto_shrink([false, true]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded).show(ui, |ui| {
                    let mut select = None;
                    let mut toggle_pin: Option<String> = None;
                    let mut mark_unread: Option<usize> = None;
                    for (pos, &i) in order.iter().enumerate() {
                        let t = &self.tabs[i];
                        if narrow {
                            if pos == n_pinned && n_pinned > 0 {
                                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 9.0), egui::Sense::hover());
                                ui.painter().hline(r.x_range().shrink(8.0), r.center().y, Stroke::new(1.0, theme::line()));
                            }
                        } else if pos == 0 && n_pinned > 0 {
                            section(ui, "Pinned");
                        } else if pos == n_pinned {
                            section(ui, if n_pinned > 0 { "Chats" } else { "Open chats" });
                        }
                        let selected = i == self.current && self.page == Page::Chat;
                        let tab_hue = if i == self.current { hue } else { topic_hue(topic_text(t)) };
                        let state = tab_state(t);
                        let pinned = pos < n_pinned;
                        crate::at("sidebar: row");
                        let (resp, act) = if narrow { tile(ui, t, selected, tab_hue, state, side) } else { row(ui, t, selected, tab_hue, state, side, pinned) };
                        crate::at("sidebar: anchor");
                        crate::guide::anchor(ui, &format!("tab-{}", t.local), resp.rect);
                        crate::at("sidebar: flyout");
                        flyout(ui, &resp, t, &ages[i], narrow);
                        match act {
                            RowAct::Close => self.actions.push(Action::Close(t.local)),
                            RowAct::Pin => toggle_pin = Some(pin_key(t)),
                            RowAct::None if resp.clicked() => select = Some(i),
                            RowAct::None => {}
                        }
                        if resp.middle_clicked() {
                            self.actions.push(Action::Close(t.local));
                        }
                        let actions = &mut self.actions;
                        crate::at("sidebar: tab menu");
                        crate::menu::popup(ui, resp.rect, egui::Id::new(("tab-menu", t.local)), |ui| {
                            use crate::menu::{danger, item, separator, sub};
                            let mut done = false;
                            if item(ui, "\u{E70F}", "Rename", "R") {
                                ask_rename(ui.ctx(), t.local, t.title.clone());
                                done = true;
                            }
                            if item(ui, if pinned { "\u{E77A}" } else { "\u{E718}" }, if pinned { "Unpin" } else { "Pin" }, "P") {
                                toggle_pin = Some(pin_key(t));
                                done = true;
                            }
                            if item(ui, "\u{E890}", "Mark as unread", "U") {
                                mark_unread = Some(i);
                                done = true;
                            }
                            if item(ui, "\u{E8AB}", "Continue in a new chat", "N") {
                                actions.push(Action::Continue(t.local));
                                done = true;
                            }
                            separator(ui);
                            let cwd = t.opts.get("cwd").and_then(Value::as_str).map(str::to_string);
                            done |= sub(ui, ic::COPY, "Copy", |ui| {
                                let mut d = false;
                                if item(ui, ic::COPY, "Copy the whole chat", "C") {
                                    actions.push(Action::CopyChat(t.local));
                                    d = true;
                                }
                                if let Some(c) = &cwd
                                    && item(ui, ic::FOLDER, "Copy the working folder", "D")
                                {
                                    ui.ctx().copy_text(c.clone());
                                    d = true;
                                }
                                if item(ui, ic::SAVE, "Save as Markdown", "M") {
                                    actions.push(Action::Export(t.local));
                                    d = true;
                                }
                                d
                            });
                            if let Some(c) = &cwd
                                && item(ui, "\u{E8A7}", "Open the working folder", "F")
                            {
                                crate::md::open_local(std::path::Path::new(c));
                                done = true;
                            }
                            if item(ui, "\u{E8E5}", "Open a saved chat (.md)\u{2026}", "O") {
                                actions.push(Action::OpenMd);
                                done = true;
                            }
                            separator(ui);
                            if item(ui, "\u{E894}", "Clear conversation", "L") {
                                actions.push(Action::Clear(t.local));
                                done = true;
                            }
                            if danger(ui, ic::CLOSE, "Close chat", "W") {
                                actions.push(Action::Close(t.local));
                                done = true;
                            }
                            done
                        });
                    }
                    crate::at("sidebar: after rows");
                    if let Some(k) = toggle_pin {
                        flip_pin(k);
                    }
                    if let Some(i) = mark_unread
                        && let Some(t) = self.tabs.get_mut(i)
                    {
                        t.unread = true;
                    }
                    if let Some(i) = select {
                        self.current = i;
                        self.page = Page::Chat;
                        if let Some(t) = self.tabs.get_mut(i) {
                            if t.unread && !t.busy {
                                // it finished while you were elsewhere: Zahra shows what happened since your last message
                                let since = t.items.iter().rposition(|it| matches!(it, Item::User { .. })).unwrap_or(0);
                                let ctx = ui.ctx();
                                ctx.data_mut(|d| {
                                    d.insert_temp(egui::Id::new(("guide-catchup", t.local)), true);
                                    let base = d.get_temp_mut_or_insert_with(egui::Id::new(("guide-base", t.local)), || since);
                                    *base = (*base).min(since);
                                });
                            }
                            t.unread = false;
                        }
                    }
                });
                crate::at("sidebar: bottom");
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    let dot = if self.engine_ok { theme::accent2() } else { theme::WARN };
                    let row = ui.horizontal(|ui| {
                        theme::dot(ui, dot);
                        if !self.narrow {
                            ui.label(RichText::new(&self.engine).size(11.5).color(theme::muted()));
                        }
                    });
                    crate::guide::anchor(ui, "engine", row.response.rect);
                    for (page, glyph, label) in [(Page::Settings, ic::SETTINGS, "Settings & account"), (Page::Dashboard, ic::DASH, "Dashboard"), (Page::History, ic::HISTORY, "History"), (Page::Chat, ic::MIC, "Zahra")] {
                        if glyph == ic::MIC {
                            use crate::zahra_link::State;
                            crate::at("sidebar: zahra");
                            let state = crate::zahra_link::state();
                            let (word, tip) = match state {
                                State::Off => ("off", "Zahra is off. Turn her on: she opens as her own app, connected to the Studio, and listens and helps with your chats."),
                                State::Starting => ("opening\u{2026}", "Zahra is opening."),
                                State::On => ("on", "Zahra is on for the Studio. Click to turn her off (she closes)."),
                                State::Alone => ("open alone", "Zahra is open on her own (from her shortcut). The Studio leaves her be."),
                            };
                            let lit = matches!(state, State::On | State::Starting);
                            let ink = if lit { theme::PINK } else { theme::muted() };
                            let r = theme::nav_row(ui, glyph, &format!("{label}  \u{00B7} {word}"), self.narrow, state == State::On, Some(ink));
                            crate::guide::anchor(ui, "zahra-switch", r.rect);
                            if r.on_hover_text(tip).clicked() {
                                self.actions.push(Action::DeskDive);
                            }
                            if state == State::Starting {
                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                            }
                            continue;
                        }
                        let sel = self.page == page;
                        if theme::nav_row(ui, glyph, label, self.narrow, sel, None).on_hover_text(label).clicked() {
                            self.page = page;
                            if page == Page::History {
                                self.net.get("/api/history", crate::net::Tag::Quiet);
                            }
                        }
                    }
                });
            }
        }
    }

    // ------------------------------------------------------------------ chat

    pub(crate) fn history_page(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new().inner_margin(Margin::symmetric(32, 20)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("History").family(theme::bold()).size(24.0));
                ui.add_space(16.0);
                ui.label(theme::icon(ic::SEARCH, 14.0).color(theme::muted()));
                let id = egui::Id::new("history-filter");
                let mut layouter = crate::rtl::layouter(id, egui::FontId::proportional(14.5));
                let edit = egui::TextEdit::singleline(&mut self.history_filter).id(id).hint_text("Search chats").desired_width(320.0).layouter(&mut layouter);
                crate::rtl::show_edit(ui, edit, id);
            });
            ui.add_space(10.0);
            let filter = self.history_filter.to_lowercase();
            let rows: Vec<Value> = self
                .history
                .iter()
                .filter(|c| {
                    filter.is_empty()
                        || [sv(c, "title"), sv(c, "first"), sv(&c["opts"], "model")].iter().any(|t| t.to_lowercase().contains(&filter))
                })
                .cloned()
                .collect();
            ui.label(RichText::new(format!("{} chats", rows.len())).color(theme::muted()).size(12.0));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 58.0, rows.len(), |ui, range| {
                for c in &rows[range] {
                    card(theme::panel()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let local = sv(&c["opts"], "model").starts_with("local:");
                            ui.label(theme::icon(if local { ic::CHIP } else { ic::CLOUD }, 16.0).color(theme::accent()));
                            ui.vertical(|ui| {
                                let title = if sv(c, "title").is_empty() { sv(c, "first") } else { sv(c, "title") };
                                let title = if title.is_empty() { "Untitled chat" } else { title };
                                let title = crate::rtl::fit(ui, title, &egui::FontId::proportional(14.0), ui.available_width() - 60.0);
                                ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(title).size(14.0))).truncate());
                                let when = c["updated"].as_f64().map(ago).unwrap_or_default();
                                ui.label(RichText::new(format!("{}  \u{00B7}  {when}", sv(&c["opts"], "model").trim_start_matches("local:"))).size(11.5).color(theme::muted()));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::icon_button(ui, ic::DELETE, "Remove from History").clicked() {
                                    self.actions.push(Action::Forget(sv(c, "key").to_string()));
                                }
                                if ui.button("Open").clicked() {
                                    self.actions.push(Action::OpenHistory(c.clone()));
                                }
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
            });
        });
    }

    // ------------------------------------------------------------------ settings
}

/// Ask for a chat's new title (the sidebar menu, /rename).
pub(crate) fn ask_rename(ctx: &egui::Context, local: u64, title: String) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("rename-chat"), Some((local, title))));
}

/// The rename box, while one is open. Enter saves, Esc cancels.
pub(crate) fn rename_dialog(ctx: &egui::Context, actions: &mut Vec<Action>) {
    let id = egui::Id::new("rename-chat");
    let Some(Some((local, mut title))) = ctx.data(|d| d.get_temp::<Option<(u64, String)>>(id)) else { return };
    let mut keep = true;
    let modal = egui::Modal::new(egui::Id::new("rename-modal")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(RichText::new("Rename chat").size(16.0).family(theme::bold()));
        ui.add_space(6.0);
        let lay = crate::rtl::layouter(egui::Id::new("rename-edit"), egui::FontId::proportional(14.5));
        let mut lay = lay;
        let edit = egui::TextEdit::singleline(&mut title).id(egui::Id::new("rename-edit")).desired_width(f32::INFINITY).layouter(&mut lay);
        let out = crate::rtl::show_edit(ui, edit, egui::Id::new("rename-edit"));
        out.response.request_focus();
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() || enter {
                actions.push(Action::Rename(local, title.clone()));
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    if modal.should_close() {
        keep = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, if keep { Some((local, title)) } else { None }));
}

/// What a chat tab shows with its icon: no words, only motion.
#[derive(Clone, Copy, PartialEq)]
enum TabState {
    Idle,
    /// working: a ring that keeps turning around the icon
    Running,
    /// waiting for your answer (a question or permission): a slow breathing ring
    Asking,
    /// the last reply ended in an error: a red ring that pulses until the next message
    Error,
    /// finished while you were elsewhere: a green ripple that spreads out until you open it
    Done,
}

fn tab_state(t: &crate::chat::Tab) -> TabState {
    if !t.asks.is_empty() {
        return TabState::Asking;
    }
    if t.busy || t.helpers() > 0 {
        return TabState::Running;
    }
    for item in t.items.iter().rev() {
        match item {
            Item::Note { kind: crate::chat::NoteKind::Error, .. } => return TabState::Error,
            Item::Done { subtype, .. } if subtype.starts_with("error") => return TabState::Error,
            Item::Done { .. } => return if t.unread { TabState::Done } else { TabState::Idle },
            Item::User { .. } => return TabState::Idle,
            _ => {}
        }
    }
    TabState::Idle
}

enum RowAct {
    None,
    Close,
    Pin,
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
    ui.painter().text(egui::pos2(r.left() + 12.0, r.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(12.0), theme::muted());
    ui.add_space(2.0);
}

/// The status of a chat, drawn in the app's own activity pictures (the coral marks in their dark
/// disc): what it is doing while it works, the question mark while it waits for you, the cross
/// after an error. Finished while you were elsewhere: a coral dot that breathes until you open it.
fn status_mark(ui: &egui::Ui, c: egui::Pos2, size: f32, state: TabState, t: &Tab) {
    let time = ui.input(|i| i.time) as f32 + (t.local % 7) as f32 * 0.37;
    let p = ui.painter();
    let rect = egui::Rect::from_center_size(c, egui::vec2(size, size));
    match state {
        TabState::Idle => return,
        TabState::Running => crate::anim::paint(p, rect, crate::anim::of_tab(t), time, Color32::TRANSPARENT),
        TabState::Asking => crate::anim::paint(p, rect, crate::anim::Activity::Asking, time, Color32::TRANSPARENT),
        TabState::Error => crate::anim::paint(p, rect, crate::anim::Activity::Failed, time, Color32::TRANSPARENT),
        TabState::Done => {
            let coral = Color32::from_rgb(245, 128, 104);
            let b = 0.5 + 0.5 * (time * 2.2).sin();
            p.circle_filled(c, size * 0.42, coral.gamma_multiply(0.10 + 0.12 * b));
            p.circle_filled(c, size * 0.22, coral);
        }
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// A small key on a row (pin, close): grey at rest, its own colour when the pointer is on it.
fn row_key(ui: &mut egui::Ui, rect: egui::Rect, glyph: &str, tip: &str, id: egui::Id) -> bool {
    let r = ui.interact(rect, id, egui::Sense::click()).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
    let col = crate::icons::color(glyph);
    let h = ui.ctx().animate_bool_with_time(id.with("h"), r.hovered(), 0.08);
    let down = r.is_pointer_button_down_on();
    if h > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(6), col.gamma_multiply(0.16 * h + if down { 0.16 } else { 0.0 }));
    }
    let tint = if h > 0.5 { None } else { Some(fx::blend(theme::muted(), Color32::WHITE, 0.15)) };
    crate::icons::paint(ui, rect, glyph, 13.5 + h, tint);
    r.clicked()
}

/// A chat in the wide sidebar: a quiet row that lifts on hover, the current one on a soft pill;
/// its status at the end, replaced by pin and close while the pointer is on it.
fn row(ui: &mut egui::Ui, t: &Tab, selected: bool, hue: Color32, state: TabState, side: Color32, pinned: bool) -> (egui::Response, RowAct) {
    let slot = ui.painter().add(egui::Shape::Noop);
    let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| row.contains(q)) && ui.clip_rect().contains(row.center());
    let hover = ui.ctx().animate_bool_with_time(egui::Id::new(("tab-hover", t.local)), over, 0.10);
    let lit = ui.ctx().animate_bool_with_time(egui::Id::new(("tab-lit", t.local)), selected, 0.15);
    let rr = CornerRadius::same(9);
    let lift = if theme::is_light() { Color32::BLACK } else { Color32::WHITE };
    let bg = fx::blend(fx::blend(side, lift, 0.045 * hover.max(lit)), hue, 0.10 * lit);
    let mut paint = Vec::new();
    if hover.max(lit) > 0.0 {
        paint.push(egui::Shape::rect_filled(row, rr, bg));
    }
    if lit > 0.0 {
        paint.push(egui::Shape::rect_stroke(row, rr, Stroke::new(1.0, hue.gamma_multiply(0.30 * lit)), egui::StrokeKind::Inside));
    }
    ui.painter().set(slot, egui::Shape::Vec(paint));
    let busy = state != TabState::Idle;
    let right = if over { 60.0 } else if busy { 34.0 } else { 10.0 };
    let strip = egui::Rect::from_min_max(egui::pos2(row.left() + 12.0, row.top()), egui::pos2(row.right() - right, row.bottom()));
    let c = if selected { theme::text() } else { fx::blend(theme::text(), theme::muted(), 0.35 - 0.35 * hover) };
    marquee_title(ui, &t.title, strip, c, over, t.local, bg);
    let mut act = RowAct::None;
    if over {
        let k = |dx: f32| egui::Rect::from_center_size(egui::pos2(row.right() - dx, row.center().y), egui::vec2(24.0, 22.0));
        if row_key(ui, k(42.0), if pinned { "\u{E77A}" } else { "\u{E718}" }, if pinned { "Unpin" } else { "Pin to the top" }, egui::Id::new(("tab-pin", t.local))) {
            act = RowAct::Pin;
        }
        if row_key(ui, k(16.0), ic::CLOSE, "Close this chat (middle-click works too)", egui::Id::new(("tab-close", t.local))) {
            act = RowAct::Close;
        }
    } else if busy {
        status_mark(ui, egui::pos2(row.right() - 18.0, row.center().y), 20.0, state, t);
    }
    (resp, act)
}

/// A chat in the thin sidebar: a rounded tile in the chat's colour with its first letter, a
/// status badge on its corner, and the title in a flyout on hover.
fn tile(ui: &mut egui::Ui, t: &Tab, selected: bool, hue: Color32, state: TabState, side: Color32) -> (egui::Response, RowAct) {
    let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
    let hover = ui.ctx().animate_bool_with_time(egui::Id::new(("tab-hover", t.local)), resp.hovered(), 0.10);
    let lit = ui.ctx().animate_bool_with_time(egui::Id::new(("tab-lit", t.local)), selected, 0.15);
    let r = egui::Rect::from_center_size(row.center() - egui::vec2(0.0, hover), egui::vec2(38.0, 38.0));
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(11), fx::blend(side, hue, 0.14 + 0.10 * hover + 0.10 * lit));
    p.rect_stroke(r, CornerRadius::same(11), Stroke::new(1.0 + 0.5 * lit, hue.gamma_multiply(0.25 + 0.55 * lit.max(hover * 0.6))), egui::StrokeKind::Inside);
    if lit > 0.0 {
        let bar = egui::Rect::from_min_size(egui::pos2(row.left() - 7.0, r.center().y - 9.0), egui::vec2(3.0, 18.0 * lit));
        p.rect_filled(bar, CornerRadius::same(2), hue);
    }
    let mono: String = t.title.trim().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let ink = fx::blend(hue, Color32::WHITE, 0.45);
    if mono.is_empty() || t.title == "New chat" {
        crate::icons::paint(ui, r, ic::CHAT, 18.0, None);
    } else {
        let shown = if crate::rtl::has_rtl(&mono) { crate::rtl::line(&mono) } else { mono };
        p.text(r.center(), egui::Align2::CENTER_CENTER, shown, egui::FontId::new(16.0, theme::bold()), ink);
    }
    if state != TabState::Idle {
        let c = r.right_bottom() - egui::vec2(3.0, 3.0);
        ui.painter().circle_filled(c, 9.5, side);
        status_mark(ui, c, 17.0, state, t);
    }
    (resp, RowAct::None)
}

/// The full title beside the sidebar while the pointer rests on a chat, with where it runs and its age.
fn flyout(ui: &egui::Ui, resp: &egui::Response, t: &Tab, age: &str, narrow: bool) {
    let id = egui::Id::new(("tab-fly", t.local));
    let now = ui.input(|i| i.time);
    let since = if resp.hovered() { ui.ctx().data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now)) } else {
        ui.ctx().data_mut(|d| d.remove::<f64>(id));
        return;
    };
    let wait = if narrow { 0.15 } else { 0.55 };
    if now - since < wait {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        return;
    }
    let a = ((now - since - wait) / 0.12).clamp(0.0, 1.0) as f32;
    if a < 1.0 {
        ui.ctx().request_repaint();
    }
    let x = resp.rect.right() + if narrow { 18.0 } else { 22.0 };
    egui::Area::new(id.with("area"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(egui::pos2(x, resp.rect.center().y - 17.0))
        .show(ui.ctx(), |ui| {
            ui.set_opacity(a);
            crate::menu::frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    crate::rtl::label(ui, &t.title, egui::FontId::proportional(13.5), theme::text());
                    ui.add_space(10.0);
                    let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    crate::icons::paint(ui, r, if t.is_local() { ic::CHIP } else { ic::CLOUD }, 14.0, Some(theme::muted()));
                    if !age.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(age).size(12.0).color(theme::muted()));
                    }
                });
            });
        });
}

/// How long ago the chat last changed, from History: "now", "5m", "3h", "2d", "2w", "4mo".
fn age_of(history: &[Value], t: &Tab) -> String {
    let Some(at) = history.iter().find(|h| h["key"].as_str() == Some(t.id.as_str()) && !t.id.is_empty()).and_then(|h| h["updated"].as_f64()) else { return String::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(at);
    let s = (now - at).max(0.0);
    match s {
        s if s < 60.0 => "now".into(),
        s if s < 3600.0 => format!("{}m", (s / 60.0) as u64),
        s if s < 86400.0 => format!("{}h", (s / 3600.0) as u64),
        s if s < 86400.0 * 14.0 => format!("{}d", (s / 86400.0) as u64),
        s if s < 86400.0 * 60.0 => format!("{}w", (s / 604800.0) as u64),
        s => format!("{}mo", (s / 2592000.0) as u64),
    }
}

/// Pinned chats stay at the top of the list (kept in pins.json in the Studio's data folder).
static PINS: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

fn pins_file() -> Option<std::path::PathBuf> {
    studio_core::Paths::discover().map(|p| p.data.join("pins.json"))
}

fn pins() -> Vec<String> {
    let mut g = PINS.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| pins_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()).clone()
}

fn flip_pin(key: String) {
    let mut list = pins();
    if let Some(i) = list.iter().position(|k| *k == key) {
        list.remove(i);
    } else {
        list.push(key);
    }
    if let Some(f) = pins_file() {
        let _ = std::fs::write(f, serde_json::to_string(&list).unwrap_or_default());
    }
    *PINS.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
}

fn pin_key(t: &Tab) -> String {
    if t.id.is_empty() { format!("local-{}", t.local) } else { t.id.clone() }
}

/// A tab title in `strip`. Too long: faded at the end; while the pointer is on the tab it slides
/// to show the rest, rests, glides back to the start, rests, and so on.
fn marquee_title(ui: &egui::Ui, title: &str, strip: egui::Rect, color: Color32, hovered: bool, local: u64, bg: Color32) {
    let font = egui::FontId::proportional(13.5);
    let rtl = crate::rtl::has_rtl(title);
    let shown = if rtl { crate::rtl::line(title) } else { title.replace('\n', " ") };
    // shaped Arabic is already in display order: lay it out as it is, or egui turns it around again
    let mut job = egui::text::LayoutJob::single_section(shown, egui::TextFormat::simple(font, color));
    job.wrap.max_width = f32::INFINITY;
    let g = ui.painter().layout_job(crate::rtl::as_is(job));
    let room = strip.width().max(10.0);
    let extra = (g.size().x - room).max(0.0);
    let y = strip.center().y - g.size().y / 2.0;
    let id = egui::Id::new(("tab-marquee", local));
    let now = ui.input(|i| i.time);
    let mut off = 0.0_f32;
    if extra > 0.0 && hovered {
        let since = ui.ctx().data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
        // rest 0.7 s, slide at 45 px/s, rest 1.1 s, glide back in 0.45 s
        let (rest_a, slide, rest_b, back) = (0.7, extra as f64 / 45.0, 1.1, 0.45);
        let cycle = rest_a + slide + rest_b + back;
        let ph = (now - since) % cycle;
        let f = if ph < rest_a {
            0.0
        } else if ph < rest_a + slide {
            let u = ((ph - rest_a) / slide) as f32;
            u * u * (3.0 - 2.0 * u)
        } else if ph < rest_a + slide + rest_b {
            1.0
        } else {
            let u = ((ph - rest_a - slide - rest_b) / back) as f32;
            1.0 - u * u * (3.0 - 2.0 * u)
        };
        off = f * extra;
        ui.ctx().request_repaint();
    } else {
        ui.ctx().data_mut(|d| d.remove::<f64>(id));
    }
    // left-to-right text starts at the left and slides left; Arabic starts at the right and slides right
    let x = if rtl && extra > 0.0 { strip.left() - extra + off } else { strip.left() - off };
    // where the text is cut it fades out by itself (no band over the background, which is a gradient)
    let fade = if extra > 0.0 { 22.0 } else { 0.0 };
    let cut_right = extra > 0.0 && (!rtl && off < extra - 0.5 || rtl && off > 0.5);
    let cut_left = extra > 0.0 && (!rtl && off > 0.5 || rtl && off < extra - 0.5);
    let clip = strip.intersect(ui.clip_rect());
    let core = egui::Rect::from_min_max(
        egui::pos2(clip.left() + if cut_left { fade } else { 0.0 }, clip.top()),
        egui::pos2(clip.right() - if cut_right { fade } else { 0.0 }, clip.bottom()),
    );
    let pos = egui::pos2(x, y);
    ui.painter().with_clip_rect(core).galley(pos, g.clone(), color);
    // the app's text shadows would leave dark marks under the fading letters: keep the fade zones plain
    if cut_right {
        crate::fx::plain_text(ui.ctx(), egui::Rect::from_min_max(egui::pos2(core.right(), clip.top()), clip.right_bottom()));
    }
    if cut_left {
        crate::fx::plain_text(ui.ctx(), egui::Rect::from_min_max(clip.left_top(), egui::pos2(core.left(), clip.bottom())));
    }
    let steps = 8;
    for k in 0..steps {
        let w = fade / steps as f32;
        let a = 1.0 - (k as f32 + 0.5) / steps as f32;
        if cut_right {
            let r = egui::Rect::from_min_max(egui::pos2(core.right() + k as f32 * w, clip.top()), egui::pos2(core.right() + (k + 1) as f32 * w, clip.bottom())).intersect(clip);
            ui.painter().with_clip_rect(r).galley_with_override_text_color(pos, g.clone(), color.gamma_multiply(a));
        }
        if cut_left {
            let r = egui::Rect::from_min_max(egui::pos2(core.left() - (k + 1) as f32 * w, clip.top()), egui::pos2(core.left() - k as f32 * w, clip.bottom())).intersect(clip);
            ui.painter().with_clip_rect(r).galley_with_override_text_color(pos, g.clone(), color.gamma_multiply(a));
        }
    }
    let _ = bg;
}

