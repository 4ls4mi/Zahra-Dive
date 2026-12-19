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
    /// a light look: dark ink on light surfaces
    pub light: bool,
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
    /// the reply bubble
    pub reply: Color32,
    pub bg: Color32,
    pub bg2: Color32,
    pub side: Color32,
    pub side_card: Color32,
    pub line: Color32,
    pub code_bg: Color32,
    pub code_ink: Color32,
    /// controls under the pointer, and pressed
    pub hover: Color32,
    pub press: Color32,
    /// the message box: its two-stop glass and its edge
    pub glass_a: Color32,
    pub glass_b: Color32,
    pub edge: Color32,
    /// floating panels (menus, the model chip's panel) and the jump-down pill
    pub float: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const fn glow(v: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const((v >> 16) as u8, (v >> 8) as u8, v as u8, a)
}

/// The looks to choose from (id, name, what it is), as the WPF app had them, and the creamy two.
pub const THEMES: &[(&str, &str, &str)] = &[
    ("contour", "Contour", "Warm charcoal with fine topographic lines, frosted glass panels, lime and violet light."),
    ("nebula", "Nebula", "Ink-indigo glass with a slow violet and rose aurora, fine grain and a faint dot grid."),
    ("cream", "Cream", "Smooth, creamy surfaces on warm espresso: soft caramel light, cream ink."),
    ("cream-light", "Cream Light", "The creamy look in daylight: ivory and milk surfaces, cocoa ink."),
    ("studio", "Studio", "Deep graphite with a teal glow low on the left and a violet one on the right."),
    ("classic", "Classic", "Textured graphite with mint accents."),
    ("silk", "Studio Silk", "Midnight blue and violet, soft lilac light."),
    ("linen", "Studio Linen", "Warm dark brown with an amber light."),
    ("molded", "Molded Graphite", "Smooth graphite surfaces with softly rounded seams."),
    ("woven", "Interwoven Layers", "Mint and violet folds slip beneath the edges of the chat."),
    ("terraces", "Carved Terraces", "Stepped edges descend into the conversation."),
    ("fusion", "Interwoven + Terraces", "Luminous folds emerge from a layered graphite frame."),
    ("lens", "Lens", "Clear, separate glass bubbles on deep night blue."),
    ("flow", "Flow", "Replies curve out of the left edge; your messages flow from the right."),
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
        light: false,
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
        reply: hex(0x303443),
        bg: BG,
        bg2: BG2,
        side: SIDE,
        side_card: SIDE_CARD,
        line: LINE,
        code_bg: CODE_BG,
        code_ink: CODE_INK,
        hover: hex(0x2A3646),
        press: hex(0x2F4A62),
        glass_a: hex(0x1A262C),
        glass_b: hex(0x1D1E24),
        edge: hex(0x424852),
        float: hex(0x1F232C),
    };
    // Cream: a smooth, creamy material on warm espresso (not white), soft caramel light.
    let cream = Palette {
        id: "cream",
        light: false,
        base_a: hex(0x1C1815),
        base_b: hex(0x231E1A),
        glow1: glow(0xE8B98A, 0x1E),
        glow2: glow(0xD9A7B4, 0x1A),
        accent: hex(0xF2CB9B),
        accent2: hex(0xB5E3CB),
        panel: hex(0x2A2420),
        raised: hex(0x342C27),
        text: hex(0xF7EFE4),
        muted: hex(0xC4B6A6),
        user_bubble: hex(0x41352C),
        reply: hex(0x2E2723),
        bg: hex(0x1E1A17),
        bg2: hex(0x241F1B),
        side: hex(0x181512),
        side_card: hex(0x27211D),
        line: Color32::from_rgba_premultiplied(0x30, 0x2A, 0x24, 0x30),
        code_bg: hex(0x1A1714),
        code_ink: hex(0xF3DDBE),
        hover: hex(0x3C332C),
        press: hex(0x4C4036),
        glass_a: hex(0x2E2722),
        glass_b: hex(0x26211D),
        edge: hex(0x564A3F),
        float: hex(0x2B2521),
    };
    if eq(b, b"cream") {
        cream
    } else if eq(b, b"cream-light") {
        // Cream Light: ivory and milk surfaces, cocoa ink, caramel and sage accents.
        Palette {
            id: "cream-light",
            light: true,
            base_a: hex(0xF8F2E8),
            base_b: hex(0xEFE5D5),
            glow1: glow(0xF0C38E, 0x46),
            glow2: glow(0xE8B4C6, 0x34),
            accent: hex(0xA8692F),
            accent2: hex(0x2E8466),
            panel: hex(0xFBF6EE),
            raised: hex(0xFFFCF6),
            text: hex(0x2F2620),
            muted: hex(0x7B6B5C),
            user_bubble: hex(0xEAD9C2),
            reply: hex(0xFFFBF4),
            bg: hex(0xF5EEE3),
            bg2: hex(0xEFE6D8),
            side: hex(0xEEE5D7),
            side_card: hex(0xF8F1E6),
            line: Color32::from_rgba_premultiplied(0x2F, 0x26, 0x20, 0x26),
            code_bg: hex(0xF2E9DB),
            code_ink: hex(0x5B3D22),
            hover: hex(0xEFE3D1),
            press: hex(0xE5D2B8),
            glass_a: hex(0xFFFBF4),
            glass_b: hex(0xF7EEE1),
            edge: hex(0xD9C8B1),
            float: hex(0xFFFAF2),
        }
    } else if eq(b, b"classic") {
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
    } else if eq(b, b"lens") || eq(b, b"flow") {
        // Lens and Flow: deep night blue with clear glass bubbles
        Palette { id: if eq(b, b"lens") { "lens" } else { "flow" }, base_a: hex(0x070A13), base_b: hex(0x0B1020), accent: hex(0x9CBEFF), accent2: hex(0xCBDBF8), panel: hex(0x141927), raised: hex(0x1B2133), text: hex(0xF4F7FF), muted: hex(0xBBC5D7), user_bubble: hex(0x1B2740), reply: hex(0x121A2B), bg: hex(0x070A13), bg2: hex(0x0C1120), side: hex(0x151A29), side_card: hex(0x171D2D), float: hex(0x171D2B), edge: hex(0x39547E), glow1: glow(0x6F9BFF, 0x1C), glow2: glow(0xB7C8F0, 0x12), ..base }
    } else if eq(b, b"contour") {
        // Contour: warm charcoal, frosted glass, a lime accent with violet beside it
        Palette {
            id: "contour",
            base_a: hex(0x0F0F11),
            base_b: hex(0x141416),
            glow1: glow(0xB8F25A, 0x0E),
            glow2: glow(0x8B7CF6, 0x14),
            accent: hex(0xC6F36B),
            accent2: hex(0xB4A5FF),
            panel: hex(0x18181B),
            raised: hex(0x1F1F23),
            text: hex(0xF4F4F5),
            muted: hex(0x9E9EA8),
            user_bubble: hex(0x26262C),
            reply: hex(0x18181B),
            bg: hex(0x0F0F11),
            bg2: hex(0x151518),
            side: hex(0x131315),
            side_card: hex(0x161619),
            line: Color32::from_rgba_premultiplied(0x30, 0x30, 0x34, 0x30),
            code_bg: hex(0x121214),
            code_ink: hex(0xE4F7C4),
            hover: hex(0x232328),
            press: hex(0x2C2C33),
            glass_a: hex(0x1C1C20),
            glass_b: hex(0x161618),
            edge: hex(0x3A3A42),
            float: hex(0x1C1C20),
            ..base
        }
    } else if eq(b, b"nebula") {
        // Nebula: frosted ink-indigo glass, violet and rose light, no cyan
        Palette {
            id: "nebula",
            base_a: hex(0x07070F),
            base_b: hex(0x0E0B1C),
            glow1: glow(0x7C5CFF, 0x26),
            glow2: glow(0xE2559E, 0x1C),
            accent: hex(0xA594FF),
            accent2: hex(0xF29BD0),
            panel: hex(0x13121F),
            raised: hex(0x1B1A2B),
            text: hex(0xF5F3FF),
            muted: hex(0xA8A3C4),
            user_bubble: hex(0x2A2350),
            reply: hex(0x161527),
            bg: hex(0x08080F),
            bg2: hex(0x0E0D19),
            side: hex(0x0E0D18),
            side_card: hex(0x121120),
            line: Color32::from_rgba_premultiplied(0x2A, 0x26, 0x40, 0x30),
            code_bg: hex(0x100F1C),
            code_ink: hex(0xD9CCFF),
            hover: hex(0x241F3E),
            press: hex(0x31295A),
            glass_a: hex(0x1A1730),
            glass_b: hex(0x121120),
            edge: hex(0x3B3463),
            float: hex(0x1A1830),
            ..base
        }
    } else if eq(b, b"studio") {
        base
    } else {
        // no look chosen yet: the creamy one
        cream
    }
}

static PAL: std::sync::RwLock<Palette> = std::sync::RwLock::new(palette_for("cream"));

/// A backdrop chosen from another theme whose lightness differs from the theme's (a dark backdrop
/// under a light theme, or the reverse). What sits right on it (the chat's header and conversation,
/// the title bar) takes that backdrop's colours, so its text stays readable; panels keep the theme.
static BACKDROP: std::sync::RwLock<Option<Palette>> = std::sync::RwLock::new(None);
static ON_BACKDROP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_backdrop(p: Option<Palette>) {
    *BACKDROP.write().unwrap() = p;
}

/// Draw on the backdrop from here (true) or stop (false).
pub fn backdrop(on: bool) {
    ON_BACKDROP.store(on && BACKDROP.read().unwrap().is_some(), std::sync::atomic::Ordering::Relaxed);
}

/// The text colours of a panel's own Ui follow the backdrop (call first thing inside the panel).
pub fn backdrop_ink(ui: &mut egui::Ui) {
    if !ON_BACKDROP.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let p = pal();
    let v = ui.visuals_mut();
    v.override_text_color = Some(p.text);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.fg_stroke.color = p.text;
    }
}

pub fn pal() -> Palette {
    if ON_BACKDROP.load(std::sync::atomic::Ordering::Relaxed)
        && let Some(b) = *BACKDROP.read().unwrap()
    {
        return b;
    }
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
/// The reply bubble.
pub fn reply() -> Color32 {
    pal().reply
}

/// True for the light looks (cream light): screens pick dark ink on light surfaces.
/// The creamy looks are made of a puffy, pill-round material.
pub fn puffy() -> bool {
    pal().id.starts_with("cream")
}

pub fn is_light() -> bool {
    pal().light
}
pub fn bg() -> Color32 {
    pal().bg
}
pub fn side() -> Color32 {
    pal().side
}
pub fn side_card() -> Color32 {
    pal().side_card
}
/// Hairlines and separators in the current look.
pub fn line() -> Color32 {
    pal().line
}
/// The window's second surface (behind cards).
pub fn bg2() -> Color32 {
    pal().bg2
}
/// Code blocks: background and ink.
pub fn code_bg() -> Color32 {
    pal().code_bg
}
pub fn code_ink() -> Color32 {
    pal().code_ink
}
/// Text drawn on top of an accent-filled button.
pub fn on_accent() -> Color32 {
    if is_light() { Color32::from_rgb(0xFF, 0xFB, 0xF5) } else { Color32::from_rgb(0x0B, 0x10, 0x16) }
}
/// Floating panels, menus and pills.
pub fn float() -> Color32 {
    pal().float
}
pub fn hover() -> Color32 {
    pal().hover
}
pub fn edge() -> Color32 {
    pal().edge
}
/// A hairline of strength `a` (0–255): light on dark looks, dark on light ones.
pub fn hair(a: u8) -> Color32 {
    if is_light() { Color32::from_black_alpha((a as f32 * 0.75) as u8) } else { Color32::from_white_alpha(a) }
}
/// A shadow of strength `a`: softer on light looks.
pub fn shade(a: u8) -> Color32 {
    Color32::from_black_alpha(if is_light() { a / 4 } else { a })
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
/// The serif italic of the quotation message style (Georgia).
pub fn quote() -> FontFamily {
    FontFamily::Name("quote".into())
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
    /// Send now: end the running reply and start with this message
    pub const SEND_NOW: &str = "\u{EB9D}";
    pub const BACK: &str = "\u{E72B}";
    pub const FILE: &str = "\u{E8A5}";
    pub const DASH: &str = "\u{E9D9}";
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
    // the quotation style's serif italic
    let quote_ok = add("quote", &["georgiai.ttf", "georgia.ttf", "cambriai.ttf"]);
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
    if arabic {
        monos.push("arabic".into());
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
    let mut q = f.families[&FontFamily::Proportional].clone();
    if quote_ok {
        q.insert(0, "quote".into());
    }
    f.families.insert(quote(), q);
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
        let p = pal();
        *v = if p.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        v.panel_fill = p.bg;
        v.window_fill = p.float;
        v.window_stroke = Stroke::new(1.0, hair(28));
        v.window_corner_radius = CornerRadius::same(if p.id.starts_with("cream") { 22 } else { 14 });
        if p.id.starts_with("cream") {
            v.menu_corner_radius = CornerRadius::same(18);
            v.window_shadow = egui::epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: shade(140) };
            v.popup_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 22, spread: 0, color: shade(130) };
        } else {
            v.window_shadow.color = shade(96);
            v.popup_shadow.color = shade(96);
        }
        v.extreme_bg_color = if p.light { Color32::from_rgb(0xFF, 0xFD, 0xF9) } else { blend_dark(p.bg) };
        v.faint_bg_color = p.bg2;
        v.hyperlink_color = if p.light { Color32::from_rgb(0x2C, 0x6F, 0xB0) } else if p.id == "cream" { Color32::from_rgb(0xF5, 0xD3, 0xA8) } else { Color32::from_rgb(0x9F, 0xE6, 0xFF) };
        v.override_text_color = Some(text());
        v.selection.bg_fill = accent().gamma_multiply(if p.light { 0.28 } else { 0.35 });
        v.selection.stroke = Stroke::new(1.0, accent());
        // the creamy looks: every control is a soft pill
        let r = if p.id.starts_with("cream") { CornerRadius::same(255) } else { CornerRadius::same(8) };
        v.widgets.noninteractive.bg_fill = p.panel;
        v.widgets.noninteractive.weak_bg_fill = p.panel;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, hair(22));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text());
        v.widgets.inactive.weak_bg_fill = raised();
        v.widgets.inactive.bg_fill = raised();
        v.widgets.inactive.corner_radius = r;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, hair(18));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, text());
        v.widgets.hovered.corner_radius = r;
        v.widgets.hovered.fg_stroke = Stroke::new(1.5, text());
        v.widgets.active.corner_radius = r;
        v.widgets.open.weak_bg_fill = p.hover;
        v.widgets.open.bg_fill = p.hover;
        v.widgets.open.corner_radius = r;
        v.widgets.open.fg_stroke = Stroke::new(1.0, text());
        // Every control answers the pointer at once: a soft wash on hover, a deeper one with an
        // accent edge while pressed, and short fades so it feels instant.
        v.widgets.hovered.weak_bg_fill = p.hover;
        v.widgets.hovered.bg_fill = p.hover;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, accent().gamma_multiply(0.6));
        v.widgets.hovered.expansion = 1.0;
        v.widgets.active.weak_bg_fill = p.press;
        v.widgets.active.bg_fill = p.press;
        v.widgets.active.fg_stroke = Stroke::new(1.5, text());
        v.widgets.active.bg_stroke = Stroke::new(1.5, accent());
        v.widgets.active.expansion = 0.0;
        s.animation_time = 0.06;
    });
}

/// The deepest well (text fields) under a dark base.
fn blend_dark(c: Color32) -> Color32 {
    Color32::from_rgb((c.r() as f32 * 0.8) as u8, (c.g() as f32 * 0.8) as u8, (c.b() as f32 * 0.8) as u8)
}

/// A small coloured dot.
pub fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// A font glyph in its own colour (callers may still set another colour).
pub fn icon(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text).family(icons()).size(size).color(crate::icons::color(text))
}

/// An icon button with a tooltip: a detailed coloured icon; hovering lights the key in the
/// icon's colour, pressing flashes it and sinks the icon a little.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    let col = crate::icons::color(glyph);
    let hover = ui.ctx().animate_bool_with_time(r.id.with("hover"), r.hovered(), 0.12);
    let press = ui.ctx().animate_bool_with_time(r.id.with("press"), r.is_pointer_button_down_on(), 0.06);
    let p = ui.painter();
    let rr = CornerRadius::same(9);
    if hover > 0.0 || press > 0.0 {
        p.rect_filled(rect, rr, col.gamma_multiply(0.10 * hover + 0.16 * press));
        p.rect_stroke(rect, rr, Stroke::new(1.0, col.gamma_multiply(0.55 * hover)), egui::StrokeKind::Inside);
        // a soft glow under the icon
        p.add(crate::fx::radial_glow(rect, egui::vec2(0.5, 0.5), egui::vec2(0.45, 0.5), col.gamma_multiply(0.16 * hover)));
    }
    let at = rect.translate(egui::vec2(0.0, press * 1.0));
    crate::icons::paint(ui, at, glyph, 18.0 + hover * 1.0 - press * 1.0, None);
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}

/// While a copy (or quote) button is hovered, what it acts on lights up: a soft backdrop and
/// edge in the button's colour, painted into `slot` (reserved before the content was drawn, so
/// it sits behind the text). `key` remembers the hover from the button, drawn after the content.
pub fn act_glow(ui: &egui::Ui, slot: egui::layers::ShapeIdx, rect: egui::Rect, key: egui::Id, glyph: &str) {
    let hot = ui.ctx().animate_bool_with_time(key, ui.ctx().data(|d| d.get_temp::<bool>(key.with("on")).unwrap_or(false)), 0.12);
    if hot <= 0.0 {
        return;
    }
    let col = crate::icons::color(glyph);
    let r = rect.expand2(egui::vec2(8.0, 5.0));
    ui.painter().set(
        slot,
        egui::Shape::Vec(vec![
            egui::Shape::rect_filled(r, CornerRadius::same(12), col.gamma_multiply(0.09 * hot)),
            egui::Shape::rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0, col.gamma_multiply(0.45 * hot)), egui::StrokeKind::Inside),
        ]),
    );
}

/// Remember whether the button for `key` is hovered, for `act_glow` on the next frame.
pub fn act_hover(ui: &egui::Ui, key: egui::Id, hovered: bool) {
    let was = ui.ctx().data(|d| d.get_temp::<bool>(key.with("on")).unwrap_or(false));
    if was != hovered {
        ui.ctx().data_mut(|d| d.insert_temp(key.with("on"), hovered));
        ui.ctx().request_repaint();
    }
}

/// A small action under a message (copy, quote): the icon, and on hover a soft rounded backdrop
/// in the icon's colour; pressing deepens it. `glyph` may be a detailed icon or a plain mark.
pub fn mini_button(ui: &mut egui::Ui, glyph: &str, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(28.0, 24.0), egui::Sense::click());
    let col = crate::icons::color(glyph);
    let hover = ui.ctx().animate_bool_with_time(r.id.with("hover"), r.hovered(), 0.10);
    let press = ui.ctx().animate_bool_with_time(r.id.with("press"), r.is_pointer_button_down_on(), 0.05);
    let p = ui.painter();
    if hover > 0.0 || press > 0.0 {
        p.rect_filled(rect, CornerRadius::same(7), col.gamma_multiply(0.16 * hover + 0.14 * press));
        p.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0, col.gamma_multiply(0.45 * hover)), egui::StrokeKind::Inside);
    }
    let c = if crate::icons::color(glyph) == crate::icons::color("") { muted() } else { col };
    let _ = c;
    crate::icons::paint(ui, rect, glyph, 14.0 + hover, Some(Color32::WHITE.gamma_multiply(0.7 + 0.3 * hover)));
    r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A 32-high key with a detailed icon and a label, both centred on the key's middle line.
pub fn chip_button(ui: &mut egui::Ui, glyph: &str, label: &str) -> egui::Response {
    let font = FontId::proportional(13.0);
    let g = ui.painter().layout_no_wrap(label.to_string(), font, text());
    let icon_w = 16.0;
    let gap = if label.is_empty() { 0.0 } else { 7.0 };
    let w = 12.0 + icon_w + gap + g.size().x + 12.0;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(w, 32.0), egui::Sense::click());
    let col = crate::icons::color(glyph);
    let hover = ui.ctx().animate_bool_with_time(r.id.with("hover"), r.hovered(), 0.12);
    let press = ui.ctx().animate_bool_with_time(r.id.with("press"), r.is_pointer_button_down_on(), 0.06);
    let p = ui.painter();
    let rr = CornerRadius::same(10);
    p.rect_filled(rect, rr, crate::fx::blend(float(), col, 0.06 * hover + 0.10 * press));
    p.rect_stroke(rect, rr, Stroke::new(1.0, crate::fx::blend(hair(28), col, 0.55 * hover)), egui::StrokeKind::Inside);
    let cy = rect.center().y + press;
    crate::icons::paint(ui, egui::Rect::from_center_size(egui::pos2(rect.left() + 12.0 + icon_w / 2.0, cy), egui::vec2(icon_w, icon_w)), glyph, icon_w, None);
    // the text's middle on the key's middle (not its baseline)
    let x = rect.left() + 12.0 + icon_w + gap;
    ui.painter().galley(egui::pos2(x, cy - g.size().y / 2.0), g, text());
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A full-width row with a detailed icon and a label; hover and the chosen one glow in the icon's colour.
pub fn nav_row(ui: &mut egui::Ui, glyph: &str, label: &str, narrow: bool, selected: bool, ink: Option<Color32>) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let col = crate::icons::color(glyph);
    let hover = ui.ctx().animate_bool_with_time(r.id.with("hover"), r.hovered(), 0.12);
    let press = ui.ctx().animate_bool_with_time(r.id.with("press"), r.is_pointer_button_down_on(), 0.06);
    let sel = ui.ctx().animate_bool(r.id.with("sel"), selected);
    let p = ui.painter();
    let rr = CornerRadius::same(10);
    let k = (0.09 * hover + 0.14 * sel + 0.12 * press).min(0.3);
    if k > 0.0 {
        p.rect_filled(rect, rr, col.gamma_multiply(k));
        p.rect_stroke(rect, rr, Stroke::new(1.0, col.gamma_multiply(0.5 * hover.max(sel))), egui::StrokeKind::Inside);
    }
    let icon_rect = egui::Rect::from_center_size(egui::pos2(if narrow { rect.center().x } else { rect.left() + 20.0 }, rect.center().y + press), egui::vec2(28.0, 28.0));
    crate::icons::paint(ui, icon_rect, glyph, 18.0 + hover, None);
    if !narrow {
        let c = ink.unwrap_or(if selected { fx_blend(text(), col, 0.35) } else { text() });
        ui.painter().text(egui::pos2(rect.left() + 40.0, rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(14.0), c);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn fx_blend(a: Color32, b: Color32, t: f32) -> Color32 {
    crate::fx::blend(a, b, t)
}

/// A full-width raised key with an icon and coloured label (the original finish's New chat).
pub fn raised_button(ui: &mut egui::Ui, glyph: &str, text: &str, color: Color32) -> egui::Response {
    // flat glass, not a raised key: a faint fill, a hairline, and the colour coming up on hover
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::click());
    let ctx = ui.ctx().clone();
    let hover = ctx.animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.12);
    let press = ctx.animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), 0.06);
    let p = ui.painter();
    let rr = CornerRadius::same(11);
    p.rect_filled(rect, rr, crate::fx::blend(float(), color, 0.06 + 0.10 * hover + 0.14 * press));
    p.rect_stroke(rect, rr, Stroke::new(1.0, crate::fx::blend(hair(26), color, 0.6 * hover)), egui::StrokeKind::Inside);
    let label = p.layout_no_wrap(text.to_string(), FontId::new(14.5, bold()), color);
    let icon_w = 17.0;
    let total = icon_w + 9.0 + label.size().x;
    let x = rect.center().x - total / 2.0;
    let cy = rect.center().y + press;
    crate::icons::paint(ui, egui::Rect::from_center_size(egui::pos2(x + icon_w / 2.0, cy), egui::vec2(icon_w, icon_w)), glyph, icon_w, None);
    ui.painter().galley(egui::pos2(x + icon_w + 9.0, cy - label.size().y / 2.0), label, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The vivid gradient pill used for primary actions.
pub fn vivid_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::new(14.0, bold()), on_accent());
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
    p.galley(r.center() - galley.size() / 2.0, galley, on_accent());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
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
