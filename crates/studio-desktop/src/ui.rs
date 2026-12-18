//! The screens: sidebar, chat, composer and pickers, side answers, History and Settings.

use crate::chat::{Item, NoteKind, Tab};
use crate::theme::{self, ic};
#[allow(unused_imports)]
use crate::{Action, Page, Studio, fx, md};
#[allow(unused_imports)]
use crate::{chat_view::*, composer::*};
#[allow(unused_imports)]
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
#[allow(unused_imports)]
use serde_json::{Map, Value};

pub(crate) fn card(fill: Color32) -> egui::Frame {
    egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(14, 10))
}

pub(crate) fn sv<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn ago(secs: f64) -> String {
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
pub(crate) fn signal(t: &Tab) -> Option<(Color32, &'static str)> {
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

/// What a chat is doing, for the edge lights: waiting for you, paused, thinking, running a tool,
/// writing its reply; else its last outcome (an error, or just finished) until the next message.
pub(crate) fn mood(t: &Tab) -> fx::Mood {
    use crate::anim::Activity as A;
    if !t.asks.is_empty() {
        return fx::Mood::Asking;
    }
    if !t.busy && t.helpers() > 0 {
        return fx::Mood::Tool;
    }
    if t.busy {
        if t.paused {
            return fx::Mood::Waiting;
        }
        return match crate::anim::of_tab(t) {
            A::Thinking | A::Planning => fx::Mood::Thinking,
            A::Writing if !matches!(t.items.last(), Some(Item::Tool { .. })) => fx::Mood::Streaming,
            A::Waiting => fx::Mood::Waiting,
            _ => fx::Mood::Tool,
        };
    }
    for item in t.items.iter().rev() {
        match item {
            Item::Note { kind: NoteKind::Error, .. } => return fx::Mood::Error,
            Item::Done { subtype, .. } if subtype.starts_with("error") => return fx::Mood::Error,
            Item::Done { .. } => return fx::Mood::Done,
            Item::User { .. } => return fx::Mood::Idle,
            _ => {}
        }
    }
    fx::Mood::Idle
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
    pub(crate) fn update_lights(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        let now = ui.input(|i| i.time);
        let minimized = ui.input(|i| i.viewport().minimized.unwrap_or(false));
        let st = self.settings();
        let demo = std::env::var("STUDIO_THEME_DEMO").ok();
        theme::apply(ctx, demo.as_deref().unwrap_or(st["theme"].as_str().unwrap_or("cream")));
        let strength = st["studio_pointer"].as_f64().unwrap_or(78.0).clamp(0.0, 100.0) as f32 / 100.0;
        let style = |k: &str, d| fx::RimStyle::parse(st[k].as_str(), d);
        let styles = [style("studio_speed_style", fx::RimStyle::Silk), style("studio_composer_style", fx::RimStyle::Comet), style("studio_sidebar_style", fx::RimStyle::Comet)];
        // a light set still (or saved with the old "still" style) holds its own design in place
        let still = |k: &str, s: &str| st[k].as_bool().unwrap_or(false) || st[s].as_str() == Some("still");
        let stills = [still("studio_speed_still", "studio_speed_style"), still("studio_composer_still", "studio_composer_style"), still("studio_sidebar_still", "studio_sidebar_style")];
        self.lights.styles = styles;
        self.lights.still = stills;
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
            (text, if theme::is_light() { fx::blend(color, Color32::BLACK, 0.45) } else { fx::blend(color, Color32::WHITE, 0.3) })
        });
        let rate = owner.filter(|t| t.busy && !t.paused).map(|t| t.live.tps).unwrap_or(0.0);
        let owner_id = owner.map(|t| t.local).unwrap_or(0);
        self.lights.mood = match std::env::var("STUDIO_MOOD_DEMO").ok().as_deref() {
            Some("thinking") => fx::Mood::Thinking,
            Some("asking") => fx::Mood::Asking,
            Some("error") => fx::Mood::Error,
            Some("tool") => fx::Mood::Tool,
            _ => owner.map(mood).unwrap_or_default(),
        };
        self.lights.update(now, color, rate, owner_id, !minimized);
    }

    pub fn draw(&mut self, ui: &mut egui::Ui) {
        crate::at("lights");
        self.update_lights(ui);
        // The original finish: a deep diagonal base under every panel.
        let screen = ui.ctx().content_rect();
        let p = ui.painter();
        // the background can come from any theme (setting "background"); panels and ink follow the theme
        let chosen = std::env::var("STUDIO_BG_DEMO").ok().unwrap_or_else(|| self.settings().get("background").and_then(Value::as_str).unwrap_or("theme").to_string());
        let pal = if theme::THEMES.iter().any(|t| t.0 == chosen) { theme::palette_for(&chosen) } else { theme::pal() };
        theme::set_backdrop((pal.light != theme::pal().light).then_some(pal));
        p.add(fx::gradient_rect(ui.ctx(), screen, 0.0, egui::vec2(1.0, 1.0), pal.base_a, pal.base_b));
        // A glow low on the left and another high on the right (GridGlow, GridGlow2), in the theme's colours.
        p.add(fx::radial_glow(screen, egui::vec2(0.12, 0.86), egui::vec2(0.53, 0.62), pal.glow1));
        p.add(fx::radial_glow(screen, egui::vec2(0.94, 0.04), egui::vec2(0.58, 0.72), pal.glow2));
        if pal.id == "nebula" {
            crate::at("background");
            crate::ui::nebula(ui, screen);
        }
        if pal.id == "contour" {
            crate::ui::contour(ui, screen);
        } else {
            crate::ui::line_texture(ui, screen, pal.id, pal.light);
        }
        // the Studio's own title bar, and the window edges for resizing
        crate::at("titlebar");
        crate::titlebar::resize_edges(ui.ctx());
        crate::titlebar::show(ui);
        // Settings and History are pages of their own: the whole window, with a way back.
        if self.page == Page::Chat {
            crate::at("sidebar");
            self.sidebar(ui);
        } else {
            let back_esc = ui.input(|i| i.key_pressed(egui::Key::Escape)) && !crate::page_media::dialog_open();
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
                Page::Chat => { crate::at("chat page"); self.chat_page(ui) }
                Page::History => self.history_page(ui),
                Page::Settings => self.settings_page(ui),
                Page::Dashboard => self.dashboard_page(ui),
                Page::Media => self.media_page(ui),
                Page::Providers => self.providers_page(ui),
            });
        crate::at("toasts");
        self.draw_toasts(ui.ctx());
        crate::at("viewer");
        crate::viewer::show(ui.ctx());
        crate::at("guide");
        crate::guide::paint(ui.ctx());
    }

    // ------------------------------------------------------------------ sidebar

    pub(crate) fn draw_toasts(&mut self, ctx: &egui::Context) {
        for (i, t) in self.toasts.iter().enumerate() {
            egui::Area::new(egui::Id::new(("toast", i)))
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-20.0, -20.0 - i as f32 * 54.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    card(if t.error { fx::blend(theme::raised(), theme::DANGER, 0.18) } else { theme::raised() })
                        .stroke(Stroke::new(1.0, if t.error { theme::DANGER } else { theme::accent() }.gamma_multiply(0.6)))
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.label(RichText::new(&t.text).size(13.0));
                        });
                });
        }
    }
}

pub(crate) fn run_pill(ui: &mut egui::Ui, actual: &Value, actions: &mut Vec<Action>) {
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
    crate::guide::anchor(ui, "run-pill", resp.rect);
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

pub(crate) fn short_label(l: &str) -> String {
    let l = l.replace("Qwen4 35B A3B ", "Qwen4 ");
    l.chars().take(36).collect()
}

/// A control on a raised key: drop shadow, lit top and cool edge, as the WPF chips.
pub(crate) fn key(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    let slot = ui.painter().add(egui::Shape::Noop);
    let r = add(ui);
    ui.painter().set(slot, fx::raised(ui.ctx(), r.rect, 8.0, theme::panel()));
    r
}

/// The Nebula material: aurora light drifting slowly, a third soft glow, then a fine grain and a
/// faint dot grid (one small tiled texture) so the surface reads as frosted glass, not flat paint.
pub(crate) fn nebula(ui: &egui::Ui, screen: egui::Rect) {
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    let drift = |k: f32, a: f32| (t * 0.05 * k + a).sin() * 0.06;
    p.add(fx::radial_glow(screen, egui::vec2(0.30 + drift(1.0, 0.0), 0.18 + drift(0.7, 1.0)), egui::vec2(0.50, 0.42), Color32::from_rgba_unmultiplied(0x6E, 0x4B, 0xFF, 0x1E)));
    p.add(fx::radial_glow(screen, egui::vec2(0.78 + drift(0.8, 2.0), 0.70 + drift(1.1, 3.0)), egui::vec2(0.46, 0.46), Color32::from_rgba_unmultiplied(0xE0, 0x4F, 0x9A, 0x16)));
    p.add(fx::radial_glow(screen, egui::vec2(0.52 + drift(0.6, 4.0), 1.02), egui::vec2(0.70, 0.30), Color32::from_rgba_unmultiplied(0x3F, 0x3C, 0xC8, 0x18)));
    let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new("nebula-grain"))).unwrap_or_else(|| {
        const N: usize = 192;
        let mut seed: u32 = 0x9E37_79B9;
        let mut px = Vec::with_capacity(N * N);
        for y in 0..N {
            for x in 0..N {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let n = (seed >> 24) as u8;
                // grain: a whisper of light or shade
                let mut a = (n as f32 / 255.0 * 9.0) as u8;
                let mut v = if n & 1 == 0 { 255 } else { 0 };
                // the dot grid, every 24 px
                if x % 24 == 0 && y % 24 == 0 {
                    a = 26;
                    v = 255;
                }
                px.push(Color32::from_rgba_unmultiplied(v, v, v, a));
            }
        }
        let img = egui::ColorImage::new([N, N], px);
        let opts = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::NEAREST };
        let h = ui.ctx().load_texture("nebula-grain", img, opts);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("nebula-grain"), h.clone()));
        h
    });
    let ppp = ui.ctx().pixels_per_point();
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(screen.width() * ppp / 192.0, screen.height() * ppp / 192.0));
    p.image(tex.id(), screen, uv, Color32::WHITE);
}

/// The Contour material: a fine topographic map (thin, softly varying contour lines from a
/// seamless height field), lit by a lime glow high on the left and a violet one low on the right.
pub(crate) fn contour(ui: &egui::Ui, screen: egui::Rect) {
    let p = ui.painter();
    p.add(fx::radial_glow(screen, egui::vec2(0.18, 0.08), egui::vec2(0.55, 0.45), Color32::from_rgba_unmultiplied(0xB8, 0xF2, 0x5A, 0x10)));
    p.add(fx::radial_glow(screen, egui::vec2(0.88, 0.95), egui::vec2(0.60, 0.50), Color32::from_rgba_unmultiplied(0x8B, 0x7C, 0xF6, 0x16)));
    let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new("contour-map"))).unwrap_or_else(|| {
        const N: usize = 640;
        use std::f32::consts::TAU;
        // a height field that wraps at the tile's edges (whole periods only), so tiles join unseen
        let h = |x: f32, y: f32| {
            let (u, v) = (x / N as f32 * TAU, y / N as f32 * TAU);
            (u + 0.7 * (v * 2.0).sin()).sin() * 1.0
                + (2.0 * v + 0.9 * (u * 1.0).cos()).sin() * 0.8
                + (3.0 * u - 2.0 * v + 1.3).sin() * 0.45
                + (u * 2.0 + v * 3.0 + 0.4 * (u * 3.0).sin()).cos() * 0.35
        };
        let mut px = Vec::with_capacity(N * N);
        for y in 0..N {
            for x in 0..N {
                let (fx_, fy) = (x as f32, y as f32);
                let v = h(fx_, fy) * 4.2;
                // distance to the nearest contour, in pixels (value step / gradient)
                let gx = (h(fx_ + 1.0, fy) - h(fx_ - 1.0, fy)) * 4.2 / 2.0;
                let gy = (h(fx_, fy + 1.0) - h(fx_, fy - 1.0)) * 4.2 / 2.0;
                let g = (gx * gx + gy * gy).sqrt().max(1e-4);
                let f = v - v.round();
                let d = f.abs() / g;
                // anti-aliased one-pixel line; every fifth contour a little stronger
                let line = (1.0 - (d - 0.35).max(0.0) / 0.9).clamp(0.0, 1.0);
                let major = (v.round() as i32).rem_euclid(5) == 0;
                let a = line * if major { 22.0 } else { 11.0 };
                px.push(Color32::from_rgba_unmultiplied(255, 255, 255, a as u8));
            }
        }
        let img = egui::ColorImage::new([N, N], px);
        let opts = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
        let h = ui.ctx().load_texture("contour-map", img, opts);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("contour-map"), h.clone()));
        h
    });
    let ppp = ui.ctx().pixels_per_point();
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(screen.width() * ppp / 640.0, screen.height() * ppp / 640.0));
    p.image(tex.id(), screen, uv, Color32::WHITE);
}

/// Every look has a fine line texture of its own (like Contour's map): the lines of one or two
/// seamless fields, drawn one pixel wide and anti-aliased, every fifth line a little stronger.
fn pattern(id: &str) -> Vec<Box<dyn Fn(f32, f32) -> f32>> {
    use std::f32::consts::TAU;
    let k = |n: f32| n / TAU;
    match id {
        // flowing waves
        "cream" | "cream-light" => vec![Box::new(move |u, v| k(8.0) * v + 0.35 * (2.0 * u + 0.8 * v.sin()).sin())],
        // a diamond lattice
        "studio" => vec![Box::new(move |u, v| k(10.0) * (u + v)), Box::new(move |u, v| k(10.0) * (u - v))],
        // a fine diagonal hatch
        "classic" => vec![Box::new(move |u, v| k(28.0) * (u + v))],
        // silk ribbons
        "silk" => vec![Box::new(move |u, v| k(6.0) * v + 0.9 * (u + 1.5 * (2.0 * v).sin()).sin() + 0.4 * (2.0 * u - v).sin())],
        // a woven weave
        "linen" => vec![Box::new(move |u, v| k(22.0) * u + 0.12 * (22.0 * v).sin()), Box::new(move |u, v| k(22.0) * v + 0.12 * (22.0 * u).sin())],
        // soft ripples
        "molded" => vec![Box::new(move |u, v| 2.0 * (u.cos() + v.cos() + (u + v).cos()))],
        // interlaced waves
        "woven" => vec![Box::new(move |u, v| k(7.0) * v + 0.5 * (2.0 * u).sin()), Box::new(move |u, v| k(7.0) * u + 0.5 * (2.0 * v).sin())],
        // stepped terraces
        "terraces" => vec![Box::new(move |u, v| k(7.0) * v + 1.1 * (u.sin() + 0.5 * (2.0 * v + u).sin()))],
        // dense contours
        "fusion" => vec![Box::new(move |u, v| 3.2 * ((u + 0.7 * (2.0 * v).sin()).sin() + 0.8 * (2.0 * v + 0.9 * u.cos()).sin() + 0.45 * (3.0 * u - 2.0 * v + 1.3).sin()))],
        // flow lines
        "lens" | "flow" => vec![Box::new(move |u, v| k(9.0) * v + 1.2 * (u + v.sin()).sin())],
        // orbits
        "nebula" => vec![Box::new(move |u, v| 2.4 * (u.cos() * v.cos()) + 1.2 * (2.0 * u + v).cos())],
        _ => vec![Box::new(move |u, v| k(8.0) * v + 0.35 * (2.0 * u + 0.8 * v.sin()).sin())],
    }
}

pub(crate) fn line_texture(ui: &egui::Ui, screen: egui::Rect, id: &'static str, light: bool) {
    const N: usize = 512;
    let key = egui::Id::new(("line-texture", id));
    let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(key)).unwrap_or_else(|| {
        use std::f32::consts::TAU;
        let fields = pattern(id);
        let step = TAU / N as f32;
        let mut px = Vec::with_capacity(N * N);
        let ink = if light { 0u8 } else { 255u8 };
        let (minor, major) = if light { (14.0, 26.0) } else { (10.0, 20.0) };
        for y in 0..N {
            for x in 0..N {
                let (u, v) = (x as f32 * step, y as f32 * step);
                let mut a: f32 = 0.0;
                for f in &fields {
                    let val = f(u, v);
                    let gx = (f(u + step, v) - f(u - step, v)) / 2.0;
                    let gy = (f(u, v + step) - f(u, v - step)) / 2.0;
                    let g = (gx * gx + gy * gy).sqrt().max(1e-5);
                    let d = (val - val.round()).abs() / g;
                    let line = (1.0 - (d - 0.35).max(0.0) / 0.9).clamp(0.0, 1.0);
                    let strong = (val.round() as i32).rem_euclid(5) == 0;
                    a = a.max(line * if strong { major } else { minor });
                }
                px.push(Color32::from_rgba_unmultiplied(ink, ink, ink, a as u8));
            }
        }
        let img = egui::ColorImage::new([N, N], px);
        let opts = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
        let h = ui.ctx().load_texture(format!("line-texture-{id}"), img, opts);
        ui.ctx().data_mut(|d| d.insert_temp(key, h.clone()));
        h
    });
    let ppp = ui.ctx().pixels_per_point();
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(screen.width() * ppp / N as f32, screen.height() * ppp / N as f32));
    ui.painter().image(tex.id(), screen, uv, Color32::WHITE);
}
