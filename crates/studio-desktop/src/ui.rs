//! The screens: sidebar, chat, composer and pickers, side answers, History and Settings.

use crate::chat::{Item, NoteKind, Tab};
use crate::theme::{self, ic};
use crate::{Action, Page, Studio, fx, md};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use serde_json::{Map, Value};

fn card(fill: Color32) -> egui::Frame {
    egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(14, 10))
}

fn sv<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn ago(secs: f64) -> String {
    let now = chrono::Local::now().timestamp() as f64;
    let d = (now - secs).max(0.0);
    match d as u64 {
        0..60 => "now".into(),
        60..3600 => format!("{} min ago", (d / 60.0) as u64),
        3600..86400 => format!("{} h ago", (d / 3600.0) as u64),
        _ => chrono::DateTime::from_timestamp(secs as i64, 0)
            .map(|t| t.with_timezone(&chrono::Local).format("%d %b %Y").to_string())
            .unwrap_or_default(),
    }
}

/// The idle light of the original finish.
pub const IDLE: Color32 = Color32::from_rgb(98, 227, 247);

/// The composer signal of a chat, as `MainWindow.Signal.cs` reads it.
fn signal(t: &Tab) -> Option<(Color32, &'static str)> {
    if t.busy && t.paused {
        return Some((fx::rgb(0xFFC241), "Paused"));
    }
    if !t.asks.is_empty() {
        return Some((fx::rgb(0xFFD798), "Waiting for you"));
    }
    if t.side.waiting {
        return Some((fx::rgb(0xBF84FF), "Side chat"));
    }
    if t.busy {
        let p = t.phase.as_str();
        let busy = p == "Thinking" || p.starts_with("Preparing ") || p.starts_with("Running ") || p.starts_with("Sub-agent");
        return Some(if busy { (fx::rgb(0x64A0FF), "Busy") } else { (fx::rgb(0x3FF4BF), "Running") });
    }
    // The last outcome stays lit until the next message.
    for item in t.items.iter().rev() {
        match item {
            Item::Note { kind: NoteKind::Error, .. } => return Some((fx::rgb(0xFF5371), "Error")),
            Item::Note { kind: NoteKind::Stopped, .. } => return Some((fx::rgb(0xFF864F), "Stopped")),
            Item::Done { subtype, .. } if subtype.starts_with("error") => return Some((fx::rgb(0xFF5371), "Error")),
            Item::Done { .. } | Item::User { .. } => return None,
            _ => {}
        }
    }
    None
}

/// A chat's topic colour from its title, as `SetTopic` picks it.
/// The text a chat's topic colour is read from: its first message, else its title.
pub fn topic_text(t: &Tab) -> &str {
    let first = t.items.iter().find_map(|i| if let Item::User { text, .. } = i { Some(text.as_str()) } else { None });
    let s = first.unwrap_or(&t.title);
    match s.char_indices().nth(400) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

pub fn topic_hue(title: &str) -> Color32 {
    use std::sync::OnceLock;
    static TOPICS: OnceLock<Vec<(regex::Regex, u32)>> = OnceLock::new();
    let topics = TOPICS.get_or_init(|| {
        [
            (r"godot|game|level|sprite|player|enemy|\.gd\b|tscn", 0xF9A8D4),
            (r"video|mp4|clip|youtube|film|animation", 0xFFB86B),
            (r"\bcloud\b|\bssh\b|\bremote\b", 0x74BFFF),
            (r"website|browser|http|\burl\b|web page|google|chrome|site", 0x79D1FF),
            (r"image|picture|photo|png|jpg|icon|logo|draw", 0x93C5FD),
            (r"math|calculate|equation|formula|dps|percent|\d+\s*[*/+-]\s*\d+", 0xFDE68A),
            (r"spend|usage|cost|token", 0x8FD3FF),
            (r"code|bug|error|function|script|python|c#|class|compile|build|test", 0x8FD3FF),
            (r"screen|desktop|window|click", 0x93C5FD),
        ]
        .into_iter()
        .filter_map(|(re, c)| regex::RegexBuilder::new(re).case_insensitive(true).build().ok().map(|r| (r, c)))
        .collect()
    });
    topics.iter().find(|(re, _)| re.is_match(title)).map(|(_, c)| fx::rgb(*c)).unwrap_or(fx::rgb(0xCEB3FF))
}

impl Studio {
    /// Colours, caption and clock for this frame.
    fn update_lights(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        let now = ui.input(|i| i.time);
        let minimized = ui.input(|i| i.viewport().minimized.unwrap_or(false));
        let st = self.settings();
        let demo = std::env::var("STUDIO_THEME_DEMO").ok();
        theme::apply(ctx, demo.as_deref().unwrap_or(st["theme"].as_str().unwrap_or("studio")));
        let strength = st["studio_pointer"].as_f64().unwrap_or(78.0).clamp(0.0, 100.0) as f32 / 100.0;
        let style = |k: &str, d| fx::RimStyle::parse(st[k].as_str(), d);
        self.lights.styles = [style("studio_speed_style", fx::RimStyle::Silk), style("studio_composer_style", fx::RimStyle::Comet), style("studio_sidebar_style", fx::RimStyle::Comet)];
        let focused = ui.input(|i| i.focused);
        self.lights.pointer = if focused && self.page == Page::Chat { ctx.pointer_hover_pos() } else { None };
        self.lights.shine = strength;
        let cur = self.tabs.get(self.current);
        self.lights.hue = cur.map(|t| topic_hue(topic_text(t))).unwrap_or_else(theme::accent);
        // The current chat's signal, or another chat's that is still working.
        let mut owner = cur;
        let mut sig = cur.and_then(signal);
        let mut elsewhere = false;
        if sig.is_none()
            && let Some(t) = self.tabs.iter().find(|t| t.busy || t.side.waiting)
        {
            owner = Some(t);
            sig = signal(t);
            elsewhere = true;
        }
        let (color, caption) = sig.map(|(c, s)| (c, Some(s))).unwrap_or((theme::accent(), None));
        self.lights.caption = caption.map(|s| {
            let text = if elsewhere { format!("Other chat \u{00B7} {s}") } else { s.to_string() };
            (text, fx::blend(color, Color32::WHITE, 0.3))
        });
        let rate = owner.filter(|t| t.busy && !t.paused).map(|t| t.live.tps).unwrap_or(0.0);
        let owner_id = owner.map(|t| t.local).unwrap_or(0);
        self.lights.update(now, color, rate, owner_id, !minimized);
    }

    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.update_lights(ui);
        // The original finish: a deep diagonal base under every panel.
        let screen = ui.ctx().content_rect();
        let p = ui.painter();
        let pal = theme::pal();
        p.add(fx::gradient_rect(ui.ctx(), screen, 0.0, egui::vec2(1.0, 1.0), pal.base_a, pal.base_b));
        // A glow low on the left and another high on the right (GridGlow, GridGlow2), in the theme's colours.
        p.add(fx::radial_glow(screen, egui::vec2(0.12, 0.86), egui::vec2(0.53, 0.62), pal.glow1));
        p.add(fx::radial_glow(screen, egui::vec2(0.94, 0.04), egui::vec2(0.58, 0.72), pal.glow2));
        // Settings and History are pages of their own: the whole window, with a way back.
        if self.page == Page::Chat {
            self.sidebar(ui);
        } else {
            let back_esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            egui::Panel::top("page-bar")
                .exact_size(58.0)
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 18, right: 18, top: 12, bottom: 6 }))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let back = ui.scope(|ui| {
                            ui.set_width(170.0);
                            theme::raised_button(ui, ic::BACK, "Back to chat", theme::accent())
                        });
                        if back.inner.on_hover_text("Back to your chats (Esc)").clicked() || back_esc {
                            self.page = Page::Chat;
                        }
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::ZERO))
            .show(ui, |ui| match self.page {
                Page::Chat => self.chat_page(ui),
                Page::History => self.history_page(ui),
                Page::Settings => self.settings_page(ui),
            });
        self.draw_toasts(ui.ctx());
    }

    // ------------------------------------------------------------------ sidebar

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let width = if self.narrow { 66.0 } else { 260.0 } + 9.0;
        let hue = self.lights.hue;
        let side = theme::SIDE_CARD;
        egui::Panel::left("sidebar")
            .exact_size(width)
            .resizable(false)
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 9, right: 0, top: 9, bottom: 10 }))
            .show(ui, |ui| {
                // A floating card: a faint wash of the chat's hue at the top, a hairline edge, and the rim.
                let card = ui.available_rect_before_wrap();
                let ctx = ui.ctx().clone();
                ui.painter().add(fx::gradient_rect(&ctx, card, 19.0, egui::vec2(0.0, 1.0), fx::blend(side, hue, 0.055), side));
                ui.painter().rect_stroke(card, CornerRadius::same(19), Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
                let pad = if self.narrow { Margin::symmetric(9, 12) } else { Margin { left: 14, right: 14, top: 12, bottom: 14 } };
                egui::Frame::new().inner_margin(pad).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.sidebar_body(ui, hue, side);
                });
                fx::rim(ui.painter(), card.shrink(1.0), false, &self.lights.sidebar());
            });
    }

    fn sidebar_body(&mut self, ui: &mut egui::Ui, hue: Color32, side: Color32) {
        {
            {
                ui.horizontal(|ui| {
                    if theme::icon_button(ui, ic::SIDEBAR, "Narrow sidebar (Ctrl+B)").clicked() {
                        self.narrow = !self.narrow;
                    }
                    if !self.narrow {
                        ui.label(RichText::new("ALSAMI AI").family(theme::bold()).size(16.0).color(theme::accent()));
                        ui.label(RichText::new("Code Studio").size(13.0).color(theme::muted()));
                    }
                });
                ui.add_space(10.0);
                if self.narrow {
                    if theme::icon_button(ui, ic::ADD, "New chat (Ctrl+N)").clicked() {
                        self.actions.push(Action::NewChat);
                    }
                } else if theme::raised_button(ui, ic::ADD, "New chat", theme::accent()).on_hover_text("New chat (Ctrl+N)").clicked() {
                    self.actions.push(Action::NewChat);
                }
                ui.add_space(12.0);
                if !self.narrow {
                    ui.label(RichText::new("OPEN CHATS").size(11.0).color(theme::muted()));
                }
                let bottom_h = 132.0;
                let list_h = (ui.available_height() - bottom_h).max(60.0);
                egui::ScrollArea::vertical().id_salt("tabs").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
                    let mut select = None;
                    for (i, t) in self.tabs.iter().enumerate() {
                        let selected = i == self.current && self.page == Page::Chat;
                        let tab_hue = if i == self.current { hue } else { topic_hue(topic_text(t)) };
                        let slot = ui.painter().add(egui::Shape::Noop);
                        let resp = egui::Frame::new()
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                // Leave room for the key's edge and shadow inside the card.
                                ui.set_width(ui.available_width() - 6.0);
                                ui.horizontal(|ui| {
                                    let glyph = if t.is_local() { ic::CHIP } else { ic::CLOUD };
                                    let color = if t.busy { theme::accent2() } else if selected { fx::blend(tab_hue, Color32::WHITE, 0.25) } else { tab_hue.gamma_multiply(0.85) };
                                    ui.label(theme::icon(glyph, 14.0).color(color));
                                    if !self.narrow {
                                        let mut title: String = t.title.chars().take(30).collect();
                                        if t.title.chars().count() > 30 {
                                            title.push('\u{2026}');
                                        }
                                        let c = if selected { theme::text() } else { Color32::from_rgb(0xC8, 0xCE, 0xDD) };
                                        ui.add(egui::Label::new(RichText::new(title).size(13.5).color(c)).truncate());
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if t.busy {
                                                fx::morph_dots(ui, 16.0);
                                            } else if t.unread {
                                                theme::dot(ui, theme::PINK);
                                            }
                                        });
                                    }
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        // The current chat sits on a raised key lit with its topic colour.
                        let lit = ui.ctx().animate_bool(egui::Id::new(("tab-lit", t.local)), selected);
                        let hover = ui.ctx().animate_bool(egui::Id::new(("tab-hover", t.local)), resp.hovered());
                        let r = resp.rect;
                        let mut paint = Vec::new();
                        if lit > 0.0 {
                            let ctx = ui.ctx();
                            let fade = |c: Color32| c.gamma_multiply(lit);
                            paint.push(fx::key_shadow(r, 9.0));
                            paint.push(fx::gradient_rect(ctx, r, 9.0, egui::vec2(0.0, 1.0), fade(fx::blend(side, tab_hue, 0.38)), fade(fx::blend(side, tab_hue, 0.21))));
                            paint.push(fx::gradient_edge(ctx, r, 9.0, 1.0, egui::vec2(0.0, 1.0), fade(fx::blend(side, tab_hue, 0.64)), fade(fx::blend(side, tab_hue, 0.24))));
                        }
                        if hover > 0.0 && !selected {
                            paint.push(egui::Shape::rect_filled(r, CornerRadius::same(9), tab_hue.gamma_multiply(0.10 * hover)));
                        }
                        ui.painter().set(slot, egui::Shape::Vec(paint));
                        let resp = resp.on_hover_text(&t.title);
                        if resp.clicked() {
                            select = Some(i);
                        }
                        if resp.middle_clicked() {
                            self.actions.push(Action::Close(t.local));
                        }
                        resp.context_menu(|ui| {
                            if ui.button("Save as Markdown").clicked() {
                                self.actions.push(Action::Export(t.local));
                                ui.close();
                            }
                            if ui.button("Clear conversation").clicked() {
                                self.actions.push(Action::Clear(t.local));
                                ui.close();
                            }
                            if ui.button("Close").clicked() {
                                self.actions.push(Action::Close(t.local));
                                ui.close();
                            }
                        });
                    }
                    if let Some(i) = select {
                        self.current = i;
                        self.page = Page::Chat;
                        if let Some(t) = self.tabs.get_mut(i) {
                            t.unread = false;
                        }
                    }
                });
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    let dot = if self.engine_ok { theme::accent2() } else { theme::WARN };
                    ui.horizontal(|ui| {
                        theme::dot(ui, dot);
                        if !self.narrow {
                            ui.label(RichText::new(&self.engine).size(11.5).color(theme::muted()));
                        }
                    });
                    for (page, glyph, label) in [(Page::Settings, ic::SETTINGS, "Settings & account"), (Page::History, ic::HISTORY, "History"), (Page::Chat, ic::MIC, "DeskDive bubble")] {
                        if glyph == ic::MIC {
                            let text = if self.narrow {
                                theme::icon(glyph, 16.0)
                            } else {
                                RichText::new(format!("{glyph}   {label}")).family(theme::icons()).size(14.0)
                            };
                            let b = egui::Button::new(text.color(theme::PINK)).frame_when_inactive(false).min_size(egui::vec2(ui.available_width(), 32.0));
                            if ui.add(b).on_hover_text("Open the DeskDive orb: voice and desktop control").clicked() {
                                self.actions.push(Action::DeskDive);
                            }
                            continue;
                        }
                        let sel = self.page == page;
                        let text = if self.narrow {
                            theme::icon(glyph, 16.0)
                        } else {
                            RichText::new(format!("{glyph}   {label}")).family(theme::icons()).size(14.0)
                        };
                        let b = egui::Button::new(text.color(if sel { theme::accent() } else { theme::text() }))
                            .frame_when_inactive(sel)
                            .min_size(egui::vec2(ui.available_width(), 32.0));
                        if ui.add(b).clicked() {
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

    fn chat_page(&mut self, ui: &mut egui::Ui) {
        if self.tabs.is_empty() {
            ui.centered_and_justified(|ui| ui.label(RichText::new(&self.engine).color(theme::muted())));
            return;
        }
        let cur = self.current.min(self.tabs.len() - 1);
        self.current = cur;
        let models = self.state["models"].as_array().cloned().unwrap_or_default();
        let modes = self.state["modes"].as_array().cloned().unwrap_or_default();
        let efforts_by = self.state["efforts_by"].clone();
        let actual = self.actual.clone();
        let frame_ms = self.frame_ms;
        let dictating = self.dictation.as_ref().map(|d| d.0);
        let layout = self.settings()["message_layout"].as_str().unwrap_or("twin").to_string();
        let mut actions = Vec::new();
        let tab = &mut self.tabs[cur];

        // Title strip
        egui::Panel::top("chat-top")
            .exact_size(48.0)
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::symmetric(16, 8)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // Right side first, so a long title is cut short instead of running under the buttons.
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(ui, ic::SAVE, "Save as Markdown (Ctrl+S)").clicked() {
                            actions.push(Action::Export(tab.local));
                        }
                        if theme::icon_button(ui, ic::SIDE, "Side answer: ask without disturbing the chat").clicked() {
                            tab.side.open = !tab.side.open;
                        }
                        if theme::icon_button(ui, ic::FOLDER, "Open the chat's folder").clicked()
                            && let Some(cwd) = tab.opts.get("cwd").and_then(Value::as_str)
                        {
                            let _ = std::process::Command::new("explorer").arg(cwd).spawn();
                        }
                        run_pill(ui, &actual, &mut actions);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.label(theme::icon(if tab.is_local() { ic::CHIP } else { ic::CLOUD }, 16.0).color(theme::accent()));
                            ui.add(egui::Label::new(RichText::new(&tab.title).family(theme::bold()).size(15.5)).truncate());
                        });
                    });
                });
            });

        // Side answers
        if tab.side.open {
            egui::Panel::right("side-answer")
                .default_size(340.0)
                .frame(egui::Frame::new().fill(theme::panel()).inner_margin(Margin::same(12)))
                .show(ui, |ui| side_panel(ui, tab, &mut actions));
        }

        // Composer
        let lights = &self.lights;
        egui::Panel::bottom("composer")
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 16 }))
            .show(ui, |ui| composer(ui, tab, &models, &modes, &efforts_by, dictating, lights, &mut actions));

        // Conversation
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 0 }))
            .show(ui, |ui| {
                let jump_id = egui::Id::new(("conv-jump", tab.local));
                let jump = ui.ctx().data_mut(|d| d.remove_temp::<bool>(jump_id)).unwrap_or(false);
                let mut area = egui::ScrollArea::vertical()
                    .id_salt(("conv", tab.local))
                    .stick_to_bottom(true)
                    .auto_shrink([false, false]);
                if jump {
                    area = area.vertical_scroll_offset(f32::MAX);
                }
                let out = area
                    .show(ui, |ui| {
                        let pad = 28.0;
                        let max_w = ui.available_width() - 2.0 * pad;
                        ui.add_space(8.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(pad);
                            ui.vertical(|ui| {
                                ui.set_max_width(max_w);
                                conversation(ui, tab, &layout, &mut actions);
                            });
                        });
                        ui.add_space(16.0);
                    });
                // Scrolled up: a floating status in the middle (working mark while it runs) and an
                // arrow back down to the latest messages.
                let from_bottom = out.content_size.y - out.inner_rect.height() - out.state.offset().y;
                if from_bottom > 160.0 {
                    let view = out.inner_rect;
                    let busy = tab.busy;
                    let phase = if tab.phase.is_empty() { "Working".to_string() } else { tab.phase.clone() };
                    let w = if busy { 210.0 } else { 44.0 };
                    let r = egui::Rect::from_center_size(egui::pos2(view.center().x, view.bottom() - 34.0), egui::vec2(w, 40.0));
                    egui::Area::new(egui::Id::new(("conv-jump-area", tab.local)))
                        .order(egui::Order::Foreground)
                        .fixed_pos(r.min)
                        .show(ui.ctx(), |ui| {
                            let (rect, resp) = ui.allocate_exact_size(r.size(), egui::Sense::click());
                            let hot = resp.hovered();
                            let p = ui.painter();
                            p.rect_filled(rect.translate(egui::vec2(0.0, 2.0)), CornerRadius::same(20), Color32::from_black_alpha(90));
                            p.rect_filled(rect, CornerRadius::same(20), if hot { fx::rgb(0x2A2F3A) } else { fx::rgb(0x1F232C) });
                            p.rect_stroke(rect, CornerRadius::same(20), Stroke::new(1.0, if hot { theme::accent2().gamma_multiply(0.7) } else { fx::rgb(0x3A404C) }), egui::StrokeKind::Inside);
                            let arrow_c = egui::pos2(rect.right() - 22.0, rect.center().y);
                            if busy {
                                let t = ui.input(|i| i.time) as f32;
                                fx::paint_morph_dots(p, egui::pos2(rect.left() + 22.0, rect.center().y), 12.0, t);
                                p.text(egui::pos2(rect.left() + 42.0, rect.center().y), egui::Align2::LEFT_CENTER, format!("{phase}\u{2026}"), egui::FontId::proportional(13.0), theme::accent2());
                                ui.ctx().request_repaint();
                            }
                            // the down arrow
                            let s = Stroke::new(2.0, if hot { Color32::WHITE } else { theme::text() });
                            p.line_segment([arrow_c + egui::vec2(0.0, -7.0), arrow_c + egui::vec2(0.0, 6.0)], s);
                            p.line_segment([arrow_c + egui::vec2(-5.0, 1.5), arrow_c + egui::vec2(0.0, 6.5)], s);
                            p.line_segment([arrow_c + egui::vec2(5.0, 1.5), arrow_c + egui::vec2(0.0, 6.5)], s);
                            if resp.on_hover_text("Go to the latest messages").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                ui.ctx().data_mut(|d| d.insert_temp(jump_id, true));
                                ui.ctx().request_repaint();
                            }
                        });
                }
            });
        let _ = frame_ms;
        self.actions.extend(actions);
    }

    // ------------------------------------------------------------------ history

    fn history_page(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new().inner_margin(Margin::symmetric(32, 20)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("History").family(theme::bold()).size(24.0));
                ui.add_space(16.0);
                ui.label(theme::icon(ic::SEARCH, 14.0).color(theme::muted()));
                ui.add(egui::TextEdit::singleline(&mut self.history_filter).hint_text("Search chats").desired_width(320.0));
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
                                ui.add(egui::Label::new(RichText::new(title).size(14.0)).truncate());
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

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin::symmetric(32, 20)).show(ui, |ui| {
                ui.label(RichText::new("Settings & account").family(theme::bold()).size(24.0));
                ui.add_space(12.0);
                self.settings_appearance(ui);
                ui.add_space(12.0);
                self.settings_models(ui);
                ui.add_space(12.0);
                self.settings_engine(ui);
                ui.add_space(12.0);
                self.settings_accounts(ui);
                ui.add_space(12.0);
                self.settings_about(ui);
            });
        });
    }

    fn settings_models(&mut self, ui: &mut egui::Ui) {
        let st = self.settings().clone();
        let models = self.state["models"].as_array().cloned().unwrap_or_default();
        card(theme::panel()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Models & defaults").family(theme::bold()).size(16.0));
            ui.label(RichText::new("New chats start with these.").color(theme::muted()).size(12.5));
            ui.add_space(6.0);
            let mut model = sv(&st, "model").to_string();
            let before = model.clone();
            egui::Grid::new("defaults").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label("Model");
                model_combo(ui, "def-model", &models, &mut model);
                ui.end_row();
                let presets = models.iter().find(|m| sv(m, "id") == model).and_then(|m| m["presets"].as_array().cloned()).unwrap_or_default();
                if !presets.is_empty() {
                    ui.label("Memory preset");
                    let mut preset = sv(&st, "preset").to_string();
                    let b = preset.clone();
                    preset_combo(ui, "def-preset", &presets, &mut preset);
                    if preset != b {
                        let mut f = Map::new();
                        f.insert("preset".into(), preset.into());
                        self.actions.push(Action::SaveSettings(f));
                    }
                    ui.end_row();
                }
                ui.label("Translate local requests into a brief");
                let mut tr = st.get("translate").and_then(Value::as_bool).unwrap_or(true);
                if ui.checkbox(&mut tr, "").changed() {
                    let mut f = Map::new();
                    f.insert("translate".into(), tr.into());
                    self.actions.push(Action::SaveSettings(f));
                }
                ui.end_row();
                ui.label("Hide to tray on close");
                let mut tray = st.get("tray_on_close").and_then(Value::as_bool).unwrap_or(true);
                if ui.checkbox(&mut tray, "").changed() {
                    let mut f = Map::new();
                    f.insert("tray_on_close".into(), tray.into());
                    self.actions.push(Action::SaveSettings(f));
                }
                ui.end_row();
            });
            if model != before {
                let mut f = Map::new();
                f.insert("model".into(), model.into());
                self.actions.push(Action::SaveSettings(f));
            }
        });
    }

    /// Appearance: the theme, your message style, the three edge lights and the pointer shine.
    fn settings_appearance(&mut self, ui: &mut egui::Ui) {
        let st = self.settings().clone();
        let save = |actions: &mut Vec<Action>, k: &str, v: Value| {
            let mut f = Map::new();
            f.insert(k.into(), v);
            actions.push(Action::SaveSettings(f));
        };
        card(theme::panel()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Appearance").family(theme::bold()).size(16.0));
            ui.add_space(4.0);
            ui.label(RichText::new("Theme").size(12.0).color(theme::muted()));
            let now = theme::pal().id;
            let cols = ((ui.available_width() + 10.0) / 200.0).floor().max(1.0) as usize;
            let w = (ui.available_width() - 10.0 * (cols as f32 - 1.0)) / cols as f32;
            for row in theme::THEMES.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (id, name, about) in row {
                        let p = theme::palette_for(id);
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 112.0), egui::Sense::click());
                        let resp = resp.on_hover_text(*about).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let painter = ui.painter();
                        let sel = *id == now;
                        // a small picture of the theme: its base, its two glows, a sidebar, a bubble
                        let pic = egui::Rect::from_min_size(rect.min, egui::vec2(w, 74.0));
                        painter.add(fx::gradient_rect(ui.ctx(), pic, 10.0, egui::vec2(1.0, 1.0), p.base_a, p.base_b));
                        painter.add(fx::radial_glow(pic, egui::vec2(0.15, 0.9), egui::vec2(0.6, 0.7), p.glow1.gamma_multiply(2.5)));
                        painter.add(fx::radial_glow(pic, egui::vec2(0.9, 0.1), egui::vec2(0.6, 0.7), p.glow2.gamma_multiply(2.5)));
                        let side = egui::Rect::from_min_size(pic.min + egui::vec2(8.0, 8.0), egui::vec2(w * 0.22, 58.0));
                        painter.rect_filled(side, CornerRadius::same(6), p.panel);
                        painter.rect_stroke(side, CornerRadius::same(6), Stroke::new(1.0, p.accent.gamma_multiply(0.7)), egui::StrokeKind::Inside);
                        let b1 = egui::Rect::from_min_size(egui::pos2(pic.right() - w * 0.42 - 10.0, pic.top() + 12.0), egui::vec2(w * 0.42, 14.0));
                        painter.rect_filled(b1, CornerRadius::same(7), p.user_bubble);
                        let b2 = egui::Rect::from_min_size(egui::pos2(side.right() + 8.0, pic.top() + 32.0), egui::vec2(w * 0.45, 14.0));
                        painter.rect_filled(b2, CornerRadius::same(7), p.raised);
                        let bar = egui::Rect::from_min_size(egui::pos2(side.right() + 8.0, pic.bottom() - 16.0), egui::vec2(pic.right() - side.right() - 18.0, 8.0));
                        painter.rect_filled(bar, CornerRadius::same(4), p.panel);
                        painter.rect_stroke(bar, CornerRadius::same(4), Stroke::new(1.0, p.accent2.gamma_multiply(0.8)), egui::StrokeKind::Inside);
                        painter.rect_stroke(rect, CornerRadius::same(10), Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { theme::accent() } else if resp.hovered() { Color32::from_white_alpha(70) } else { Color32::from_white_alpha(24) }), egui::StrokeKind::Inside);
                        painter.circle_filled(egui::pos2(rect.left() + 12.0, rect.bottom() - 24.0), 5.0, p.accent);
                        painter.text(egui::pos2(rect.left() + 22.0, rect.bottom() - 24.0), egui::Align2::LEFT_CENTER, *name, egui::FontId::proportional(13.5), theme::text());
                        if sel {
                            painter.text(egui::pos2(rect.right() - 10.0, rect.bottom() - 24.0), egui::Align2::RIGHT_CENTER, "\u{2713}", egui::FontId::proportional(14.0), theme::accent());
                        }
                        if resp.clicked() && !sel {
                            theme::apply(ui.ctx(), id);
                            save(&mut self.actions, "theme", (*id).into());
                        }
                    }
                });
                ui.add_space(6.0);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Your messages").size(12.0).color(theme::muted()));
            let layout = st["message_layout"].as_str().unwrap_or("violet").to_string();
            ui.horizontal_wrapped(|ui| {
                for (id, name) in MESSAGE_STYLES {
                    let (fill, ink) = message_colors(id);
                    let sel = layout == *id;
                    let b = egui::Button::new(RichText::new(*name).color(ink).size(13.0))
                        .fill(fill)
                        .stroke(Stroke::new(if sel { 2.0 } else { 0.0 }, theme::accent()))
                        .corner_radius(CornerRadius::same(14))
                        .min_size(egui::vec2(0.0, 30.0));
                    if ui.add(b).clicked() && !sel {
                        save(&mut self.actions, "message_layout", (*id).into());
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Edge lights").size(12.0).color(theme::muted()));
            egui::Grid::new("edge-lights").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                for (key, label, default) in [("studio_composer_style", "Message box", "comet"), ("studio_sidebar_style", "Sidebar", "comet"), ("studio_speed_style", "Speed line", "silk")] {
                    ui.label(label);
                    let now = st[key].as_str().unwrap_or(default).to_string();
                    ui.horizontal(|ui| {
                        for (v, name, tip) in [("comet", "Comet", "A bright head running round the edge"), ("dashes", "Dashes", "Short lights marching along the edge"), ("silk", "Silk", "A soft, wide sheen")] {
                            if ui.selectable_label(now == v, name).on_hover_text(tip).clicked() && now != v {
                                save(&mut self.actions, key, v.into());
                            }
                        }
                    });
                    ui.end_row();
                }
                ui.label("Pointer shine");
                let mut v = st["studio_pointer"].as_f64().unwrap_or(78.0) as f32;
                let r = ui.add(egui::Slider::new(&mut v, 0.0..=100.0).suffix("%").step_by(1.0));
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    save(&mut self.actions, "studio_pointer", (v.round() as i64).into());
                }
                ui.end_row();
            });
        });
    }

    fn settings_engine(&mut self, ui: &mut egui::Ui) {
        let models = self.state["models"].as_array().cloned().unwrap_or_default();
        let locals: Vec<Value> = models.iter().filter(|m| sv(m, "id").starts_with("local:")).cloned().collect();
        if self.adv_profile.is_empty() {
            self.adv_profile = sv(&self.state, "active_local").to_string();
            self.adv_preset = sv(&self.state, "active_preset").to_string();
        }
        card(theme::panel()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Local engine").family(theme::bold()).size(16.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Unload").clicked() {
                        self.actions.push(Action::UnloadModel);
                    }
                    if ui.button("Load now").clicked() {
                        self.actions.push(Action::LoadModel);
                    }
                });
            });
            ui.label(RichText::new("Basalt options of one memory preset. A backup is saved before each change.").color(theme::muted()).size(12.5));
            ui.add_space(6.0);
            let mut changed = false;
            ui.horizontal(|ui| {
                let mut id = format!("local:{}", self.adv_profile);
                let before = id.clone();
                model_combo(ui, "adv-model", &locals, &mut id);
                if id != before {
                    self.adv_profile = id.trim_start_matches("local:").to_string();
                    self.adv_preset.clear();
                    changed = true;
                }
                let presets = locals.iter().find(|m| sv(m, "id") == id).and_then(|m| m["presets"].as_array().cloned()).unwrap_or_default();
                if self.adv_preset.is_empty()
                    && let Some(p) = presets.first()
                {
                    self.adv_preset = sv(p, "id").to_string();
                }
                let b = self.adv_preset.clone();
                preset_combo(ui, "adv-preset", &presets, &mut self.adv_preset);
                changed |= b != self.adv_preset;
                if ui.button("Show options").clicked() {
                    changed = true;
                }
            });
            if changed {
                self.actions.push(Action::LoadAdvanced);
            }
            if let Some(opts) = self.adv["options"].as_object().cloned() {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{} · {}", sv(&self.adv, "label"), sv(&self.adv, "file"))).color(theme::accent()).size(12.5));
                egui::Grid::new("adv").num_columns(3).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                    for (k, o) in &opts {
                        ui.label(RichText::new(k).font(theme::mono(12.5)));
                        let cur = self.adv_edits.get(k).cloned().unwrap_or_else(|| o["value"].clone());
                        match sv(o, "kind") {
                            "bool" => {
                                let mut b = cur.as_bool().unwrap_or(false);
                                if ui.checkbox(&mut b, "").changed() {
                                    self.adv_edits.insert(k.clone(), b.into());
                                }
                            }
                            _ => {
                                let mut text = match &cur {
                                    Value::String(s) => s.clone(),
                                    v => v.to_string(),
                                };
                                if ui.add_sized([150.0, 26.0], egui::TextEdit::singleline(&mut text)).changed() {
                                    let v = if sv(o, "kind") == "int" { text.trim().parse::<i64>().map(Value::from).unwrap_or(Value::String(text)) } else { Value::String(text) };
                                    self.adv_edits.insert(k.clone(), v);
                                }
                            }
                        }
                        ui.label(RichText::new(sv(o, "help")).size(12.0).color(theme::muted()));
                        ui.end_row();
                    }
                    ui.label(RichText::new("max-output").font(theme::mono(12.5)));
                    let mut mo = self.adv_edits.get("max_output").cloned().unwrap_or_else(|| self.adv["max_output"].clone()).to_string().trim_matches('"').to_string();
                    if ui.add_sized([150.0, 26.0], egui::TextEdit::singleline(&mut mo)).changed() {
                        self.adv_edits.insert("max_output".into(), mo.trim().parse::<i64>().map(Value::from).unwrap_or(Value::Null));
                    }
                    ui.label(RichText::new("Longest single reply, in tokens").size(12.0).color(theme::muted()));
                    ui.end_row();
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let dirty = !self.adv_edits.is_empty();
                    if ui.add_enabled(dirty, egui::Button::new("Save")).clicked() {
                        self.actions.push(Action::SaveAdvanced { reload: false });
                    }
                    if ui.add_enabled(dirty, egui::Button::new("Save and reload the model")).clicked() {
                        self.actions.push(Action::SaveAdvanced { reload: true });
                    }
                });
            }
        });
    }

    fn settings_accounts(&mut self, ui: &mut egui::Ui) {
        let auth = self.state["auth"].clone();
        card(theme::panel()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Accounts").family(theme::bold()).size(16.0));
            ui.horizontal(|ui| {
                let signed = auth["loggedIn"].as_bool().unwrap_or(false);
                theme::dot(ui, if signed { theme::accent2() } else { theme::WARN });
                let plan = sv(&auth, "subscriptionType");
                ui.label(if signed { format!("Claude: signed in{}", if plan.is_empty() { String::new() } else { format!(" ({plan})") }) } else { "Claude: not signed in".into() });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(if signed { "Sign out" } else { "Sign in" }).clicked() {
                        self.actions.push(Action::Auth(if signed { "logout" } else { "login" }));
                    }
                });
            });
            let gpt: Vec<&str> = self.state["models"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).filter(|m| m.starts_with("chatgpt:")).collect();
            ui.horizontal(|ui| {
                theme::dot(ui, if gpt.is_empty() { theme::muted() } else { theme::accent2() });
                ui.label(if gpt.is_empty() { "ChatGPT: not signed in (sign in through Free Claude Code)".to_string() } else { format!("ChatGPT: {} models", gpt.len()) });
            });
        });
    }

    fn settings_about(&mut self, ui: &mut egui::Ui) {
        let frame_ms = self.frame_ms;
        card(theme::panel()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("About").family(theme::bold()).size(16.0));
            ui.label(format!("ALSAMI AI Code Studio {} (Rust, GPU-rendered with wgpu)", env!("CARGO_PKG_VERSION")));
            ui.label(RichText::new(format!("Engine: {} on {}  ·  draw time {:.2} ms", self.engine, self.net.base, frame_ms)).color(theme::muted()).size(12.5));
            if let Some(r) = &self.root {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(r.display().to_string()).font(theme::mono(12.0)).color(theme::muted()));
                    if ui.button("Open app data").clicked() {
                        let _ = std::process::Command::new("explorer").arg(r.join("app-data")).spawn();
                    }
                });
            }
            ui.label(RichText::new("Shortcuts: Enter send · Shift+Enter new line · Esc stop · Ctrl+N new chat · Ctrl+W close · Ctrl+S save .md · Ctrl+O attach · Ctrl+B sidebar · Ctrl+Shift+K unload model").size(12.0).color(theme::muted()));
        });
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        for (i, t) in self.toasts.iter().enumerate() {
            egui::Area::new(egui::Id::new(("toast", i)))
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-20.0, -20.0 - i as f32 * 54.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    card(if t.error { Color32::from_rgb(0x3A, 0x1D, 0x24) } else { theme::raised() })
                        .stroke(Stroke::new(1.0, if t.error { theme::DANGER } else { theme::accent() }.gamma_multiply(0.6)))
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.label(RichText::new(&t.text).size(13.0));
                        });
                });
        }
    }
}

fn run_pill(ui: &mut egui::Ui, actual: &Value, actions: &mut Vec<Action>) {
    let state = sv(actual, "state");
    let (color, word) = match state {
        "ready" => (theme::accent2(), "ready"),
        "loading" => (theme::WARN, "loading"),
        "paused" => (theme::PINK, "GPU lent"),
        "" => (theme::muted(), "checking"),
        _ => (theme::muted(), "not loaded"),
    };
    let label = sv(actual, "label");
    let tps = actual["tps"].as_f64().unwrap_or(0.0);
    let text = if label.is_empty() {
        format!("Local model {word}")
    } else if tps > 0.0 {
        format!("{} · {word} · {tps:.0} tok/s", short_label(label))
    } else {
        format!("{} · {word}", short_label(label))
    };
    let resp = egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::dot(ui, color);
                ui.label(RichText::new(text).size(12.5));
            });
        })
        .response
        .interact(egui::Sense::click());
    resp.context_menu(|ui| {
        if ui.button("Load the local model").clicked() {
            actions.push(Action::LoadModel);
            ui.close();
        }
        if ui.button("Unload (free GPU and RAM)").clicked() {
            actions.push(Action::UnloadModel);
            ui.close();
        }
    })
    .map(|_| ());
    let _ = resp.on_hover_text("Right-click: load or unload the local model");
}

fn short_label(l: &str) -> String {
    let l = l.replace("Qwen4 35B A3B ", "Qwen4 ");
    l.chars().take(36).collect()
}

fn model_combo(ui: &mut egui::Ui, id: &str, models: &[Value], model: &mut String) -> egui::Response {
    let label = models.iter().find(|m| sv(m, "id") == model.as_str()).map(|m| sv(m, "label").to_string()).unwrap_or_else(|| model.clone());
    egui::ComboBox::from_id_salt(id).selected_text(short_label(&label)).width(250.0).show_ui(ui, |ui| {
        let mut group = "";
        for m in models {
            let g = sv(m, "group");
            if g != group {
                group = g;
                ui.label(RichText::new(g).size(11.0).color(theme::muted()));
            }
            ui.selectable_value(model, sv(m, "id").to_string(), sv(m, "label"));
        }
    })
    .response
}

/// One chip for the model and its effort. Click: a panel above it with the models and an effort
/// slider. At the highest effort the chip's edge lights up with a moving glow.
fn model_chip(ui: &mut egui::Ui, id: &str, models: &[Value], model: &mut String, levels: &[String], effort: &mut String) {
    let label = models.iter().find(|m| sv(m, "id") == model.as_str()).map(|m| sv(m, "label").to_string()).unwrap_or_else(|| model.clone());
    let demo_max = std::env::var("STUDIO_CHIP_DEMO").as_deref() == Ok("max");
    let idx = if demo_max { levels.len().saturating_sub(1) } else { levels.iter().position(|l| l == effort).unwrap_or(levels.len().saturating_sub(1).min(2)) };
    let max = !levels.is_empty() && idx + 1 == levels.len();
    let open_id = egui::Id::new(("chip-open", id));
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id).unwrap_or_else(|| std::env::var("STUDIO_CHIP_DEMO").as_deref() == Ok("1")));
    // the chip: model name, then effort bars and the level
    let shown_effort = if demo_max { levels.last().cloned().unwrap_or_default() } else { effort.clone() };
    let text = format!("{}  \u{00B7}  {}", short_label(&label), if levels.is_empty() { "" } else { shown_effort.as_str() });
    let galley = ui.painter().layout_no_wrap(text, egui::FontId::proportional(12.5), theme::text());
    let bars_w = if levels.is_empty() { 0.0 } else { 6.0 * levels.len() as f32 + 6.0 };
    let size = egui::vec2(galley.size().x + bars_w + 34.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let resp = resp.on_hover_text("Model and effort");
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    let hot = resp.hovered() || open;
    p.rect_filled(rect.translate(egui::vec2(0.0, 2.0)), CornerRadius::same(15), Color32::from_black_alpha(70));
    p.rect_filled(rect, CornerRadius::same(15), if hot { Color32::from_rgb(0x26, 0x2B, 0x34) } else { Color32::from_rgb(0x1E, 0x22, 0x2A) });
    p.rect_stroke(rect, CornerRadius::same(15), Stroke::new(1.0, Color32::from_white_alpha(if hot { 50 } else { 28 })), egui::StrokeKind::Inside);
    if max {
        // the max-effort glow: a bright spot running round the edge, and a soft halo breathing
        let per = 2.0 * (rect.width() + rect.height());
        let at = |d: f32| -> egui::Pos2 {
            let d = d.rem_euclid(per);
            let (w, h) = (rect.width(), rect.height());
            if d < w { egui::pos2(rect.left() + d, rect.top()) }
            else if d < w + h { egui::pos2(rect.right(), rect.top() + d - w) }
            else if d < 2.0 * w + h { egui::pos2(rect.right() - (d - w - h), rect.bottom()) }
            else { egui::pos2(rect.left(), rect.bottom() - (d - 2.0 * w - h)) }
        };
        let warm = Color32::from_rgb(0xFF, 0x9F, 0x5A);
        let breathe = 0.5 + 0.5 * (t * 2.2).sin();
        p.rect_stroke(rect.expand(2.0), CornerRadius::same(17), Stroke::new(2.0, warm.gamma_multiply(0.18 + 0.22 * breathe)), egui::StrokeKind::Outside);
        let head = (t * 140.0) % per;
        for k in 0..30 {
            let f = 1.0 - k as f32 / 30.0;
            p.circle_filled(at(head - k as f32 * 3.0), 1.8 * f + 0.3, warm.gamma_multiply(0.9 * f));
        }
        ui.ctx().request_repaint();
    }
    let x0 = rect.left() + 12.0;
    p.galley(egui::pos2(x0, rect.center().y - galley.size().y / 2.0), galley.clone(), theme::text());
    // effort bars
    let bx = x0 + galley.size().x + 8.0;
    for i in 0..levels.len() {
        let hgt = 5.0 + 2.0 * i as f32;
        let r = egui::Rect::from_min_size(egui::pos2(bx + i as f32 * 6.0, rect.center().y + 6.0 - hgt), egui::vec2(3.5, hgt));
        let lit = i <= idx;
        let c = if lit { if max { Color32::from_rgb(0xFF, 0x9F, 0x5A) } else { theme::accent() } } else { Color32::from_white_alpha(40) };
        p.rect_filled(r, CornerRadius::same(1), c);
    }
    // caret
    let cx = rect.right() - 12.0;
    let cy = rect.center().y;
    p.add(egui::Shape::convex_polygon(vec![egui::pos2(cx - 3.5, cy - 1.5), egui::pos2(cx + 3.5, cy - 1.5), egui::pos2(cx, cy + 2.5)], theme::muted(), Stroke::NONE));
    if resp.clicked() {
        open = !open;
    }
    if open {
        let w = 300.0;
        let area = egui::Area::new(egui::Id::new(("chip-panel", id)))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(egui::pos2(rect.left(), rect.top() - 6.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(0x17, 0x1A, 0x21))
                    .stroke(Stroke::new(1.0, Color32::from_white_alpha(36)))
                    .corner_radius(CornerRadius::same(14))
                    .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(140) })
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(w);
                        ui.label(RichText::new("Model").size(11.5).color(theme::muted()));
                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                            let mut group = "";
                            for m in models {
                                let g = sv(m, "group");
                                if g != group {
                                    group = g;
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(g).size(11.0).color(theme::muted()));
                                }
                                let sel = sv(m, "id") == model.as_str();
                                let r = ui.add(egui::Button::selectable(sel, RichText::new(sv(m, "label")).size(13.0)).min_size(egui::vec2(0.0, 26.0)));
                                if r.clicked() {
                                    *model = sv(m, "id").to_string();
                                }
                            }
                            });
                        });
                        if !levels.is_empty() {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Effort").size(11.5).color(theme::muted()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let c = if max { Color32::from_rgb(0xFF, 0x9F, 0x5A) } else { theme::accent() };
                                    ui.label(RichText::new(effort.as_str()).size(13.0).color(c).strong());
                                });
                            });
                            let mut v = idx as f32;
                            let n = (levels.len() - 1) as f32;
                            ui.spacing_mut().slider_width = w - 8.0;
                            let s = ui.add(egui::Slider::new(&mut v, 0.0..=n).step_by(1.0).show_value(false));
                            let ni = v.round() as usize;
                            if s.changed() && ni < levels.len() {
                                *effort = levels[ni].clone();
                            }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Quicker").size(11.0).color(theme::muted()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new("Thinks harder").size(11.0).color(theme::muted()));
                                });
                            });
                        }
                    });
            });
        // a click anywhere else closes it
        let clicked_out = ui.input(|i| i.pointer.any_click())
            && !resp.clicked()
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|q| !area.response.rect.contains(q));
        if clicked_out || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
}

fn preset_combo(ui: &mut egui::Ui, id: &str, presets: &[Value], preset: &mut String) -> egui::Response {
    let label = presets.iter().find(|p| sv(p, "id") == preset.as_str()).map(|p| sv(p, "label").to_string()).unwrap_or_else(|| preset.clone());
    egui::ComboBox::from_id_salt(id).selected_text(label).width(190.0).show_ui(ui, |ui| {
        for p in presets {
            let r = ui.selectable_value(preset, sv(p, "id").to_string(), sv(p, "label"));
            let d = sv(p, "detail");
            if !d.is_empty() {
                r.on_hover_text(d);
            }
        }
    })
    .response
}

#[allow(clippy::too_many_arguments)]
fn composer(ui: &mut egui::Ui, tab: &mut Tab, models: &[Value], modes: &[Value], efforts_by: &Value, dictating: Option<u64>, lights: &fx::Lights, actions: &mut Vec<Action>) {
    let local = tab.local;
    // The speed line runs across the whole lane, past the composer's side margins.
    let top = ui.cursor().top();
    let lane = ui.max_rect();
    let line = egui::Rect::from_min_max(egui::pos2(lane.left() - 24.0, top), egui::pos2(lane.right() + 24.0, top + 10.0));
    fx::rim(ui.painter(), line, true, &lights.speed_line());
    ui.add_space(10.0);
    // Questions, permission prompts and plans waiting for the user.
    let mut answer = None;
    for (i, ask) in tab.asks.iter_mut().enumerate() {
        ask_card(ui, ask, i, &mut answer);
        ui.add_space(6.0);
    }
    if let Some((idx, allow, scope)) = answer {
        actions.push(Action::Answer { tab: local, idx, allow, scope });
    }
    // Activity line
    if tab.busy {
        ui.horizontal(|ui| {
            fx::morph_dots(ui, 22.0);
            let secs = tab.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
            let phase = if tab.phase.is_empty() { "Working" } else { &tab.phase };
            ui.label(RichText::new(format!("{phase}\u{2026}  {}:{:02}", secs / 60, secs % 60)).size(12.5).color(theme::accent2()));
            if tab.live.tps > 0.0 {
                ui.label(RichText::new(format!("{:.0} tok/s · {} tokens", tab.live.tps, tab.live.output)).size(12.5).color(theme::muted()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new(theme::icon(if tab.paused { ic::PLAY } else { ic::PAUSE }, 12.0))).on_hover_text(if tab.paused { "Resume" } else { "Pause everything this chat runs" }).clicked() {
                    actions.push(Action::Pause(local, !tab.paused));
                }
                if let Some((text, color)) = &lights.caption {
                    ui.label(RichText::new(text).size(13.0).family(theme::bold()).color(*color));
                }
            });
        });
    } else if !tab.status.is_empty() || lights.caption.is_some() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&tab.status).size(12.0).color(theme::muted()));
            if let Some((text, color)) = &lights.caption {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(text).size(13.0).family(theme::bold()).color(*color));
                });
            }
        });
    }
    if let Some(s) = tab.suggestion.clone() {
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new(format!("\u{1F4A1} {s}   Tab \u{21E5}")).size(12.5)).corner_radius(CornerRadius::same(12))).clicked() {
                tab.draft = s.clone();
                tab.suggestion = None;
            }
        });
    }
    // Glass: a cool-to-neutral gradient, a hairline edge, and the signal rim on top.
    let glass = ui.painter().add(egui::Shape::Noop);
    let frame = egui::Frame::new()
        .stroke(Stroke::new(1.0, fx::rgb(0x424852)))
        .corner_radius(CornerRadius::same(18))
        .inner_margin(Margin::symmetric(14, 11));
    let boxed = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !tab.files.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let mut remove = None;
                for (i, f) in tab.files.iter().enumerate() {
                    let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    if let Some(tex) = theme::thumb(ui.ctx(), f) {
                        let s = tex.size_vec2();
                        let k = 56.0 / s.y.max(1.0);
                        let resp = ui.add(egui::Image::new(&tex).fit_to_exact_size(s * k).corner_radius(CornerRadius::same(8)).sense(egui::Sense::click()));
                        if resp.hovered() {
                            ui.painter().text(resp.rect.right_top() + egui::vec2(-8.0, 8.0), egui::Align2::CENTER_CENTER, "\u{2715}", egui::FontId::proportional(13.0), Color32::WHITE);
                        }
                        if resp.on_hover_text(format!("{f}\nClick to remove")).clicked() {
                            remove = Some(i);
                        }
                        continue;
                    }
                    if ui.add(egui::Button::new(RichText::new(format!("\u{1F4CE} {name}  \u{2715}")).size(12.0)).corner_radius(CornerRadius::same(10))).on_hover_text(f).clicked() {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    tab.files.remove(i);
                }
            });
        }
        let inner_w = ui.available_width();
        let id = egui::Id::new(("composer", local));
        let hint = if tab.busy && tab.is_local() { "Add to the running task (it continues)\u{2026}" } else { "Message ALSAMI AI\u{2026}" };
        let edit = egui::TextEdit::multiline(&mut tab.draft)
            .id(id)
            .hint_text(hint)
            .desired_rows(2)
            .desired_width(inner_w)
            .frame(egui::Frame::NONE)
            .font(egui::FontId::proportional(15.0))
            .return_key(Some(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)));
        let out = egui::ScrollArea::vertical().id_salt(("draft", local)).max_height(220.0).max_width(inner_w).auto_shrink([false, true]).show(ui, |ui| edit.show(ui)).inner;
        let focused = out.response.has_focus();
        if focused && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
            actions.push(Action::Send(local));
        }
        if focused && tab.draft.is_empty() && tab.suggestion.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
            tab.draft = tab.suggestion.take().unwrap_or_default();
        }
        if !ui.ctx().memory(|m| m.focused().is_some()) && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_)))) {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        ui.add_space(4.0);
        // Send and Stop keep their place on the right; the pickers wrap onto a second line when narrow.
        ui.horizontal_wrapped(|ui| {
            // Pickers sit on raised keys; plain icon buttons stay flat until hovered.
            let w = &mut ui.visuals_mut().widgets;
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_stroke = Stroke::NONE;
            for s in [&mut w.hovered, &mut w.active, &mut w.open, &mut w.inactive] {
                s.corner_radius = CornerRadius::same(8);
            }
            if theme::icon_button(ui, ic::ATTACH, "Attach files (Ctrl+O), drop files or pictures on the window, or paste them (Ctrl+V)").clicked() {
                actions.push(Action::Attach(local));
            }
            let live = dictating == Some(local);
            let mic = egui::Button::new(theme::icon(ic::MIC, 15.0).color(if live { theme::DANGER } else { theme::text() }))
                .fill(if live { theme::DANGER.gamma_multiply(0.2) } else { Color32::TRANSPARENT })
                .frame_when_inactive(live);
            if ui.add(mic).on_hover_text(if live { "Stop dictation" } else { "Dictate with the microphone (live Whisper)" }).clicked() {
                actions.push(Action::Dictate(local));
            }
            // Model, memory preset, effort, permissions, folder
            let mut model = tab.model();
            let before = model.clone();
            let prov0 = if model.starts_with("local:") { "local" } else if model.starts_with("chatgpt:") { "chatgpt" } else { "claude" };
            let levels0: Vec<String> = efforts_by[prov0].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(str::to_string)).collect();
            let mut e = tab.opts.get("effort").and_then(Value::as_str).unwrap_or("high").to_string();
            let e_before = e.clone();
            model_chip(ui, &format!("chip{local}"), models, &mut model, &levels0, &mut e);
            let mut fields = Map::new();
            if e != e_before {
                fields.insert("effort".into(), e.clone().into());
            }
            if model != before {
                fields.insert("model".into(), model.clone().into());
            }
            let presets = models.iter().find(|m| sv(m, "id") == model).and_then(|m| m["presets"].as_array().cloned()).unwrap_or_default();
            if !presets.is_empty() {
                let mut p = tab.opts.get("preset").and_then(Value::as_str).unwrap_or_default().to_string();
                let b = p.clone();
                key(ui, |ui| preset_combo(ui, &format!("p{local}"), &presets, &mut p));
                if p != b {
                    fields.insert("preset".into(), p.into());
                }
            }
            if model.starts_with("local:") {
                let mut m = tab.opts.get("mode").and_then(Value::as_str).unwrap_or("default").to_string();
                let b = m.clone();
                let label = modes.iter().find(|x| sv(x, "id") == m).map(|x| sv(x, "label").to_string()).unwrap_or_else(|| m.clone());
                key(ui, |ui| {
                    egui::ComboBox::from_id_salt(format!("mode{local}"))
                        .selected_text(label)
                        .width(160.0)
                        .show_ui(ui, |ui| {
                            for x in modes {
                                ui.selectable_value(&mut m, sv(x, "id").to_string(), sv(x, "label"));
                            }
                        })
                        .response
                });
                if m != b {
                    fields.insert("mode".into(), m.into());
                }
            }
            if !fields.is_empty() {
                actions.push(Action::ChangeOpts { tab: local, fields });
            }
            let cwd = tab.opts.get("cwd").and_then(Value::as_str).unwrap_or_default();
            let folder = std::path::Path::new(cwd).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "folder".into());
            let folder_btn = egui::Button::new(RichText::new(format!("{}  {}", ic::FOLDER, folder.chars().take(22).collect::<String>())).family(theme::icons()).size(12.5));
            if key(ui, |ui| ui.add(folder_btn)).on_hover_text(cwd).clicked() {
                actions.push(Action::PickFolder(local));
            }
            let need = if tab.busy { 92.0 } else { 48.0 };
            let left = ui.available_size_before_wrap().x;
            if left > need {
                ui.add_space(left - need);
            }
            let send = egui::Button::new(theme::icon(ic::SEND, 14.0).color(Color32::from_rgb(0x06, 0x1A, 0x24))).fill(theme::accent()).min_size(egui::vec2(36.0, 30.0));
            if ui.add(send).on_hover_text("Send (Enter)").clicked() {
                actions.push(Action::Send(local));
            }
            if tab.busy {
                let stop = egui::Button::new(theme::icon(ic::STOP, 14.0).color(Color32::WHITE)).fill(theme::DANGER.gamma_multiply(0.85)).min_size(egui::vec2(36.0, 30.0));
                if ui.add(stop).on_hover_text("Stop this task (Esc)").clicked() {
                    actions.push(Action::Stop(local));
                }
            }
        });
    });
    ui.painter().set(glass, fx::gradient_rect(ui.ctx(), boxed.response.rect, 18.0, egui::vec2(0.8, 1.0), fx::rgb(0x1A262C), fx::rgb(0x1D1E24)));
    fx::rim(ui.painter(), boxed.response.rect, false, &lights.composer());
}

/// A control on a raised key: drop shadow, lit top and cool edge, as the WPF chips.
fn key(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    let slot = ui.painter().add(egui::Shape::Noop);
    let r = add(ui);
    ui.painter().set(slot, fx::raised(ui.ctx(), r.rect, 8.0, theme::panel()));
    r
}

fn ask_card(ui: &mut egui::Ui, ask: &mut crate::chat::Ask, idx: usize, answer: &mut Option<(usize, bool, &'static str)>) {
    card(Color32::from_rgb(0x22, 0x25, 0x31)).stroke(Stroke::new(1.0, theme::WARN.gamma_multiply(0.6))).show(ui, |ui| {
        ui.set_width(ui.available_width());
        match ask.tool.as_str() {
            "AskUserQuestion" => {
                let qs = ask.input["questions"].as_array().cloned().unwrap_or_default();
                for q in &qs {
                    let question = sv(q, "question").to_string();
                    ui.label(RichText::new(&question).family(theme::bold()).size(14.5));
                    ui.horizontal_wrapped(|ui| {
                        for o in q["options"].as_array().into_iter().flatten() {
                            let label = sv(o, "label").to_string();
                            let chosen = ask.answers.get(&question).and_then(Value::as_str) == Some(label.as_str());
                            let r = ui.add(egui::Button::new(&label).selected(chosen));
                            let d = sv(o, "description");
                            let r = if d.is_empty() { r } else { r.on_hover_text(d) };
                            if r.clicked() {
                                ask.answers.insert(question.clone(), label.clone().into());
                            }
                        }
                    });
                }
                ui.horizontal(|ui| {
                    let ready = ask.answers.len() >= qs.len();
                    if ui.add_enabled(ready, egui::Button::new("Send answers").fill(theme::accent().gamma_multiply(0.35))).clicked() {
                        *answer = Some((idx, true, "once"));
                    }
                    if ui.button("Skip").clicked() {
                        *answer = Some((idx, false, "once"));
                    }
                });
            }
            "ExitPlanMode" => {
                ui.label(RichText::new("Plan ready for your approval").family(theme::bold()).size(14.5).color(theme::WARN));
                let plan = sv(&ask.input, "plan");
                egui::ScrollArea::vertical().id_salt(("plan", idx)).max_height(260.0).show(ui, |ui| md::render(ui, &md::parse(plan)));
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new("Approve and build").fill(theme::accent().gamma_multiply(0.35))).clicked() {
                        *answer = Some((idx, true, "once"));
                    }
                    if ui.button("Keep planning").clicked() {
                        *answer = Some((idx, false, "once"));
                    }
                });
            }
            tool => {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(ic::WARN, 15.0).color(theme::WARN));
                    ui.label(RichText::new(format!("Allow {tool}?")).family(theme::bold()).size(14.5));
                });
                let summary = crate::chat::tool_summary(tool, &ask.input);
                if !summary.is_empty() {
                    ui.label(RichText::new(summary).font(theme::mono(12.5)).color(theme::CODE_INK));
                }
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new("Allow once").fill(theme::accent().gamma_multiply(0.35))).clicked() {
                        *answer = Some((idx, true, "once"));
                    }
                    if ui.button("Allow for this chat").clicked() {
                        *answer = Some((idx, true, "session"));
                    }
                    if ui.button("Always allow").clicked() {
                        *answer = Some((idx, true, "always"));
                    }
                    if ui.button("Deny").clicked() {
                        *answer = Some((idx, false, "once"));
                    }
                });
            }
        }
    });
}

fn side_panel(ui: &mut egui::Ui, tab: &mut Tab, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Side answer").family(theme::bold()).size(15.0).color(theme::PINK));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(ui, ic::CLOSE, "Close").clicked() {
                tab.side.open = false;
            }
        });
    });
    ui.label(RichText::new("Ask about this chat without interrupting it.").size(12.0).color(theme::muted()));
    ui.add_space(6.0);
    let input_h = 96.0;
    egui::ScrollArea::vertical().id_salt(("side", tab.local)).stick_to_bottom(true).max_height(ui.available_height() - input_h).auto_shrink([false, false]).show(ui, |ui| {
        for (mine, text) in &tab.side.items {
            if *mine {
                card(theme::user_bubble()).show(ui, |ui| {
                    ui.label(text);
                });
            } else {
                md::render(ui, &md::parse(text));
            }
            ui.add_space(6.0);
        }
        if tab.side.waiting {
            ui.label(RichText::new("Thinking\u{2026}").color(theme::accent2()));
        }
    });
    let id = egui::Id::new(("side-input", tab.local));
    let r = ui.add(egui::TextEdit::multiline(&mut tab.side.draft).id(id).hint_text("Side question\u{2026}").desired_rows(2).desired_width(f32::INFINITY)
        .return_key(Some(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))));
    if (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift)) || ui.button("Ask").clicked() {
        actions.push(Action::SideAsk(tab.local));
    }
}

/// A rounded message with a small tail, as the WPF `MessageSkin` paints the twin layout:
/// the tail sits bottom-right on your messages and bottom-left on replies.
fn bubble<R>(ui: &mut egui::Ui, fill: Color32, outgoing: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let slot = ui.painter().add(egui::Shape::Noop);
    let out = egui::Frame::new().inner_margin(Margin::symmetric(20, 12)).show(ui, add);
    let r = out.response.rect;
    let mut shapes = vec![egui::Shape::rect_filled(r, CornerRadius::same(23), fill)];
    // The tail: a short wedge that curves out past the corner.
    let (w, h) = (r.width(), r.height());
    if w > 40.0 && h > 26.0 {
        let mut pts = vec![egui::pos2(w - 24.0, h), egui::pos2(w - 18.0, h - 24.0), egui::pos2(w, h - 24.0)];
        for k in 1..=8 {
            let t = k as f32 / 8.0;
            let (a, c, b) = (egui::vec2(w, h - 24.0), egui::vec2(w, h - 3.0), egui::vec2(w + 9.0, h));
            let p = a * (1.0 - t) * (1.0 - t) + c * 2.0 * t * (1.0 - t) + b * t * t;
            pts.push(p.to_pos2());
        }
        let place = |p: egui::Pos2| if outgoing { r.min + p.to_vec2() } else { egui::pos2(r.max.x - p.x, r.min.y + p.y) };
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(place(egui::pos2(w - 12.0, h - 8.0)), fill);
        for p in &pts {
            mesh.colored_vertex(place(*p), fill);
        }
        let n = pts.len() as u32;
        for i in 1..=n {
            let j = if i == n { 1 } else { i + 1 };
            mesh.add_triangle(0, i, j);
        }
        shapes.push(egui::Shape::mesh(mesh));
    }
    ui.painter().set(slot, egui::Shape::Vec(shapes));
    out.inner
}

/// The message styles to choose from: (id, name, your bubble, its text).
pub const MESSAGE_STYLES: &[(&str, &str)] = &[("violet", "Soft violet"), ("amber", "Amber mark"), ("teal", "Teal fade"), ("twin", "Twin bubbles"), ("theme", "Theme colour")];

fn message_colors(layout: &str) -> (Color32, Color32) {
    match layout {
        "twin" => (fx::rgb(0xFFAF9C), fx::rgb(0x381818)),
        "amber" => (fx::rgb(0x3A2C17), fx::rgb(0xFFE2B0)),
        "teal" => (fx::rgb(0x123532), fx::rgb(0xCFFFF5)),
        "violet" => (fx::rgb(0x2E2752), fx::rgb(0xF1EDFF)),
        _ => (theme::user_bubble(), theme::text()),
    }
}

fn conversation(ui: &mut egui::Ui, tab: &mut Tab, layout: &str, _actions: &mut Vec<Action>) {
    let twin = layout == "twin";
    if tab.items.is_empty() {
        ui.add_space(80.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("What should we build?").family(theme::bold()).size(28.0));
            ui.add_space(6.0);
            let model = tab.model();
            ui.label(RichText::new(format!("{} \u{00B7} {}", model.trim_start_matches("local:"), tab.opts.get("cwd").and_then(Value::as_str).unwrap_or_default())).color(theme::muted()));
        });
        return;
    }
    let n = tab.items.len();
    for (i, item) in tab.items.iter_mut().enumerate() {
        match item {
            Item::User { text, files } => {
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.add_space(9.0);
                    let (fill, ink) = message_colors(layout);
                    let _ = twin;
                    let max = ui.available_width() * 0.8;
                    bubble(ui, fill, true, |ui| {
                        ui.set_max_width(max);
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(RichText::new(text.as_str()).size(16.0).family(theme::bold()).color(ink)).wrap());
                            for f in files.iter() {
                                if let Some(tex) = theme::thumb(ui.ctx(), f) {
                                    let s = tex.size_vec2();
                                    let k = (140.0 / s.y.max(1.0)).min(1.0);
                                    ui.add(egui::Image::new(&tex).fit_to_exact_size(s * k).corner_radius(CornerRadius::same(10))).on_hover_text(f.as_str());
                                    continue;
                                }
                                ui.label(RichText::new(format!("\u{1F4CE} {f}")).size(12.0).color(ink.gamma_multiply(0.8)));
                            }
                        });
                    });
                });
                ui.add_space(12.0);
            }
            Item::Assistant { text, thinking, cache, model } => {
                if !thinking.trim().is_empty() {
                    egui::CollapsingHeader::new(RichText::new(format!("{}  Thinking", ic::BRAIN)).family(theme::icons()).size(12.5).color(theme::VIOLET))
                        .id_salt(("think", i))
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.label(RichText::new(thinking.as_str()).size(13.0).color(theme::muted()).italics());
                        });
                }
                if !text.trim().is_empty() {
                    let fresh = cache.as_ref().is_none_or(|c| c.len != text.len());
                    if fresh {
                        *cache = Some(crate::chat::Rendered { len: text.len(), blocks: md::parse(text) });
                    }
                    if let Some(c) = cache {
                        ui.horizontal_top(|ui| {
                            ui.add_space(9.0);
                            let w = ui.available_width() - 9.0;
                            bubble(ui, fx::rgb(0x303443), false, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(w - 40.0);
                                    md::render(ui, &c.blocks);
                                });
                            });
                        });
                    }
                    let resp = ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(theme::icon(ic::COPY, 11.0).color(theme::muted())).frame_when_inactive(false)).on_hover_text("Copy reply").clicked() {
                            ui.ctx().copy_text(text.clone());
                        }
                        if let Some(m) = model.as_deref() {
                            ui.label(RichText::new(m.trim_start_matches("openai/")).size(11.0).color(theme::muted()));
                        }
                    });
                    let _ = resp;
                }
                ui.add_space(8.0);
            }
            Item::Tool { name, input, result, error, agent, .. } => {
                let running = result.is_none() && tab.busy && i + 3 >= n;
                let color = if *error { theme::DANGER } else if running { theme::accent2() } else { theme::accent() };
                let head = format!("{}  {}{}", if *error { ic::WARN } else if running { ic::SPARK } else { ic::CHECK }, if *agent { "agent · " } else { "" }, name);
                egui::Frame::new()
                    .fill(Color32::from_rgb(0x18, 0x1B, 0x22))
                    .stroke(Stroke::new(1.0, color.gamma_multiply(0.25)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if running {
                            // the running mark sits at the right end of the header row
                            let r = ui.max_rect();
                            fx::paint_morph_dots(ui.painter(), egui::pos2(r.right() - 9.0, r.top() + 10.0), 8.0, ui.input(|i| i.time) as f32);
                            ui.ctx().request_repaint();
                        }
                        egui::CollapsingHeader::new(RichText::new(head).family(theme::icons()).size(12.5).color(color))
                            .id_salt(("tool", i))
                            .default_open(false)
                            .show(ui, |ui| {
                                if !input.is_empty() {
                                    ui.label(RichText::new(input.as_str()).font(theme::mono(12.0)).color(theme::CODE_INK));
                                }
                                if let Some(r) = result.as_deref() {
                                    ui.separator();
                                    egui::ScrollArea::vertical().id_salt(("tr", i)).max_height(220.0).show(ui, |ui| {
                                        ui.label(RichText::new(r).font(theme::mono(11.5)).color(if *error { theme::DANGER } else { theme::muted() }));
                                    });
                                }
                            });
                        if !input.is_empty() {
                            ui.add(egui::Label::new(RichText::new(input.as_str()).font(theme::mono(11.5)).color(theme::muted())).truncate());
                        }
                    });
                ui.add_space(4.0);
            }
            Item::Note { kind, text } => {
                let (color, glyph) = match kind {
                    NoteKind::Error => (theme::DANGER, ic::WARN),
                    NoteKind::Stopped => (theme::WARN, ic::STOP),
                    NoteKind::Translation => (theme::VIOLET, ic::BRAIN),
                    NoteKind::Info => (theme::muted(), ic::INFO),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::icon(glyph, 12.0).color(color));
                    let prefix = if *kind == NoteKind::Translation { "Understood as: " } else { "" };
                    ui.label(RichText::new(format!("{prefix}{text}")).size(12.5).color(color));
                });
                ui.add_space(4.0);
            }
            Item::Media { path } => {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(ic::FOLDER, 12.0).color(theme::accent()));
                    if ui.link(path.as_str()).clicked() {
                        let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
                    }
                });
            }
            Item::Done { secs, tps, out_tokens, cost, subtype } => {
                let mut parts = vec![format!("{:.1} s", secs)];
                if *out_tokens > 0 {
                    parts.push(format!("{out_tokens} tokens"));
                }
                if let Some(t) = tps {
                    parts.push(format!("{t:.0} tok/s"));
                }
                if let Some(c) = cost
                    && *c > 0.0
                {
                    parts.push(format!("${c:.3}"));
                }
                if !subtype.is_empty() && subtype != "success" {
                    parts.push(subtype.clone());
                }
                ui.label(RichText::new(parts.join("  \u{00B7}  ")).size(11.5).color(theme::muted()));
                ui.add_space(12.0);
            }
        }
    }
}
