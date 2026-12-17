//! Window tools for Zahra: list the open windows, and move, resize, snap, maximize, minimize,
//! restore or raise one. Done through Windows itself (no mouse is used, so yours stays yours),
//! with the window gliding to its new place while the orb's cursor shows the grab and pull.

use serde_json::{Value, json};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

/// One window as Zahra sees it.
#[derive(Clone, Debug)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub process: String,
    /// the visible frame, screen pixels (left, top, right, bottom)
    pub frame: [i32; 4],
    pub minimized: bool,
    pub maximized: bool,
}

/// Real screen pixels on this thread, whatever the program's own scaling setting.
pub fn real_pixels() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Tests and captures: the whole program in real screen pixels, as the app runs.
#[cfg(test)]
pub fn real_pixels_process() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

fn title_of(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn process_of(h: HWND) -> (u32, String) {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    let name = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .ok()
            .and_then(|p| {
                let mut buf = [0u16; 520];
                let mut len = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
                let _ = CloseHandle(p);
                ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
            })
            .and_then(|p| std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().to_string()))
            .unwrap_or_default()
    };
    (pid, name)
}

/// The visible frame (without the invisible resize borders Windows adds around it).
fn frame_of(h: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    let ok = unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32) }.is_ok();
    if !ok {
        let _ = unsafe { GetWindowRect(h, &mut r) };
    }
    [r.left, r.top, r.right, r.bottom]
}

fn outer_of(h: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    [r.left, r.top, r.right, r.bottom]
}

fn cloaked(h: HWND) -> bool {
    let mut c = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut c as *mut _ as *mut _, 4) }.is_ok() && c != 0
}

/// The open app windows, front to back (Zahra's own windows left out).
pub fn list() -> Vec<Win> {
    real_pixels();
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let out = unsafe { &mut *(l.0 as *mut Vec<isize>) };
        out.push(h.0 as isize);
        BOOL(1)
    }
    let mut all: Vec<isize> = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    let me = std::process::id();
    all.into_iter()
        .filter_map(|raw| {
            let h = hwnd(raw);
            unsafe {
                if !IsWindowVisible(h).as_bool() || cloaked(h) || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
                    return None;
                }
                let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
                if ex & WS_EX_TOOLWINDOW.0 != 0 {
                    return None;
                }
            }
            let title = title_of(h);
            if title.trim().is_empty() {
                return None;
            }
            let (pid, process) = process_of(h);
            if pid == me || process.eq_ignore_ascii_case("TextInputHost") || title == "Program Manager" {
                return None;
            }
            Some(Win {
                hwnd: raw,
                title,
                process,
                frame: frame_of(h),
                minimized: unsafe { IsIconic(h).as_bool() },
                maximized: unsafe { IsZoomed(h).as_bool() },
            })
        })
        .collect()
}

/// Find a window by part of its title or its program name; "" or "active" is the one in front.
pub fn find(query: &str) -> Option<Win> {
    let wins = list();
    let q = query.trim().to_lowercase();
    if q.is_empty() || q == "active" || q == "foreground" || q == "current" {
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        return wins.iter().find(|w| w.hwnd == fg).cloned().or_else(|| wins.first().cloned());
    }
    wins.iter()
        .find(|w| w.title.to_lowercase() == q)
        .or_else(|| wins.iter().find(|w| w.title.to_lowercase().contains(&q)))
        .or_else(|| wins.iter().find(|w| w.process.to_lowercase() == q || w.process.to_lowercase().contains(&q)))
        .cloned()
}

/// The usable part of the screen the window is on (without the taskbar).
fn work_area(h: HWND) -> [i32; 4] {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(m, &mut mi);
    }
    let r = mi.rcWork;
    [r.left, r.top, r.right, r.bottom]
}

/// Which corner or edge is pulled when resizing.
fn corner(name: &str) -> (f32, f32) {
    match name {
        "top_left" => (0.0, 0.0),
        "top_right" => (1.0, 0.0),
        "bottom_left" => (0.0, 1.0),
        "top" => (0.5, 0.0),
        "bottom" => (0.5, 1.0),
        "left" => (0.0, 0.5),
        "right" => (1.0, 0.5),
        _ => (1.0, 1.0),
    }
}

fn lerp(a: [i32; 4], b: [i32; 4], t: f32) -> [i32; 4] {
    let l = |x: i32, y: i32| (x as f32 + (y - x) as f32 * t).round() as i32;
    [l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2]), l(a[3], b[3])]
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// Put the visible frame at `to`, compensating for the invisible borders.
fn place(h: HWND, to: [i32; 4]) {
    let (f, o) = (frame_of(h), outer_of(h));
    let (dl, dt, dr, db) = (f[0] - o[0], f[1] - o[1], o[2] - f[2], o[3] - f[3]);
    let (x, y) = (to[0] - dl, to[1] - dt);
    let (w, hh) = ((to[2] - to[0]) + dl + dr, (to[3] - to[1]) + dt + db);
    let _ = unsafe { SetWindowPos(h, None, x, y, w.max(120), hh.max(60), SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Glide the window's frame to `to` over `secs` (after `delay`, while the cursor gets there).
fn glide(h: HWND, from: [i32; 4], to: [i32; 4], delay: f32, secs: f32) {
    real_pixels();
    std::thread::sleep(Duration::from_secs_f32(delay));
    let start = Instant::now();
    loop {
        let t = start.elapsed().as_secs_f32() / secs;
        place(h, lerp(from, to, ease(t)));
        if t >= 1.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn bring_front(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        // Windows lets only the app in front hand the focus on: borrow its input for a moment
        let fg = GetForegroundWindow();
        let their = GetWindowThreadProcessId(fg, None);
        let mine = GetCurrentThreadId();
        let attached = their != mine && AttachThreadInput(mine, their, true).as_bool();
        let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(h);
        if attached {
            let _ = AttachThreadInput(mine, their, false);
        }
    }
}

/// What the orb's cursor shows for a window change.
pub struct Show {
    /// where it grabs (screen pixels) and where it lets go
    pub grab: (f32, f32),
    pub release: (f32, f32),
    pub from: [i32; 4],
    pub to: [i32; 4],
    /// "resize", "move" or "button" (maximize, minimize, snap: a press on the title bar's buttons)
    pub kind: &'static str,
    pub secs: f32,
}

/// How long the cursor takes to reach the grab point before the window starts to move.
pub const LEAD: f32 = 0.55;
const GLIDE: f32 = 0.6;

/// Do one window action. Returns what to tell Claude, and what the cursor should show.
pub fn arrange(a: &Value) -> Result<(String, Option<Show>), String> {
    real_pixels();
    let query = a["window"].as_str().unwrap_or("active");
    let w = find(query).ok_or_else(|| format!("No open window matches \u{201C}{query}\u{201D}. Use window_list to see the open windows."))?;
    let h = hwnd(w.hwnd);
    let action = a["action"].as_str().unwrap_or("").to_lowercase();
    let frac = |k: &str| a[k].as_f64().map(|v| v as f32);
    let name = if w.title.chars().count() > 60 { format!("{}\u{2026}", w.title.chars().take(60).collect::<String>()) } else { w.title.clone() };
    // a maximized or minimized window is restored first, so it can be moved and sized
    let needs_normal = matches!(action.as_str(), "move" | "resize" | "scale" | "bounds" | "snap_left" | "snap_right" | "snap_top" | "snap_bottom" | "center");
    if needs_normal && (w.minimized || w.maximized) {
        unsafe {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let from = frame_of(h);
    let wa = work_area(h);
    let (ww, wh) = ((wa[2] - wa[0]) as f32, (wa[3] - wa[1]) as f32);
    let (fw, fh) = ((from[2] - from[0]) as f32, (from[3] - from[1]) as f32);
    let px = |f: f32, total: f32| (f * total).round() as i32;
    let size_from = |c: (f32, f32), nw: f32, nh: f32| -> [i32; 4] {
        // the corner opposite the pulled one stays put
        let ax = from[0] as f32 + fw * (1.0 - c.0);
        let ay = from[1] as f32 + fh * (1.0 - c.1);
        let (nw, nh) = (if c.0 == 0.5 { fw } else { nw }, if c.1 == 0.5 { fh } else { nh });
        let l = if c.0 >= 0.5 { if c.0 == 0.5 { from[0] as f32 } else { ax } } else { ax - nw };
        let t = if c.1 >= 0.5 { if c.1 == 0.5 { from[1] as f32 } else { ay } } else { ay - nh };
        [l.round() as i32, t.round() as i32, (l + nw).round() as i32, (t + nh).round() as i32]
    };
    let grab_at = |r: [i32; 4], c: (f32, f32)| (r[0] as f32 + (r[2] - r[0]) as f32 * c.0, r[1] as f32 + (r[3] - r[1]) as f32 * c.1);
    let title_bar = |r: [i32; 4]| (r[0] as f32 + (r[2] - r[0]) as f32 * 0.42, r[1] as f32 + 16.0);
    let buttons = |r: [i32; 4], which: f32| (r[2] as f32 - 23.0 - 46.0 * which, r[1] as f32 + 16.0);
    let half = |side: &str| -> [i32; 4] {
        match side {
            "left" => [wa[0], wa[1], wa[0] + (ww / 2.0) as i32, wa[3]],
            "right" => [wa[0] + (ww / 2.0) as i32, wa[1], wa[2], wa[3]],
            "top" => [wa[0], wa[1], wa[2], wa[1] + (wh / 2.0) as i32],
            _ => [wa[0], wa[1] + (wh / 2.0) as i32, wa[2], wa[3]],
        }
    };
    let glide_to = |to: [i32; 4]| {
        let h2 = w.hwnd;
        std::thread::spawn(move || glide(hwnd(h2), from, to, LEAD, GLIDE));
    };
    match action.as_str() {
        "resize" | "scale" => {
            let c = corner(a["corner"].as_str().unwrap_or("bottom_right"));
            let (nw, nh) = if action == "scale" {
                let k = a["factor"].as_f64().unwrap_or(1.2).clamp(0.2, 5.0) as f32;
                (fw * k, fh * k)
            } else {
                (frac("width").map(|f| f * ww).unwrap_or(fw), frac("height").map(|f| f * wh).unwrap_or(fh))
            };
            let (nw, nh) = (nw.clamp(160.0, ww), nh.clamp(100.0, wh));
            let mut to = size_from(c, nw, nh);
            // keep it on the screen
            let dx = (wa[0] - to[0]).max(0) - (to[2] - wa[2]).max(0);
            let dy = (wa[1] - to[1]).max(0) - (to[3] - wa[3]).max(0);
            to = [to[0] + dx, to[1] + dy, to[2] + dx, to[3] + dy];
            glide_to(to);
            let show = Show { grab: grab_at(from, c), release: grab_at(to, c), from, to, kind: "resize", secs: GLIDE };
            Ok((format!("Resized \u{201C}{name}\u{201D} to {}\u{d7}{}.", to[2] - to[0], to[3] - to[1]), Some(show)))
        }
        "move" | "center" | "bounds" => {
            let to = match action.as_str() {
                "center" => {
                    let (l, t) = (wa[0] + ((ww - fw) / 2.0) as i32, wa[1] + ((wh - fh) / 2.0) as i32);
                    [l, t, l + fw as i32, t + fh as i32]
                }
                "bounds" => {
                    let l = wa[0] + px(frac("x").unwrap_or((from[0] - wa[0]) as f32 / ww), ww);
                    let t = wa[1] + px(frac("y").unwrap_or((from[1] - wa[1]) as f32 / wh), wh);
                    let nw = frac("width").map(|f| px(f, ww)).unwrap_or(fw as i32).max(160);
                    let nh = frac("height").map(|f| px(f, wh)).unwrap_or(fh as i32).max(100);
                    [l, t, l + nw, t + nh]
                }
                _ => {
                    let l = wa[0] + px(frac("x").unwrap_or((from[0] - wa[0]) as f32 / ww), ww);
                    let t = wa[1] + px(frac("y").unwrap_or((from[1] - wa[1]) as f32 / wh), wh);
                    [l, t, l + fw as i32, t + fh as i32]
                }
            };
            glide_to(to);
            let kind = if action == "bounds" && ((to[2] - to[0]) as f32 - fw).abs() > 2.0 { "resize" } else { "move" };
            let (g, r) = if kind == "resize" { (grab_at(from, (1.0, 1.0)), grab_at(to, (1.0, 1.0))) } else { (title_bar(from), title_bar(to)) };
            let show = Show { grab: g, release: r, from, to, kind, secs: GLIDE };
            Ok((format!("Moved \u{201C}{name}\u{201D} to {},{} ({}\u{d7}{}).", to[0], to[1], to[2] - to[0], to[3] - to[1]), Some(show)))
        }
        "snap_left" | "snap_right" | "snap_top" | "snap_bottom" => {
            let side = action.trim_start_matches("snap_");
            let to = half(side);
            glide_to(to);
            let show = Show { grab: title_bar(from), release: title_bar(to), from, to, kind: "move", secs: GLIDE };
            Ok((format!("Snapped \u{201C}{name}\u{201D} to the {side} half of the screen."), Some(show)))
        }
        "maximize" => {
            let h2 = w.hwnd;
            let to = wa;
            std::thread::spawn(move || {
                glide(hwnd(h2), from, to, LEAD, GLIDE * 0.8);
                real_pixels();
                unsafe {
                    let _ = ShowWindow(hwnd(h2), SW_MAXIMIZE);
                }
            });
            let b = buttons(from, 1.0);
            Ok((format!("Maximized \u{201C}{name}\u{201D}."), Some(Show { grab: b, release: b, from, to, kind: "button", secs: GLIDE * 0.8 })))
        }
        "minimize" => {
            let h2 = w.hwnd;
            std::thread::spawn(move || {
                real_pixels();
                std::thread::sleep(Duration::from_secs_f32(LEAD));
                unsafe {
                    let _ = ShowWindow(hwnd(h2), SW_MINIMIZE);
                }
            });
            let b = buttons(from, 2.0);
            let cx = (wa[0] + wa[2]) / 2;
            let to = [cx - 60, wa[3] - 10, cx + 60, wa[3]];
            Ok((format!("Minimized \u{201C}{name}\u{201D}."), Some(Show { grab: b, release: b, from, to, kind: "button", secs: 0.45 })))
        }
        "restore" => {
            unsafe {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let to = frame_of(h);
            Ok((format!("Restored \u{201C}{name}\u{201D}."), Some(Show { grab: title_bar(to), release: title_bar(to), from: to, to, kind: "button", secs: 0.4 })))
        }
        "front" | "focus" => {
            bring_front(h);
            let f = frame_of(h);
            Ok((format!("Brought \u{201C}{name}\u{201D} to the front."), Some(Show { grab: title_bar(f), release: title_bar(f), from: f, to: f, kind: "button", secs: 0.4 })))
        }
        "topmost" | "not_topmost" => {
            let on = action == "topmost";
            unsafe {
                let _ = SetWindowPos(h, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            Ok((format!("\u{201C}{name}\u{201D} {} on top of other windows.", if on { "now stays" } else { "no longer stays" }), None))
        }
        "" => Err("Say which action: move, resize, scale, bounds, center, snap_left, snap_right, snap_top, snap_bottom, maximize, minimize, restore, front, topmost or not_topmost.".into()),
        other => Err(format!("Unknown window action \u{201C}{other}\u{201D}.")),
    }
}

/// The open windows for Claude, with their place as fractions of their screen's usable area.
pub fn list_json() -> Value {
    let fg = unsafe { GetForegroundWindow() }.0 as isize;
    let rows: Vec<Value> = list()
        .into_iter()
        .take(30)
        .map(|w| {
            json!({
                "title": w.title,
                "app": w.process,
                "in_front": w.hwnd == fg,
                "state": if w.minimized { "minimized" } else if w.maximized { "maximized" } else { "normal" },
                "bounds_px": {"x": w.frame[0], "y": w.frame[1], "width": w.frame[2] - w.frame[0], "height": w.frame[3] - w.frame[1]},
            })
        })
        .collect();
    json!({"windows": rows})
}

#[cfg(test)]
mod tests {
    #[test]
    fn corners() {
        assert_eq!(super::corner("top_left"), (0.0, 0.0));
        assert_eq!(super::corner(""), (1.0, 1.0));
        assert_eq!(super::lerp([0, 0, 100, 100], [100, 100, 300, 300], 0.5), [50, 50, 200, 200]);
    }

    #[test]
    fn lists_windows() {
        // whatever is open: each has a title and a sensible frame
        for w in super::list() {
            assert!(!w.title.is_empty());
            assert!(w.frame[2] >= w.frame[0] && w.frame[3] >= w.frame[1]);
        }
    }
}
