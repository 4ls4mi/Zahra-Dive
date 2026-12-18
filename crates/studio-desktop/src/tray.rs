//! The notification-area icon, as the WPF app had it: closing the window hides it here and
//! keeps every task running; a left click brings the window back; the menu can unload the
//! model or quit for real (which also stops the engine, since it watches this process).

use eframe::egui;
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow};

pub struct Tray {
    _icon: TrayIcon,
    pub hwnd: Arc<AtomicIsize>,
    pub quitting: Arc<AtomicBool>,
    pub hidden: Arc<AtomicBool>,
}

fn show(h: isize, hidden: &AtomicBool) {
    if h == 0 {
        return;
    }
    let hwnd = HWND(h as *mut _);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    hidden.store(false, Ordering::SeqCst);
}

/// Sends a small POST to the local engine without the async runtime (menu clicks arrive on the UI thread).
fn post(port: u16, path: &str) {
    let path = path.to_string();
    std::thread::spawn(move || {
        if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            let req = format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
            let _ = s.write_all(req.as_bytes());
            let mut sink = Vec::new();
            let _ = s.read_to_end(&mut sink);
        }
    });
}

impl Tray {
    pub fn start(ctx: egui::Context, port: u16) -> Option<Tray> {
        let img = image::load_from_memory(include_bytes!("../assets/icon_256.png")).ok()?.resize(32, 32, image::imageops::FilterType::Lanczos3).into_rgba8();
        let (w, h) = img.dimensions();
        let icon = Icon::from_rgba(img.into_raw(), w, h).ok()?;
        let open = MenuItem::new("Open Code Studio", true, None);
        let unload = MenuItem::new("Unload the model (free the GPU)", true, None);
        let quit = MenuItem::new("Quit (stop every task)", true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &unload, &PredefinedMenuItem::separator(), &quit]).ok()?;
        let tray = TrayIconBuilder::new()
            .with_tooltip("ALSAMI AI Code Studio")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        let hwnd = Arc::new(AtomicIsize::new(0));
        let quitting = Arc::new(AtomicBool::new(false));
        let hidden = Arc::new(AtomicBool::new(false));
        {
            let (hwnd, hidden, ctx) = (hwnd.clone(), hidden.clone(), ctx.clone());
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    show(hwnd.load(Ordering::SeqCst), &hidden);
                    ctx.request_repaint();
                }
            }));
        }
        {
            let (hwnd, hidden, quitting) = (hwnd.clone(), hidden.clone(), quitting.clone());
            let (open, unload, quit) = (open.id().clone(), unload.id().clone(), quit.id().clone());
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
                if e.id == open {
                    show(hwnd.load(Ordering::SeqCst), &hidden);
                } else if e.id == unload {
                    post(port, "/api/model/unload");
                } else if e.id == quit {
                    quitting.store(true, Ordering::SeqCst);
                    show(hwnd.load(Ordering::SeqCst), &hidden);
                    { crate::crash_log(concat!("CLOSE sent by tray.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
                }
                ctx.request_repaint();
            }));
        }
        Some(Tray { _icon: tray, hwnd, quitting, hidden })
    }

    /// Hides the window to the tray instead of closing it.
    pub fn hide(&self) {
        let h = self.hwnd.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = ShowWindow(HWND(h as *mut _), SW_HIDE);
            }
            self.hidden.store(true, Ordering::SeqCst);
        }
    }

    /// Shows the window again when it was hidden to the tray.
    pub fn show(&self) {
        if self.is_hidden() {
            show(self.hwnd.load(Ordering::SeqCst), &self.hidden);
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden.load(Ordering::SeqCst)
    }
}
