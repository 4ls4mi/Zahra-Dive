//! The Settings page: models, appearance, engine, accounts, about.
#![allow(unused_imports)]

use crate::chat::{Item, NoteKind, Tab};
use crate::theme::{self, ic};
use crate::{Action, Page, Studio, fx, md};
use crate::ui::*;
use crate::composer::*;
use crate::chat_view::*;
use crate::sidebar::*;
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use serde_json::{Map, Value};

impl Studio {
    pub(crate) fn settings_page(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin::symmetric(32, 20)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Settings & account").family(theme::bold()).size(24.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let id = egui::Id::new("settings-search");
                        let mut q = ui.ctx().data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| std::env::var("STUDIO_SETTINGS_FIND").unwrap_or_default());
                        ui.add(egui::TextEdit::singleline(&mut q).hint_text("\u{1F50D} Search settings").desired_width(260.0));
                        ui.ctx().data_mut(|d| d.insert_temp(id, q));
                    });
                });
                let q = ui.ctx().data(|d| d.get_temp::<String>(egui::Id::new("settings-search"))).unwrap_or_default();
                let show = |words: &str| crate::settings_more::matches(&q, words);
                let mut any = false;
                let mut gap = |ui: &mut egui::Ui| ui.add_space(12.0);
                ui.add_space(12.0);
                if show("appearance background backdrop wallpaper look theme cream lens flow message style bubbles edge lights pointer shine colour color") {
                    self.settings_appearance(ui);
                    gap(ui);
                    any = true;
                }
                if show("models defaults model effort speed tokens preset memory translate sounds sound volume feedback notifications zahra tray brain folder skills agents commands plugin raw") {
                    self.settings_models(ui);
                    gap(ui);
                    any = true;
                }
                if show("cloud workspace this pc chat only remote ssh host tools") {
                    self.settings_workspace(ui);
                    gap(ui);
                    any = true;
                }
                if show("ai behaviour behavior permissions browser chrome web side questions working folder concise replies brief short thinking answers headless hidden test browser screenshots clips") {
                    self.settings_behaviour(ui);
                    gap(ui);
                    any = true;
                }
                if show("voice dictation mic microphone speech whisper arabic english languages model recognition recogniser recognizer microsoft online windows typing device level test") {
                    self.settings_voice(ui);
                    gap(ui);
                    any = true;
                }
                if show("engine local model gpu memory context basalt output backup reload") {
                    self.settings_engine(ui);
                    gap(ui);
                    any = true;
                }
                if show("accounts sign in claude chatgpt plan login") {
                    self.settings_accounts(ui);
                    gap(ui);
                    any = true;
                }
                if show("keyboard shortcuts keys ctrl commands") {
                    self.settings_shortcuts(ui);
                    gap(ui);
                    any = true;
                }
                if show("about version updates app data") {
                    self.settings_about(ui);
                    any = true;
                }
                if !any {
                    ui.label(RichText::new("Nothing matches. Try another word.").color(theme::muted()));
                }
            });
        });
    }

    pub(crate) fn settings_models(&mut self, ui: &mut egui::Ui) {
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
                // the default effort, on the same liquid slider as the message box
                let prov = if model.starts_with("local:") { "local" } else if model.starts_with("chatgpt:") { "chatgpt" } else { "claude" };
                let levels: Vec<String> = self.state["efforts_by"][prov].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(str::to_string)).collect();
                if !levels.is_empty() {
                    let eff = sv(&st, "effort").to_string();
                    let idx = levels.iter().position(|l| *l == eff).unwrap_or(levels.len().saturating_sub(1).min(2));
                    ui.label("Effort");
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let c = crate::liquid::colors(idx, levels.len()).1;
                            ui.label(RichText::new(levels[idx].as_str()).size(13.0).color(c).strong());
                        });
                        if let Some(ni) = crate::liquid::slider(ui, egui::Id::new("def-effort-liquid"), idx, &levels, 320.0) {
                            let mut f = Map::new();
                            f.insert("effort".into(), levels[ni].clone().into());
                            self.actions.push(Action::SaveSettings(f));
                        }
                    });
                    ui.end_row();
                }
                // how fast the open chat ran: live while it writes, else its last reply
                if let Some(tab) = self.tabs.get(self.current) {
                    let sp = crate::composer::Speed::of(tab);
                    ui.label("Speed");
                    if sp.tps > 0.0 {
                        ui.label(RichText::new(format!("{:.0} tok/s \u{00B7} {} tokens{}", sp.tps, sp.tokens, if sp.live { " \u{00B7} live" } else { " \u{00B7} last reply" })).color(fx::speed_color(sp.tps)));
                    } else {
                        ui.label(RichText::new("shows after the open chat's first reply").color(theme::muted()));
                    }
                    ui.end_row();
                }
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
                // only the classic engine translates: the Rust engine shows it, but not as working
                let classic = self.engine == "full engine";
                let r = ui.add_enabled_ui(classic, |ui| ui.checkbox(&mut tr, if classic { "" } else { "not in the new engine yet" })).inner;
                if r.changed() {
                    let mut f = Map::new();
                    f.insert("translate".into(), tr.into());
                    self.actions.push(Action::SaveSettings(f));
                }
                r.on_hover_text("Only local models generate a second reading of your message (shown as \u{201C}Understood as\u{201D}).")
                    .on_disabled_hover_text("The new (Rust) engine does not translate requests yet. The setting is kept for when it does.");
                ui.end_row();
                ui.label("Keep improving until it passes");
                let mut ug = st.get("until_good").and_then(Value::as_bool).unwrap_or(false);
                let mut rounds = st.get("until_good_rounds").and_then(Value::as_i64).unwrap_or(8).clamp(3, 20) as i32;
                let r = ui.add_enabled_ui(classic, |ui| {
                    ui.horizontal(|ui| {
                        let a = ui.checkbox(&mut ug, "");
                        let b = ui.add_enabled(ug, egui::DragValue::new(&mut rounds).range(3..=20).suffix(" rounds"));
                        a.changed() || b.changed()
                    })
                    .inner
                });
                if r.inner {
                    let mut f = Map::new();
                    f.insert("until_good".into(), ug.into());
                    f.insert("until_good_rounds".into(), rounds.into());
                    self.actions.push(Action::SaveSettings(f));
                }
                r.response
                    .on_hover_text("After each review the work goes back with the findings, round after round, until every check passes. It stops at the round limit, or sooner when two corrections in a row stop reducing the problems. Off: at most 2 corrections.")
                    .on_disabled_hover_text("Needs the full engine.");
                ui.end_row();
                ui.label("Sounds");
                let mut snd = st.get("sounds").and_then(Value::as_bool).unwrap_or(true);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut snd, "").on_hover_text("The Studio's sounds: buttons and hover, faint keys while the AI writes, send, reply, steps, done, errors, permissions, agents").changed() {
                        let mut f = Map::new();
                        f.insert("sounds".into(), snd.into());
                        self.actions.push(Action::SaveSettings(f));
                    }
                    let held = egui::Id::new("sound-volume-drag");
                    let saved = (st.get("sound_volume").and_then(Value::as_f64).unwrap_or(0.6) * 100.0) as f32;
                    let mut vol = ui.ctx().data(|d| d.get_temp::<f32>(held)).unwrap_or(saved);
                    let r = ui.add_enabled(snd, egui::Slider::new(&mut vol, 0.0..=100.0).suffix(" %").show_value(true)).on_hover_text("Volume");
                    if r.dragged() {
                        ui.ctx().data_mut(|d| d.insert_temp(held, vol));
                    } else {
                        ui.ctx().data_mut(|d| d.remove::<f32>(held));
                    }
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        let mut f = Map::new();
                        f.insert("sound_volume".into(), ((vol / 100.0) as f64).into());
                        self.actions.push(Action::SaveSettings(f));
                        crate::sfx::configure(true, vol / 100.0);
                        crate::sfx::play("done", 0);
                    }
                });
                ui.end_row();
                ui.label("Notifications");
                let mut nt = st.get("notify").and_then(Value::as_bool).unwrap_or(true);
                if ui.checkbox(&mut nt, "").on_hover_text("Flash the taskbar button when a chat finishes or needs you while the window is in the background").changed() {
                    let mut f = Map::new();
                    f.insert("notify".into(), nt.into());
                    self.actions.push(Action::SaveSettings(f));
                }
                ui.end_row();
                ui.label("Zahra points out new things");
                let mut pointer = st.get("zahra_pointer").and_then(Value::as_bool).unwrap_or(true);
                if ui.checkbox(&mut pointer, "").on_hover_text("Her pointer visits new images, links, files, errors and finished chats").changed() {
                    let mut f = Map::new();
                    f.insert("zahra_pointer".into(), pointer.into());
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
            self.brain_section(ui, &st);
            if model != before {
                let mut f = Map::new();
                f.insert("model".into(), model.into());
                self.actions.push(Action::SaveSettings(f));
            }
        });
    }

    /// Appearance: the theme, your message style, the three edge lights and the pointer shine.
    pub(crate) fn settings_appearance(&mut self, ui: &mut egui::Ui) {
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
                        painter.rect_stroke(rect, CornerRadius::same(10), Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { theme::accent() } else if resp.hovered() { theme::hair(70) } else { theme::hair(24) }), egui::StrokeKind::Inside);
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
            ui.label(RichText::new("Background \u{00B7} any theme's backdrop under your theme").size(12.0).color(theme::muted()));
            let bg_now = st["background"].as_str().unwrap_or("theme").to_string();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                let follow = std::iter::once(("theme", "Match the theme", "Use the theme's own background"));
                for (id, name, about) in follow.chain(theme::THEMES.iter().copied()) {
                    let p = if id == "theme" { theme::pal() } else { theme::palette_for(id) };
                    let sel = bg_now == id || (id == "theme" && !theme::THEMES.iter().any(|t| t.0 == bg_now));
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(96.0, 74.0), egui::Sense::click());
                    let resp = resp.on_hover_text(about).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let painter = ui.painter();
                    let pic = egui::Rect::from_min_size(rect.min, egui::vec2(96.0, 50.0));
                    painter.add(fx::gradient_rect(ui.ctx(), pic, 8.0, egui::vec2(1.0, 1.0), p.base_a, p.base_b));
                    painter.add(fx::radial_glow(pic, egui::vec2(0.15, 0.9), egui::vec2(0.6, 0.7), p.glow1.gamma_multiply(2.5)));
                    painter.add(fx::radial_glow(pic, egui::vec2(0.9, 0.1), egui::vec2(0.6, 0.7), p.glow2.gamma_multiply(2.5)));
                    if id == "theme" {
                        painter.text(pic.center(), egui::Align2::CENTER_CENTER, "\u{21BA}", egui::FontId::proportional(18.0), theme::text());
                    }
                    painter.rect_stroke(pic, CornerRadius::same(8), Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { theme::accent() } else if resp.hovered() { theme::hair(70) } else { theme::hair(24) }), egui::StrokeKind::Inside);
                    let short: String = if name.chars().count() > 14 { format!("{}\u{2026}", name.chars().take(13).collect::<String>()) } else { name.to_string() };
                    painter.text(egui::pos2(rect.center().x, rect.bottom() - 10.0), egui::Align2::CENTER_CENTER, short, egui::FontId::proportional(11.5), if sel { theme::accent() } else { theme::text() });
                    if resp.clicked() && !sel {
                        save(&mut self.actions, "background", id.into());
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Your messages").size(12.0).color(theme::muted()));
            let layout = crate::msg_style::valid(st["message_layout"].as_str().unwrap_or("theme")).to_string();
            ui.horizontal_wrapped(|ui| {
                for (id, name) in crate::msg_style::STYLES {
                    let (fill, ink) = crate::msg_style::swatch(id);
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
            ui.horizontal(|ui| {
                const STILL: [&str; 3] = ["studio_composer_still", "studio_sidebar_still", "studio_speed_still"];
                let is_still = |k: &str| st[k].as_bool().unwrap_or(false) || st[k.replace("_still", "_style").as_str()].as_str() == Some("still");
                let all_still = STILL.iter().all(|k| is_still(k));
                let mut v = all_still;
                if ui.checkbox(&mut v, "All still").on_hover_text("Hold every edge light in place: each keeps its own design and still shows the status colour").changed() {
                    for k in STILL {
                        save(&mut self.actions, k, v.into());
                    }
                }
            });
            egui::Grid::new("edge-lights").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                for (key, label, default) in [("studio_composer_style", "Message box", "comet"), ("studio_sidebar_style", "Sidebar", "comet"), ("studio_speed_style", "Speed line", "silk")] {
                    ui.label(label);
                    let raw = st[key].as_str().unwrap_or(default).to_string();
                    // the old "still" style is now Comet held still
                    let now = if raw == "still" { "comet".to_string() } else { raw.clone() };
                    let still_key = key.replace("_style", "_still");
                    ui.horizontal(|ui| {
                        for (v, name, tip) in [("comet", "Comet", "A bright head running round the edge"), ("dashes", "Dashes", "Short lights marching along the edge"), ("silk", "Silk", "A soft, wide sheen")] {
                            if ui.selectable_label(now == v, name).on_hover_text(tip).clicked() && now != v {
                                save(&mut self.actions, key, v.into());
                            }
                        }
                        ui.separator();
                        let mut still = st[still_key.as_str()].as_bool().unwrap_or(false) || raw == "still";
                        if ui.checkbox(&mut still, "Still").on_hover_text("Hold this light in place: same design, still shows the status colour").changed() {
                            save(&mut self.actions, &still_key, still.into());
                            if raw == "still" {
                                save(&mut self.actions, key, "comet".into());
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

    pub(crate) fn settings_engine(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn settings_accounts(&mut self, ui: &mut egui::Ui) {
        let auth = self.state["auth"].clone();
        // ask once for the plan usage and the ChatGPT sign-in when Accounts is first shown
        if !self.data.contains_key("limits") && !crate::demo_mode() {
            self.actions.push(Action::Limits { force: false });
        }
        if !self.data.contains_key("chatgpt") && !crate::demo_mode() {
            self.data.insert("chatgpt".into(), serde_json::json!({"loading": true}));
            self.actions.push(Action::ChatGpt("status"));
        }
        let gs = self.data.get("chatgpt").cloned().unwrap_or(Value::Null);
        let limits = self.data.get("limits").cloned().unwrap_or(Value::Null);
        card(theme::panel()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Accounts").family(theme::bold()).size(16.0));
            ui.add_space(4.0);
            // Claude
            ui.horizontal(|ui| {
                let signed = auth["loggedIn"].as_bool().unwrap_or(false);
                theme::dot(ui, if signed { theme::accent2() } else { theme::WARN });
                let plan = sv(&auth, "subscriptionType");
                let email = sv(&auth, "email");
                ui.label(if signed {
                    format!("Claude: signed in{}{}", if email.is_empty() { String::new() } else { format!(" as {email}") }, if plan.is_empty() { String::new() } else { format!(" \u{b7} {plan}") })
                } else {
                    "Claude: not signed in".into()
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(if signed { "Sign out" } else { "Sign in" }).clicked() {
                        self.actions.push(Action::Auth(if signed { "logout" } else { "login" }));
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Change plan or buy more (payment happens on claude.ai)").size(12.5).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Extra usage").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab("https://claude.ai/settings/usage"));
                    }
                    if ui.button("Upgrade plan").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab("https://claude.ai/upgrade"));
                    }
                });
            });
            ui.add_space(10.0);
            // ChatGPT, through the local bridge
            let gpt_in = gs["connected"] == true;
            ui.horizontal(|ui| {
                theme::dot(ui, if gpt_in { theme::accent2() } else { theme::muted() });
                let n = gs["models"].as_array().map(Vec::len).unwrap_or(0);
                let email = gs["email"].as_str().map(|e| format!(" as {e}")).unwrap_or_default();
                ui.label(if gs["loading"] == true && !gpt_in {
                    "ChatGPT: checking\u{2026}".to_string()
                } else if gpt_in {
                    format!("ChatGPT: signed in{email} \u{b7} {n} models")
                } else if let Some(e) = gs["error"].as_str() {
                    format!("ChatGPT: not signed in ({e})")
                } else {
                    "ChatGPT: not signed in".to_string()
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if gpt_in {
                        if ui.button("Sign out").clicked() {
                            self.actions.push(Action::ChatGpt("logout"));
                        }
                    } else if ui.button("Sign in").clicked() {
                        self.actions.push(Action::ChatGpt("login"));
                    }
                });
            });
            ui.label(RichText::new("Uses your ChatGPT subscription through the local bridge").size(12.5).color(theme::muted()));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Change plan or buy more (payment happens on chatgpt.com)").size(12.5).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Buy credits").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab("https://chatgpt.com/codex/settings/usage"));
                    }
                    if ui.button("Upgrade plan").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab("https://chatgpt.com/#pricing"));
                    }
                });
            });
        });
        ui.add_space(8.0);
        self.plan_usage(ui, &limits);
    }

    /// "Code Studio X is available": install and restart, or read what's new.
    pub(crate) fn update_offer(&mut self, ui: &mut egui::Ui, rel: &crate::studio_update::Release, located: Option<&str>, installing: bool) {
        egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, Color32::from_rgb(0x34, 0xD3, 0x99).gamma_multiply(0.5))).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Code Studio {} is available \u{b7} {:.2} MB", rel.version, rel.size as f64 / 1048576.0)).family(theme::bold()).color(Color32::from_rgb(0x34, 0xD3, 0x99)));
            let notes_id = egui::Id::new("update-notes-open");
            let mut notes = ui.ctx().data(|d| d.get_temp::<bool>(notes_id)).unwrap_or(false);
            ui.horizontal(|ui| {
                if located.is_none() && ui.add_enabled(!installing, egui::Button::new("Install and restart")).clicked() {
                    // as the WPF Studio: never restart over running work or unsent drafts
                    let busy = self.tabs.iter().any(|t| t.busy || !t.asks.is_empty());
                    let drafts = self.tabs.iter().any(|t| !t.draft.trim().is_empty() || !t.files.is_empty());
                    if busy || self.dictation.is_some() {
                        self.toast("Wait for active chats and recordings to finish, then retry.", true);
                    } else if drafts {
                        self.toast("Save or send drafts and attachments before restarting.", true);
                    } else if let Some(root) = self.root.clone() {
                        crate::studio_update::start_install(root, rel.clone(), ui.ctx().clone());
                    }
                }
                if ui.button(if notes { "Hide what's new" } else { "What's new" }).clicked() {
                    notes = !notes;
                }
            });
            ui.ctx().data_mut(|d| d.insert_temp(notes_id, notes));
            if let Some(why) = located {
                ui.label(RichText::new(why).size(12.5).color(theme::muted()));
            }
            if notes {
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    ui.label(RichText::new(&rel.notes).size(13.0));
                });
            }
        });
    }

    /// Plan usage of Claude and ChatGPT: a meter for each window (5 hours, the week…), when it
    /// resets, and the usage credits.
    fn plan_usage(&mut self, ui: &mut egui::Ui, d: &Value) {
        if d["loading"] == true {
            ui.label(RichText::new("Checking your plan usage\u{2026}").color(theme::muted()));
        } else if let Some(e) = d["error"].as_str()
            && d.get("claude").is_none()
            && d.get("chatgpt").is_none()
        {
            ui.label(RichText::new(e).color(theme::DANGER));
        }
        for (key, name, color) in [("claude", "Claude plan", Color32::from_rgb(0xF5, 0x9E, 0x7B)), ("chatgpt", "ChatGPT plan", Color32::from_rgb(0x5E, 0xEA, 0xD4))] {
            let x = &d[key];
            if x.is_null() {
                continue;
            }
            egui::Frame::new()
                .fill(theme::raised())
                .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin { left: 16, right: 16, top: 12, bottom: 14 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let plan = sv(x, "plan");
                    ui.label(RichText::new(if plan.is_empty() { name.to_string() } else { format!("{name}  \u{b7}  {plan}") }).family(theme::bold()).color(color));
                    if let Some(err) = x["error"].as_str() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err).color(theme::muted()));
                    }
                    for w in x["windows"].as_array().into_iter().flatten() {
                        let used = w["used"].as_f64().unwrap_or(0.0);
                        let left = (100.0 - used).clamp(0.0, 100.0);
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(sv(w, "name"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(format!("({used:.0}% used)")).size(12.0).color(theme::muted()));
                                let c = if left <= 10.0 { Color32::from_rgb(0xFB, 0x71, 0x85) } else if left <= 30.0 { Color32::from_rgb(0xFB, 0xBF, 0x24) } else { color };
                                ui.label(RichText::new(format!("{left:.0}% left")).family(theme::bold()).color(c));
                            });
                        });
                        // the meter: a soft track and a glowing fill that grows into place
                        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
                        let id = ui.id().with(("plan-meter", key, sv(w, "name")));
                        let shown = ui.ctx().animate_value_with_time(id, (left / 100.0) as f32, 0.5);
                        let p = ui.painter();
                        p.rect_filled(r, 4.0, Color32::from_white_alpha(18));
                        let mut f = r;
                        f.set_width((r.width() * shown).max(0.0));
                        if f.width() > 0.5 {
                            p.rect_filled(f.expand(2.0), 6.0, color.gamma_multiply(0.18));
                            p.rect_filled(f, 4.0, color);
                        }
                        if let Some(rs) = w["resets"].as_str().filter(|s| !s.is_empty())
                            && let Ok(when) = chrono::DateTime::parse_from_rfc3339(rs)
                        {
                            ui.label(RichText::new(format!("Resets {}", when.with_timezone(&chrono::Local).format("%a %-d %b, %H:%M"))).size(12.0).color(theme::muted()));
                        }
                    }
                    if let Some(ex) = x["extra"].as_object() {
                        let n = |k: &str| ex.get(k).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_default();
                        let t = if key == "chatgpt" {
                            if ex.get("unlimited") == Some(&Value::Bool(true)) { "Credits: unlimited".to_string() } else { format!("Credits left: {}", n("balance")) }
                        } else if ex.get("left").is_some_and(|v| !v.is_null()) {
                            format!(
                                "Usage credits: {} left{} ({} spent this month)",
                                n("left"),
                                if ex.get("limit").is_some_and(|v| !v.is_null()) { format!(" of {}", n("limit")) } else { String::new() },
                                n("used")
                            )
                        } else {
                            format!(
                                "Usage credits: {} spent this month. No spending cap is set, so credits keep paying after the plan limit (no fixed amount left to show).{}",
                                n("used"),
                                if ex.get("reached") == Some(&Value::Bool(true)) { " Spending limit reached." } else { "" }
                            )
                        };
                        ui.add_space(8.0);
                        ui.label(t);
                    }
                });
            ui.add_space(8.0);
        }
        if ui.button("Refresh").clicked() {
            self.actions.push(Action::Limits { force: true });
        }
    }

    pub(crate) fn settings_about(&mut self, ui: &mut egui::Ui) {
        let frame_ms = self.frame_ms;
        card(theme::panel()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("About").family(theme::bold()).size(16.0));
            ui.label(format!("ALSAMI AI Code Studio {} (Rust, GPU-rendered with wgpu)", crate::studio_update::current()));
            ui.label(RichText::new(format!("Engine: {} on {}  ·  draw time {:.2} ms", self.engine, self.net.base, frame_ms)).color(theme::muted()).size(12.5));
            if let Some(r) = &self.root {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(r.display().to_string()).font(theme::mono(12.0)).color(theme::muted()));
                    if ui.button("Open app data").clicked() {
                        let _ = std::process::Command::new("explorer").arg(r.join("app-data")).spawn();
                    }
                });
            }
            // updates from the private releases channel
            ui.add_space(8.0);
            let st = crate::studio_update::status();
            let located = crate::studio_update::check_location(self.root.as_deref());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Updates").family(theme::bold()));
                ui.label(RichText::new("Use an invited GitHub account for the private update channel.").size(12.5).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(r) = &self.root
                        && ui.button("Release notes").clicked()
                    {
                        let _ = std::process::Command::new("explorer").arg(r.join("setup").join("RELEASE_NOTES.md")).spawn();
                    }
                    if ui.add_enabled(!st.checking && !st.installing, egui::Button::new("Check for updates")).clicked() {
                        crate::studio_update::start_check(self.root.clone(), ui.ctx().clone(), false);
                    }
                });
            });
            if !st.message.is_empty() {
                ui.label(RichText::new(&st.message).size(12.5).color(theme::muted()));
            }
            if let Some(rel) = st.offer.clone() {
                self.update_offer(ui, &rel, located.as_deref(), st.installing);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Shortcuts: Enter send · Shift+Enter new line · Esc stop · Ctrl+N new chat · Ctrl+W close · Ctrl+S save .md · Ctrl+O attach · Ctrl+B sidebar · Ctrl+Shift+K unload model").size(12.0).color(theme::muted()));
        });
    }
}

impl Studio {
    /// The brain: every skill, agent, guide and check working with the model, or the model raw;
    /// and a check that says what is missing.
    fn brain_section(&mut self, ui: &mut egui::Ui, st: &Value) {
        let full_engine = self.engine == "full engine";
        ui.add_space(18.0);
        ui.label(RichText::new("Brain").size(16.0).family(theme::bold()).color(theme::text()));
        ui.label(RichText::new("Skills, delegation, agents, guides, planning, questionnaires and reviews working with the AI model. Run raw to compare the model on its own.").size(12.0).color(theme::muted()));
        ui.add_space(6.0);
        let raw = st.get("brain_mode").and_then(Value::as_str) == Some("raw");
        ui.add_enabled_ui(full_engine, |ui| {
            ui.horizontal(|ui| {
                let mut pick = None;
                if ui.add(egui::Button::selectable(!raw, RichText::new("Full brain").size(13.0))).on_hover_text("Skills, agents, delegation, the plan and questions, reviews and project lessons").clicked() {
                    pick = Some("full");
                }
                if ui.add(egui::Button::selectable(raw, RichText::new("Raw model").size(13.0))).on_hover_text("Only the model and its basic tools: no skills, agents, Studio notes, planning, questions or reviews. New chats only.").clicked() {
                    pick = Some("raw");
                }
                if let Some(m) = pick {
                    let mut f = Map::new();
                    f.insert("brain_mode".into(), m.into());
                    self.actions.push(Action::SaveSettings(f));
                    self.data.remove("brain-health");
                }
                ui.add_space(12.0);
                let busy = self.data.get("brain-health").is_some_and(|v| v.get("pending").is_some());
                if ui.add_enabled(!busy, egui::Button::new(RichText::new(if busy { "Checking\u{2026}" } else { "Check the brain" }).size(13.0))).on_hover_text("Tests every part: files, skill copies, routing of sample tasks, the questionnaire, and whether your last tasks really ran with a plan and review").clicked() {
                    self.data.insert("brain-health".into(), serde_json::json!({"pending": true}));
                    let m = self.tabs.get(self.current).and_then(|t| t.opts.get("model")).and_then(Value::as_str).unwrap_or_default().to_string();
                    self.net.get(&format!("/api/brain/health?model={}", url_part(&m)), crate::net::Tag::Data("brain-health".into()));
                }
            });
            if raw {
                ui.label(RichText::new("Raw: chats you start now run without the brain. Open chats keep how they started.").size(12.0).color(theme::WARN));
            }
        }).response.on_disabled_hover_text("Needs the full engine.");
        // the brain folder for the model in use: open it, or connect another folder to this model
        let model = self.tabs.get(self.current).and_then(|t| t.opts.get("model")).and_then(Value::as_str).filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| st.get("model").and_then(Value::as_str).unwrap_or_default().to_string());
        let dirs = st.get("brain_dirs").and_then(Value::as_object).cloned().unwrap_or_default();
        let mine = dirs.get(&model).and_then(Value::as_str).map(str::to_string);
        let all = dirs.get("*").and_then(Value::as_str).map(str::to_string);
        let default = self.root.as_ref().map(|r| r.join("qwen-memory-plugin").to_string_lossy().to_string()).unwrap_or_else(|| "qwen-memory-plugin".into());
        let folder = mine.clone().or(all.clone()).unwrap_or(default.clone());
        let label = self.state["models"].as_array().into_iter().flatten().find(|m| m["id"].as_str() == Some(model.as_str())).and_then(|m| m["label"].as_str()).map(crate::composer::brief_label).unwrap_or_else(|| model.clone());
        ui.add_space(8.0);
        ui.add_enabled_ui(full_engine, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("Brain folder for {label}:")).size(12.5).color(theme::muted()));
                ui.label(RichText::new(&folder).size(12.5).color(theme::text()));
                if mine.is_none() && all.is_none() {
                    ui.label(RichText::new("(Studio's own)").size(11.5).color(theme::muted()));
                } else if mine.is_none() {
                    ui.label(RichText::new("(your folder, for every model)").size(11.5).color(theme::muted()));
                }
            });
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Open the folder").size(12.5)).on_hover_text("See its skills, agents, commands, hooks and notes").clicked() {
                    crate::md::open_local(std::path::Path::new(&folder));
                }
                let mut save: Option<Map<String, Value>> = None;
                if ui.button(RichText::new(format!("Choose a folder for {label}\u{2026}")).size(12.5)).on_hover_text("Connect your own brain folder (skills/, agents/, commands/, hooks/, Markdown notes) to this model. New chats use it.").clicked()
                    && let Some(dir) = rfd::FileDialog::new().set_title("Choose the brain folder for this model").set_directory(&folder).pick_folder()
                {
                    let mut d = dirs.clone();
                    d.insert(model.clone(), dir.to_string_lossy().to_string().into());
                    save = Some(d);
                }
                if ui.button(RichText::new("For every model\u{2026}").size(12.5)).on_hover_text("Use one brain folder for all models that have no folder of their own").clicked()
                    && let Some(dir) = rfd::FileDialog::new().set_title("Choose the brain folder for every model").set_directory(&folder).pick_folder()
                {
                    let mut d = dirs.clone();
                    d.insert("*".into(), dir.to_string_lossy().to_string().into());
                    save = Some(d);
                }
                if (mine.is_some() || all.is_some()) && ui.button(RichText::new("Use Studio's own").size(12.5)).on_hover_text("Back to qwen-memory-plugin for this model").clicked() {
                    let mut d = dirs.clone();
                    d.remove(&model);
                    if mine.is_none() {
                        d.remove("*");
                    }
                    save = Some(d);
                }
                if let Some(d) = save {
                    let mut f = Map::new();
                    f.insert("brain_dirs".into(), Value::Object(d));
                    self.actions.push(Action::SaveSettings(f));
                    self.data.insert("brain-health".into(), serde_json::json!({"pending": true}));
                    self.net.get(&format!("/api/brain/health?model={}", url_part(&model)), crate::net::Tag::Data("brain-health".into()));
                }
            });
        });
        brain_folder_guide(ui, &self.root, &mut self.data);
        let Some(h) = self.data.get("brain-health").cloned() else { return };
        if h.get("pending").is_some() {
            return;
        }
        if let Some(e) = h.get("error").and_then(Value::as_str) {
            ui.label(RichText::new(format!("The check failed: {e}")).size(12.0).color(theme::DANGER));
            return;
        }
        ui.add_space(6.0);
        let items = h["items"].as_array().cloned().unwrap_or_default();
        let bad = items.iter().filter(|i| i["ok"] != true && i["group"] != "Recent tasks").count();
        let (head, col) = if bad == 0 { ("Everything is connected.".to_string(), theme::accent2()) } else { (format!("{bad} part{} missing or off", if bad == 1 { "" } else { "s" }), theme::DANGER) };
        ui.label(RichText::new(head).size(13.5).family(theme::bold()).color(col));
        let mut group = String::new();
        for i in &items {
            let g = i["group"].as_str().unwrap_or_default();
            if g != group {
                group = g.to_string();
                ui.add_space(4.0);
                ui.label(RichText::new(g.to_uppercase()).size(10.5).color(theme::muted()));
            }
            let ok = i["ok"] == true;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(if ok { "\u{2714}" } else { "\u{2716}" }).size(12.0).color(if ok { theme::accent2() } else { theme::DANGER }));
                ui.label(RichText::new(i["name"].as_str().unwrap_or_default()).size(12.5).color(theme::text()));
                ui.label(RichText::new(i["detail"].as_str().unwrap_or_default()).size(11.5).color(theme::muted()));
            });
            if let Some(fix) = i["fix"].as_str().filter(|f| !f.is_empty()) {
                ui.label(RichText::new(format!("    \u{2192} {fix}")).size(11.5).color(theme::WARN));
            }
        }
    }
}

/// A query value with everything but letters, digits and -_.~ percent-encoded.
fn url_part(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}


/// What a brain folder must hold, the format of each file and where to get them, plus a button
/// that writes a starter folder with one example of each.
fn brain_folder_guide(ui: &mut egui::Ui, root: &Option<std::path::PathBuf>, data: &mut std::collections::HashMap<String, Value>) {
    if std::env::var_os("STUDIO_BRAIN_GUIDE_OPEN").is_some() {
        ui.scroll_to_cursor(Some(egui::Align::Min));
    }
    egui::CollapsingHeader::new(RichText::new("How to set up a brain folder").size(12.5)).id_salt("brain-guide").default_open(std::env::var_os("STUDIO_BRAIN_GUIDE_OPEN").is_some()).show(ui, |ui| {
        let head = |ui: &mut egui::Ui, t: &str| {
            ui.add_space(4.0);
            ui.label(RichText::new(t).size(12.5).family(theme::bold()).color(theme::text()));
        };
        let line = |ui: &mut egui::Ui, t: &str| {
            ui.label(RichText::new(t).size(12.0).color(theme::muted()));
        };
        let code = |ui: &mut egui::Ui, t: &str| {
            ui.label(RichText::new(t).size(11.5).monospace().color(theme::text()));
        };
        line(ui, "A brain folder is a plugin folder. The AI picks up these parts at the start of every new chat. Everything is optional; give it at least one skill or agent.");
        head(ui, "Layout");
        code(ui, "my-brain\\\n  .claude-plugin\\plugin.json      name, version, description\n  skills\\<skill-name>\\SKILL.md    one folder per skill (+ any files it uses)\n  agents\\<agent-name>.md          one file per helper agent\n  commands\\<command>.md           a /command you can type\n  hooks\\hooks.json                scripts that run on events (advanced)\n  AGENTS.md                       notes and rules the AI should always follow");
        head(ui, "skills\\<name>\\SKILL.md");
        line(ui, "Front matter, then plain instructions. The description decides when the AI uses the skill, so say what it is for and when.");
        code(ui, "---\nname: room-builder\ndescription: \"Build a 3D room from a photo. Use when the user attaches a room photo.\"\n---\n\n# Room builder\nSteps, rules and examples\u{2026}");
        head(ui, "agents\\<name>.md");
        line(ui, "A helper the AI can hand work to. tools limits what it may use; model: inherit keeps the chat's model.");
        code(ui, "---\nname: reviewer\ndescription: \"Check a finished change against the request.\"\ntools: Read, Grep, Glob\nmodel: inherit\n---\n\nWhat it checks and how it reports back\u{2026}");
        head(ui, "commands\\<name>.md");
        line(ui, "Typing /<name> in a chat sends this text. $ARGUMENTS is what you typed after it.");
        code(ui, "---\ndescription: Plan a feature before building it\nargument-hint: <the feature>\n---\n\nPlan $ARGUMENTS step by step, then wait for my OK.");
        head(ui, "Where to get them");
        line(ui, "\u{2022} Studio's own folder (qwen-memory-plugin, \u{201c}Use Studio's own\u{201d}): copy any skill or agent folder from it.");
        line(ui, "\u{2022} plugins\\ in the Studio folder: the catalog (plugins\\INDEX.md) lists more skills you can copy.");
        line(ui, "\u{2022} Claude Code plugins and skills from GitHub (for example anthropics/skills): copy the skill's folder with its SKILL.md.");
        line(ui, "\u{2022} Your own: write a SKILL.md as above. Keep each file short and specific.");
        head(ui, "Good to know");
        line(ui, "\u{2022} For local models your folder replaces Studio's own, so Studio's memory hooks and the check-before-done gate are off. Cloud models keep Studio's own and add yours.");
        line(ui, "\u{2022} Only open chats keep their old brain; new chats use the folder you choose.");
        line(ui, "\u{2022} After choosing, press \u{201c}Check the brain\u{201d}: it counts the skills, agents and commands it found.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(RichText::new("Make a starter folder\u{2026}").size(12.5)).on_hover_text("Pick an empty folder; Studio writes the layout above with one example of each file. Nothing is connected until you choose it.").clicked()
                && let Some(dir) = rfd::FileDialog::new().set_title("Pick an empty folder for the new brain").pick_folder()
            {
                let msg = match write_starter_brain(&dir) {
                    Ok(n) => {
                        crate::md::open_local(&dir);
                        format!("Wrote {n} starter files to {}. Edit them, then choose this folder above.", dir.display())
                    }
                    Err(e) => format!("Could not write the starter folder: {e}"),
                };
                data.insert("brain-starter".into(), Value::String(msg));
            }
            if let Some(r) = root
                && ui.button(RichText::new("Open the skill catalog").size(12.5)).on_hover_text("plugins\\INDEX.md: every skill Studio ships, to copy into your folder").clicked()
            {
                crate::md::open_local(&r.join("plugins").join("INDEX.md"));
            }
        });
        if let Some(m) = data.get("brain-starter").and_then(Value::as_str) {
            ui.label(RichText::new(m).size(12.0).color(theme::accent2()));
        }
    });
}

/// The starter brain: one example of every part. Existing files are left alone.
pub(crate) fn write_starter_brain(dir: &std::path::Path) -> std::io::Result<usize> {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("my-brain").to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "-");
    let files: [(&str, String); 5] = [
        (".claude-plugin/plugin.json", format!("{{\n  \"name\": \"{name}\",\n  \"version\": \"1.0.0\",\n  \"description\": \"My own brain for ALSAMI AI Code Studio.\"\n}}\n")),
        ("skills/example-skill/SKILL.md", "---\nname: example-skill\ndescription: \"Explain what this skill does and when to use it. The AI reads this line to decide.\"\n---\n\n# Example skill\n\n1. The steps to follow.\n2. Rules to keep.\n3. How to check the result.\n".into()),
        ("agents/example-reviewer.md", "---\nname: example-reviewer\ndescription: \"Check a finished change against the request and list what is missing.\"\ntools: Read, Grep, Glob\nmodel: inherit\n---\n\nRead the request and the changed files. Report each requirement as done or missing, with the file and line.\n".into()),
        ("commands/plan.md", "---\ndescription: Plan a feature before building it\nargument-hint: <the feature>\n---\n\nPlan $ARGUMENTS step by step, list the files you will change, then wait for my OK.\n".into()),
        ("AGENTS.md", "# My rules\n\nNotes the AI should always follow in chats that use this brain.\n".into()),
    ];
    let mut n = 0;
    for (rel, body) in files {
        let p = dir.join(rel);
        if p.exists() {
            continue;
        }
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, body)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod brain_starter_tests {
    #[test]
    fn starter_has_every_part_and_keeps_existing_files() {
        let d = std::env::temp_dir().join(format!("brain-starter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("AGENTS.md"), "mine").unwrap();
        assert_eq!(super::write_starter_brain(&d).unwrap(), 4);
        for f in [".claude-plugin/plugin.json", "skills/example-skill/SKILL.md", "agents/example-reviewer.md", "commands/plan.md"] {
            assert!(d.join(f).is_file(), "{f}");
        }
        assert_eq!(std::fs::read_to_string(d.join("AGENTS.md")).unwrap(), "mine");
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(d.join(".claude-plugin/plugin.json")).unwrap()).unwrap();
        assert!(v["name"].as_str().unwrap().starts_with("brain-starter-"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
