//! The Studio's own title bar (the Windows one is off): the app's mark and name, a drag area
//! (double-click maximizes), and minimize, maximize and close as detailed coloured icons that
//! light up in their colour when hovered and pressed. The window edges resize it.

use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, Stroke, ViewportCommand};

pub const HEIGHT: f32 = 36.0;
pub const MIN: &str = "\u{E921}";
pub const MAX: &str = "\u{E922}";
pub const RESTORE: &str = "\u{E923}";
pub const CLOSE: &str = "\u{E8BB}";

/// Round corners and the window shadow for the frameless window (Windows 11).
pub fn round_corners(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    let Ok(h) = cc.window_handle() else { return };
    if let RawWindowHandle::Win32(h) = h.as_raw() {
        let pref = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(HWND(h.hwnd.get() as *mut _), DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, std::mem::size_of_val(&pref) as u32);
        }
    }
}

static DROPS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static DROP_CTX: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// Files dropped on the window the classic Windows way (WM_DROPFILES). The toolkit's own drop target
/// handles drops when it is registered; when it is not (its OLE set-up failed), this still takes them.
pub fn accept_drops(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    let Ok(h) = cc.window_handle() else { return };
    if let RawWindowHandle::Win32(h) = h.as_raw() {
        let _ = DROP_CTX.set(cc.egui_ctx.clone());
        let hwnd = HWND(h.hwnd.get() as *mut _);
        unsafe {
            windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
            let _ = windows::Win32::UI::Shell::SetWindowSubclass(hwnd, Some(drop_proc), 0xD20, 0);
        }
    }
}

/// Paths dropped since the last call.
pub fn take_drops() -> Vec<String> {
    std::mem::take(&mut *DROPS.lock().unwrap())
}

unsafe extern "system" fn drop_proc(h: windows::Win32::Foundation::HWND, msg: u32, wp: windows::Win32::Foundation::WPARAM, lp: windows::Win32::Foundation::LPARAM, _id: usize, _data: usize) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
    unsafe {
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_DROPFILES {
            let drop = HDROP(wp.0 as *mut _);
            let n = DragQueryFileW(drop, u32::MAX, None);
            let mut got = Vec::new();
            for i in 0..n {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let w = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                got.push(String::from_utf16_lossy(&buf[..w]));
            }
            DragFinish(drop);
            DROPS.lock().unwrap().extend(got);
            if let Some(c) = DROP_CTX.get() {
                c.request_repaint();
            }
            return windows::Win32::Foundation::LRESULT(0);
        }
        windows::Win32::UI::Shell::DefSubclassProc(h, msg, wp, lp)
    }
}

/// One window key: the icon in its colour; hover fills the key with that colour (close turns red).
fn key(ui: &mut egui::Ui, glyph: &str, tip: &str, fill_on_hover: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(44.0, HEIGHT), egui::Sense::click());
    let col = crate::icons::color(glyph);
    let hover = ui.ctx().animate_bool_with_time(r.id.with("hover"), r.hovered(), 0.10);
    let press = ui.ctx().animate_bool_with_time(r.id.with("press"), r.is_pointer_button_down_on(), 0.05);
    let p = ui.painter();
    let inner = rect.shrink2(egui::vec2(4.0, 5.0));
    if hover > 0.0 || press > 0.0 {
        let k = if fill_on_hover { 0.75 * hover + 0.2 * press } else { 0.16 * hover + 0.16 * press };
        p.rect_filled(inner, CornerRadius::same(8), col.gamma_multiply(k));
        if !fill_on_hover {
            p.rect_stroke(inner, CornerRadius::same(8), Stroke::new(1.0, col.gamma_multiply(0.55 * hover)), egui::StrokeKind::Inside);
        }
    }
    let tint = if fill_on_hover && hover > 0.5 { Some(Color32::WHITE) } else { None };
    crate::icons::paint(ui, rect.translate(egui::vec2(0.0, press)), glyph, 16.0 + hover, tint);
    r.on_hover_text(tip)
}

/// Draws the bar across the top of the window.
pub fn show(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    theme::backdrop(true);
    egui::Panel::top("titlebar").exact_size(HEIGHT).frame(egui::Frame::new().fill(Color32::TRANSPARENT)).show(ui, |ui| {
            theme::backdrop_ink(ui);
        let bar = ui.max_rect();
        // the drag area is everything not taken by a control
        let drag = ui.interact(bar, egui::Id::new("titlebar-drag"), egui::Sense::click_and_drag());
        if drag.double_clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        ui.horizontal_centered(|ui| {
            ui.add_space(14.0);
            let (mark, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
            crate::icons::paint(ui, mark, "\u{E945}", 16.0, None);
            ui.add_space(4.0);
            ui.label(egui::RichText::new("ALSAMI AI").family(theme::bold()).size(12.5).color(theme::text()));
            ui.label(egui::RichText::new("Code Studio").size(12.5).color(theme::muted()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(4.0);
                if key(ui, CLOSE, "Close", true).clicked() {
                    { crate::crash_log(concat!("CLOSE sent by titlebar.rs:", line!())); ctx.send_viewport_cmd(ViewportCommand::Close) };
                }
                if key(ui, if maximized { RESTORE } else { MAX }, if maximized { "Restore" } else { "Maximize" }, false).clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                }
                if key(ui, MIN, "Minimize", false).clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
            });
        });
    });
    theme::backdrop(false);
}

/// The window's edges and corners resize it (a frameless window has no border of its own).
pub fn resize_edges(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let screen = ctx.content_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let m = 6.0;
    let (l, r, t, b) = (pos.x - screen.left() < m, screen.right() - pos.x < m, pos.y - screen.top() < m, screen.bottom() - pos.y < m);
    use egui::ResizeDirection as D;
    let dir = match (l, r, t, b) {
        (true, _, true, _) => Some(D::NorthWest),
        (_, true, true, _) => Some(D::NorthEast),
        (true, _, _, true) => Some(D::SouthWest),
        (_, true, _, true) => Some(D::SouthEast),
        (true, ..) => Some(D::West),
        (_, true, ..) => Some(D::East),
        (_, _, true, _) => Some(D::North),
        (.., true) => Some(D::South),
        _ => None,
    };
    let Some(dir) = dir else { return };
    let icon = match dir {
        D::North | D::South => egui::CursorIcon::ResizeVertical,
        D::East | D::West => egui::CursorIcon::ResizeHorizontal,
        D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
        D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
    };
    ctx.set_cursor_icon(icon);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}
