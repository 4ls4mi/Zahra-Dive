//! Keeps the owner's cursor free.
//!
//! The owner's mouse got "stuck between invisible borders" while the AI worked. Windows confines a cursor
//! with ClipCursor (a browser page's pointer lock does this, among others), and a window that holds the mouse
//! capture keeps every move and click for itself. Twice a second this watcher checks both:
//! - a confinement by a program the Studio started (its browsers, Node scripts and tools, all under the
//!   Studio folder) is released at once;
//! - a fence that keeps the cursor off the taskbar (exactly the work area) for over 2 s with no mouse
//!   button down is released too, whoever set it: the owner's cursor got stuck that way again and again
//!   with every kind of window in front. A window move or resize (button held) keeps its fence;
//! - any other confinement, and a mouse capture held with no button down, is only written to
//!   `app-data\cursor-watch.log` with the program and window, so the real cause can be named. Games and
//!   other programs the owner runs keep their own cursor rules.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PWSTR;

pub fn start(root: PathBuf) {
    let _ = std::thread::Builder::new().name("cursor-watch".into()).spawn(move || watch(root));
}

fn watch(root: PathBuf) {
    let log = root.join("app-data").join("cursor-watch.log");
    let mut last_clip: Option<String> = None;
    let mut capture_since: Option<(isize, Instant)> = None;
    let mut capture_logged = 0isize;
    let mut fenced_since: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        // 1. A confined cursor.
        match clipped() {
            Some(r) => {
                let (pid, exe, title) = owner(unsafe { GetForegroundWindow() });
                let fence = is_work_area(&r) && !button_down();
                let stale = fence && fenced_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2);
                if !fence { fenced_since = None; }
                let ours = studio_owned(&exe, &root) || stale;
                let key = format!("{pid}|{}x{}", r.right - r.left, r.bottom - r.top);
                if ours {
                    let _ = unsafe { ClipCursor(None) };
                }
                if last_clip.as_deref() != Some(key.as_str()) || ours {
                    write(&log, &format!("{} the cursor confined to {},{} {}x{} while \"{}\" ({}, pid {pid}) was in front",
                        if ours { "RELEASED:" } else { "seen:" }, r.left, r.top, r.right - r.left, r.bottom - r.top, title, exe.display()));
                    last_clip = Some(key);
                }
            }
            None => { last_clip = None; fenced_since = None; }
        }
        // 2. A mouse capture that outlives every pressed button (a window keeping all mouse input).
        let held = held_capture();
        match (held, capture_since) {
            (Some(h), Some((was, since))) if h == was => {
                if since.elapsed() > Duration::from_secs(3) && capture_logged != h {
                    let (pid, exe, title) = owner(HWND(h as *mut _));
                    write(&log, &format!("seen: \"{title}\" ({}, pid {pid}) held the mouse capture for 3 s with no button down", exe.display()));
                    capture_logged = h;
                }
            }
            (Some(h), _) => capture_since = Some((h, Instant::now())),
            (None, _) => {
                capture_since = None;
                capture_logged = 0;
            }
        }
    }
}

/// The cursor's confinement, when it is smaller than the whole (virtual) screen.
fn clipped() -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetClipCursor(&mut r).ok()? };
    let screen = unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT { left: x, top: y, right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN), bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN) }
    };
    is_confined(&r, &screen).then_some(r)
}

fn is_confined(clip: &RECT, screen: &RECT) -> bool {
    clip.left > screen.left || clip.top > screen.top || clip.right < screen.right || clip.bottom < screen.bottom
}

/// The window holding the mouse capture in the front thread while no mouse button is down (menus, moves and
/// resizes are left out: they hold the capture on purpose).
fn held_capture() -> Option<isize> {
    unsafe {
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, None);
        let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(tid, &mut info).ok()?;
        if info.hwndCapture.0.is_null() || info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0 | GUI_INMOVESIZE.0 | GUI_SYSTEMMENUMODE.0) != 0 {
            return None;
        }
        (!button_down()).then_some(info.hwndCapture.0 as isize)
    }
}

fn button_down() -> bool {
    [0x01, 0x02, 0x04, 0x05, 0x06].iter().any(|&vk| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0)
}

/// The clip is exactly the work area of the monitor it sits on (the screen without the taskbar).
fn is_work_area(r: &RECT) -> bool {
    unsafe {
        let m = windows::Win32::Graphics::Gdi::MonitorFromRect(r, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST);
        let mut info = windows::Win32::Graphics::Gdi::MONITORINFO { cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32, ..Default::default() };
        windows::Win32::Graphics::Gdi::GetMonitorInfoW(m, &mut info).as_bool()
            && info.rcWork != info.rcMonitor
            && (r.left, r.top, r.right, r.bottom) == (info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom)
    }
}

fn owner(h: HWND) -> (u32, PathBuf, String) {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let mut title = [0u16; 256];
        let n = GetWindowTextW(h, &mut title).max(0) as usize;
        let mut exe = PathBuf::new();
        if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                exe = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
            }
            let _ = CloseHandle(p);
        }
        (pid, exe, String::from_utf16_lossy(&title[..n]))
    }
}

/// A program inside the Studio folder (its Chromium, Node, tools), but not the Studio window itself.
fn studio_owned(exe: &Path, root: &Path) -> bool {
    let (e, r) = (exe.to_string_lossy().to_lowercase().replace('/', "\\"), root.to_string_lossy().to_lowercase().replace('/', "\\"));
    !r.is_empty() && e.starts_with(&format!("{}\\", r.trim_end_matches('\\'))) && !e.ends_with("\\alsamistudio.exe")
}

fn write(log: &Path, line: &str) {
    use std::io::Write;
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(f, "{stamp} {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confinement_is_anything_smaller_than_the_screen() {
        let screen = RECT { left: -1920, top: 0, right: 2293, bottom: 1080 };
        assert!(!is_confined(&screen, &screen));
        assert!(is_confined(&RECT { left: 100, top: 100, right: 900, bottom: 700 }, &screen));
        assert!(is_confined(&RECT { left: 0, top: 0, right: 2293, bottom: 1080 }, &screen)); // one monitor only
    }

    #[test]
    fn only_programs_inside_the_studio_folder_are_released() {
        let root = Path::new(r"D:\ai for images-videos-and sounds\Apps\Draum-Qwen");
        assert!(studio_owned(Path::new(r"D:\ai for images-videos-and sounds\Apps\Draum-Qwen\tools\playwright\chromium-1255\chrome-win\chrome.exe"), root));
        assert!(studio_owned(Path::new(r"d:/AI for images-videos-and sounds/apps/draum-qwen/tools/node-v26.15.0-win-x64/node.exe"), root));
        assert!(!studio_owned(Path::new(r"D:\ai for images-videos-and sounds\Apps\Draum-Qwen\app\rust\dist\AlsamiStudio.exe"), root));
        assert!(!studio_owned(Path::new(r"C:\Program Files\Google\Chrome\Application\chrome.exe"), root));
        assert!(!studio_owned(Path::new(r"D:\ai for images-videos-and sounds\Apps\Draum-Qwen-other\game.exe"), root));
        assert!(!studio_owned(Path::new(""), Path::new("")));
    }
}
