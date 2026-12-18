//! Zahra and the Studio. Zahra is off unless the person turns her on with the Zahra button in the
//! sidebar: then she opens as her own app (the installed Zahra, else this exe with `--deskdive`),
//! connected to this Studio's engine. Turned off, or when the Studio closes, she closes. Started on
//! her own (her shortcut), Zahra works alone as always and the Studio leaves her be.

use std::process::Child;
use std::sync::Mutex;

/// Where Zahra is, as the sidebar button shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not running for the Studio (the default).
    Off,
    /// Opening.
    Starting,
    /// Running for the Studio.
    On,
    /// Open on her own (started from her shortcut), not by the Studio.
    Alone,
}

/// The Zahra this Studio opened, if any.
static CHILD: Mutex<Option<Child>> = Mutex::new(None);

/// Her window is up (one orb at a time, titled "Zahra").
fn window_up() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        FindWindowW(None, windows::core::w!("Zahra")).is_ok_and(|h| !h.is_invalid())
    }
    #[cfg(not(windows))]
    false
}

/// Zahra's state for the sidebar button (cheap: called every frame).
pub fn state() -> State {
    let mut child = CHILD.lock().unwrap();
    if let Some(c) = child.as_mut() {
        match c.try_wait() {
            Ok(None) => return if window_up() { State::On } else { State::Starting },
            _ => *child = None,
        }
    }
    if window_up() { State::Alone } else { State::Off }
}

/// The Zahra app to open: this Studio's own copy of her (same build, so Studio mode always
/// matches), else the installed Zahra.
fn zahra_exe() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok().filter(|p| p.is_file()).or_else(|| {
        std::env::var_os("LOCALAPPDATA")
            .map(|d| std::path::PathBuf::from(d).join("Programs").join("Zahra").join("AlsamiStudio.exe"))
            .filter(|p| p.is_file())
    })
}

/// Turn Zahra on or off for this Studio. Returns a short message for a toast.
pub fn toggle(port: u16) -> Result<String, String> {
    match state() {
        State::Off => {
            let exe = zahra_exe().ok_or("Zahra's app was not found.")?;
            let child = std::process::Command::new(&exe)
                .arg("--deskdive")
                .env("CODE_STUDIO_PORT", port.to_string())
                .env("ZAHRA_STUDIO_PID", std::process::id().to_string())
                .spawn()
                .map_err(|e| format!("Zahra did not open: {e}"))?;
            *CHILD.lock().unwrap() = Some(child);
            Ok("Zahra is on".into())
        }
        State::Starting | State::On => {
            let child = CHILD.lock().unwrap().take();
            close_window();
            // her own close stops her microphone and speech server; if she hangs, end her and her helpers
            if let Some(mut c) = child {
                std::thread::spawn(move || {
                    for _ in 0..30 {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        if matches!(c.try_wait(), Ok(Some(_))) {
                            return;
                        }
                    }
                    let mut kill = std::process::Command::new("taskkill");
                    kill.args(["/T", "/F", "/PID", &c.id().to_string()]);
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        kill.creation_flags(0x0800_0000);
                    }
                    let _ = kill.status();
                    let _ = c.wait();
                });
            }
            Ok("Zahra is off".into())
        }
        State::Alone => Err("Zahra is already open on her own. Close her from her tray icon, then turn her on here.".into()),
    }
}

/// Close the Studio's Zahra when the Studio itself closes.
pub fn on_exit() {
    if CHILD.lock().unwrap().is_some() {
        close_window();
    }
}


fn close_window() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
        if let Ok(h) = FindWindowW(None, windows::core::w!("Zahra")) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}
