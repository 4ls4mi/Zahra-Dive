//! The notification window: a small always-on-top window in the bottom-right corner of the
//! screen, in the Studio's look. It shows a finished reply (reply right there, or open the chat),
//! a permission prompt (Allow / Deny), the AI's questions (answer them right there), and a Studio
//! update with its progress. A prompt answered inside the app leaves the window by itself.

use crate::{Action, Page, Studio, theme};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use std::time::{Duration, Instant};

pub enum Kind {
    /// a reply finished: its first lines
    Reply { preview: String, failed: bool },
    /// a permission prompt or the AI's questions, by request id
    Ask { request_id: String },
}

pub struct Note {
    pub tab: u64,
    pub kind: Kind,
    pub at: Instant,
    pub draft: String,
}

const WIDTH: f32 = 380.0;
const REPLY_FOR: Duration = Duration::from_secs(14);

impl Studio {
    /// A reply finished or a prompt came in while you were not looking at that chat.
    pub(crate) fn note_reply(&mut self, tab: u64, preview: String, failed: bool) {
        if !self.settings()["notify"].as_bool().unwrap_or(true) {
            return;
        }
        self.notes.retain(|n| !(n.tab == tab && matches!(n.kind, Kind::Reply { .. })));
        self.notes.push(Note { tab, kind: Kind::Reply { preview, failed }, at: Instant::now(), draft: String::new() });
    }

    pub(crate) fn note_ask(&mut self, tab: u64, request_id: String) {
        if !self.settings()["notify"].as_bool().unwrap_or(true) || self.notes.iter().any(|n| matches!(&n.kind, Kind::Ask { request_id: r } if *r == request_id)) {
            return;
        }
        self.notes.push(Note { tab, kind: Kind::Ask { request_id }, at: Instant::now(), draft: String::new() });
    }

    /// Bring the Studio forward on a chat (and, when `focus_box`, into its message box).
    fn open_chat(&mut self, ctx: &egui::Context, tab: u64, focus_box: bool) {
        if let Some(i) = self.tabs.iter().position(|t| t.local == tab) {
            self.current = i;
            self.page = Page::Chat;
            self.tabs[i].unread = false;
            self.tabs[i].notes = 0;
        }
        if let Some(t) = &self.tray {
            t.show();
        }
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        if focus_box {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new(("composer", tab))));
        }
    }

    /// Draws the window each frame while it has something to show.
    pub(crate) fn notifications(&mut self, ctx: &egui::Context) {
        // prompts answered in the app (or chats closed) leave; replies fade after a while unless
        // you are typing an answer in them
        let watching = ctx.input(|i| i.focused) && self.page == Page::Chat;
        let current = self.tabs.get(self.current).map(|t| t.local);
        let tabs = &self.tabs;
        self.notes.retain(|n| {
            let Some(t) = tabs.iter().find(|t| t.local == n.tab) else { return false };
            match &n.kind {
                // answered, or you are looking at that chat in the app: the card there is the one to use
                Kind::Ask { request_id } => t.asks.iter().any(|a| a.request_id == *request_id) && !(watching && current == Some(n.tab)),
                Kind::Reply { .. } => !(watching && current == Some(n.tab)) && (n.at.elapsed() < REPLY_FOR || !n.draft.is_empty()),
            }
        });
        let up = crate::studio_update::status();
        let update = up.installing || up.offer.as_ref().is_some_and(|r| self.data.get("update-note-closed").and_then(|v| v.as_str()) != Some(r.version.as_str()));
        if self.notes.is_empty() && !update {
            return;
        }
        if self.notes.iter().any(|n| matches!(n.kind, Kind::Reply { .. }) && n.draft.is_empty()) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let h_id = egui::Id::new("notewin-height");
        let height: f32 = ctx.data(|d| d.get_temp(h_id)).unwrap_or(160.0);
        let monitor = ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(1920.0, 1080.0));
        let max_h = (monitor.y - 90.0).clamp(200.0, 900.0);
        let height = height.min(max_h);
        let pos = egui::pos2(monitor.x - WIDTH - 18.0, (monitor.y - height - 62.0).max(10.0));
        let builder = egui::ViewportBuilder::default()
            .with_title("Code Studio")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_position(pos)
            .with_inner_size(egui::vec2(WIDTH, height));
        let mut actions: Vec<Action> = Vec::new();
        let mut open: Option<(u64, bool)> = None;
        let mut close: Vec<usize> = Vec::new();
        let mut close_update = false;
        let mut install = false;
        let titles: Vec<(u64, String)> = self.tabs.iter().map(|t| (t.local, t.title.clone())).collect();
        let notes = &mut self.notes;
        let tabs = &mut self.tabs;
        let mut new_h = height;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("studio-notes"), builder, |ctx, _| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::TRANSPARENT)).show(ctx, |ui| {
                // a long questionnaire scrolls inside the window instead of running off the screen
                let scrolled = egui::ScrollArea::vertical().id_salt("notes").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                for (k, n) in notes.iter_mut().enumerate() {
                    let title = titles.iter().find(|t| t.0 == n.tab).map(|t| t.1.clone()).unwrap_or_default();
                    card(ui, |ui| {
                        let (glyph, head, col) = match &n.kind {
                            Kind::Reply { failed: true, .. } => (theme::ic::WARN, "Stopped with an error", theme::DANGER),
                            Kind::Reply { .. } => ("\u{E8BD}", "New reply", theme::accent()),
                            Kind::Ask { .. } => (theme::ic::INFO, "Needs your answer", theme::WARN),
                        };
                        if header(ui, glyph, head, &title, col) {
                            close.push(k);
                        }
                        match &n.kind {
                            Kind::Reply { preview, .. } => {
                                ui.label(RichText::new(preview).size(13.0).color(theme::text()));
                                ui.add_space(8.0);
                                // answer right here, or go to the chat
                                let id = egui::Id::new(("note-reply", n.tab));
                                let edit = ui.add(egui::TextEdit::singleline(&mut n.draft).id(id).hint_text("Reply\u{2026}").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)));
                                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let send = !n.draft.trim().is_empty() && (enter || ui.add(egui::Button::new(RichText::new("Send").color(theme::on_accent())).fill(theme::accent()).corner_radius(CornerRadius::same(8))).clicked());
                                    if send {
                                        actions.push(Action::Say { tab: n.tab, text: n.draft.trim().to_string() });
                                        n.draft.clear();
                                        close.push(k);
                                    }
                                    if ui.button("Reply in chat").on_hover_text("Open this chat with the message box ready").clicked() {
                                        open = Some((n.tab, true));
                                        close.push(k);
                                    }
                                    if ui.button("Open chat").clicked() {
                                        open = Some((n.tab, false));
                                        close.push(k);
                                    }
                                });
                            }
                            Kind::Ask { request_id } => {
                                // the same card as in the chat: Allow / Deny, or the questions with their choices
                                if let Some(t) = tabs.iter_mut().find(|t| t.local == n.tab)
                                    && let Some(idx) = t.asks.iter().position(|a| a.request_id == *request_id)
                                {
                                    let mut answer = None;
                                    crate::chat_view::ask_card(ui, &mut t.asks[idx], idx, &mut answer);
                                    if let Some((idx, allow, scope)) = answer {
                                        actions.push(Action::Answer { tab: n.tab, idx, allow, scope });
                                    }
                                    ui.add_space(4.0);
                                    if ui.button("Open chat").clicked() {
                                        open = Some((n.tab, false));
                                    }
                                }
                            }
                        }
                    });
                    ui.add_space(8.0);
                }
                if update {
                    card(ui, |ui| {
                        let head = if up.installing { "Updating Code Studio" } else { "Update available" };
                        let sub = up.offer.as_ref().map(|r| format!("Version {}", r.version)).unwrap_or_default();
                        if header(ui, theme::ic::DOWNLOAD, head, &sub, Color32::from_rgb(0x60, 0xA5, 0xFA)) {
                            close_update = true;
                        }
                        if up.installing {
                            let frac = crate::studio_update::progress();
                            let bar = egui::ProgressBar::new(frac.unwrap_or(0.0)).desired_height(8.0).fill(Color32::from_rgb(0x60, 0xA5, 0xFA)).corner_radius(CornerRadius::same(4));
                            ui.add(if frac.is_some() { bar.show_percentage() } else { bar.animate(true) });
                            ui.label(RichText::new(&up.message).size(12.5).color(theme::muted()));
                        } else {
                            if !up.message.is_empty() {
                                ui.label(RichText::new(&up.message).size(12.5).color(theme::muted()));
                            }
                            ui.label(RichText::new("Install now: the Studio closes, updates and opens again.").size(12.5).color(theme::muted()));
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui.add(egui::Button::new(RichText::new("Install").color(theme::on_accent())).fill(theme::accent()).corner_radius(CornerRadius::same(8))).clicked() {
                                    install = true;
                                }
                                if ui.button("Later").clicked() {
                                    close_update = true;
                                }
                            });
                        }
                    });
                }
                });
                new_h = (scrolled.content_size.y + 4.0).clamp(60.0, max_h);
            });
        });
        if (new_h - height).abs() > 1.0 {
            ctx.data_mut(|d| d.insert_temp(h_id, new_h));
            ctx.request_repaint();
        }
        close.sort_unstable();
        close.dedup();
        for k in close.into_iter().rev() {
            if k < self.notes.len() {
                self.notes.remove(k);
            }
        }
        if close_update && let Some(r) = &up.offer {
            self.data.insert("update-note-closed".into(), r.version.clone().into());
        }
        if install && let (Some(root), Some(r)) = (self.root.clone(), up.offer.clone()) {
            crate::studio_update::start_install(root, r, ctx.clone());
        }
        if let Some((tab, focus_box)) = open {
            self.open_chat(ctx, tab, focus_box);
        }
        self.actions.extend(actions);
    }
}

/// A notification card: the window's glass, rounded, with a soft shadow.
fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::float())
        .stroke(Stroke::new(1.0, theme::edge()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// The card's head: a coloured icon, what happened, the chat's name, and a close key. True = close.
fn header(ui: &mut egui::Ui, glyph: &str, head: &str, sub: &str, col: Color32) -> bool {
    let mut x = false;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
        crate::icons::paint(ui, r, glyph, 18.0, None);
        ui.vertical(|ui| {
            ui.label(RichText::new(head).size(13.5).family(theme::bold()).color(col));
            if !sub.is_empty() {
                ui.label(RichText::new(sub).size(12.0).color(theme::muted()));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            x = theme::mini_button(ui, theme::ic::CLOSE, "Dismiss").clicked();
        });
    });
    ui.add_space(6.0);
    x
}
