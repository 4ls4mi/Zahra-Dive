//! The composer: the message box, the mic, model and effort pickers, presets, the speed line.
#![allow(unused_imports)]

use crate::chat::{Item, NoteKind, Tab};
use crate::theme::{self, ic};
use crate::{Action, Page, Studio, fx, md};
use crate::ui::*;
use crate::chat_view::*;
use crate::sidebar::*;
use crate::settings_page::*;
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use serde_json::{Map, Value};

pub(crate) fn model_combo(ui: &mut egui::Ui, id: &str, models: &[Value], model: &mut String) -> egui::Response {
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
/// The chat's speed for the chip panel: tokens a second, tokens written, and whether it is live.
#[derive(Clone, Copy, Default)]
pub(crate) struct Speed {
    pub tps: f64,
    pub tokens: u64,
    pub live: bool,
}

impl Speed {
    pub fn of(tab: &Tab) -> Speed {
        if tab.busy && tab.live.tps > 0.0 {
            return Speed { tps: tab.live.tps, tokens: tab.live.output, live: true };
        }
        tab.items.iter().rev().find_map(|it| match it {
            crate::chat::Item::Done { tps: Some(t), out_tokens, .. } => Some(Speed { tps: *t, tokens: *out_tokens, live: false }),
            _ => None,
        }).unwrap_or_default()
    }
}

/// One button for how the chat runs: the model, its effort, the memory preset and the permissions.
#[allow(clippy::too_many_arguments)]
pub(crate) fn model_chip(ui: &mut egui::Ui, id: &str, models: &[Value], model: &mut String, levels: &[String], effort: &mut String, speed: Speed, presets: &[Value], preset: &mut String, modes: &[Value], mode: Option<&mut String>) {
    let mut mode = mode;
    let label = models.iter().find(|m| sv(m, "id") == model.as_str()).map(|m| sv(m, "label").to_string()).unwrap_or_else(|| model.clone());
    let demo_max = std::env::var("STUDIO_CHIP_DEMO").as_deref() == Ok("max");
    let idx = if demo_max { levels.len().saturating_sub(1) } else { levels.iter().position(|l| l == effort).unwrap_or(levels.len().saturating_sub(1).min(2)) };
    let max = !levels.is_empty() && idx + 1 == levels.len();
    let open_id = egui::Id::new(("chip-open", id));
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id).unwrap_or_else(|| std::env::var("STUDIO_CHIP_DEMO").as_deref() == Ok("1")));
    // the chip: model name, then effort bars and the level
    let shown_effort = if demo_max { levels.last().cloned().unwrap_or_default() } else { effort.clone() };
    // brief: the model in a word or two and the effort as its liquid pill (the full names are in the tooltip and the panel)
    let _ = &shown_effort;
    let text = brief_label(&label);
    let galley = ui.painter().layout_no_wrap(text, egui::FontId::proportional(12.5), theme::text());
    let bars_w = if levels.is_empty() { 0.0 } else { 30.0 };
    let size = egui::vec2(galley.size().x + bars_w + 34.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let tip = {
        let mut t = format!("{label}\nEffort: {effort}");
        if let Some(p) = presets.iter().find(|p| sv(p, "id") == preset.as_str()) {
            t.push_str(&format!("\nMemory: {}", sv(p, "label")));
        }
        if let Some(m) = mode.as_deref().and_then(|m| modes.iter().find(|x| sv(x, "id") == m)) {
            t.push_str(&format!("\nPermissions: {}", sv(m, "label")));
        }
        t.push_str("\nClick to change");
        t
    };
    let resp = resp.on_hover_text(tip);
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    let hot = resp.hovered() || open;
    p.rect_filled(rect, CornerRadius::same(15), if hot { theme::hover() } else { theme::float() });
    p.rect_stroke(rect, CornerRadius::same(15), Stroke::new(1.0, theme::hair(if hot { 50 } else { 28 })), egui::StrokeKind::Inside);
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
        let warm = crate::liquid::colors(1, 2).1;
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
    // the effort: a small pill of flowing liquid
    if !levels.is_empty() {
        let bx = x0 + galley.size().x + 8.0;
        let pill = egui::Rect::from_min_size(egui::pos2(bx, rect.center().y - 4.0), egui::vec2(24.0, 8.0));
        crate::liquid::mini(ui, pill, idx, levels.len());
    }
    let p = ui.painter();
    // caret
    let cx = rect.right() - 12.0;
    let cy = rect.center().y;
    p.add(egui::Shape::convex_polygon(vec![egui::pos2(cx - 3.5, cy - 1.5), egui::pos2(cx + 3.5, cy - 1.5), egui::pos2(cx, cy + 2.5)], theme::muted(), Stroke::NONE));
    if resp.clicked() {
        open = !open;
    }
    if open {
        let w = 320.0;
        // the panel opens upward from the button: margins, title bar and frame taken off
        let room = (rect.top() - 6.0 - ui.ctx().content_rect().top() - crate::titlebar::HEIGHT - 12.0 - 24.0).max(120.0);
        let area = egui::Area::new(egui::Id::new(("chip-panel", id)))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(egui::pos2(rect.left(), rect.top() - 6.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(theme::float())
                    .stroke(Stroke::new(1.0, theme::hair(36)))
                    .corner_radius(CornerRadius::same(14))
                    .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: theme::shade(140) })
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(w);
                        // never taller than the room above the button, so it never covers it
                        egui::ScrollArea::vertical().id_salt(("chip-scroll", id)).max_height(room).show(ui, |ui| {
                        ui.set_width(w);
                        // the starred defaults (new chats start with them) and fast mode
                        let mut stars: Value = ui.ctx().data(|d| d.get_temp::<Value>(egui::Id::new("picker-stars"))).unwrap_or_default();
                        if !stars.is_object() {
                            stars = serde_json::json!({});
                        }
                        let stars_before = stars.clone();
                        let star = |ui: &mut egui::Ui, on: bool, tip: String| -> bool {
                            ui.add(egui::Button::new(RichText::new(if on { "\u{2605}" } else { "\u{2606}" }).size(16.0).color(if on { Color32::from_rgb(0xFF, 0xD1, 0x85) } else { theme::muted() })).frame_when_inactive(false))
                                .on_hover_text(tip)
                                .clicked()
                        };
                        // an FCC client in a terminal inside this chat (one row, always in view)
                        if crate::fccterm::picker(ui, id) {
                            open = false;
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Model").size(11.5).color(theme::muted()));
                            ui.label(RichText::new("\u{2605} = default for new chats").size(10.5).color(theme::muted()));
                        });
                        let qid = egui::Id::new(("picker-search", id));
                        let mut q: String = ui.ctx().data(|d| d.get_temp(qid)).unwrap_or_default();
                        ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search models\u{2026}").desired_width(f32::INFINITY));
                        let ql = q.trim().to_lowercase();
                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                            let mut group = "";
                            let mut any = false;
                            for m in models {
                                let mid = sv(m, "id");
                                if !ql.is_empty() && !sv(m, "label").to_lowercase().contains(&ql) && !mid.to_lowercase().contains(&ql) && !sv(m, "group").to_lowercase().contains(&ql) {
                                    continue;
                                }
                                any = true;
                                let g = sv(m, "group");
                                if g != group {
                                    group = g;
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(g).size(11.0).color(theme::muted()));
                                }
                                let sel = mid == model.as_str();
                                ui.horizontal(|ui| {
                                    let on = stars["model"].as_str() == Some(mid);
                                    if star(ui, on, format!("{} default model \u{b7} {}", if on { "Clear" } else { "Set" }, sv(m, "label"))) {
                                        stars["model"] = if on { Value::Null } else { mid.into() };
                                    }
                                    let r = ui.add(egui::Button::selectable(sel, RichText::new(sv(m, "label")).size(13.0)).min_size(egui::vec2(ui.available_width(), 26.0))).on_hover_text(mid);
                                    if r.clicked() {
                                        *model = mid.to_string();
                                    }
                                });
                            }
                            if !any {
                                ui.label(RichText::new("No model matches.").size(12.5).color(theme::muted()));
                            }
                            });
                        });
                        ui.ctx().data_mut(|d| d.insert_temp(qid, q));
                        // fast mode, for ChatGPT models that offer it
                        let catalog: Value = ui.ctx().data(|d| d.get_temp::<Value>(egui::Id::new("gpt-catalog"))).unwrap_or_default();
                        let has_fast = model.strip_prefix("chatgpt:").is_some_and(|s| catalog[s]["supports_fast"] == true);
                        if has_fast {
                            let fid = egui::Id::new(("picker-fast", id));
                            let mut f = ui.ctx().data(|d| d.get_temp::<bool>(fid)).unwrap_or(false);
                            if ui.checkbox(&mut f, "\u{26A1} Fast mode").on_hover_text("Quicker answers from ChatGPT (uses more of your plan)").changed() {
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(fid, f);
                                    d.insert_temp(egui::Id::new(("picker-fast-changed", id)), true);
                                });
                            }
                        }
                        if !levels.is_empty() {
                            ui.horizontal(|ui| {
                                let on = stars["values"][model.as_str()]["effort"].as_str() == Some(effort.as_str());
                                if star(ui, on, format!("{} default effort for this model \u{b7} {effort}", if on { "Clear" } else { "Set" })) {
                                    if !stars["values"].is_object() {
                                        stars["values"] = serde_json::json!({});
                                    }
                                    if !stars["values"][model.as_str()].is_object() {
                                        stars["values"][model.as_str()] = serde_json::json!({});
                                    }
                                    stars["values"][model.as_str()]["effort"] = if on { Value::Null } else { effort.clone().into() };
                                }
                                ui.label(RichText::new("Default effort for this model").size(11.5).color(theme::muted()));
                            });
                        }
                        // the memory preset gets its star too: new chats with this model start with it
                        if !presets.is_empty() && !preset.is_empty() {
                            let label = presets.iter().find(|p| sv(p, "id") == preset.as_str()).map(|p| sv(p, "label").to_string()).unwrap_or_else(|| preset.clone());
                            ui.horizontal(|ui| {
                                let on = stars["values"][model.as_str()]["preset"].as_str() == Some(preset.as_str());
                                if star(ui, on, format!("{} default memory for this model \u{b7} {label}", if on { "Clear" } else { "Set" })) {
                                    if !stars["values"].is_object() {
                                        stars["values"] = serde_json::json!({});
                                    }
                                    if !stars["values"][model.as_str()].is_object() {
                                        stars["values"][model.as_str()] = serde_json::json!({});
                                    }
                                    stars["values"][model.as_str()]["preset"] = if on { Value::Null } else { preset.clone().into() };
                                }
                                ui.label(RichText::new(format!("Default memory for this model \u{b7} {label}")).size(11.5).color(theme::muted()));
                            });
                        }
                        if stars != stars_before {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::new("picker-stars"), stars.clone());
                                d.insert_temp(egui::Id::new("picker-stars-changed"), true);
                            });
                        }
                        if !levels.is_empty() {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Effort").size(11.5).color(theme::muted()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let c = crate::liquid::colors(idx, levels.len()).1;
                                    ui.label(RichText::new(effort.as_str()).size(13.0).color(c).strong());
                                });
                            });
                            ui.add_space(2.0);
                            if let Some(ni) = crate::liquid::slider(ui, egui::Id::new(("effort-liquid", id)), idx, levels, w) {
                                *effort = levels[ni].clone();
                            }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Quicker").size(11.0).color(theme::muted()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new("Thinks harder").size(11.0).color(theme::muted()));
                                });
                            });
                        }
                        // memory and permissions live here too
                        let row = |ui: &mut egui::Ui, title: &str, list: &[Value], cur: &mut String| {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.label(RichText::new(title).size(11.5).color(theme::muted()));
                            ui.horizontal_wrapped(|ui| {
                                for x in list {
                                    let xid = sv(x, "id");
                                    let r = ui.add(egui::Button::selectable(cur.as_str() == xid, RichText::new(sv(x, "label")).size(12.5)));
                                    let d = sv(x, "detail");
                                    let r = if d.is_empty() { r } else { r.on_hover_text(d) };
                                    if r.clicked() {
                                        *cur = xid.to_string();
                                    }
                                }
                            });
                        };
                        if !presets.is_empty() {
                            row(ui, "Memory", presets, preset);
                        }
                        if let Some(m) = mode.as_deref_mut() {
                            if !modes.is_empty() {
                                row(ui, "Permissions", modes, m);
                            }
                        }
                        // the speed of this chat: live while it writes, else its last reply
                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Speed").size(11.5).color(theme::muted()));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if speed.tps > 0.0 {
                                    let c = fx::speed_color(speed.tps);
                                    ui.label(RichText::new(format!("{} tokens", speed.tokens)).size(12.0).color(theme::muted()));
                                    ui.label(RichText::new(format!("{:.0} tok/s", speed.tps)).size(13.0).color(c).strong());
                                    if speed.live {
                                        theme::dot(ui, c);
                                    }
                                } else {
                                    ui.label(RichText::new("shows after the first reply").size(11.5).color(theme::muted()));
                                }
                            });
                        });
                        });
                    });
            });
        // a click anywhere else closes it
        let clicked_out = ui.input(|i| i.pointer.any_click())
            && !resp.clicked()
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|q| !area.response.rect.contains(q) && !rect.contains(q));
        if clicked_out || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
}

/// The suggested next message: a quiet pill with a lit bulb (a warm glow round it, no motion).
/// Returns true when clicked (Tab does the same in the message box).
fn suggestion_tip(ui: &mut egui::Ui, text: &str) -> bool {
    tip_chip(ui, text, true)
}

/// A suggestion pill with its lit bulb; `main`: the one Tab takes (with its key cap).
fn tip_chip(ui: &mut egui::Ui, text: &str, main: bool) -> bool {
    let shown: String = if text.chars().count() > 70 { format!("{}\u{2026}", text.chars().take(69).collect::<String>()) } else { text.to_string() };
    let g = ui.painter().layout_no_wrap(shown, egui::FontId::proportional(12.5), theme::text());
    let key = ui.painter().layout_no_wrap("Tab".into(), egui::FontId::proportional(10.5), theme::muted());
    let size = egui::vec2(30.0 + g.size().x + if main { 10.0 + key.size().x + 12.0 + 8.0 } else { 12.0 }, 26.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let hot = ui.ctx().animate_bool_with_time(r.id.with("hot"), r.hovered(), 0.12);
    let press = ui.ctx().animate_bool_with_time(r.id.with("press"), r.is_pointer_button_down_on(), 0.06);
    let warm = Color32::from_rgb(0xFF, 0xD5, 0x6B);
    let p = ui.painter();
    let rr = CornerRadius::same(13);
    p.rect_filled(rect, rr, fx::blend(theme::float(), warm, 0.05 + 0.07 * hot + 0.08 * press));
    p.rect_stroke(rect, rr, Stroke::new(1.0, fx::blend(theme::hair(30), warm, 0.25 + 0.4 * hot)), egui::StrokeKind::Inside);
    // the bulb: an empty outline that fills with light from the bottom up, then sends out short
    // rays of light around it, fades and starts again (faster while the pointer is on the tip)
    let bulb = egui::pos2(rect.left() + 15.0, rect.center().y - 1.0);
    let t = ui.input(|i| i.time) as f32 * (1.0 + 0.6 * hot) + (text.len() % 5) as f32 * 0.4;
    let ph = t % 3.4;
    let fill = (ph / 1.1).clamp(0.0, 1.0);
    let rays = ((ph - 1.0) / 0.7).clamp(0.0, 1.0);
    let fade = 1.0 - ((ph - 2.8) / 0.6).clamp(0.0, 1.0);
    let ease = |u: f32| u * u * (3.0 - 2.0 * u);
    let (fill, rays) = (ease(fill) * fade, ease(rays) * fade);
    let br = 4.8;
    if rays > 0.0 {
        p.add(fx::radial_glow(egui::Rect::from_center_size(bulb, egui::vec2(30.0, 30.0)), egui::vec2(0.5, 0.5), egui::vec2(0.5, 0.5), warm.gamma_multiply(0.30 * rays)));
    }
    // the light inside, rising from the bottom of the glass
    if fill > 0.0 {
        let top = bulb.y + br - 2.0 * br * fill;
        let clip = egui::Rect::from_min_max(egui::pos2(bulb.x - br - 1.0, top), egui::pos2(bulb.x + br + 1.0, bulb.y + br + 1.0));
        let pc = p.with_clip_rect(clip.intersect(p.clip_rect()));
        pc.circle_filled(bulb, br - 0.6, warm.gamma_multiply(0.55 + 0.45 * fill));
        if fill > 0.85 {
            p.circle_filled(bulb - egui::vec2(1.2, 1.4), 1.5, Color32::from_rgb(0xFF, 0xFB, 0xE6).gamma_multiply((fill - 0.85) / 0.15));
        }
    }
    // the glass and its screw base
    p.circle_stroke(bulb, br, Stroke::new(1.3, fx::blend(warm, theme::muted(), 0.35 - 0.35 * fill)));
    p.rect_filled(egui::Rect::from_center_size(bulb + egui::vec2(0.0, br + 1.6), egui::vec2(4.4, 2.6)), CornerRadius::same(1), Color32::from_rgb(0xB8, 0xB2, 0xA6));
    // little lines of light around it, growing outward
    if rays > 0.0 {
        for k in 0..7 {
            let a = (-180.0 + k as f32 * 30.0_f32).to_radians();
            let dir = egui::vec2(a.cos(), a.sin());
            let start = bulb + dir * (br + 2.2);
            let end = bulb + dir * (br + 2.2 + 3.6 * rays);
            p.line_segment([start, end], Stroke::new(1.3, warm.gamma_multiply(0.85 * rays)));
        }
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    let tx = rect.left() + 30.0;
    p.galley(egui::pos2(tx, rect.center().y - g.size().y / 2.0), g.clone(), theme::text());
    if !main {
        return r.on_hover_text(format!("{text}\n\nAnother idea for your next message. Click to put it in the message box.")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    }
    // a small key cap for Tab
    let kr = egui::Rect::from_min_size(egui::pos2(tx + g.size().x + 10.0, rect.center().y - 8.0), egui::vec2(key.size().x + 12.0, 16.0));
    p.rect_stroke(kr, CornerRadius::same(4), Stroke::new(1.0, theme::hair(50)), egui::StrokeKind::Inside);
    p.galley(egui::pos2(kr.left() + 6.0, kr.center().y - key.size().y / 2.0), key, theme::muted());
    r.on_hover_text(format!("{text}\n\nSuggested next message. Click or press Tab to put it in the message box, edit it, then Enter to send."))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// "Qwen4 35B A3B Abliterated 8-bit (MXFP8)" -> "Qwen4 35B · MXFP8"; "Claude Opus 5.5" -> "Opus 5.5".
pub(crate) fn brief_label(label: &str) -> String {
    let quant = label.split_once('(').and_then(|(_, r)| r.split_once(')')).map(|(q, _)| q.trim().to_string());
    let head = label.split('(').next().unwrap_or(label);
    let words: Vec<&str> = head.split_whitespace().filter(|w| !matches!(w.to_lowercase().as_str(), "claude" | "chatgpt" | "abliterated" | "uncensored" | "instruct")).collect();
    let size = words.iter().position(|w| w.len() <= 5 && w.ends_with(['B', 'b']) && w[..w.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.'));
    let mut out = match size {
        Some(k) if k > 0 => format!("{} {}", words[0], words[k]),
        _ => words.iter().take(2).copied().collect::<Vec<_>>().join(" "),
    };
    if let Some(q) = quant {
        out.push_str(&format!(" \u{00B7} {q}"));
    }
    out.chars().take(22).collect()
}

#[allow(dead_code)]
pub(crate) fn preset_combo(ui: &mut egui::Ui, id: &str, presets: &[Value], preset: &mut String) -> egui::Response {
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

/// Height of the band between the speed line and the message box.
const BAND: f32 = 36.0;

/// What the mic's menu shows: the chosen languages and model, and the models on this PC.
pub(crate) struct VoiceSetup {
    pub langs: String,
    /// the model folder you picked ("" = the usual large-v3-turbo)
    pub model: String,
    pub root: Option<std::path::PathBuf>,
    /// the recogniser ("live", "inapp", "windows") and microphone (-1 = Windows default)
    pub engine: &'static str,
    pub mic: i64,
    /// the level of the microphone dictation is listening to
    pub level: Option<std::sync::Arc<std::sync::atomic::AtomicU32>>,
}

impl VoiceSetup {
    pub fn from_settings(settings: &Value, root: Option<std::path::PathBuf>) -> Self {
        Self {
            langs: settings["dictation_langs"].as_str().filter(|l| !l.is_empty()).unwrap_or("ar,en").to_string(),
            model: settings["dictation_model"].as_str().unwrap_or_default().to_string(),
            root,
            engine: crate::voice_ui::engine(settings),
            mic: crate::voice_ui::mic_index(settings),
            level: None,
        }
    }

    pub fn with_level(mut self, level: Option<std::sync::Arc<std::sync::atomic::AtomicU32>>) -> Self {
        self.level = level;
        self
    }
}

const LANGS: [(&str, &str); 4] = [("ar,en", "Arabic and English"), ("ar", "Arabic only"), ("en", "English only"), ("auto", "Any language")];

/// The mic: click to dictate (click again to stop); the arrow beside it opens the voice menu.
fn mic(ui: &mut egui::Ui, local: u64, live: bool, voice: &VoiceSetup, actions: &mut Vec<Action>) {
    let lang_label = LANGS.iter().find(|l| l.0 == voice.langs).map(|l| l.1).unwrap_or("Arabic and English");
    let model_name = if voice.model.is_empty() {
        "large-v3-turbo".to_string()
    } else {
        std::path::Path::new(&voice.model).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    };
    let live = live || crate::voice::win_typing() == Some(local);
    // one split key: the mic and, joined to it, the arrow for its menu
    let (whole, _) = ui.allocate_exact_size(egui::vec2(52.0, 32.0), egui::Sense::hover());
    let mic_rect = egui::Rect::from_min_size(whole.min, egui::vec2(34.0, 32.0));
    let arrow_rect = egui::Rect::from_min_max(egui::pos2(mic_rect.right(), whole.top()), whole.max);
    let r = ui.interact(mic_rect, ui.id().with(("mic", local)), egui::Sense::click());
    let ar = ui.interact(arrow_rect, ui.id().with(("mic-menu", local)), egui::Sense::click());
    let col = if live { theme::DANGER } else { crate::icons::color(ic::MIC) };
    {
        let hm = ui.ctx().animate_bool_with_time(r.id.with("h"), r.hovered(), 0.12);
        let ha = ui.ctx().animate_bool_with_time(ar.id.with("h"), ar.hovered(), 0.12);
        let p = ui.painter();
        let rr = CornerRadius::same(9);
        let any = hm.max(ha);
        p.rect_filled(whole, rr, col.gamma_multiply(if live { 0.2 } else { 0.06 + 0.06 * any }));
        p.rect_stroke(whole, rr, Stroke::new(1.0, col.gamma_multiply(0.25 + 0.4 * any)), egui::StrokeKind::Inside);
        if hm > 0.0 {
            p.rect_filled(mic_rect, CornerRadius { nw: 9, sw: 9, ne: 0, se: 0 }, col.gamma_multiply(0.10 * hm));
        }
        if ha > 0.0 {
            p.rect_filled(arrow_rect, CornerRadius { nw: 0, sw: 0, ne: 9, se: 9 }, col.gamma_multiply(0.12 * ha));
        }
        p.line_segment([egui::pos2(mic_rect.right(), whole.top() + 7.0), egui::pos2(mic_rect.right(), whole.bottom() - 7.0)], Stroke::new(1.0, col.gamma_multiply(0.35)));
        crate::icons::paint(ui, mic_rect, ic::MIC, 18.0, None);
        let c = arrow_rect.center();
        p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x - 3.5, c.y - 1.5), egui::pos2(c.x + 3.5, c.y - 1.5), egui::pos2(c.x, c.y + 2.5)], col.gamma_multiply(0.6 + 0.4 * ha), Stroke::NONE));
    }
    let tip = match (live, voice.engine) {
        (true, _) => "Stop dictation".to_string(),
        (false, "live") => format!("Dictate with the microphone\n{lang_label} \u{00B7} Whisper {model_name}"),
        (false, e) => format!("Dictate with the microphone\n{}", crate::voice_ui::engine_name(e)),
    };
    let r = r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
    if live {
        crate::voice_ui::meter_under(ui, r.rect, voice.level.as_ref());
    }
    if r.clicked() {
        actions.push(Action::Dictate(local));
    }
    let save = |actions: &mut Vec<Action>, k: &str, v: String| {
        let mut f = Map::new();
        f.insert(k.into(), v.into());
        actions.push(Action::SaveSettings(f));
    };
    let ar = ar.on_hover_text("Voice: language and speech model").on_hover_cursor(egui::CursorIcon::PointingHand);
    egui::Popup::menu(&ar).show(|ui| {
        ui.set_min_width(270.0);
        crate::voice_ui::menu_choices(ui, voice.engine, voice.mic, actions);
        ui.separator();
        ui.label(RichText::new("Language I speak").size(11.5).color(theme::muted()));
        for (id, label) in LANGS {
            if ui.radio(voice.langs == id, label).clicked() {
                save(actions, "dictation_langs", id.to_string());
            }
        }
        ui.separator();
        ui.label(RichText::new("Speech model (Whisper)").size(11.5).color(theme::muted()));
        let found = voice.root.as_deref().map(crate::voice::whisper_models).unwrap_or_default();
        let mut listed = false;
        for m in &found {
            let name = m.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let chosen = if voice.model.is_empty() { name == "large-v3-turbo" } else { std::path::Path::new(&voice.model) == m.as_path() };
            listed |= chosen;
            if ui.radio(chosen, name).clicked() {
                save(actions, "dictation_model", m.to_string_lossy().to_string());
            }
        }
        if !voice.model.is_empty() && !listed {
            let _ = ui.radio(true, format!("{model_name} (your folder)"));
        }
        if found.is_empty() && voice.model.is_empty() {
            ui.label(RichText::new("No Whisper model found on this PC.").size(12.0).color(theme::WARN));
        }
        if ui.button("Choose a model folder\u{2026}").on_hover_text("A Whisper model folder with a model.bin in it").clicked() {
            actions.push(Action::PickSpeechModel);
            ui.close();
        }
        ui.separator();
        let picked = (!voice.model.is_empty()).then(|| std::path::Path::new(&voice.model));
        let ready = voice.root.as_deref().and_then(|r| crate::voice::whisper_paths_for(r, picked)).is_some();
        if ready {
            ui.label(RichText::new(format!("\u{2714} Ready: {lang_label}, {model_name}")).size(12.0).color(theme::accent2()));
        } else {
            ui.label(RichText::new("Voice is not set up yet: the Whisper program or model is missing.").size(12.0).color(theme::WARN));
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn composer(ui: &mut egui::Ui, tab: &mut Tab, models: &[Value], modes: &[Value], efforts_by: &Value, dictating: Option<u64>, voice: &VoiceSetup, running: usize, lights: &fx::Lights, actions: &mut Vec<Action>) {
    let local = tab.local;
    // The speed line runs across the whole lane, past the composer's side margins: the border
    // between the conversation and the message box, a steady band above the box.
    let top = ui.cursor().top();
    let lane = ui.max_rect();
    let line = egui::Rect::from_min_max(egui::pos2(lane.left() - 24.0, top), egui::pos2(lane.right() + 24.0, top + 10.0));
    fx::rim(ui.painter(), line, true, &lights.speed_line());
    ui.add_space(10.0);
    let band_top = ui.cursor().top();
    // Questions, permission prompts and plans waiting for the user.
    let mut answer = None;
    if !tab.asks.is_empty() {
        // A long questionnaire scrolls in its own area: the message-box panel never grows past
        // the window, so the conversation can't be painted over it (it used to be unclickable).
        let win_h = ui.ctx().content_rect().height();
        let max_h = (win_h * 0.62 - 120.0).max(160.0);
        egui::ScrollArea::vertical()
            .id_salt(("asks", local))
            .max_height(max_h)
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                for (i, ask) in tab.asks.iter_mut().enumerate() {
                    ask_card(ui, ask, i, &mut answer);
                    ui.add_space(6.0);
                }
            });
    }
    if let Some((idx, allow, scope)) = answer {
        actions.push(Action::Answer { tab: local, idx, allow, scope });
    }
    queued_list(ui, tab, actions);
    // Activity line (also while only its helpers are still working)
    let helpers = tab.helpers();
    if tab.busy || helpers > 0 {
        ui.horizontal(|ui| {
            let doing = crate::anim::of_tab(tab);
            crate::anim::show(ui, doing, 22.0, Color32::TRANSPARENT);
            let secs = tab.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
            let phase = if tab.phase.is_empty() { doing.label() } else { &tab.phase };
            ui.label(RichText::new(format!("{phase}\u{2026}  {}:{:02}", secs / 60, secs % 60)).size(12.5).color(theme::accent2()));
            if tab.live.tps > 0.0 {
                ui.label(RichText::new(format!("{:.0} tok/s · {} tokens", tab.live.tps, tab.live.output)).size(12.5).color(theme::muted()));
            }
            if helpers > 0 {
                let last = tab.bg.values().filter(|b| !b.done && !b.last.is_empty()).map(|b| b.last.clone()).next_back().unwrap_or_default();
                ui.label(RichText::new(format!("{helpers} helper{} working", if helpers == 1 { "" } else { "s" })).size(12.5).color(theme::VIOLET)).on_hover_text(last);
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
    } else {
        // one suggestion for the next message, on the right of the status line
        let tip = if !tab.side.open && (tab.draft.is_empty() || crate::cards::suggestion_fits(tab)) { tab.suggestion.clone() } else { None };
        if !tab.status.is_empty() || lights.caption.is_some() || tip.is_some() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&tab.status).size(12.0).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(t) = &tip {
                        if suggestion_tip(ui, t) {
                            crate::sfx::play("take", 200);
                            tab.draft = t.clone();
                            tab.suggestion = None;
                            // the box takes the focus on the next frame (this click would take it away
                            // again now), caret at the end: Enter then sends it
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("composer-refocus", local)), true));
                            ui.ctx().request_repaint();
                        }
                    } else if let Some((text, color)) = &lights.caption {
                        ui.label(RichText::new(text).size(13.0).family(theme::bold()).color(*color));
                    }
                });
            });
        }
    }
    // other chats still working: say so, with a way to stop them all
    if running > 1 || (running == 1 && !tab.busy) {
        ui.horizontal(|ui| {
            let others = if tab.busy { running - 1 } else { running };
            ui.label(RichText::new(format!("Still running: {running} chat{}{}", if running == 1 { "" } else { "s" }, if others > 0 && tab.busy { format!(" ({others} besides this one)") } else { String::new() })).size(12.0).color(theme::muted()));
            if ui.add(egui::Button::new(RichText::new("Stop all").size(12.0).color(theme::DANGER)).corner_radius(CornerRadius::same(10))).on_hover_text("Stop every running chat").clicked() {
                actions.push(Action::KillAll);
            }
        });
    }
    // the PC is short of memory: end a program, or wait and let the task go on by itself
    if let Some(ram) = tab.ram.clone() {
        let orange = Color32::from_rgb(0xFF, 0xB8, 0x6B);
        egui::Frame::new()
            .fill(fx::blend(theme::raised(), orange, 0.08))
            .stroke(Stroke::new(1.0, orange.gamma_multiply(0.5)))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin { left: 16, right: 16, top: 12, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Your PC is short of memory").size(15.0).family(theme::bold()).color(orange));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ram.settled && theme::icon_button(ui, theme::ic::CLOSE, "Hide").clicked() {
                            actions.push(Action::RamDismiss(local));
                        }
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{:.1} GB free; the local model needs about {:.1} GB free to go on. You can end a program to free memory, or not: then the task waits and continues by itself once memory is free.",
                        ram.free as f64 / 1024.0,
                        ram.need as f64 / 1024.0
                    ))
                    .size(12.5)
                    .color(theme::muted()),
                );
                ui.add_space(6.0);
                ui.add_enabled_ui(!ram.settled, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (name, mb) in &ram.programs {
                            if ui
                                .button(RichText::new(format!("End {name}  \u{b7}  {:.1} GB", *mb as f64 / 1024.0)).size(12.5).color(Color32::from_rgb(0xFB, 0x71, 0x85)))
                                .on_hover_text(format!("Closes every {name} window (asked politely first). Unsaved work in it can be lost."))
                                .clicked()
                            {
                                actions.push(Action::RamEnd { tab: local, name: name.clone() });
                            }
                        }
                        if ui.button(RichText::new("Don't end anything, wait").size(12.5)).clicked() {
                            actions.push(Action::RamWait(local));
                        }
                    });
                });
                if !ram.status.is_empty() {
                    ui.label(RichText::new(&ram.status).size(12.5).color(theme::muted()));
                }
            });
        ui.add_space(4.0);
    }
    // the provider's usage ran out: switch to another model and carry on
    if let Some(why) = tab.limit.clone() {
        let here = tab.model();
        let prov = |m: &str| m.split(':').next().unwrap_or("").to_string();
        let mut picks: Vec<(String, String)> = Vec::new();
        for m in models {
            let id = sv(m, "id");
            if prov(id) != prov(&here) && !picks.iter().any(|(p, _)| prov(p) == prov(id)) {
                picks.push((id.to_string(), sv(m, "label").to_string()));
            }
        }
        egui::Frame::new()
            .fill(fx::blend(theme::raised(), theme::WARN, 0.10))
            .stroke(Stroke::new(1.0, theme::WARN.gamma_multiply(0.6)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Usage limit reached").size(14.0).family(theme::bold()).color(theme::WARN));
                if !why.is_empty() {
                    ui.label(RichText::new(&why).size(12.5).color(theme::muted()));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Switch and continue with:").size(12.5));
                    for (id, label) in picks.iter().take(4) {
                        if ui.button(RichText::new(short_label(label)).size(12.5)).on_hover_text(format!("Switch this chat to {label} and carry on where it stopped")).clicked() {
                            actions.push(Action::SwitchAndContinue { tab: local, model: id.clone() });
                        }
                    }
                    if picks.is_empty() {
                        ui.label(RichText::new("No other provider is set up.").size(12.5).color(theme::muted()));
                    }
                    if prov(&here) != "chatgpt" && !picks.iter().any(|(p, _)| prov(p) == "chatgpt") && ui.button(RichText::new("Sign in to ChatGPT").size(12.5)).clicked() {
                        actions.push(Action::ChatGpt("login"));
                    }
                    if ui.button(RichText::new("FCC models").size(12.5)).on_hover_text("Providers and free models in Free Claude Code").clicked() {
                        actions.push(Action::Open(crate::Page::Providers));
                    }
                });
            });
        ui.add_space(4.0);
    }
    // typing a command: the matching ones, Tab finishes the first
    if tab.draft.starts_with('/') && !tab.draft.contains('\n') {
        let first_word_done = tab.draft.contains(char::is_whitespace);
        let typed = tab.draft.trim().to_lowercase();
        let list: Vec<_> = crate::palette::matches(&tab.draft).into_iter().filter(|c| c.0.starts_with(typed.as_str())).collect();
        if !list.is_empty() && !first_word_done {
            ui.horizontal_wrapped(|ui| {
                for (k, (c, a, h)) in list.iter().take(6).enumerate() {
                    let text = if a.is_empty() { c.to_string() } else { format!("{c} {a}") };
                    let b = egui::Button::new(RichText::new(text).size(12.5).color(if k == 0 { theme::accent() } else { theme::text() })).corner_radius(CornerRadius::same(10));
                    if ui.add(b).on_hover_text(*h).clicked() {
                        tab.draft = format!("{c} ");
                    }
                }
                ui.label(RichText::new("Tab \u{21E5} finishes").size(11.5).color(theme::muted()));
            });
            let id = egui::Id::new(("composer", local));
            let has_focus = ui.ctx().memory(|m| m.has_focus(id));
            if has_focus && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
                tab.draft = format!("{} ", list[0].0);
                // the caret to the end
                let n = tab.draft.chars().count();
                let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text_selection::CCursorRange::one(egui::text::CCursor::new(n))));
                st.store(ui.ctx(), id);
            }
        }
    }
    // the band under the line keeps its height whether or not a status shows in it
    let used = ui.cursor().top() - band_top;
    if used < BAND {
        ui.add_space(BAND - used);
    }
    // Glass: a cool-to-neutral gradient, a hairline edge, and the signal rim on top.
    let glass = ui.painter().add(egui::Shape::Noop);
    // the side chat uses this same box: pink edge and words, so it is clear where a message goes
    let side = tab.side.open;
    // the main box is night glass, the side chat's the linked pane (STUDIO_SIDEBOX_DEMO=0..6 overrides for shots)
    let skin = side_design(side);
    let frame = egui::Frame::new()
        .stroke(if skin > 0 { Stroke::NONE } else if side { Stroke::new(1.6, theme::PINK.gamma_multiply(0.85)) } else { Stroke::new(1.0, theme::edge()) })
        .corner_radius(CornerRadius::same(18))
        .inner_margin(if skin == 6 { Margin { left: 58, right: 14, top: 11, bottom: 11 } } else if skin == 4 { Margin { left: 14, right: 14, top: 30, bottom: 11 } } else if skin == 5 { Margin { left: 22, right: 14, top: 11, bottom: 11 } } else { Margin::symmetric(14, 11) });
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
                    let video = std::path::Path::new(f).extension().and_then(|e| e.to_str()).is_some_and(|e| ["mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv"].contains(&e.to_lowercase().as_str()));
                    let mark = if video { "\u{1F3AC}" } else { "\u{1F4CE}" };
                    if ui.add(egui::Button::new(RichText::new(format!("{mark} {name}  \u{2715}")).size(12.0)).corner_radius(CornerRadius::same(10))).on_hover_text(f).clicked() {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    tab.files.remove(i);
                }
            });
        }
        if side && skin == 0 {
            ui.horizontal(|ui| {
                ui.label(theme::icon(ic::SIDE, 13.0).color(theme::PINK));
                ui.label(RichText::new(if tab.side.waiting { "Side chat \u{00B7} answering\u{2026}" } else { "Side chat \u{00B7} the main chat is not interrupted" }).size(12.0).family(theme::bold()).color(theme::PINK));
            });
        }
        let inner_w = ui.available_width();
        let id = if side { egui::Id::new(("side-input", local)) } else { egui::Id::new(("composer", local)) };
        // the next message the AI suggests shows in the empty box; Tab puts it in
        let ghost: Option<String> = None;
        let hint = if side {
            "Ask a side question\u{2026}  (Esc returns to the main chat)".to_string()
        } else if let Some(g) = &ghost {
            format!("{g}   \u{21E5} Tab")
        } else if tab.busy {
            "Waits until the task finishes (Ctrl+Enter sends now)\u{2026}".to_string()
        } else {
            "Message ALSAMI AI\u{2026}".to_string()
        };
        // a suggestion was just put in (click or Tab): focus here with the caret at the end
        let refocus = egui::Id::new(("composer-refocus", local));
        if !side && ui.ctx().data(|d| d.get_temp::<bool>(refocus)).unwrap_or(false) && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            ui.ctx().data_mut(|d| d.remove_temp::<bool>(refocus));
            let n = tab.draft.chars().count();
            let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text_selection::CCursorRange::one(egui::text::CCursor::new(n))));
            st.store(ui.ctx(), id);
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        // Arabic is shown joined and right to left while you type it
        let mut layouter = crate::rtl::layouter(id, egui::FontId::proportional(15.0));
        let target = if side { &mut tab.side.draft } else { &mut tab.draft };
        let edit = egui::TextEdit::multiline(target)
            .id(id)
            .hint_text(hint)
            .desired_rows(2)
            .desired_width(inner_w)
            .frame(egui::Frame::NONE)
            .font(egui::FontId::proportional(15.0))
            .layouter(&mut layouter)
            .return_key(Some(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)));
        let out = egui::ScrollArea::vertical().id_salt(("draft", local)).max_height(220.0).max_width(inner_w).auto_shrink([false, true]).show(ui, |ui| crate::rtl::show_edit(ui, edit, id)).inner;
        // right-click: the usual editing commands, plus files and pictures
        out.response.context_menu(|ui| {
            let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let text = if side { tab.side.draft.clone() } else { tab.draft.clone() };
            let n = text.chars().count();
            let (a, b) = st.cursor.char_range().map(|r| { let (x, y) = (r.primary.index.0, r.secondary.index.0); (x.min(y).min(n), x.max(y).min(n)) }).unwrap_or((n, n));
            let byte = |c: usize| text.char_indices().nth(c).map(|(i, _)| i).unwrap_or(text.len());
            let selected = text[byte(a)..byte(b)].to_string();
            let set = |tab: &mut crate::chat::Tab, v: String| if side { tab.side.draft = v } else { tab.draft = v };
            let mut put_cursor = |at: usize, ctx: &egui::Context| {
                st.cursor.set_char_range(Some(egui::text_selection::CCursorRange::one(egui::text::CCursor::new(at))));
                st.clone().store(ctx, id);
                ctx.memory_mut(|m| m.request_focus(id));
            };
            ui.set_min_width(190.0);
            if ui.add_enabled(a < b, egui::Button::new("Cut").shortcut_text("Ctrl+X")).clicked() {
                ui.ctx().copy_text(selected.clone());
                set(tab, format!("{}{}", &text[..byte(a)], &text[byte(b)..]));
                put_cursor(a, ui.ctx());
                ui.close();
            }
            if ui.add_enabled(a < b, egui::Button::new("Copy").shortcut_text("Ctrl+C")).clicked() {
                ui.ctx().copy_text(selected.clone());
                ui.close();
            }
            if ui.add(egui::Button::new("Paste").shortcut_text("Ctrl+V")).clicked() {
                // text goes in at the caret; files, pictures and video paths become attachments
                if let Ok(mut cb) = arboard::Clipboard::new()
                    && let Ok(t) = cb.get_text()
                {
                    let t = t.replace("\r\n", "\n");
                    set(tab, format!("{}{}{}", &text[..byte(a)], t, &text[byte(b)..]));
                    put_cursor(a + t.chars().count(), ui.ctx());
                }
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("paste-files-now"), true));
                ui.ctx().request_repaint();
                ui.close();
            }
            if ui.add_enabled(n > 0, egui::Button::new("Select all").shortcut_text("Ctrl+A")).clicked() {
                let mut all = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                all.cursor.set_char_range(Some(egui::text_selection::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                all.store(ui.ctx(), id);
                ui.ctx().memory_mut(|m| m.request_focus(id));
                ui.close();
            }
            ui.separator();
            if ui.button("Attach files\u{2026}").clicked() {
                actions.push(Action::Attach(local));
                ui.close();
            }
            if ui.add_enabled(n > 0, egui::Button::new("Clear message")).clicked() {
                set(tab, String::new());
                put_cursor(0, ui.ctx());
                ui.close();
            }
        });
        let focused = out.response.has_focus();
        if focused && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
            let now = !side && tab.busy && ui.input(|i| i.modifiers.command);
            actions.push(if side { Action::SideAsk(local) } else if now { Action::SendNow(local) } else { Action::Send(local) });
        }
        if side && focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            tab.side.open = false;
            ui.ctx().memory_mut(|m| m.request_focus(egui::Id::new(("composer", local))));
        }
        // Tab takes the tip while the box has (or just had) the keyboard, or nothing else has it:
        // egui may already have moved the focus on this Tab, so the box takes it back below
        let had = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new(("composer-had-focus", local)))).unwrap_or(false);
        let free = ui.ctx().memory(|m| m.focused().is_none_or(|f| f == id));
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("composer-had-focus", local)), focused));
        let tip_ok = tab.suggestion.is_some() && (tab.draft.trim().is_empty() || crate::cards::suggestion_fits(tab) || !tab.files.is_empty() && tab.suggestion.as_deref().is_some_and(|x| x.to_lowercase().starts_with(&tab.draft.to_lowercase())));
        if !side && (focused || had || free) && !tab.draft.starts_with('/') && tip_ok && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
            tab.draft = tab.suggestion.take().unwrap_or_default();
            crate::sfx::play("take", 200);
            // keep the focus here (Tab would move it on), caret at the end: Enter then sends it
            ui.ctx().data_mut(|d| d.insert_temp(refocus, true));
            ui.ctx().memory_mut(|m| m.request_focus(id));
            ui.ctx().request_repaint();
        }
        if !crate::menu::any_open(ui.ctx()) && !ui.ctx().memory(|m| m.focused().is_some()) && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_)))) {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        ui.add_space(4.0);
        // One line that never rearranges: the controls on the left, mic, Send and Stop pinned on the
        // right. When narrow, the folder shows its icon only instead of moving anything.
        ui.horizontal(|ui| {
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
            // the side chat: ask without disturbing the main chat (the screen splits)
            let side_r = theme::icon_button(ui, ic::SIDE, "");
            if side {
                ui.painter().rect_stroke(side_r.rect, CornerRadius::same(9), Stroke::new(1.6, theme::PINK), egui::StrokeKind::Inside);
                ui.painter().rect_filled(side_r.rect, CornerRadius::same(9), theme::PINK.gamma_multiply(0.16));
            }
            if side_r.on_hover_text(if side { "Back to the main chat (Esc)" } else { "Side chat: ask a question without interrupting the main chat" }).clicked() {
                tab.side.open = !tab.side.open;
                let to = if tab.side.open { egui::Id::new(("side-input", local)) } else { egui::Id::new(("composer", local)) };
                ui.ctx().memory_mut(|m| m.request_focus(to));
            }
            // Model, memory preset, effort, permissions, folder
            let mut model = tab.model();
            let before = model.clone();
            let prov0 = if model.starts_with("local:") { "local" } else if model.starts_with("chatgpt:") { "chatgpt" } else { "claude" };
            let levels0: Vec<String> = efforts_by[prov0].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(str::to_string)).collect();
            let mut e = tab.opts.get("effort").and_then(Value::as_str).unwrap_or("high").to_string();
            let e_before = e.clone();
            let chip_id = format!("chip{local}");
            let fast_id = egui::Id::new(("picker-fast", chip_id.as_str()));
            let fast_changed = egui::Id::new(("picker-fast-changed", chip_id.as_str()));
            if !ui.ctx().data(|d| d.get_temp::<bool>(fast_changed).unwrap_or(false)) {
                let f = tab.opts.get("fast").and_then(Value::as_bool).unwrap_or(false);
                ui.ctx().data_mut(|d| d.insert_temp(fast_id, f));
            }
            // the presets and permissions of the model chosen now
            let presets = models.iter().find(|m| sv(m, "id") == model).and_then(|m| m["presets"].as_array().cloned()).unwrap_or_default();
            let mut p = tab.opts.get("preset").and_then(Value::as_str).unwrap_or_default().to_string();
            let p_before = p.clone();
            let mut m = tab.opts.get("mode").and_then(Value::as_str).unwrap_or("default").to_string();
            let m_before = m.clone();
            let local_model = model.starts_with("local:");
            model_chip(ui, &chip_id, models, &mut model, &levels0, &mut e, Speed::of(tab), &presets, &mut p, modes, if local_model { Some(&mut m) } else { None });
            let mut fields = Map::new();
            if ui.ctx().data_mut(|d| d.remove_temp::<bool>(fast_changed)).unwrap_or(false) {
                let f = ui.ctx().data(|d| d.get_temp::<bool>(fast_id)).unwrap_or(false);
                fields.insert("fast".into(), f.into());
            }
            if e != e_before {
                fields.insert("effort".into(), e.clone().into());
            }
            if model != before {
                fields.insert("model".into(), model.clone().into());
            }
            if p != p_before {
                fields.insert("preset".into(), p.into());
            }
            if m != m_before {
                fields.insert("mode".into(), m.into());
            }
            if !fields.is_empty() {
                actions.push(Action::ChangeOpts { tab: local, fields });
            }
            let cwd = tab.opts.get("cwd").and_then(Value::as_str).unwrap_or_default();
            let folder = std::path::Path::new(cwd).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "folder".into());
            let sp = ui.spacing().item_spacing.x;
            let need = 52.0 + sp + 40.0 + if tab.busy { sp + 40.0 } else { 0.0 };
            let room = ui.available_width() - need - 16.0;
            let chars = (((room - 40.0) / 7.5).floor().max(0.0) as usize).min(22);
            let shown = if chars >= 4 { format!("{}  {}", ic::FOLDER, folder.chars().take(chars).collect::<String>()) } else { ic::FOLDER.to_string() };
            let shown = shown.trim_start_matches(ic::FOLDER).trim().to_string();
            if theme::chip_button(ui, ic::FOLDER, &shown).on_hover_text(cwd).clicked() {
                actions.push(Action::PickFolder(local));
            }
            // the mic and its menu sit on the right, next to Send
            let left = ui.available_size_before_wrap().x;
            // the gap before Send's edge matches the gap after Attach's edge
            if left > need {
                ui.add_space(left - need + ui.spacing().item_spacing.x);
            }
            mic(ui, local, dictating == Some(local), voice, actions);
            let send = egui::Button::new(theme::icon(ic::SEND, 14.0).color(theme::on_accent())).fill(theme::accent()).corner_radius(CornerRadius::same(10)).min_size(egui::vec2(40.0, 32.0));
            if ui.add(send).on_hover_text(if side { "Ask the side chat (Enter)" } else { "Send (Enter)" }).clicked() {
                actions.push(if side { Action::SideAsk(local) } else { Action::Send(local) });
            }
            if tab.busy {
                let stop = egui::Button::new(theme::icon(ic::STOP, 14.0).color(Color32::WHITE)).fill(theme::DANGER.gamma_multiply(0.85)).corner_radius(CornerRadius::same(10)).min_size(egui::vec2(40.0, 32.0));
                if ui.add(stop).on_hover_text("Stop this task (Esc)").clicked() {
                    actions.push(Action::Stop(local));
                }
            }
        });
    });
    queued_badge(ui, tab, boxed.response.rect);
    if skin > 0 {
        // stars twinkle slowly (a few repaints a second); with every light held still they rest
        let still = lights.all_still();
        let t = if still { 0.0 } else { ui.input(|i| i.time) as f32 };
        side_skin(ui, glass, boxed.response.rect, skin, t, tab.side.waiting, &tab.title, side);
        if !still {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
        // the edge light runs on top of every look
        fx::rim(ui.painter(), boxed.response.rect, false, &lights.composer());
        return;
    }
    ui.painter().set(glass, fx::gradient_rect(ui.ctx(), boxed.response.rect, 18.0, egui::vec2(0.8, 1.0), theme::pal().glass_a, theme::pal().glass_b));
    fx::rim(ui.painter(), boxed.response.rect, false, &lights.composer());
}

/// The message box's look: night glass (1) for the main chat, the linked pane (6) in side-chat mode.
/// The screenshot mode (SIDEBOX) and STUDIO_SIDEBOX_DEMO=0..6 pick another one for the side chat.
pub(crate) static SIDEBOX: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);
fn side_design(side: bool) -> u8 {
    if !side {
        return 1;
    }
    let n = SIDEBOX.load(std::sync::atomic::Ordering::Relaxed);
    if n != 255 {
        return n;
    }
    std::env::var("STUDIO_SIDEBOX_DEMO").ok().and_then(|v| v.parse().ok()).filter(|n| (0..=6).contains(n)).unwrap_or(6)
}

/// The side-chat message box looks (drawn behind the box's contents, in its `glass` slot, plus
/// marks around its edge that never cover the text).
#[allow(clippy::too_many_arguments)]
fn side_skin(ui: &egui::Ui, glass: egui::layers::ShapeIdx, r: egui::Rect, design: u8, t: f32, waiting: bool, main_title: &str, side: bool) {
    use egui::{Shape, pos2, vec2};
    let ctx = ui.ctx();
    let p = ui.painter();
    let pal = theme::pal();
    let pink = theme::PINK;
    let violet = Color32::from_rgb(0xA7, 0x8B, 0xFA);
    let teal = Color32::from_rgb(0x5E, 0xEA, 0xD4);
    let mut back: Vec<Shape> = Vec::new();
    let label = |p: &egui::Painter, at: egui::Pos2, align: egui::Align2, text: &str, col: Color32, size: f32| {
        p.text(at, align, text, egui::FontId::new(size, theme::bold()), col);
    };
    match design {
        // 1 · Night glass: the box turns to deep violet night with drifting stars and a slow comet
        1 => {
            // light themes get a pale lavender dusk, so their dark text stays readable
            let (top, bottom, star) = if pal.light {
                (Color32::from_rgb(0xF4, 0xF0, 0xFF), Color32::from_rgb(0xE4, 0xDC, 0xF8), Color32::from_rgb(0x7C, 0x5C, 0xD6))
            } else {
                (Color32::from_rgb(0x1B, 0x12, 0x33), Color32::from_rgb(0x0C, 0x0A, 0x1A), Color32::WHITE)
            };
            back.push(fx::gradient_rect(ctx, r, 18.0, vec2(0.3, 1.0), top, bottom));
            back.push(fx::radial_glow(r, vec2(0.85, 0.0), vec2(0.5, 1.2), violet.gamma_multiply(if pal.light { 0.12 } else { 0.18 })));
            for k in 0..38u32 {
                let h = k.wrapping_mul(2654435761);
                let x = r.left() + 10.0 + (h % 997) as f32 / 997.0 * (r.width() - 20.0);
                let y = r.top() + 6.0 + ((h >> 10) % 991) as f32 / 991.0 * (r.height() - 12.0);
                let tw = 0.35 + 0.65 * (0.5 + 0.5 * (t * 0.9 + k as f32).sin());
                back.push(Shape::circle_filled(pos2(x, y), if k % 7 == 0 { 1.3 } else { 0.8 }, star.gamma_multiply(0.45 * tw)));
            }
            back.push(Shape::rect_stroke(r, CornerRadius::same(18), Stroke::new(1.2, violet.gamma_multiply(0.55)), egui::StrokeKind::Inside));
            // no comet of its own: the edge light runs round this box
            if side {
                label(p, pos2(r.left() + 16.0, r.top() - 9.0), egui::Align2::LEFT_CENTER, "\u{2726} SIDE CHAT", violet, 11.0);
            }
        }
        // 2 · Stacked sheets: the main box stays behind, lifted and dimmed; the side box sits in front
        2 => {
            let behind = egui::Rect::from_min_max(pos2(r.left() + 22.0, r.top() - 14.0), pos2(r.right() - 22.0, r.top() + 20.0));
            back.push(Shape::rect_filled(behind, CornerRadius::same(14), fx::blend(pal.glass_b, Color32::BLACK, 0.25)));
            back.push(Shape::rect_stroke(behind, CornerRadius::same(14), Stroke::new(1.0, theme::hair(30)), egui::StrokeKind::Inside));
            p.text(pos2(behind.left() + 14.0, behind.top() + 7.0), egui::Align2::LEFT_CENTER, format!("Main chat \u{00B7} {}", main_title.chars().take(48).collect::<String>()), egui::FontId::proportional(10.5), theme::muted());
            back.push(fx::gradient_rect(ctx, r, 18.0, vec2(0.8, 1.0), fx::blend(pal.glass_a, pink, 0.10), fx::blend(pal.glass_b, pink, 0.04)));
            back.push(Shape::rect_stroke(r, CornerRadius::same(18), Stroke::new(1.4, pink.gamma_multiply(0.7)), egui::StrokeKind::Inside));
            label(p, pos2(r.right() - 16.0, r.top() + 12.0), egui::Align2::RIGHT_CENTER, "SIDE", pink.gamma_multiply(0.9), 10.5);
        }
        // 3 · Speech bubble: the box becomes a bubble whose tail points up at the side answers
        3 => {
            let fill = fx::blend(pal.raised, pink, 0.13);
            back.push(Shape::rect_filled(r, CornerRadius { nw: 22, ne: 22, sw: 22, se: 6 }, fill));
            let tx = r.left() + 70.0;
            back.push(Shape::convex_polygon(vec![pos2(tx - 14.0, r.top() + 1.0), pos2(tx + 2.0, r.top() - 16.0), pos2(tx + 14.0, r.top() + 1.0)], fill, Stroke::NONE));
            back.push(Shape::rect_stroke(r, CornerRadius { nw: 22, ne: 22, sw: 22, se: 6 }, Stroke::new(1.0, pink.gamma_multiply(0.35)), egui::StrokeKind::Inside));
            let bob = 1.5 * (t * 2.0).sin();
            label(p, pos2(tx + 22.0, r.top() - 8.0 + bob), egui::Align2::LEFT_CENTER, if waiting { "answering\u{2026}" } else { "ask about what's above" }, pink, 11.0);
        }
        // 4 · Holographic foil: an iridescent band across the top, shimmering as it slides
        4 => {
            back.push(fx::gradient_rect(ctx, r, 18.0, vec2(0.8, 1.0), pal.glass_a, pal.glass_b));
            let band = egui::Rect::from_min_max(r.min, pos2(r.right(), r.top() + 22.0));
            let n = 48;
            for k in 0..n {
                let x0 = band.left() + band.width() * k as f32 / n as f32;
                let x1 = band.left() + band.width() * (k + 1) as f32 / n as f32;
                let ph = k as f32 / n as f32 * 6.28 - t * 1.4;
                let w = 0.5 + 0.5 * ph.sin();
                let w2 = 0.5 + 0.5 * (ph + 2.1).sin();
                let c = fx::blend(fx::blend(pink, violet, w), teal, w2 * 0.6);
                let cell = egui::Rect::from_min_max(pos2(x0, band.top()), pos2(x1 + 0.5, band.bottom()));
                back.push(Shape::rect_filled(cell, CornerRadius { nw: if k == 0 { 18 } else { 0 }, ne: if k == n - 1 { 18 } else { 0 }, sw: 0, se: 0 }, c.gamma_multiply(0.55)));
            }
            back.push(Shape::rect_stroke(r, CornerRadius::same(18), Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside));
            label(p, pos2(band.left() + 14.0, band.center().y), egui::Align2::LEFT_CENTER, "SIDE CHAT  \u{00B7}  the main task keeps running", Color32::WHITE, 11.0);
        }
        // 5 · Notebook: ruled paper with a red margin line, the side note you jot beside the work
        5 => {
            let paper = if pal.light { Color32::from_rgb(0xFF, 0xFB, 0xF0) } else { Color32::from_rgb(0x26, 0x24, 0x2A) };
            back.push(Shape::rect_filled(r, CornerRadius::same(10), paper));
            let mut y = r.top() + 22.0;
            while y < r.bottom() - 4.0 {
                back.push(Shape::line_segment([pos2(r.left() + 8.0, y), pos2(r.right() - 8.0, y)], Stroke::new(1.0, Color32::from_rgb(0x7D, 0xA7, 0xD9).gamma_multiply(0.22))));
                y += 20.0;
            }
            back.push(Shape::line_segment([pos2(r.left() + 10.0, r.top()), pos2(r.left() + 10.0, r.bottom())], Stroke::new(1.4, Color32::from_rgb(0xF0, 0x5A, 0x5A).gamma_multiply(0.7))));
            for k in 0..3 {
                let c = pos2(r.left() - 7.0, r.top() + r.height() * (0.25 + 0.25 * k as f32));
                back.push(Shape::circle_filled(c, 3.2, theme::muted().gamma_multiply(0.5)));
            }
            back.push(Shape::rect_stroke(r, CornerRadius::same(10), Stroke::new(1.0, theme::hair(30)), egui::StrokeKind::Inside));
            label(p, pos2(r.right() - 14.0, r.top() + 11.0), egui::Align2::RIGHT_CENTER, "side note", Color32::from_rgb(0xF0, 0x5A, 0x5A).gamma_multiply(0.85), 11.0);
        }
        // 6 · Linked pane: a gutter on the left holds the link to the main chat, the box reads as attached
        _ => {
            back.push(fx::gradient_rect(ctx, r, 18.0, vec2(0.8, 1.0), pal.glass_a, pal.glass_b));
            let gut = egui::Rect::from_min_max(r.min, pos2(r.left() + 46.0, r.bottom()));
            back.push(Shape::rect_filled(gut, CornerRadius { nw: 18, sw: 18, ne: 0, se: 0 }, fx::blend(pal.raised, pink, 0.22)));
            back.push(Shape::rect_stroke(r, CornerRadius::same(18), Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside));
            // a chain link that pulses while the side chat answers
            let c = gut.center();
            let pulse = if waiting { 0.5 + 0.5 * (t * 4.0).sin() } else { 1.0 };
            let col = pink.gamma_multiply(0.6 + 0.4 * pulse);
            back.push(Shape::rect_stroke(egui::Rect::from_center_size(c - vec2(0.0, 6.0), vec2(12.0, 16.0)), CornerRadius::same(6), Stroke::new(2.0, col), egui::StrokeKind::Middle));
            back.push(Shape::rect_stroke(egui::Rect::from_center_size(c + vec2(0.0, 6.0), vec2(12.0, 16.0)), CornerRadius::same(6), Stroke::new(2.0, col), egui::StrokeKind::Middle));
            label(p, pos2(c.x, gut.bottom() - 12.0), egui::Align2::CENTER_CENTER, "side", pink, 10.5);
        }
    }
    p.set(glass, Shape::Vec(back));
}

/// Messages waiting for the running task: a small badge on the message box's top-right corner with their
/// count. Clicking it opens the list just above (each with Go to, and Send all now).
fn queued_badge(ui: &mut egui::Ui, tab: &Tab, boxed: egui::Rect) {
    let local = tab.local;
    let open_id = egui::Id::new(("queued-open", local));
    if tab.queued.is_empty() {
        ui.ctx().data_mut(|d| d.remove::<bool>(open_id));
        return;
    }
    let amber = Color32::from_rgb(0xFF, 0xC8, 0x6B);
    let n = tab.queued.len();
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let what = if n == 1 { "1 message is".to_string() } else { format!("{n} messages are") };
    let when = if tab.busy { "until this task finishes" } else if tab.hold_queue { "(the task was stopped)" } else { "to be sent" };
    // the badge sits inside the box, in its top-right corner (clear of the status row above)
    let badge = egui::Area::new(egui::Id::new(("queued-badge", local)))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(egui::pos2(boxed.right() - 12.0, boxed.top() + 10.0))
        .show(ui.ctx(), |ui| {
            let ink = Color32::from_rgb(0x2A, 0x1E, 0x08);
            let mut job = egui::text::LayoutJob::default();
            job.append(ic::HISTORY, 0.0, egui::TextFormat { font_id: egui::FontId::new(12.5, theme::icons()), color: ink, valign: egui::Align::Center, ..Default::default() });
            job.append(&n.to_string(), 6.0, egui::TextFormat { font_id: egui::FontId::new(12.5, theme::bold()), color: ink, valign: egui::Align::Center, ..Default::default() });
            let b = egui::Button::new(job).fill(amber).stroke(Stroke::new(1.0, amber.gamma_multiply(0.6))).corner_radius(CornerRadius::same(11)).min_size(egui::vec2(44.0, 22.0));
            ui.add(b).on_hover_text(format!("{what} waiting {when}. Click for the list."))
        });
    if badge.inner.clicked() {
        open = !open;
    }
    if open && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
}

/// The waiting messages' list, opened from the badge: it takes its own place above the status line
/// (the chat moves up), so it covers neither the messages nor the status and pause buttons.
fn queued_list(ui: &mut egui::Ui, tab: &Tab, actions: &mut Vec<Action>) {
    let local = tab.local;
    let open_id = egui::Id::new(("queued-open", local));
    if tab.queued.is_empty() || !ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false) {
        return;
    }
    let amber = Color32::from_rgb(0xFF, 0xC8, 0x6B);
    let n = tab.queued.len();
    let what = if n == 1 { "1 message is".to_string() } else { format!("{n} messages are") };
    let when = if tab.busy { "until this task finishes" } else if tab.hold_queue { "(the task was stopped)" } else { "to be sent" };
    egui::Frame::new()
        .fill(fx::blend(theme::raised(), amber, 0.06))
        .stroke(Stroke::new(1.0, amber.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin { left: 14, right: 12, top: 8, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{what} waiting {when}")).size(13.0).family(theme::bold()).color(amber));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::mini_button(ui, ic::CLOSE, "Close the list (Esc)").clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                    }
                    let tip = if tab.busy { "End the current reply and send all of them now, together" } else { "Send all of them now, together" };
                    if ui.add(egui::Button::new(RichText::new("Send all now").size(12.5).color(theme::on_accent())).fill(theme::accent()).corner_radius(CornerRadius::same(9))).on_hover_text(tip).clicked() {
                        actions.push(Action::QueuedAll(local));
                    }
                });
            });
            egui::ScrollArea::vertical().id_salt(("queued-list", local)).max_height(4.0 * 30.0).auto_shrink([false, true]).show(ui, |ui| {
                for (k, q) in tab.queued.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let mut line: String = q.text.lines().next().unwrap_or_default().chars().take(90).collect();
                        if line.chars().count() < q.text.chars().count() {
                            line.push('\u{2026}');
                        }
                        if !q.files.is_empty() {
                            line = format!("{line}  \u{1F4CE}{}", q.files.len());
                        }
                        ui.label(RichText::new(format!("{}.", k + 1)).size(12.5).color(theme::muted()));
                        let lw = (ui.available_width() - 64.0).max(40.0);
                        ui.allocate_ui_with_layout(egui::vec2(lw, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_width(lw);
                            ui.add(egui::Label::new(RichText::new(line).size(12.5).color(theme::text())).truncate());
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("Go to").size(12.0)).corner_radius(CornerRadius::same(8))).on_hover_text("Show it in the chat").clicked() {
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("queued-goto", local)), q.id));
                            }
                        });
                    });
                }
            });
        });
    ui.add_space(4.0);
}
