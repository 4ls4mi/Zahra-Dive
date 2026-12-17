//! The Studio look: the colours of `App.xaml`, Segoe UI and Cascadia Code, Segoe Fluent icons.

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x13, 0x14, 0x17);
pub const BG2: Color32 = Color32::from_rgb(0x17, 0x18, 0x1C);
pub const SIDE: Color32 = Color32::from_rgb(0x0E, 0x0F, 0x12);
/// The floating sidebar card of the original finish.
pub const SIDE_CARD: Color32 = Color32::from_rgb(0x19, 0x1C, 0x21);
pub const LINE: Color32 = Color32::from_rgba_premultiplied(0x26, 0x26, 0x26, 0x26);
pub const PINK: Color32 = Color32::from_rgb(0xFB, 0xB6, 0xDC);
pub const DANGER: Color32 = Color32::from_rgb(0xFB, 0x71, 0x85);
pub const WARN: Color32 = Color32::from_rgb(0xFB, 0xD3, 0x6B);
pub const CODE_INK: Color32 = Color32::from_rgb(0xC0, 0xEF, 0xFF);
pub const VIOLET: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);
pub const CODE_BG: Color32 = Color32::from_rgb(0x15, 0x17, 0x1D);

/// One look of the Studio: the window's base, its two glows, and the colours that follow.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub id: &'static str,
    pub base_a: Color32,
    pub base_b: Color32,
    pub glow1: Color32,
    pub glow2: Color32,
    pub accent: Color32,
    pub accent2: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub user_bubble: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const fn glow(v: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const((v >> 16) as u8, (v >> 8) as u8, v as u8, a)
}

/// The looks to choose from (id, name, what it is), as the WPF app had them.
pub const THEMES: &[(&str, &str, &str)] = &[
    ("studio", "Studio", "Deep graphite with a teal glow low on the left and a violet one on the right."),
    ("classic", "Classic", "Textured graphite with mint accents."),
    ("silk", "Studio Silk", "Midnight blue and violet, soft lilac light."),
    ("linen", "Studio Linen", "Warm dark brown with an amber light."),
    ("molded", "Molded Graphite", "Smooth graphite surfaces with softly rounded seams."),
    ("woven", "Interwoven Layers", "Mint and violet folds slip beneath the edges of the chat."),
    ("terraces", "Carved Terraces", "Stepped edges descend into the conversation."),
    ("fusion", "Interwoven + Terraces", "Luminous folds emerge from a layered graphite frame."),
];

const fn eq(a: &[u8], s: &[u8]) -> bool {
    if a.len() != s.len() {
        return false;
    }
    let mut i = 0;
    while i < s.len() {
        if s[i] != a[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub const fn palette_for(id: &str) -> Palette {
    let b = id.as_bytes();
    let base = Palette {
        id: "studio",
        base_a: hex(0x101519),
        base_b: hex(0x13151C),
        glow1: glow(0x2AC8A9, 0x20),
        glow2: glow(0x6B60EB, 0x23),
        accent: hex(0x7DD3FC),
        accent2: hex(0x67F0DA),
        panel: hex(0x1D1F25),
        raised: hex(0x24272F),
        text: hex(0xFEFEFF),
        muted: hex(0xA9AFC4),
        user_bubble: hex(0x222B3A),
    };
    if eq(b, b"classic") {
        Palette { id: "classic", base_a: hex(0x0C1014), base_b: hex(0x11121B), accent: hex(0x82F5D6), accent2: hex(0xC6CEFF), panel: hex(0x1C2028), raised: hex(0x252A33), glow1: glow(0x82F5D6, 0x1A), glow2: glow(0xC6CEFF, 0x16), ..base }
    } else if eq(b, b"silk") || eq(b, b"original-silk") {
        Palette { id: "silk", base_a: hex(0x080D21), base_b: hex(0x271E49), accent: hex(0xB3AEFF), accent2: hex(0xE0C8FF), panel: hex(0x1A1A36), raised: hex(0x252448), muted: hex(0xB9B6D8), user_bubble: hex(0x2C2856), glow1: glow(0x7C6CFF, 0x22), glow2: glow(0xD08BFF, 0x20), ..base }
    } else if eq(b, b"linen") || eq(b, b"original-linen") {
        Palette { id: "linen", base_a: hex(0x161416), base_b: hex(0x221C19), accent: hex(0xFFCB8B), accent2: hex(0xF5B48A), panel: hex(0x231E1C), raised: hex(0x2E2724), muted: hex(0xC9BBAE), user_bubble: hex(0x3A2C22), glow1: glow(0xFFB46A, 0x18), glow2: glow(0xE9876B, 0x16), ..base }
    } else if eq(b, b"molded") {
        Palette { id: "molded", base_a: hex(0x20222C), base_b: hex(0x1A1C24), accent: hex(0xA2EBDF), accent2: hex(0xDCCDFF), panel: hex(0x222831), raised: hex(0x2B313B), glow1: glow(0x8EDDC9, 0x12), glow2: glow(0x9F96DD, 0x14), ..base }
    } else if eq(b, b"woven") {
        Palette { id: "woven", base_a: hex(0x0F1218), base_b: hex(0x141821), accent: hex(0x57F6D7), accent2: hex(0xD7B7FF), panel: hex(0x1D252F), raised: hex(0x26303B), glow1: glow(0x11A095, 0x24), glow2: glow(0x663AB4, 0x28), ..base }
    } else if eq(b, b"terraces") {
        Palette { id: "terraces", base_a: hex(0x101318), base_b: hex(0x161A20), accent: hex(0x86EBDC), accent2: hex(0xB3BBFF), panel: hex(0x23272E), raised: hex(0x2C3139), glow1: glow(0x8EDDC9, 0x12), glow2: glow(0x9F96DD, 0x14), ..base }
    } else if eq(b, b"fusion") {
        Palette { id: "fusion", base_a: hex(0x0F111A), base_b: hex(0x151826), accent: hex(0x63FFE4), accent2: hex(0xCCABFF), panel: hex(0x222534), raised: hex(0x2B2F40), glow1: glow(0x11A095, 0x24), glow2: glow(0x8A5CF0, 0x2A), ..base }
    } else {
        base
    }
}

static PAL: std::sync::RwLock<Palette> = std::sync::RwLock::new(palette_for("studio"));

pub fn pal() -> Palette {
    *PAL.read().unwrap()
}
pub fn panel() -> Color32 {
    pal().panel
}
pub fn raised() -> Color32 {
    pal().raised
}
pub fn text() -> Color32 {
    pal().text
}
pub fn muted() -> Color32 {
    pal().muted
}
pub fn accent() -> Color32 {
    pal().accent
}
pub fn accent2() -> Color32 {
    pal().accent2
}
pub fn user_bubble() -> Color32 {
    pal().user_bubble
}

/// Switch the look (a theme id from settings). Cheap when it is already the one shown.
pub fn apply(ctx: &egui::Context, id: &str) {
    let want = palette_for(id);
    if pal() == want {
        return;
    }
    *PAL.write().unwrap() = want;
    style(ctx);
}

pub fn icons() -> FontFamily {
    FontFamily::Name("icons".into())
}
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Segoe Fluent Icons code points used in the app.
pub mod ic {
    pub const ADD: &str = "\u{E710}";
    pub const SEND: &str = "\u{E724}";
    pub const STOP: &str = "\u{E71A}";
    pub const PAUSE: &str = "\u{E769}";
    pub const PLAY: &str = "\u{E768}";
    pub const ATTACH: &str = "\u{E723}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const CHAT: &str = "\u{E8BD}";
    pub const CLOSE: &str = "\u{E711}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const SAVE: &str = "\u{E74E}";
    pub const COPY: &str = "\u{E8C8}";
    pub const CHIP: &str = "\u{E950}";
    pub const CLOUD: &str = "\u{E753}";
    pub const TOOL: &str = "\u{E90F}";
    pub const CHECK: &str = "\u{E73E}";
    pub const WARN: &str = "\u{E7BA}";
    pub const INFO: &str = "\u{E946}";
    pub const SIDEBAR: &str = "\u{E700}";
    pub const SPARK: &str = "\u{E945}";
    pub const DELETE: &str = "\u{E74D}";
    pub const SEARCH: &str = "\u{E721}";
    pub const BRAIN: &str = "\u{EA80}";
    pub const SIDE: &str = "\u{E8A0}";
    pub const UPLOAD: &str = "\u{E898}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const MIC: &str = "\u{E720}";
    pub const BACK: &str = "\u{E72B}";
}

fn load(path: &str) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

pub fn fonts(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let fonts = |name: &str| format!("{win}\\Fonts\\{name}");
    let mut add = |key: &str, files: &[&str]| -> bool {
        for file in files {
            if let Some(bytes) = load(&fonts(file)) {
                f.font_data.insert(key.into(), Arc::new(FontData::from_owned(bytes)));
                return true;
            }
        }
        false
    };
    let ui = add("ui", &["segoeui.ttf", "SegUIVar.ttf"]);
    let bold_ok = add("ui-bold", &["segoeuisb.ttf", "segoeuib.ttf"]);
    let mono_ok = add("mono", &["CascadiaCode.ttf", "CascadiaMono.ttf", "consola.ttf"]);
    let icons_ok = add("icons", &["SegoeIcons.ttf", "segmdl2.ttf"]);
    let emoji = add("emoji", &["seguiemj.ttf"]);
    let symbols = add("symbols", &["seguisym.ttf"]);
    // Arabic letters (Segoe UI's egui copy shows boxes for them)
    let arabic = add("arabic", &["tahoma.ttf", "arial.ttf", "segoeui.ttf"]);
    let prop = f.families.entry(FontFamily::Proportional).or_default();
    if ui {
        prop.insert(0, "ui".into());
    }
    for extra in [("arabic", arabic), ("symbols", symbols), ("emoji", emoji)] {
        if extra.1 {
            prop.push(extra.0.into());
        }
    }
    let base = f.families[&FontFamily::Proportional].clone();
    let monos = f.families.entry(FontFamily::Monospace).or_default();
    if mono_ok {
        monos.insert(0, "mono".into());
    }
    if ui {
        monos.push("ui".into());
    }
    let mut b = base.clone();
    if bold_ok {
        b.insert(0, "ui-bold".into());
    }
    f.families.insert(bold(), b);
    let mut i = Vec::new();
    if icons_ok {
        i.push("icons".to_string());
    }
    i.extend(base);
    f.families.insert(icons(), i);
    ctx.set_fonts(f);
}

pub fn style(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::new(21.0, bold())),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
            (TextStyle::Button, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = panel();
        v.window_stroke = Stroke::new(1.0, Color32::from_white_alpha(28));
        v.window_corner_radius = CornerRadius::same(14);
        v.extreme_bg_color = Color32::from_rgb(0x10, 0x11, 0x14);
        v.faint_bg_color = BG2;
        v.hyperlink_color = Color32::from_rgb(0x9F, 0xE6, 0xFF);
        v.override_text_color = Some(text());
        v.selection.bg_fill = accent().gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, accent());
        let r = CornerRadius::same(8);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(22));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text());
        v.widgets.inactive.weak_bg_fill = raised();
        v.widgets.inactive.bg_fill = raised();
        v.widgets.inactive.corner_radius = r;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(18));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, text());
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2C, 0x34, 0x42);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x2C, 0x34, 0x42);
        v.widgets.hovered.corner_radius = r;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x7D, 0xD3, 0xFC, 120));
        v.widgets.hovered.fg_stroke = Stroke::new(1.5, text());
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0x33, 0x41, 0x55);
        v.widgets.active.bg_fill = Color32::from_rgb(0x33, 0x41, 0x55);
        v.widgets.active.corner_radius = r;
        v.widgets.active.bg_stroke = Stroke::new(1.0, accent());
        v.widgets.open.weak_bg_fill = Color32::from_rgb(0x2C, 0x34, 0x42);
        v.widgets.open.corner_radius = r;
        // Every control answers the pointer at once: a cool wash on hover, a brighter one with an
        // accent edge while pressed, and short fades so it feels instant.
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2A, 0x36, 0x46);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x2A, 0x36, 0x46);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x7D, 0xD3, 0xFC, 150));
        v.widgets.hovered.expansion = 1.0;
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0x2F, 0x4A, 0x62);
        v.widgets.active.bg_fill = Color32::from_rgb(0x2F, 0x4A, 0x62);
        v.widgets.active.bg_stroke = Stroke::new(1.5, accent());
        v.widgets.active.expansion = 0.0;
        s.animation_time = 0.06;
    });
}

/// A small coloured dot.
pub fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

pub fn icon(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text).family(icons()).size(size)
}

/// An icon button with a tooltip.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, tip: &str) -> egui::Response {
    ui.add(egui::Button::new(icon(glyph, 15.0)).min_size(egui::vec2(32.0, 30.0)).frame(true))
        .on_hover_text(tip)
}

/// A full-width raised key with an icon and coloured label (the original finish's New chat).
pub fn raised_button(ui: &mut egui::Ui, glyph: &str, text: &str, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::click());
    let ctx = ui.ctx().clone();
    let hover = ctx.animate_bool(resp.id.with("hover"), resp.hovered());
    let press = ctx.animate_bool(resp.id.with("press"), resp.is_pointer_button_down_on());
    let r = rect.translate(egui::vec2(0.0, press * 1.0));
    let p = ui.painter();
    p.add(crate::fx::raised(&ctx, r, 10.0, panel()));
    if hover > 0.0 {
        p.rect_filled(r, CornerRadius::same(10), Color32::from_rgba_unmultiplied(0x7D, 0xD3, 0xFC, (0x2A as f32 * hover) as u8));
        p.rect_stroke(r, CornerRadius::same(10), Stroke::new(1.0, color.gamma_multiply(0.7 * hover)), egui::StrokeKind::Inside);
    }
    let icon = p.layout_no_wrap(glyph.to_string(), FontId::new(15.0, icons()), color);
    let label = p.layout_no_wrap(text.to_string(), FontId::new(15.0, bold()), color);
    let total = icon.size().x + 10.0 + label.size().x;
    let x = r.center().x - total / 2.0;
    p.galley(egui::pos2(x, r.center().y - icon.size().y / 2.0), icon.clone(), color);
    p.galley(egui::pos2(x + icon.size().x + 10.0, r.center().y - label.size().y / 2.0), label, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The vivid gradient pill used for primary actions.
pub fn vivid_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::new(14.0, bold()), Color32::from_rgb(0x06, 0x1A, 0x24));
    let size = galley.size() + egui::vec2(28.0, 14.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let t = if resp.hovered() { 1.0 } else { 0.0 };
    let left = Color32::from_rgb(0x5E, 0xEA, 0xD4).gamma_multiply(0.9 + 0.1 * t);
    let right = Color32::from_rgb(0x38, 0xBD, 0xF8).gamma_multiply(0.9 + 0.1 * t);
    let mut mesh = egui::Mesh::default();
    let r = rect;
    let idx = mesh.vertices.len() as u32;
    mesh.colored_vertex(r.left_top(), left);
    mesh.colored_vertex(r.right_top(), right);
    mesh.colored_vertex(r.right_bottom(), right);
    mesh.colored_vertex(r.left_bottom(), left);
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx, idx + 2, idx + 3);
    // Round the pill by drawing it into a clipped layer: approximate with a rounded rect fill
    // of the mean colour under the gradient mesh, inset so corners stay round.
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(10), left.lerp_to_gamma(right, 0.5));
    let inner = r.shrink2(egui::vec2(10.0, 0.0));
    let mut m2 = egui::Mesh::default();
    m2.colored_vertex(inner.left_top(), left.lerp_to_gamma(right, 0.15));
    m2.colored_vertex(inner.right_top(), right.lerp_to_gamma(left, 0.15));
    m2.colored_vertex(inner.right_bottom(), right.lerp_to_gamma(left, 0.15));
    m2.colored_vertex(inner.left_bottom(), left.lerp_to_gamma(right, 0.15));
    m2.add_triangle(0, 1, 2);
    m2.add_triangle(0, 2, 3);
    p.add(m2);
    let _ = mesh;
    p.galley(r.center() - galley.size() / 2.0, galley, Color32::from_rgb(0x06, 0x1A, 0x24));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Arabic for egui, which draws one letter at a time left to right: join the letters
/// (presentation forms) and put the text in visual order. Other text is returned unchanged.
pub fn vis(s: &str) -> String {
    if !s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)) {
        return s.to_string();
    }
    let joined = ar_reshaper::reshape_line(s);
    let info = unicode_bidi::BidiInfo::new(&joined, None);
    info.paragraphs
        .iter()
        .map(|p| info.reorder_line(p, p.range.clone()).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A small picture of an image file for attachment chips (cached; None for other files).
pub fn thumb(ctx: &egui::Context, path: &str) -> Option<egui::TextureHandle> {
    let ext = std::path::Path::new(path).extension()?.to_string_lossy().to_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        return None;
    }
    let id = egui::Id::new(("thumb", path));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    let tex = image::open(path).ok().map(|im| {
        let im = im.thumbnail(160, 160).to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([im.width() as usize, im.height() as usize], im.as_raw());
        ctx.load_texture(format!("thumb-{path}"), ci, egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}
