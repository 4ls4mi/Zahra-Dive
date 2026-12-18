//! Telling you when something needs you: a short sound (the old Studio's own sounds) when a reply is
//! ready, a permission is waiting or a task failed, and the taskbar button flashing while the
//! window is not in front. Settings: `sounds` and `notify` (both on unless turned off).
use std::sync::atomic::{AtomicIsize, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cue {
    /// a reply is ready
    Done,
    /// a permission or a question waits for you
    Needs,
    /// a task failed
    Error,
    /// background helpers finished
    Agents,
}

static DONE: &[u8] = include_bytes!("../assets/sounds/done.wav");
static ERROR: &[u8] = include_bytes!("../assets/sounds/error.wav");
static NEEDS: &[u8] = include_bytes!("../assets/sounds/permission.wav");
static AGENTS: &[u8] = include_bytes!("../assets/sounds/agent-done.wav");

/// The Studio window's handle, set each frame.
static HWND_MAIN: AtomicIsize = AtomicIsize::new(0);

pub fn set_window(h: Option<isize>) {
    if let Some(h) = h {
        HWND_MAIN.store(h, Ordering::Relaxed);
    }
}

/// Where the mouse is inside the Studio window, in physical pixels. egui gets no position while
/// files are dragged in from Explorer, so drops ask Windows directly.
pub fn cursor_in_window() -> Option<(f32, f32)> {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let h = HWND_MAIN.load(Ordering::Relaxed);
    if h == 0 {
        return None;
    }
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p).ok()?;
        if !ScreenToClient(HWND(h as *mut _), &mut p).as_bool() {
            return None;
        }
    }
    Some((p.x as f32, p.y as f32))
}

/// Play the cue's sound (never blocks) and, when the window is not in front, flash its taskbar
/// button until you come back.
pub fn cue(c: Cue, sounds: bool, flash: bool, focused: bool) {
    if sounds && std::env::var_os("STUDIO_NO_SOUND").is_none() {
        let wav = match c {
            Cue::Done => DONE,
            Cue::Needs => NEEDS,
            Cue::Error => ERROR,
            Cue::Agents => AGENTS,
        };
        play(wav);
    }
    if flash && !focused {
        flash_taskbar();
    }
}

#[cfg(windows)]
fn play(wav: &'static [u8]) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    use windows::core::PCWSTR;
    // SND_MEMORY reads the bytes in place; they are 'static, so they outlive the async play
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(not(windows))]
fn play(_wav: &'static [u8]) {}

#[cfg(windows)]
fn flash_taskbar() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx};
    let h = HWND_MAIN.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let info = FLASHWINFO { cbSize: std::mem::size_of::<FLASHWINFO>() as u32, hwnd: HWND(h as *mut _), dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 3, dwTimeout: 0 };
    unsafe {
        let _ = FlashWindowEx(&info);
    }
}

#[cfg(not(windows))]
fn flash_taskbar() {}

/// The count on the Studio's taskbar button: a red badge with the number of new messages and
/// questions waiting (0 takes it away). Set again only when the number changes.
#[cfg(windows)]
pub fn set_badge(n: usize) {
    use std::sync::atomic::AtomicUsize;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
    use windows::core::PCWSTR;
    static SHOWN: AtomicUsize = AtomicUsize::new(usize::MAX);
    let h = HWND_MAIN.load(Ordering::Relaxed);
    if h == 0 || SHOWN.load(Ordering::Relaxed) == n {
        return;
    }
    SHOWN.store(n, Ordering::Relaxed);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(bar) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) else { return };
        let _ = bar.HrInit();
        if n == 0 {
            let _ = bar.SetOverlayIcon(HWND(h as *mut _), HICON::default(), PCWSTR::null());
            return;
        }
        let Some(icon) = badge_icon(n) else { return };
        let label: Vec<u16> = format!("{n} new\0").encode_utf16().collect();
        let _ = bar.SetOverlayIcon(HWND(h as *mut _), icon, PCWSTR(label.as_ptr()));
        let _ = DestroyIcon(icon);
    }
}

#[cfg(not(windows))]
pub fn set_badge(_n: usize) {}

/// A 32 x 32 badge: a red disc with a white edge and the number (9+ past nine).
#[cfg(windows)]
fn badge_icon(n: usize) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use resvg::usvg::{self, TreeParsing, TreeTextToPath};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};
    static FONTS: std::sync::OnceLock<usvg::fontdb::Database> = std::sync::OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        for f in ["segoeuib.ttf", "seguisb.ttf", "arialbd.ttf"] {
            let _ = db.load_font_file(format!("{win}\\Fonts\\{f}"));
        }
        db
    });
    let text = if n > 9 { "9+".to_string() } else { n.to_string() };
    let size = if n > 9 { 15 } else { 19 };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="15" fill="#EF4444" stroke="#FFFFFF" stroke-width="2"/><text x="16" y="{y}" font-family="Segoe UI, Arial" font-weight="bold" font-size="{size}" fill="#FFFFFF" text-anchor="middle">{text}</text></svg>"##,
        y = if n > 9 { 21.5 } else { 23.0 }
    );
    let mut tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    tree.convert_text(fonts);
    let mut pix = resvg::tiny_skia::Pixmap::new(32, 32)?;
    resvg::Tree::from_usvg(&tree).render(resvg::tiny_skia::Transform::identity(), &mut pix.as_mut());
    // straight (not premultiplied) BGRA, top row first
    let mut bgra = Vec::with_capacity(32 * 32 * 4);
    for p in pix.pixels() {
        let c = p.demultiply();
        bgra.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let mask = vec![0u8; 32 * 32 / 8];
    unsafe {
        let color = CreateBitmap(32, 32, 1, 32, Some(bgra.as_ptr() as *const _));
        let mono = CreateBitmap(32, 32, 1, 1, Some(mask.as_ptr() as *const _));
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mono, hbmColor: color };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mono.into());
        icon
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sounds_are_wave_files() {
        for w in [super::DONE, super::ERROR, super::NEEDS, super::AGENTS] {
            assert_eq!(&w[0..4], b"RIFF");
            assert_eq!(&w[8..12], b"WAVE");
        }
    }
}
