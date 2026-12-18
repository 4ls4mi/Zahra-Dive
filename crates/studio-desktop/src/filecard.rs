//! A card for a file in the chat, as the WPF Studio's FileCard: a preview (a picture, or a clip's
//! play mark), the name and size, and Open · Save as… · Copy file · Copy path · Show in folder.
//! Clicking the preview opens it large in the viewer.

use crate::theme::{self, ic};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};

pub fn is_image(p: &str) -> bool {
    let l = p.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| l.ends_with(e))
}

pub fn is_video(p: &str) -> bool {
    let l = p.to_lowercase();
    [".mp4", ".webm", ".mov", ".mkv", ".avi", ".wmv", ".m4v"].iter().any(|e| l.ends_with(e))
}

pub fn is_audio(p: &str) -> bool {
    let l = p.to_lowercase();
    [".mp3", ".wav", ".flac", ".ogg", ".m4a", ".aac"].iter().any(|e| l.ends_with(e))
}

fn size_text(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{:.0} KB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

/// A sharp preview of a picture (up to 1120 px on its long side), cached by path and change time.
pub fn preview(ctx: &egui::Context, path: &str) -> Option<egui::TextureHandle> {
    if !is_image(path) {
        return None;
    }
    let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
    let id = egui::Id::new(("file-preview", path, stamp));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    let tex = std::fs::read(path).ok().and_then(|b| image::load_from_memory(&b).ok()).and_then(|im| {
        let (w, h) = (im.width(), im.height());
        if w == 0 || h == 0 || (w as u64) * (h as u64) > 64_000_000 {
            return None;
        }
        let im = if w.max(h) > 1120 { im.thumbnail(1120, 1120) } else { im }.to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([im.width() as usize, im.height() as usize], im.as_raw());
        Some(ctx.load_texture(format!("file-{path}"), ci, egui::TextureOptions::LINEAR))
    });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

pub(crate) fn open(path: &str) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

/// Copy the file itself (paste it in Explorer, a mail, a chat app).
pub(crate) fn copy_file(path: &str) -> bool {
    arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&[path])).is_ok()
}

pub(crate) fn save_as(path: &str) -> Option<String> {
    let p = std::path::Path::new(path);
    let mut d = rfd::FileDialog::new().set_title("Save a copy");
    if let Some(n) = p.file_name() {
        d = d.set_file_name(n.to_string_lossy());
    }
    let to = d.save_file()?;
    std::fs::copy(p, &to).ok()?;
    Some(to.display().to_string())
}

/// Draw the card; returns the preview's rect (or the card's) for Zahra's pointer, and a message to
/// show (Saved…, Copied…) when one of its buttons did something.
pub fn show(ui: &mut egui::Ui, path: &str, sent: bool) -> (egui::Rect, Option<String>) {
    let mut said = None;
    let mut pic_rect = None;
    let exists = std::path::Path::new(path).is_file();
    let card = egui::Frame::new()
        .fill(theme::raised())
        .stroke(Stroke::new(1.0, theme::edge()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_max_width(580.0);
            if let Some(tex) = preview(ui.ctx(), path) {
                let s = tex.size_vec2();
                let k = (320.0 / s.y.max(1.0)).min(560.0_f32.min(ui.available_width()) / s.x.max(1.0)).min(1.0);
                let r = ui.add(egui::Image::new(&tex).fit_to_exact_size(s * k).corner_radius(CornerRadius::same(12)).sense(egui::Sense::click()));
                pic_rect = Some(r.rect);
                if crate::cinema::hover(ui, r, &tex, path, "Open large").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    crate::viewer::open(ui.ctx(), path);
                }
                ui.add_space(6.0);
            } else if is_video(path) || is_audio(path) {
                let h = if is_video(path) { 180.0 } else { 64.0 };
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(560.0), h), egui::Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 12.0, Color32::from_rgb(0x0B, 0x0D, 0x11));
                let c = r.center();
                let hot = resp.hovered();
                p.circle_filled(c, 24.0, if hot { theme::accent() } else { Color32::from_white_alpha(40) });
                p.add(egui::Shape::convex_polygon(vec![c + egui::vec2(-7.0, -11.0), c + egui::vec2(12.0, 0.0), c + egui::vec2(-7.0, 11.0)], Color32::WHITE, Stroke::NONE));
                pic_rect = Some(r);
                if resp.on_hover_text("Play").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    crate::viewer::open(ui.ctx(), path);
                }
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                let glyph = if is_image(path) || is_video(path) { ic::SPARK } else { ic::FILE };
                ui.label(theme::icon(glyph, 17.0).color(theme::accent2()));
                ui.vertical(|ui| {
                    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
                    ui.add(egui::Label::new(RichText::new(name).family(theme::bold())).truncate()).on_hover_text(path);
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    let who = if sent { "you sent" } else { "from the AI" };
                    ui.label(RichText::new(if exists { format!("{} \u{b7} {who}", size_text(size)) } else { format!("no longer on this PC \u{b7} {who}") }).size(11.5).color(theme::muted()));
                });
            });
            ui.add_space(4.0);
            ui.add_enabled_ui(exists, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open").clicked() {
                        open(path);
                    }
                    if ui.button("Save as\u{2026}").clicked()
                        && let Some(to) = save_as(path)
                    {
                        said = Some(format!("Saved {to}"));
                    }
                    if ui.button("Copy file").on_hover_text("Paste it in Explorer, a mail or another app").clicked() {
                        said = Some(if copy_file(path) { "Copied the file".into() } else { "The file could not be copied".into() });
                    }
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(path.to_string());
                        said = Some("Copied the path".into());
                    }
                    if ui.button("Show in folder").clicked() {
                        let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
                    }
                });
            });
        });
    (pic_rect.unwrap_or(card.response.rect), said)
}
