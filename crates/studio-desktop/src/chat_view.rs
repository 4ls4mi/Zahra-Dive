//! The chat page: the conversation, its side answers and permission cards.
#![allow(unused_imports)]

use crate::chat::{Item, NoteKind, Tab};
use crate::theme::{self, ic};
use crate::{Action, Page, Studio, fx, md};
use crate::ui::*;
use crate::composer::*;
use crate::sidebar::*;
use crate::settings_page::*;
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use serde_json::{Map, Value};

impl Studio {
    pub(crate) fn chat_page(&mut self, ui: &mut egui::Ui) {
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
        let layout = crate::msg_style::valid(self.settings()["message_layout"].as_str().unwrap_or("theme")).to_string();
        let voice = crate::composer::VoiceSetup::from_settings(self.settings(), self.root.clone()).with_level(self.dictation.as_ref().map(|d| d.1.level.clone()));
        let running = self.tabs.iter().filter(|t| t.busy).count();
        let mut actions = Vec::new();
        // what you have read: other chats forget their "New" line, this one marks what is new
        let seen_now = ui.input(|i| i.focused) && self.page == Page::Chat;
        for (k, t) in self.tabs.iter_mut().enumerate() {
            if k != cur && t.new_from.is_some() && t.read_upto.is_some_and(|r| r >= t.items.len()) {
                t.new_from = None;
            }
        }
        let tab = &mut self.tabs[cur];
        if seen_now {
            tab.notes = 0;
        }
        let at_bottom = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new(("conv-at-bottom", tab.local)))).unwrap_or(true);
        // "away" means the window was not in front or another chat/page was shown (not scrolling:
        // scrolling up and coming back down, or the jump arrow, never moves you to the New line)
        let frame = ui.ctx().cumulative_frame_nr();
        let seen_id = egui::Id::new(("conv-seen-frame", tab.local));
        let last_seen = ui.ctx().data(|d| d.get_temp::<u64>(seen_id));
        let back = seen_now && last_seen.is_none_or(|f| f + 1 < frame);
        if seen_now {
            ui.ctx().data_mut(|d| d.insert_temp(seen_id, frame));
        }
        match tab.read_upto {
            None => tab.read_upto = Some(tab.items.len()),
            // a chat still loading its history (0 items) is not "new": it is just being opened
            Some(0) if !tab.busy => tab.read_upto = Some(tab.items.len()),
            Some(r) if tab.items.len() > r && back && last_seen.is_some() => {
                // you are back and these arrived meanwhile: a "New" line above the first of them
                tab.new_from = Some(r);
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("conv-to-new", tab.local)), true));
                tab.read_upto = Some(tab.items.len());
            }
            Some(r) if seen_now && at_bottom && tab.items.len() > r => tab.read_upto = Some(tab.items.len()),
            _ => {}
        }
        // a chat opened from before (once its history is in): a suggestion for its last reply too
        let seeded = egui::Id::new(("ideas-seeded", tab.local));
        if !tab.items.is_empty() && !ui.ctx().data(|d| d.get_temp::<bool>(seeded).unwrap_or(false)) {
            ui.ctx().data_mut(|d| d.insert_temp(seeded, true));
            let last_user = tab.items.iter().rposition(|it| matches!(it, Item::User { .. }));
            let answered = tab.items.iter().enumerate().any(|(k, it)| matches!(it, Item::Assistant { text, .. } if !text.trim().is_empty()) && last_user.is_none_or(|u| k > u));
            if !tab.busy && tab.ideas.is_empty() && tab.suggestion.is_none() && answered {
                for idea in crate::cards::follow_ups(tab, "") {
                    crate::cards::offer(tab, &idea);
                }
            }
        }

        // Title strip
        theme::backdrop(true);
        egui::Panel::top("chat-top")
            .exact_size(48.0)
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::symmetric(16, 8)))
            .show(ui, |ui| {
            theme::backdrop_ink(ui);
                ui.horizontal_centered(|ui| {
                    // Right side first, so a long title is cut short instead of running under the buttons.
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // the main features, icons only, in the top-right corner
                        let pc = tab.is_local() || tab.opts.get("cloud_target").and_then(Value::as_str) == Some("pc");
                        crate::tasks::icons(ui, tab.local, pc, &mut actions);
                        ui.add_space(6.0);
                        let (sep, _) = ui.allocate_exact_size(egui::vec2(1.0, 22.0), egui::Sense::hover());
                        ui.painter().rect_filled(sep, 0.0, theme::edge());
                        ui.add_space(6.0);
                        if theme::icon_button(ui, ic::SAVE, "Save as Markdown (Ctrl+S)").clicked() {
                            actions.push(Action::Export(tab.local));
                        }
                        crate::files_panel::button(ui);
                        if theme::icon_button(ui, ic::FOLDER, "Open the chat's folder").clicked()
                            && let Some(cwd) = tab.opts.get("cwd").and_then(Value::as_str)
                        {
                            let _ = std::process::Command::new("explorer").arg(cwd).spawn();
                        }
                        if tab.is_local() && theme::icon_button(ui, "\u{E82D}", "Project learning (/learn)").clicked() {
                            crate::learning::request(ui.ctx(), tab.local);
                        }
                        run_pill(ui, &actual, &mut actions);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.label(theme::icon(if tab.is_local() { ic::CHIP } else { ic::CLOUD }, 16.0).color(theme::accent()));
                            let title = crate::rtl::fit(ui, &tab.title, &egui::FontId::new(15.5, theme::bold()), ui.available_width());
                            ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(title).family(theme::bold()).size(15.5))).truncate());
                        });
                    });
                });
            });
        theme::backdrop(false);

        // Files (the chat's working folder)
        crate::at("files panel");
        crate::files_panel::panel(ui, tab, &mut actions);

        // The FCC terminal, when this chat shows one, takes the conversation's place
        crate::at("terminal");
        crate::fccterm::pump(&self.net, ui.ctx(), tab.local);
        if crate::fccterm::shown(tab.local) {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 0 }))
                .show(ui, |ui| crate::fccterm::panel(ui, tab.local, &mut actions));
        } else {

        // Composer
        let lights = &self.lights;
        egui::Panel::bottom("composer")
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 16 }))
            .show(ui, |ui| { crate::at("composer"); composer(ui, tab, &models, &modes, &efforts_by, dictating, &voice, running, lights, &mut actions) });

        // Side chat: the screen splits. The main chat stays on top, the side chat sits under it,
        // above the same message box (which now asks the side chat).
        if tab.side.open {
            let h = ui.available_height();
            egui::Panel::bottom("side-chat")
                .resizable(true)
                .default_size((h * 0.42).clamp(140.0, 520.0))
                .min_size(110.0)
                .max_size((h - 120.0).max(140.0))
                .frame(egui::Frame::new().fill(fx::blend(theme::panel(), theme::PINK, 0.05)).inner_margin(Margin { left: 24, right: 24, top: 8, bottom: 6 }))
                .show(ui, |ui| side_panel(ui, tab, &mut actions));
        }

        theme::backdrop(true);
        // Conversation
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 0 }))
            .show(ui, |ui| {
            theme::backdrop_ink(ui);
                let jump_id = egui::Id::new(("conv-jump", tab.local));
                let jump = ui.ctx().data_mut(|d| d.remove_temp::<bool>(jump_id)).unwrap_or(false);
                crate::at("messages");
                let mut area = egui::ScrollArea::vertical()
                    .id_salt(("conv", tab.local))
                    .stick_to_bottom(std::env::var_os("STUDIO_ANIM_DEMO").is_none())
                    .auto_shrink([false, false]);
                // the arrow glides down to the latest message (eased, quicker for short trips);
                // stick-to-bottom keeps it there as more arrives
                if std::env::var_os("STUDIO_ANIM_DEMO").is_some() {
                    area = area.vertical_scroll_offset(0.0);
                } else if let Some(y) = ui.ctx().data_mut(|d| d.remove_temp::<f32>(egui::Id::new(("conv-snap", tab.local)))) {
                    area = area.vertical_scroll_offset(y + 4000.0);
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
                        if jump {
                            ui.scroll_to_cursor_animation(Some(Align::Max), egui::style::ScrollAnimation::new(5200.0, egui::Rangef::new(0.35, 0.75)));
                        }
                    });
                // Scrolled up: a floating status in the middle (working mark while it runs) and an
                // arrow back down to the latest messages.
                if jump {
                    ui.ctx().request_repaint();
                }
                let mut from_bottom = out.content_size.y - out.inner_rect.height() - out.state.offset().y;
                // New content always brings you down to it, even when you had scrolled up; the one
                // exception is while your mouse rests on an image (so you can look at it in peace).
                let on_image = ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::new("conv-image-hover"))).unwrap_or(false);
                let h_id = egui::Id::new(("conv-content-h", tab.local));
                let n_id = egui::Id::new(("conv-items", tab.local));
                let (last_h, last_n) = ui.ctx().data(|d| (d.get_temp::<f32>(h_id), d.get_temp::<usize>(n_id)));
                let n_now = tab.items.len();
                ui.ctx().data_mut(|d| {
                    d.insert_temp(h_id, out.content_size.y);
                    d.insert_temp(n_id, n_now);
                });
                let grew = last_h.is_some_and(|h| out.content_size.y > h + 0.5) && last_n.is_some_and(|n| n_now >= n);
                if grew && !on_image && from_bottom > 1.0 && std::env::var_os("STUDIO_ANIM_DEMO").is_none() {
                    if from_bottom > 160.0 {
                        ui.ctx().data_mut(|d| d.insert_temp(jump_id, true));
                    } else {
                        // a short way: snap down on the next frame
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("conv-snap", tab.local)), (out.content_size.y - out.inner_rect.height()).max(0.0)));
                        from_bottom = 0.0;
                    }
                    ui.ctx().request_repaint();
                }
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("conv-at-bottom", tab.local)), from_bottom < 60.0));
                if from_bottom > 160.0 {
                    let view = out.inner_rect;
                    // also while only its helpers work, or a question waits for you
                    let helpers = tab.helpers();
                    let busy = tab.busy || helpers > 0 || !tab.asks.is_empty() || std::env::var_os("STUDIO_ANIM_DEMO").is_some();
                    let doing = crate::anim::of_tab(tab);
                    let phase = if !tab.asks.is_empty() {
                        "Waiting for your answer".to_string()
                    } else if !tab.busy && helpers > 0 {
                        format!("Delegating \u{00B7} {helpers} helper{} working", if helpers == 1 { "" } else { "s" })
                    } else if tab.phase.is_empty() {
                        doing.label().to_string()
                    } else if helpers > 0 {
                        format!("{} \u{00B7} {helpers} helper{}", tab.phase, if helpers == 1 { "" } else { "s" })
                    } else {
                        tab.phase.clone()
                    };
                    // just the round arrow: what the chat is doing shows as a turning ring and in the tooltip
                    let w = 44.0;
                    let r = egui::Rect::from_center_size(egui::pos2(view.center().x, view.bottom() - 36.0), egui::vec2(w, 44.0));
                    egui::Area::new(egui::Id::new(("conv-jump-area", tab.local)))
                        .order(egui::Order::Foreground)
                        .fixed_pos(r.min)
                        .show(ui.ctx(), |ui| {
                            let (rect, resp) = ui.allocate_exact_size(r.size(), egui::Sense::click());
                            let hot = resp.hovered();
                            let p = ui.painter().clone();
                            let cr = CornerRadius::same(22);
                            let coral = Color32::from_rgb(0xE0, 0x6E, 0x50);
                            p.rect_filled(rect.translate(egui::vec2(0.0, 3.0)), cr, theme::shade(100));
                            if hot {
                                p.add(egui::epaint::Shadow { offset: [0, 0], blur: 18, spread: 1, color: coral.gamma_multiply(0.35) }.as_shape(rect, cr));
                            }
                            p.rect_filled(rect, cr, crate::fx::blend(theme::float(), coral, if hot { 0.16 } else { 0.07 }));
                            p.rect_stroke(rect, cr, Stroke::new(1.0, coral.gamma_multiply(if hot { 0.9 } else { 0.5 })), egui::StrokeKind::Inside);
                            let arrow_c = rect.center();
                            let t = ui.input(|i| i.time) as f32;
                            // the button shows only the chat's status; under the pointer the
                            // animated arrow fades in its place
                            let h = ui.ctx().animate_bool_with_time(resp.id.with("jump-hover"), hot, 0.18);
                            let fresh = tab.items.len() > tab.read_upto.unwrap_or(0);
                            let col = coral;
                            if h < 0.99 {
                                let k = 1.0 - h;
                                if busy {
                                    // working, a helper, or waiting for you: the chat's own activity animation
                                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_center_size(arrow_c, egui::vec2(24.0, 24.0))));
                                    child.set_opacity(k);
                                    crate::anim::show(&mut child, doing, 22.0, Color32::TRANSPARENT);
                                } else if fresh {
                                    // something new below: a coral dot with ripples
                                    p.circle_filled(arrow_c, 4.0, col.gamma_multiply(k));
                                    for j in 0..2 {
                                        let f = (t * 0.8 + j as f32 * 0.5) % 1.0;
                                        p.circle_stroke(arrow_c, 4.0 + f * 11.0, Stroke::new(1.3, col.gamma_multiply(0.6 * (1.0 - f) * k)));
                                    }
                                } else {
                                    // finished, nothing new: a calm green tick
                                    let g = Color32::from_rgb(0x3F, 0xF4, 0xBF).gamma_multiply(k * (0.75 + 0.25 * (t * 1.6).sin()));
                                    let s2 = Stroke::new(2.0, g);
                                    p.line_segment([arrow_c + egui::vec2(-6.0, 0.5), arrow_c + egui::vec2(-1.5, 5.0)], s2);
                                    p.line_segment([arrow_c + egui::vec2(-1.5, 5.0), arrow_c + egui::vec2(6.5, -5.0)], s2);
                                }
                            }
                            if h > 0.01 {
                                // the down arrow: it bobs downward, with a soft glow behind it and a short wave under it
                                let bob = ((t * 3.2).sin() * 0.5 + 0.5).powf(1.6) * 3.5;
                                let breathe = 0.5 + 0.5 * (t * 2.4).sin();
                                p.add(crate::fx::radial_glow(egui::Rect::from_center_size(arrow_c, egui::vec2(34.0, 34.0)), egui::vec2(0.5, 0.5), egui::vec2(0.5, 0.5), col.gamma_multiply(h * (0.3 + 0.15 * breathe))));
                                let a = arrow_c + egui::vec2(0.0, bob - 1.5);
                                let mut wave = Vec::new();
                                for k in 0..=16 {
                                    let x = arrow_c.x - 9.0 + k as f32 * 18.0 / 16.0;
                                    wave.push(egui::pos2(x, arrow_c.y + 11.0 + ((x - arrow_c.x) / 6.0 * std::f32::consts::TAU / 2.0 - t * 6.0).sin() * 1.2));
                                }
                                p.add(egui::Shape::line(wave, Stroke::new(1.1, col.gamma_multiply(0.7 * h))));
                                let s = Stroke::new(2.2, crate::fx::blend(col, Color32::WHITE, 0.45).gamma_multiply(h));
                                p.line_segment([a + egui::vec2(0.0, -7.0), a + egui::vec2(0.0, 6.0)], s);
                                p.line_segment([a + egui::vec2(-5.0, 1.5), a + egui::vec2(0.0, 6.5)], s);
                                p.line_segment([a + egui::vec2(5.0, 1.5), a + egui::vec2(0.0, 6.5)], s);
                            }
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
                            if resp.on_hover_text(if busy { format!("Go to the latest messages \u{00B7} {phase}") } else { "Go to the latest messages".to_string() }).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                ui.ctx().data_mut(|d| d.insert_temp(jump_id, true));
                                ui.ctx().request_repaint();
                            }
                        });
                }
            });
        theme::backdrop(false);
        }
        let _ = frame_ms;
        self.actions.extend(actions);
    }

    // ------------------------------------------------------------------ history
}

pub(crate) fn ask_card(ui: &mut egui::Ui, ask: &mut crate::chat::Ask, idx: usize, answer: &mut Option<(usize, bool, &'static str)>) {
    let shown = card(theme::raised()).stroke(Stroke::new(1.0, theme::WARN.gamma_multiply(0.6))).show(ui, |ui| {
        ui.set_width(ui.available_width());
        match ask.tool.as_str() {
            "AskUserQuestion" => question_form(ui, ask, idx, answer),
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
                    ui.label(crate::rtl::rich(ui, RichText::new(crate::rtl::code(&summary)).font(theme::mono(12.5)).color(theme::code_ink())));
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
    crate::guide::note(ui, egui::Id::new(("ask", ask.request_id.as_str())), crate::guide::Spot::Question, shown.response.rect, true);
}

/// What you picked and wrote in a question form, kept between frames (by request).
#[derive(Clone, Default)]
struct FormState {
    picked: std::collections::HashMap<String, Vec<String>>,
    own: std::collections::HashMap<String, String>,
}

/// A picture or clip named in an option's description (a local file), and the description without it.
fn option_media(desc: &str) -> (Option<String>, String) {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r#"(?i)[A-Za-z]:[\\/][^\n"<>|*?`]+?\.(?:png|jpe?g|gif|webp|bmp|mp4|webm|mov|m4v)"#).unwrap());
    for m in re.find_iter(desc) {
        let p = m.as_str().trim();
        if std::path::Path::new(p).is_file() {
            let mut d = desc.replace(m.as_str(), "").replace("()", "").replace("``", "");
            d = d.trim_matches(|c: char| " -:\u{b7},".contains(c)).to_string();
            static TAIL: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
            let tail = TAIL.get_or_init(|| regex::Regex::new(r"(?i)[\s.,;:-]*\b(?:example|see|preview|picture|image|clip)\s*:?\s*$").unwrap());
            d = tail.replace(&d, "").trim().to_string();
            if !d.is_empty() && !d.ends_with('.') {
                d.push('.');
            }
            return (Some(p.to_string()), d);
        }
    }
    (None, desc.to_string())
}

/// A larger picture for an option card (cached). Clips show a play mark instead.
fn option_picture(ctx: &egui::Context, path: &str) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("option-pic", path));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    let tex = image::open(path).ok().map(|im| {
        let im = im.thumbnail(600, 340).to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([im.width() as usize, im.height() as usize], im.as_raw());
        ctx.load_texture(format!("option-{path}"), ci, egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// The AI asks questions with ready answers (AskUserQuestion), as the WPF Studio showed them: one
/// block per question, click one or several answers, or write your own, then Send answers.
/// Options that show a picture or a clip become a gallery of picture cards.
fn question_form(ui: &mut egui::Ui, ask: &mut crate::chat::Ask, idx: usize, answer: &mut Option<(usize, bool, &'static str)>) {
    let qs = ask.input["questions"].as_array().cloned().unwrap_or_default();
    let sid = egui::Id::new(("ask-form", ask.request_id.as_str()));
    let mut st: FormState = ui.ctx().data(|d| d.get_temp(sid)).unwrap_or_default();
    let caption = ask.input["caption"].as_str().map(str::to_string).unwrap_or_else(|| if qs.len() == 1 { "One question".into() } else { format!("{} questions", qs.len()) });
    ui.horizontal(|ui| {
        ui.label(theme::icon(ic::INFO, 16.0).color(theme::accent2()));
        ui.label(RichText::new(caption).family(theme::bold()).size(15.0));
        ui.label(RichText::new("Your input").size(12.0).color(theme::muted()));
    });
    ui.label(RichText::new(ask.input["intro"].as_str().unwrap_or("Select the options you want. Add details below each question.")).size(13.5).color(theme::muted()));
    ui.add_space(10.0);
    let hues = [theme::accent2(), Color32::from_rgb(0xFF, 0xD5, 0x8A), theme::accent(), Color32::from_rgb(0x93, 0xC5, 0xFD)];
    for (qi, q) in qs.iter().enumerate() {
        let text = sv(q, "question").to_string();
        let header = sv(q, "header");
        let hue = hues[qi % hues.len()];
        let opts: Vec<(String, String, Option<String>)> = q["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| {
                let (media, desc) = option_media(sv(o, "description"));
                (sv(o, "label").to_string(), desc, media)
            })
            .collect();
        let gallery = opts.iter().any(|o| o.2.is_some());
        // the Studio's planner ("studio-clarify-…") may ask for exactly one answer
        let exclusive = ask.request_id.starts_with("studio-clarify-") && q["exclusive"] == true;
        // a side line in the question's colour, like messages
        let start = ui.cursor().min;
        let inner = ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(format!("{:02}    {}", qi + 1, if header.is_empty() { "Question" } else { header })).family(theme::bold()).size(13.0).color(hue));
                crate::rtl::label(ui, &text, egui::FontId::new(16.0, theme::bold()), theme::text());
                ui.add_space(6.0);
                let picked = st.picked.entry(text.clone()).or_default();
                let mut toggle = |label: &str, picked: &mut Vec<String>| {
                    if let Some(i) = picked.iter().position(|p| p == label) {
                        picked.remove(i);
                    } else {
                        if exclusive {
                            picked.clear();
                        }
                        picked.push(label.to_string());
                    }
                };
                if gallery {
                    ui.horizontal_wrapped(|ui| {
                        for (label, desc, media) in &opts {
                            let on = picked.contains(label);
                            let r = egui::Frame::new()
                                .stroke(Stroke::new(if on { 2.0 } else { 1.0 }, if on { hue } else { theme::edge() }))
                                .corner_radius(CornerRadius::same(18))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width(300.0);
                                    let (pr, _) = ui.allocate_exact_size(egui::vec2(300.0, 170.0), egui::Sense::hover());
                                    let tex = media.as_deref().and_then(|m| option_picture(ui.ctx(), m));
                                    match &tex {
                                        Some(t) => {
                                            let s = t.size_vec2();
                                            let k = (pr.width() / s.x).min(pr.height() / s.y);
                                            let r = egui::Rect::from_center_size(pr.center(), s * k);
                                            ui.painter().image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                        }
                                        None => {
                                            ui.painter().rect_filled(pr, 10.0, theme::bg2());
                                            ui.painter().text(pr.center(), egui::Align2::CENTER_CENTER, if media.is_some() { "\u{25B6}" } else { "\u{1F5BC}" }, egui::FontId::proportional(28.0), hue.gamma_multiply(0.7));
                                        }
                                    }
                                    if on {
                                        let m = egui::Rect::from_min_size(egui::pos2(pr.right() - 36.0, pr.top() + 8.0), egui::vec2(28.0, 28.0));
                                        ui.painter().rect_filled(m, 7.0, hue);
                                        ui.painter().text(m.center(), egui::Align2::CENTER_CENTER, "\u{2713}", egui::FontId::proportional(16.0), Color32::from_rgb(0x13, 0x16, 0x1B));
                                    }
                                    // open the picture large
                                    if let Some(m) = media {
                                        let zr = egui::Rect::from_min_size(egui::pos2(pr.left() + 8.0, pr.bottom() - 34.0), egui::vec2(26.0, 26.0));
                                        let z = ui.interact(zr, ui.id().with(("zoom", m.as_str())), egui::Sense::click());
                                        ui.painter().rect_filled(zr, 7.0, Color32::from_black_alpha(if z.hovered() { 200 } else { 140 }));
                                        ui.painter().text(zr.center(), egui::Align2::CENTER_CENTER, "\u{2922}", egui::FontId::proportional(14.0), Color32::WHITE);
                                        if z.on_hover_text(format!("See {label} large")).clicked() {
                                            crate::viewer::open(ui.ctx(), m);
                                        }
                                    }
                                    ui.label(RichText::new(label).family(theme::bold()).size(15.0));
                                    if !desc.is_empty() {
                                        ui.label(RichText::new(desc).size(13.5).color(theme::muted()));
                                    }
                                });
                            let hit = ui.interact(r.response.rect, ui.id().with(("opt", label.as_str())), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if hit.clicked() {
                                toggle(label, picked);
                            }
                        }
                    });
                } else {
                    for (label, desc, _) in &opts {
                        let on = picked.contains(label);
                        let r = ui.horizontal(|ui| {
                            ui.label(RichText::new(if on { "\u{2611}" } else { "\u{2610}" }).size(17.0).color(hue));
                            ui.vertical(|ui| {
                                crate::rtl::label(ui, label, egui::FontId::new(15.0, theme::bold()), theme::text());
                                if !desc.is_empty() {
                                    ui.label(RichText::new(desc).size(13.5).color(theme::muted()));
                                }
                            });
                        });
                        let hit = ui.interact(r.response.rect, ui.id().with(("opt", label.as_str())), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if hit.hovered() || on {
                            let y = r.response.rect.bottom() + 3.0;
                            ui.painter().hline(r.response.rect.x_range(), y, Stroke::new(1.0, if on { hue } else { theme::edge() }));
                        }
                        if hit.clicked() {
                            toggle(label, picked);
                        }
                        ui.add_space(6.0);
                    }
                }
                let own = st.own.entry(text.clone()).or_default();
                ui.add(egui::TextEdit::multiline(own).hint_text("Add more details, or write your own answer\u{2026}").desired_rows(1).desired_width(f32::INFINITY));
            });
        });
        let r = inner.response.rect;
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(start.x, r.top() + 2.0), egui::pos2(start.x + 3.0, r.bottom() - 2.0)), 2.0, hue.gamma_multiply(0.8));
        ui.add_space(14.0);
    }
    // the answers as the CLI wants them, worded as the WPF Studio did
    let words = |st: &FormState| {
        let mut m = Map::new();
        for q in &qs {
            let text = sv(q, "question").to_string();
            let multi = q["multiSelect"] == true || (ask.request_id.starts_with("studio-clarify-") && q["exclusive"] == true);
            let parts = st.picked.get(&text).cloned().unwrap_or_default();
            let mut a = if parts.len() > 1 && !multi {
                format!("A mix of {} (combine them; if they truly conflict, ask me which wins)", parts.join(" + "))
            } else {
                parts.join(", ")
            };
            let own = st.own.get(&text).map(|s| s.trim().to_string()).unwrap_or_default();
            if !own.is_empty() {
                a = if a.is_empty() { own } else { format!("{a}. My details: {own}") };
            }
            if a.is_empty() {
                a = "No preference: you decide".into();
            }
            m.insert(text, a.into());
        }
        m
    };
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui.add(egui::Button::new(RichText::new("Send answers").color(Color32::WHITE)).fill(theme::accent().gamma_multiply(0.5))).clicked() {
            ask.answers = words(&st);
            *answer = Some((idx, true, "once"));
        }
        let keep_plan = ask.request_id.starts_with("studio-clarify-") && ask.input["previewApproval"] == true;
        if ui.button(RichText::new(if keep_plan { "Keep plan only" } else { "Skip, decide yourself" }).color(Color32::from_rgb(0xFB, 0x71, 0x85))).clicked() {
            ask.answers = words(&st);
            *answer = Some((idx, false, "once"));
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(sid, st));
}

pub(crate) fn side_panel(ui: &mut egui::Ui, tab: &mut Tab, actions: &mut Vec<Action>) {
    // a pink rule across the top: where the main chat ends and the side chat begins
    let top = ui.max_rect().top() - 8.0;
    let r = ui.max_rect();
    ui.painter().line_segment([egui::pos2(r.left() - 24.0, top), egui::pos2(r.right() + 24.0, top)], Stroke::new(2.0, theme::PINK.gamma_multiply(0.7)));
    ui.horizontal(|ui| {
        ui.label(theme::icon(ic::SIDE, 15.0).color(theme::PINK));
        ui.label(RichText::new("Side chat").family(theme::bold()).size(14.5).color(theme::PINK));
        ui.label(RichText::new("the main chat keeps working above \u{00B7} \u{201C}/main \u{2026}\u{201D} sends a request to it \u{00B7} Esc returns").size(12.0).color(theme::muted()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(ui, ic::CLOSE, "Back to the main chat (Esc): your side answers stay").clicked() {
                tab.side.open = false;
                ui.ctx().memory_mut(|m| m.request_focus(egui::Id::new(("composer", tab.local))));
            }
        });
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("side", tab.local)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
        if tab.side.items.is_empty() && !tab.side.waiting {
            ui.add_space(6.0);
            ui.label(RichText::new("Ask anything about this chat in the message box below. The answer shows here; the task above is not interrupted.").size(13.0).color(theme::muted()));
        }
        for (mine, text) in &tab.side.items {
            if *mine {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    card(fx::blend(theme::user_bubble(), theme::PINK, 0.12)).show(ui, |ui| {
                        ui.set_max_width(ui.available_width() * 0.75);
                        ui.label(text);
                    });
                });
            } else {
                md::render(ui, &md::parse(text));
            }
            ui.add_space(6.0);
        }
        if tab.side.waiting {
            match tab.side.partial.as_deref() {
                Some(p) => {
                    md::render(ui, &md::parse(p));
                    ui.label(RichText::new("Writing\u{2026}").size(12.0).color(theme::PINK));
                }
                None => {
                    ui.label(RichText::new("Thinking\u{2026}").color(theme::PINK));
                }
            }
        }
        // a request for the main chat, reviewed before it is sent
        let busy = tab.busy;
        if let Some(req) = tab.side.for_main.as_mut() {
            ui.add_space(6.0);
            card(theme::raised()).stroke(Stroke::new(1.0, theme::accent2().gamma_multiply(0.5))).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Send to main chat").family(theme::bold()).size(14.0));
                let note = if busy { "Sending will interrupt the current reply and update the task. Only the text below will be sent." } else { "Review the request. Only the text below will be sent to this chat." };
                ui.label(RichText::new(note).size(12.0).color(theme::muted()));
                ui.add(egui::TextEdit::multiline(req).desired_rows(3).desired_width(f32::INFINITY));
                let t = req.trim();
                let ok = !t.is_empty() && !t.starts_with('/') && t.chars().count() <= 32000;
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new(if busy { "Update main task" } else { "Send to main chat" })).clicked() {
                        actions.push(Action::SendToMain { tab: tab.local, text: req.clone() });
                    }
                    if ui.button("Cancel").clicked() {
                        actions.push(Action::SendToMain { tab: tab.local, text: String::new() });
                    }
                });
            });
        }
    });
}

/// A rounded message with a small tail, as the WPF `MessageSkin` paints the twin layout:
/// the tail sits bottom-right on your messages and bottom-left on replies.
pub(crate) fn bubble<R>(ui: &mut egui::Ui, fill: Color32, outgoing: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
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


/// the quote mark, drawn as a detailed icon
const QUOTE: &str = "\u{E9B1}";

/// Messages written while the task runs, at the end of the chat: each waits until the task finishes,
/// with Send now (ends the current reply), Add to the task (local chats: joins without stopping) and Remove.
fn queued_messages(ui: &mut egui::Ui, tab: &Tab, actions: &mut Vec<Action>) {
    if tab.queued.is_empty() {
        return;
    }
    let amber = Color32::from_rgb(0xFF, 0xC8, 0x6B);
    let goto_id = egui::Id::new(("queued-goto", tab.local));
    let goto = ui.ctx().data(|d| d.get_temp::<u64>(goto_id));
    for q in &tab.queued {
        ui.add_space(8.0);
        let lit = goto == Some(q.id);
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            let frame = egui::Frame::new()
                .fill(fx::blend(theme::raised(), amber, if lit { 0.16 } else { 0.06 }))
                .stroke(Stroke::new(if lit { 2.0 } else { 1.0 }, amber.gamma_multiply(if lit { 0.9 } else { 0.45 })))
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin { left: 14, right: 14, top: 8, bottom: 8 })
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width() * 0.78);
                    ui.horizontal(|ui| {
                        ui.label(theme::icon(ic::HISTORY, 11.5).color(amber));
                        ui.label(RichText::new(if tab.busy { "Waiting until the task finishes" } else { "Waiting to be sent" }).size(11.5).color(amber));
                    });
                    crate::rtl::label(ui, &q.text, egui::FontId::proportional(14.5), theme::text());
                    for f in &q.files {
                        ui.label(RichText::new(format!("\u{1F4CE} {f}")).size(12.0).color(theme::muted()));
                    }
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new("Send now").size(12.5).color(theme::on_accent())).fill(theme::accent()).corner_radius(CornerRadius::same(9)))
                            .on_hover_text(if tab.busy { "End the current reply and start with this message" } else { "Send it now" }).clicked()
                        {
                            actions.push(Action::QueuedNow { tab: tab.local, id: q.id });
                        }
                        if tab.busy && tab.is_local() && q.files.is_empty()
                            && ui.add(egui::Button::new(RichText::new("Add to the task").size(12.5)).corner_radius(CornerRadius::same(9)))
                                .on_hover_text("The running task takes it in at its next step, without stopping").clicked()
                        {
                            actions.push(Action::QueuedJoin { tab: tab.local, id: q.id });
                        }
                        if ui.add(egui::Button::new(RichText::new("Remove").size(12.5).color(theme::muted())).corner_radius(CornerRadius::same(9)))
                            .on_hover_text("Take it off the list (its text goes back to the message box)").clicked()
                        {
                            actions.push(Action::QueuedRemove { tab: tab.local, id: q.id });
                        }
                    });
                });
            if lit {
                ui.scroll_to_rect(frame.response.rect, Some(Align::Center));
                // the highlight fades after a moment
                let t_id = egui::Id::new(("queued-goto-at", tab.local));
                let now = ui.input(|i| i.time);
                let since = ui.ctx().data_mut(|d| *d.get_temp_mut_or_insert_with(t_id, || now));
                if now - since > 1.6 {
                    ui.ctx().data_mut(|d| {
                        d.remove::<u64>(goto_id);
                        d.remove::<f64>(t_id);
                    });
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        });
    }
}

pub(crate) fn conversation(ui: &mut egui::Ui, tab: &mut Tab, layout: &str, actions: &mut Vec<Action>) {
    crate::md::set_base(ui.ctx(), tab.opts.get("cwd").and_then(Value::as_str));
    conversation_items(ui, tab, layout, actions);
    queued_messages(ui, tab, actions);
    // while a reply is being written: the same strip, ticking (as the old app's live stats line)
    if tab.busy
        && let Some(t0) = tab.started
    {
        ui.add_space(4.0);
        let live = &tab.live;
        stats_strip(ui, t0.elapsed().as_secs_f64(), 0, live.output, Some(live.tps).filter(|t| *t > 0.0), None, "", false);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    // links drawn elsewhere (side answers, plans) are not new chat content
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("guide-fresh"), false));
}

/// A right-click menu on a message's area. It reads the right-click directly, so text inside the
/// message (selectable labels, links) can't swallow it. `items` returns true once an item ran.
pub(crate) fn message_menu(ui: &mut egui::Ui, rect: egui::Rect, id: egui::Id, items: impl FnOnce(&mut egui::Ui) -> bool) {
    crate::menu::popup(ui, rect, id, items);
}

/// Time · in · out · total · speed, each with its icon and colour (the old app's stats line).
/// `done`: the finished numbers, in muted text; otherwise live, with "reading…" before the first token.
#[allow(clippy::too_many_arguments)]
fn stats_strip(ui: &mut egui::Ui, secs: f64, input: u64, output: u64, tps: Option<f64>, cost: Option<f64>, subtype: &str, done: bool) {
    fn fmt(n: u64) -> String {
        match n {
            0..1_000 => n.to_string(),
            1_000..1_000_000 => format!("{:.1}k", n as f64 / 1000.0),
            _ => format!("{:.2}M", n as f64 / 1_000_000.0),
        }
    }
    let text = if done { theme::muted() } else { theme::text() };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let mut part = |ui: &mut egui::Ui, glyph: &str, col: u32, s: String| {
            ui.label(RichText::new(glyph).family(theme::icons()).size(12.0).color(crate::fx::rgb(col)));
            ui.label(RichText::new(s).size(11.5).color(text));
            ui.add_space(10.0);
        };
        part(ui, "\u{E916}", 0x8FD3FF, format!("{secs:.1} s"));
        if input > 0 {
            part(ui, "\u{E74B}", 0x7DD3FC, format!("in {}", fmt(input)));
        }
        if output > 0 || done {
            part(ui, "\u{E74A}", 0xF9A8D4, format!("out {}{}", if done { "" } else { "~" }, fmt(output)));
        }
        if input > 0 && (output > 0 || done) {
            part(ui, "\u{E8EF}", 0xFFD58A, format!("total {}", fmt(input + output)));
        }
        if let Some(t) = tps {
            part(ui, "\u{EC4A}", 0x67F0DA, format!("{t:.0} tok/s"));
        }
        if let Some(c) = cost.filter(|c| *c > 0.0) {
            part(ui, "\u{E8C7}", 0xFFD58A, format!("${c:.3}"));
        }
        if !done && output == 0 {
            ui.label(RichText::new("reading\u{2026}").italics().size(11.5).color(theme::muted()));
        }
        if !subtype.is_empty() && subtype != "success" {
            part(ui, "\u{E7BA}", 0xFB7185, subtype.to_string());
        }
    });
}

fn conversation_items(ui: &mut egui::Ui, tab: &mut Tab, layout: &str, actions: &mut Vec<Action>) {
    let twin = layout == "twin";
    let last_user = tab.items.iter().rposition(|it| matches!(it, Item::User { .. }));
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
    // Zahra's pointer visits only what arrives after the chat was opened here
    let base_id = egui::Id::new(("guide-base", tab.local));
    let base = ui.ctx().data_mut(|d| *d.get_temp_mut_or_insert_with(base_id, || n));
    let fresh_id = egui::Id::new("guide-fresh");
    // catching you up: back after a while, or opening a chat that finished meanwhile
    let catch_id = egui::Id::new(("guide-catchup", tab.local));
    if crate::guide::back_after(ui.ctx(), 20.0) && !tab.busy {
        ui.ctx().data_mut(|d| d.insert_temp(catch_id, true));
    }
    let catch = ui.ctx().data_mut(|d| d.remove_temp::<bool>(catch_id)).unwrap_or(false);
    let last_answer = tab.items.iter().rposition(|it| matches!(it, Item::Assistant { text, .. } if !text.trim().is_empty()));
    // the latest error offers Retry (your last message again) and Explain
    let last_err = if tab.busy { None } else { tab.items.iter().rposition(|it| matches!(it, Item::Note { kind: NoteKind::Error, .. })) };
    let retry = last_err.and_then(|e| {
        tab.items[..e].iter().rev().find_map(|it| match it {
            Item::User { text, .. } if !text.trim().is_empty() => Some(text.clone()),
            _ => None,
        })
    });
    let local = tab.local;
    let new_from = tab.new_from.filter(|&k| k < n);
    let to_new = ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::new(("conv-to-new", local)))).unwrap_or(false);
    // the files each finished reply names, found once per reply (for its Open buttons)
    for (i, it) in tab.items.iter().enumerate() {
        if !matches!(it, Item::Done { .. }) {
            continue;
        }
        let key = egui::Id::new(("done-files", local, i));
        if ui.ctx().data(|d| d.get_temp::<Vec<String>>(key)).is_some() {
            continue;
        }
        let reply = tab.items[..i].iter().rev().take_while(|it| !matches!(it, Item::User { .. })).filter_map(|it| match it {
            Item::Assistant { text, .. } => Some(text.as_str()),
            _ => None,
        }).collect::<Vec<_>>().join("\n");
        let f = crate::shots::work_files(&reply, 3);
        ui.ctx().data_mut(|d| d.insert_temp(key, f));
    }
    for (i, item) in tab.items.iter_mut().enumerate() {
        ui.ctx().data_mut(|d| d.insert_temp(fresh_id, i >= base));
        if new_from == Some(i) {
            // everything under here arrived while you were away: "New" in coral between two fine
            // wavy lines that keep flowing outward from the word
            ui.add_space(12.0);
            let _unread = n - i;
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
            let p = ui.painter();
            let t = ui.input(|inp| inp.time) as f32;
            let c = r.center();
            let coral = Color32::from_rgb(0xE0, 0x6E, 0x50);
            let g = ui.fonts_mut(|f| f.layout_no_wrap("New".to_string(), egui::FontId::proportional(16.0), coral));
            let half = g.size().x / 2.0 + 16.0;
            p.galley(egui::pos2(c.x - g.size().x / 2.0, c.y - g.size().y / 2.0), g, coral);
            let line = fx::blend(coral, theme::text(), 0.15).gamma_multiply(0.62);
            let (period, amp, speed) = (13.0f32, 1.7f32, 18.0f32);
            // one wave from the word out to `to`; its phase runs away from the word, so it flows outward
            let wave = |from: f32, to: f32| {
                let len = (to - from).abs();
                let dir = (to - from).signum();
                let n = (len / 1.5).ceil().max(2.0) as usize;
                let pts: Vec<egui::Pos2> = (0..=n)
                    .map(|k| {
                        let d = len * k as f32 / n as f32;
                        let y = c.y + ((d - t * speed) / period * std::f32::consts::TAU).sin() * amp;
                        egui::pos2(from + dir * d, y)
                    })
                    .collect();
                // fades in near the word and out at the far end
                for (k, w) in pts.windows(2).enumerate() {
                    let f = k as f32 / n as f32;
                    let fade = (f / 0.06).min(1.0) * ((1.0 - f) / 0.12).min(1.0);
                    p.line_segment([w[0], w[1]], Stroke::new(1.2, line.gamma_multiply(fade)));
                }
            };
            wave(c.x - half, r.left() + 28.0);
            wave(c.x + half, r.right() - 28.0);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            if to_new {
                ui.scroll_to_rect(r, Some(Align::Min));
            }
            ui.add_space(4.0);
        }
        // A message far outside the view is not laid out again: its space is kept with the height
        // it had last time. Long chats with many tool steps used to redo every message each frame,
        // which kept a CPU core busy and made the mouse stutter. The newest few always draw.
        let hkey = egui::Id::new(("item-h", local, i));
        let width = ui.available_width();
        let top = ui.cursor().top();
        let clip = ui.clip_rect();
        if i + 4 < n && !to_new && let Some((h, w)) = ui.ctx().data(|d| d.get_temp::<(f32, f32)>(hkey)) && (w - width).abs() < 0.5 && (top + h < clip.top() - 600.0 || top > clip.bottom() + 600.0) {
            ui.add_space(h);
            continue;
        }
        match item {
            Item::User { text, files } => {
                ui.add_space(8.0);
                let _ = twin;
                {
                    let wide = files.iter().any(|f| theme::thumb(ui.ctx(), f).is_some());
                    let copy_key = egui::Id::new(("copy-hot-sent", tab.local, i));
                    let glow_slot = ui.painter().add(egui::Shape::Noop);
                    let rect = crate::msg_style::sent(ui, layout, "", text, wide, |ui, ink, font| {
                        // Arabic hugs the right edge, so the bubble stays as small as the message
                        let align = if crate::rtl::has_rtl(text) { Align::Max } else { Align::Min };
                        ui.with_layout(Layout::top_down(align), |ui| {
                            crate::rtl::label(ui, text, font, ink);
                            for f in files.iter() {
                                if let Some(tex) = theme::thumb(ui.ctx(), f) {
                                    let s = tex.size_vec2();
                                    let k = (140.0 / s.y.max(1.0)).min(1.0);
                                    let im = ui.add(egui::Image::new(&tex).fit_to_exact_size(s * k).corner_radius(CornerRadius::same(10))).on_hover_text(f.as_str());
                                    if im.contains_pointer() {
                                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("conv-image-hover"), true));
                                    }
                                    continue;
                                }
                                ui.label(RichText::new(format!("\u{1F4CE} {f}")).size(12.0).color(ink.gamma_multiply(0.8)));
                            }
                        });
                    });
                    theme::act_glow(ui, glow_slot, rect, copy_key, ic::COPY);
                    // under your message, on its right: copy it
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        ui.add_space(6.0);
                        let b = theme::mini_button(ui, ic::COPY, "Copy message");
                        theme::act_hover(ui, copy_key, b.hovered());
                        if b.clicked() {
                            ui.ctx().copy_text(text.clone());
                            crate::guide::flash(ui, b.rect.expand(2.0));
                        }
                    });
                    {
                        // right-click: copy, quote, or (your last message) edit and send again
                        let can_edit = Some(i) == last_user && !tab.busy;
                        message_menu(ui, rect, egui::Id::new(("user-msg", tab.local, i)), |ui| {
                            let mut done = false;
                            if crate::menu::item(ui, ic::COPY, "Copy message", "C") {
                                ui.ctx().copy_text(text.clone());
                                done = true;
                            }
                            if crate::menu::item(ui, QUOTE, "Quote in reply", "Q") {
                                actions.push(Action::Quote { tab: tab.local, text: text.clone() });
                                done = true;
                            }
                            if can_edit && crate::menu::item_tip(ui, "\u{E72C}", "Edit and send again", "E", "Puts this message back in the message box to change and send") {
                                actions.push(Action::EditAgain { tab: tab.local, text: text.clone() });
                                done = true;
                            }
                            done
                        });
                    }
                }
                ui.add_space(12.0);
            }
            Item::Assistant { text, thinking, cache, model } => {
                if !thinking.trim().is_empty() {
                    egui::CollapsingHeader::new(RichText::new(format!("{}  Thinking", ic::BRAIN)).family(theme::icons()).size(12.5).color(theme::VIOLET))
                        .id_salt(("think", i))
                        .default_open(false)
                        .show(ui, |ui| {
                            crate::rtl::label(ui, thinking, egui::FontId::proportional(13.0), theme::muted());
                        });
                }
                if !text.trim().is_empty() {
                    let fresh = cache.as_ref().is_none_or(|c| c.len != text.len());
                    if fresh {
                        *cache = Some(crate::chat::Rendered { len: text.len(), blocks: md::parse(text) });
                    }
                    let copy_key = egui::Id::new(("copy-hot", local, i));
                    let quote_key = egui::Id::new(("quote-hot", local, i));
                    let glow_slot = ui.painter().add(egui::Shape::Noop);
                    if let Some(c) = cache {
                        let r = crate::msg_style::reply(ui, layout, "ALSAMI", |ui| {
                            ui.vertical(|ui| md::render(ui, &c.blocks));
                        });
                        // right-click a reply: copy it, quote it, or open the files it mentions
                        message_menu(ui, r, egui::Id::new(("reply-msg", local, i)), |ui| {
                            let mut done = false;
                            if crate::menu::item(ui, ic::COPY, "Copy message", "C") {
                                ui.ctx().copy_text(text.clone());
                                done = true;
                            }
                            if crate::menu::item(ui, "\u{E8D2}", "Copy as plain text", "T") {
                                ui.ctx().copy_text(text.replace("**", "").replace('`', ""));
                                done = true;
                            }
                            if crate::menu::item(ui, QUOTE, "Quote in reply", "Q") {
                                actions.push(Action::Quote { tab: local, text: text.clone() });
                                done = true;
                            }
                            let files = crate::shots::work_files(text, 6);
                            if !files.is_empty() {
                                crate::menu::separator(ui);
                            }
                            for f in files.iter() {
                                let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.clone());
                                if crate::menu::item_tip(ui, "\u{E8E5}", &format!("Open {name}"), "", f.as_str()) {
                                    crate::md::open_local(std::path::Path::new(f));
                                    done = true;
                                }
                            }
                            done
                        });
                        let quoting = ui.ctx().data(|d| d.get_temp::<bool>(quote_key.with("on")).unwrap_or(false));
                        if quoting {
                            theme::act_glow(ui, glow_slot, r, quote_key, QUOTE);
                        } else {
                            theme::act_glow(ui, glow_slot, r, copy_key, ic::COPY);
                        }
                        if catch && Some(i) == last_answer && !tab.busy {
                            // the top of a long answer, where reading starts
                            let top = egui::Rect::from_min_max(r.min + egui::vec2(9.0, 0.0), egui::pos2(r.right(), r.top() + r.height().min(110.0)));
                            crate::guide::note(ui, egui::Id::new(("answer", local, i)), crate::guide::Spot::Answer, top, true);
                        }
                    }

                    let resp = ui.horizontal(|ui| {
                        let b = theme::mini_button(ui, ic::COPY, "Copy reply");
                        theme::act_hover(ui, copy_key, b.hovered());
                        if b.clicked() {
                            ui.ctx().copy_text(text.clone());
                            crate::guide::flash(ui, b.rect.expand(2.0));
                        }
                        let q = theme::mini_button(ui, QUOTE, "Quote in reply");
                        theme::act_hover(ui, quote_key, q.hovered());
                        if q.clicked() {
                            actions.push(Action::Quote { tab: tab.local, text: text.clone() });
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
                // held by the Studio to keep the steps in order: a calm note, the tool runs again after
                let held = result.as_deref().is_some_and(|r| r.starts_with(crate::chat::STUDIO_CHECK));
                let color = if *error { theme::DANGER } else if held { theme::muted() } else if running { theme::accent2() } else { theme::accent() };
                let head = format!("{}  {}{}{}", if *error { ic::WARN } else if held { ic::INFO } else if running { ic::SPARK } else { ic::CHECK }, if *agent { "agent · " } else { "" }, name, if held { " \u{00B7} waits for the step before it" } else { "" });
                let row = egui::Frame::new()
                    .fill(theme::bg2())
                    .stroke(Stroke::new(1.0, color.gamma_multiply(0.25)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if running {
                            // the running mark sits at the right end of the header row
                            let r = ui.max_rect();
                            let v: Value = serde_json::from_str(input).unwrap_or_else(|_| serde_json::json!({ "command": input }));
                            let doing = crate::anim::of_tool(name, &v);
                            let at = egui::Rect::from_center_size(egui::pos2(r.right() - 10.0, r.top() + 10.0), egui::vec2(20.0, 20.0));
                            crate::anim::paint(ui.painter(), at, doing, ui.input(|i| i.time) as f32, Color32::TRANSPARENT);
                            ui.ctx().request_repaint();
                        }
                        egui::CollapsingHeader::new(RichText::new(head).family(theme::icons()).size(12.5).color(color))
                            .id_salt(("tool", i))
                            .default_open(false)
                            .show(ui, |ui| {
                                if !input.is_empty() {
                                    ui.label(RichText::new(input.as_str()).font(theme::mono(12.0)).color(theme::code_ink()));
                                }
                                if let Some(r) = result.as_deref() {
                                    ui.separator();
                                    egui::ScrollArea::vertical().id_salt(("tr", i)).max_height(220.0).show(ui, |ui| {
                                        ui.label(RichText::new(r).font(theme::mono(11.5)).color(if *error { theme::DANGER } else { theme::muted() }));
                                    });
                                }
                            });
                        if !input.is_empty() {
                            ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(crate::rtl::code(input)).font(theme::mono(11.5)).color(theme::muted()))).truncate());
                        }
                    });
                let rect = row.response.rect;
                if *error {
                    crate::guide::note(ui, egui::Id::new(("tool-err", local, i)), crate::guide::Spot::Error, rect, i >= base);
                } else if let Some(file) = crate::guide::changed_file(name, input) {
                    crate::guide::note_label(ui, egui::Id::new(("changed", local, i)), crate::guide::Spot::Changed, rect, i >= base, Some(format!("Changed {file}")));
                }
                ui.add_space(4.0);
            }
            Item::Card(c) => crate::cards::show(ui, c, local, i, actions),
            Item::Note { kind: NoteKind::Translation, text } => crate::cards::translation(ui, text, local, i),
            Item::Note { kind, text } => {
                let (color, glyph) = match kind {
                    NoteKind::Error => (theme::DANGER, ic::WARN),
                    NoteKind::Stopped => (theme::WARN, ic::STOP),
                    NoteKind::Translation => (theme::VIOLET, ic::BRAIN),
                    NoteKind::Info => (theme::muted(), ic::INFO),
                };
                // icon on the left, the text in its own column under it: a long report with several
                // lines and lists wraps down the page (it used to be laid out as side-by-side columns)
                let prefix = if *kind == NoteKind::Translation { "Understood as: " } else { "" };
                let full = format!("{prefix}{}", text.trim());
                let mut lines = full.lines().filter(|l| !l.trim().is_empty());
                let head = lines.next().unwrap_or_default().replace("**", "");
                let rest: Vec<&str> = lines.collect();
                let row = ui.horizontal_top(|ui| {
                    ui.label(theme::icon(glyph, 12.0).color(color));
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width());
                        crate::rtl::label(ui, &head, egui::FontId::proportional(12.5), color);
                        if !rest.is_empty() {
                            // the details of a long report fold away; open them on demand
                            egui::CollapsingHeader::new(RichText::new(format!("Details ({} lines)", rest.len())).size(11.5).color(color.gamma_multiply(0.8)))
                                .id_salt(("note-more", local, i))
                                .default_open(false)
                                .show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    crate::rtl::label(ui, &rest.join("\n"), egui::FontId::proportional(12.0), fx::blend(color, theme::text(), 0.45));
                                });
                        }
                    });
                });
                if *kind == NoteKind::Error {
                    crate::guide::note(ui, egui::Id::new(("err", local, i)), crate::guide::Spot::Error, row.response.rect, i >= base);
                    if Some(i) == last_err {
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            if let Some(again) = &retry
                                && ui.button(RichText::new(format!("{}  Retry", ic::PLAY)).family(theme::icons()).size(12.0)).on_hover_text("Send your last message again").clicked()
                            {
                                actions.push(Action::Say { tab: local, text: again.clone() });
                            }
                            if ui.button(RichText::new(format!("{}  Explain", ic::INFO)).family(theme::icons()).size(12.0)).on_hover_text("Ask what went wrong and how to fix it").clicked() {
                                actions.push(Action::Say { tab: local, text: format!("Explain this error in simple words, and how to fix it:\n\n{text}") });
                            }
                        });
                    }
                }
                ui.add_space(4.0);
            }
            Item::Media { path } => {
                let spot = crate::guide::Spot::of_file(path);
                let (rect, said) = crate::filecard::show(ui, path, false);
                if ui.rect_contains_pointer(rect) {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("conv-image-hover"), true));
                }
                if let Some(s) = said {
                    actions.push(Action::Toast(s));
                }
                crate::guide::note(ui, egui::Id::new(("media", tab.local, i)), spot, rect, i >= base);
                ui.add_space(6.0);
            }
            Item::Done { secs, tps, out_tokens, cost, subtype, in_tokens } => {
                stats_strip(ui, *secs, *in_tokens, *out_tokens, *tps, *cost, subtype, true);
                // the work this reply finished: open it, or its folder (files named in the reply above)
                let key = egui::Id::new(("done-files", local, i));
                let files: Vec<String> = ui.ctx().data(|d| d.get_temp::<Vec<String>>(key)).unwrap_or_default();
                let folder = tab.opts.get("cwd").and_then(Value::as_str).map(str::to_string);
                if !files.is_empty() || folder.is_some() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        // as the old app had it: Open, Show in folder, Copy file, Copy path; right-click for all of it
                        for f in &files {
                            let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            let open = theme::chip_button(ui, ic::PLAY, &format!("Open {name}")).on_hover_text(format!("{f}\nRight-click for more"));
                            if open.clicked() {
                                crate::filecard::open(f);
                            }
                            if theme::mini_button(ui, ic::FOLDER, "Show in folder").clicked() {
                                let _ = std::process::Command::new("explorer").arg(format!("/select,{f}")).spawn();
                            }
                            if theme::mini_button(ui, ic::COPY, "Copy file (paste it in Explorer, a mail or another app)").clicked() {
                                crate::filecard::copy_file(f);
                            }
                            if theme::mini_button(ui, "\u{E8E5}", "Copy path").clicked() {
                                ui.ctx().copy_text(f.clone());
                            }
                            ui.add_space(10.0);
                            message_menu(ui, open.rect, egui::Id::new(("done-file-menu", local, i, f.as_str())), |ui| {
                                let mut done = false;
                                if crate::menu::item(ui, ic::PLAY, "Open", "O") {
                                    crate::filecard::open(f);
                                    done = true;
                                }
                                if crate::menu::item(ui, ic::SAVE, "Save as\u{2026}", "S") {
                                    let _ = crate::filecard::save_as(f);
                                    done = true;
                                }
                                if crate::menu::item(ui, ic::COPY, "Copy file", "C") {
                                    crate::filecard::copy_file(f);
                                    done = true;
                                }
                                if crate::menu::item(ui, "\u{E8E5}", "Copy path", "P") {
                                    ui.ctx().copy_text(f.clone());
                                    done = true;
                                }
                                if crate::menu::item(ui, ic::FOLDER, "Show in folder", "F") {
                                    let _ = std::process::Command::new("explorer").arg(format!("/select,{f}")).spawn();
                                    done = true;
                                }
                                crate::menu::separator(ui);
                                if crate::menu::item(ui, ic::ATTACH, "Attach to the chat", "A") {
                                    actions.push(Action::AttachPath { tab: local, path: f.clone() });
                                    done = true;
                                }
                                done
                            });
                        }
                        if let Some(dir) = &folder
                            && theme::chip_button(ui, ic::FOLDER, "Open folder").on_hover_text(dir.as_str()).clicked()
                        {
                            crate::md::open_local(std::path::Path::new(dir));
                        }
                    });
                }
                ui.add_space(12.0);
            }
        }
        // remember how tall it was, so it can be skipped while it is off screen
        let h = ui.cursor().top() - top;
        if h > 0.0 {
            ui.ctx().data_mut(|d| d.insert_temp(hkey, (h, width)));
        }
    }
}
