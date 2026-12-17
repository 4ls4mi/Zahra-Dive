//! DeskDive's desktop actions done in the background, so your own mouse pointer never moves.
//!
//! Claude's `desktop_act` calls reach the orb's helper first. Clicks, moves, drags, scrolls,
//! typing and single keys are carried out with the Studio's `vinput` tool (UI Automation,
//! control messages or messages posted to the window under the point), which never moves the
//! real cursor and never takes focus. The orb's own cursor shows where each action lands.
//! What vinput cannot do (opening apps and links, key combos such as Ctrl+S) still goes to
//! DeskDive; if an app ignores background input, Claude is told so and asked to check with you
//! before the real mouse is used.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The window the last background action went to: typing and keys go there too.
static LAST: Mutex<isize> = Mutex::new(0);

/// `tools\bin\vinput.ps1` in the Studio checkout this program runs from.
fn vinput() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().map(|d| d.join("tools").join("bin").join("vinput.ps1")).find(|p| p.is_file())
}

/// The kill switch file vinput checks before every step.
fn stop_file() -> Option<PathBuf> {
    let v = vinput()?;
    Some(v.parent()?.parent()?.parent()?.join("app-data").join("vinput.stop"))
}

/// Stop or allow background actions (the orb's stop and the next turn).
pub fn set_stopped(stop: bool) {
    if let Some(f) = stop_file() {
        if stop {
            // long enough to halt what is running; the Studio's other tools use vinput too
            let _ = std::fs::write(&f, "stopped by the orb");
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(3));
                let _ = std::fs::remove_file(f);
            });
        } else {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// The top-level window under a screen point, and the point in its client pixels.
fn window_at(x: i32, y: i32) -> Option<(isize, i32, i32)> {
    unsafe {
        let h = WindowFromPoint(POINT { x, y });
        if h.0.is_null() {
            return None;
        }
        let top = GetAncestor(h, GA_ROOT);
        let top = if top.0.is_null() { h } else { top };
        let mut p = POINT { x, y };
        let _ = ScreenToClient(top, &mut p);
        Some((top.0 as isize, p.x, p.y))
    }
}

fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// Run vinput; (exit code, its JSON line or message).
fn run(args: &[String]) -> (i32, String) {
    let Some(v) = vinput() else { return (127, "vinput is missing from this Studio checkout".into()) };
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(v).args(args);
    crate::voice::no_window(&mut c);
    match c.output() {
        Ok(o) => {
            let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            (o.status.code().unwrap_or(-1), if out.is_empty() { err } else { out })
        }
        Err(e) => (127, e.to_string()),
    }
}

/// Run vinput for the orb's own instant commands.
pub fn vinput_run(args: &[String]) -> Result<(), String> {
    match run(args) {
        (0, _) => Ok(()),
        (3, _) => Err("that app ignores background input".into()),
        (5, _) => Err("stopped".into()),
        (c, out) => Err(format!("background input failed ({c}): {}", out.chars().take(160).collect::<String>())),
    }
}

fn title(h: isize) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(HWND(h as *mut _), &mut buf) };
    let t = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    if t.is_empty() { "this window".into() } else { t.chars().take(60).collect() }
}

/// The name of the control under a screen point (UI Automation), to see what a click would hit.
fn name_at(x: i32, y: i32) -> Option<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Accessibility::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let el = ui.ElementFromPoint(POINT { x, y }).ok()?;
        let name = el.CurrentName().ok()?.to_string();
        let name = name.trim().to_string();
        (!name.is_empty()).then(|| name.chars().take(60).collect())
    }
}

/// Buttons whose click cannot be taken back: sending, deleting, paying, signing out.
fn is_risky(name: &str) -> bool {
    regex::Regex::new(r"(?i)\b(send|delete|remove|erase|discard|pay|buy|purchase|order|checkout|check out|submit|post|publish|confirm|transfer|uninstall|format|sign out|log out|empty trash|move to trash|permanently)\b|إرسال|ارسال|ارسل|حذف|احذف|امسح|مسح|دفع|ادفع|شراء|اشتري|تأكيد|نشر|تحويل")
        .expect("regex")
        .is_match(name)
}

fn is_risky_keys(chord: &[&str]) -> bool {
    let has = |k: &str| chord.contains(&k);
    (has("alt") && has("f4")) || (has("shift") && has("delete")) || (has("ctrl") && has("w")) || (has("ctrl") && has("enter"))
}

/// Ask you, in a normal Windows dialog that stays until you answer (moving the mouse does not
/// close it). True = allowed.
/// Where permission questions go: Zahra's bubble shows them as its own card.
/// (title, question, reply channel); the context wakes the bubble up.
pub type Ask = (String, String, std::sync::mpsc::Sender<bool>);
pub static ASK: Mutex<Option<(std::sync::mpsc::Sender<Ask>, eframe::egui::Context)>> = Mutex::new(None);

fn confirm(what: &str, short_name: &str) -> bool {
    // Zahra's own card next to the bubble; it waits up to 2 minutes, then counts as "no"
    let asked = ASK.lock().unwrap().clone();
    if let Some((tx, ctx)) = asked {
        let (rtx, rrx) = std::sync::mpsc::channel();
        let title = format!("Allow \u{201C}{}\u{201D}?", short_name.chars().take(30).collect::<String>());
        if tx.send((title, format!("{what}\nThis may not be undoable."), rtx)).is_ok() {
            ctx.request_repaint();
            return rrx.recv_timeout(std::time::Duration::from_secs(120)).unwrap_or(false);
        }
    }
    confirm_box(what, short_name)
}

fn confirm_box(what: &str, short_name: &str) -> bool {
    use windows::core::HSTRING;
    let body = format!("{what}\n\nThis may not be undoable. Allow it?");
    let title = format!("Zahra: allow \u{201C}{}\u{201D}?", short_name.chars().take(30).collect::<String>());
    let r = unsafe { MessageBoxW(None, &HSTRING::from(body), &HSTRING::from(title), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND | MB_DEFBUTTON2) };
    r == IDYES
}

/// open_url, launch_app, focus_window, clipboard_paste, done by Windows itself.
fn semantic(sem: &Value) -> Option<Value> {
    let intent = sem["intent"].as_str()?;
    let target = sem["target"].as_str().unwrap_or("").trim().to_string();
    let open = |what: &str| -> Value {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::core::HSTRING;
        let r = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
        if r.0 as isize > 32 { text(&format!("Opened {what}."), false) } else { text(&format!("Windows could not open {what}. Try the app's exact name or its .exe."), true) }
    };
    Some(match intent {
        "open_url" => open(&if target.contains("://") { target } else { format!("https://{target}") }),
        "launch_app" => {
            let exe = crate::quick::parse(&format!("open {target}")).and_then(|q| match q {
                crate::quick::Quick::Launch(e) | crate::quick::Quick::OpenUrl(e) => Some(e),
                _ => None,
            });
            open(&exe.unwrap_or(target))
        }
        "focus_window" => {
            let want = target.to_lowercase();
            let mut found: Option<isize> = None;
            unsafe {
                let mut h = GetTopWindow(None).unwrap_or_default();
                while !h.0.is_null() {
                    if IsWindowVisible(h).as_bool() && title(h.0 as isize).to_lowercase().contains(&want) {
                        found = Some(h.0 as isize);
                        break;
                    }
                    h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
                }
            }
            match found {
                Some(h) => {
                    unsafe {
                        let _ = ShowWindow(HWND(h as *mut _), SW_RESTORE);
                        let _ = SetForegroundWindow(HWND(h as *mut _));
                    }
                    *LAST.lock().unwrap() = h;
                    text(&format!("Switched to \u{201C}{}\u{201D}.", title(h)), false)
                }
                None => text(&format!("No open window matches \u{201C}{target}\u{201D}."), true),
            }
        }
        "clipboard_paste" => {
            if set_clipboard(&target) {
                let h = *LAST.lock().unwrap();
                let h = if h != 0 { h } else { foreground() };
                match run(&["keys".into(), "-w".into(), format!("hwnd:{h}"), "^v".into()]) {
                    (0, _) => text("Pasted.", false),
                    _ => match crate::quick::press_keys(&["ctrl", "v"]) {
                        Ok(()) => text("Pasted (keyboard).", false),
                        Err(e) => text(&format!("Could not paste: {e}"), true),
                    },
                }
            } else {
                text("Could not put the text on the clipboard.", true)
            }
        }
        _ => return None,
    })
}

fn set_clipboard(t: &str) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    let wide: Vec<u16> = t.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else {
            let _ = CloseClipboard();
            return false;
        };
        let p = GlobalLock(mem) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(mem);
        }
        let ok = SetClipboardData(13, Some(HANDLE(mem.0))).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

fn text(t: &str, error: bool) -> Value {
    json!({"content": [{"type": "text", "text": t}], "isError": error})
}

/// Key names DeskDive uses → vinput's.
fn key_name(k: &str) -> String {
    match k.to_ascii_lowercase().as_str() {
        "return" | "enter" => "ENTER".into(),
        "escape" | "esc" => "ESC".into(),
        "tab" => "TAB".into(),
        "space" => "SPACE".into(),
        "backspace" | "back" => "BACK".into(),
        "delete" | "del" => "DELETE".into(),
        "up" | "arrowup" => "UP".into(),
        "down" | "arrowdown" => "DOWN".into(),
        "left" | "arrowleft" => "LEFT".into(),
        "right" | "arrowright" => "RIGHT".into(),
        "home" => "HOME".into(),
        "end" => "END".into(),
        "pageup" => "PGUP".into(),
        "pagedown" => "PGDN".into(),
        o => o.to_uppercase(),
    }
}

/// Do a `desktop_act` in the background. None: leave it to DeskDive (it does not move the mouse
/// for those: opening apps or links, waiting, labels, key combos).
pub fn act(args: &Value) -> Option<Value> {
    vinput()?;
    // native shortcuts: open a link or app, switch window, paste
    if let Some(sem) = args.pointer("/update/semantic_action") {
        return semantic(sem);
    }
    let a = args.get("action").and_then(Value::as_object)?;
    let (kind, v) = a.iter().next()?;
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN) as f64, GetSystemMetrics(SM_CYSCREEN) as f64) };
    let at = |t: &Value| -> Option<(i32, i32)> {
        let p = t.get("point")?;
        Some(((p["x"].as_f64()? * sw) as i32, (p["y"].as_f64()? * sh) as i32))
    };
    let last = || {
        let l = *LAST.lock().unwrap();
        if l != 0 && unsafe { IsWindow(Some(HWND(l as *mut _))).as_bool() } { l } else { foreground() }
    };
    let remember = |h: isize| *LAST.lock().unwrap() = h;
    let mut cmd: Vec<String> = Vec::new();
    match kind.as_str() {
        "click" | "move" | "scroll" => {
            let target = &v["target"];
            if let Some((x, y)) = at(target) {
                let (h, cx, cy) = window_at(x, y)?;
                remember(h);
                let verb = match kind.as_str() {
                    "move" => "move",
                    "scroll" => "scroll",
                    _ if v["count"].as_u64() == Some(2) => "dblclick",
                    _ if v["button"].as_str() == Some("right") => "rclick",
                    _ => "click",
                };
                if kind == "click"
                    && let Some(name) = name_at(x, y).filter(|n| is_risky(n))
                    && !confirm(&format!("Zahra wants to click \u{201C}{name}\u{201D} in \u{201C}{}\u{201D}.", title(h)), &name)
                {
                    return Some(text("The user refused this. Do not try it another way; ask them what to do.", true));
                }
                cmd = vec![verb.into(), "-w".into(), format!("hwnd:{h}"), cx.to_string(), cy.to_string()];
                if kind == "scroll" {
                    let d = v["delta"].as_i64().unwrap_or(-3);
                    cmd.push(if d < 0 { "down".into() } else { "up".into() });
                    cmd.push(d.unsigned_abs().clamp(1, 20).to_string());
                }
            } else if let Some(q) = target["query"].as_str() {
                if kind != "click" {
                    return None;
                }
                let h = last();
                if is_risky(q) && !confirm(&format!("Zahra wants to click \u{201C}{q}\u{201D} in \u{201C}{}\u{201D}.", title(h)), q) {
                    return Some(text("The user refused this. Do not try it another way; ask them what to do.", true));
                }
                cmd = vec!["click".into(), "-w".into(), format!("hwnd:{h}"), "--name".into(), q.into()];
            } else {
                return None;
            }
        }
        "drag" => {
            let (x1, y1) = at(&v["from"])?;
            let (x2, y2) = at(&v["to"])?;
            let (h, a1, b1) = window_at(x1, y1)?;
            let mut p = POINT { x: x2, y: y2 };
            unsafe {
                let _ = ScreenToClient(HWND(h as *mut _), &mut p);
            }
            remember(h);
            cmd = vec!["drag".into(), "-w".into(), format!("hwnd:{h}"), a1.to_string(), b1.to_string(), p.x.to_string(), p.y.to_string()];
        }
        "text" => {
            let t = v.as_str()?;
            cmd = vec!["type".into(), "-w".into(), format!("hwnd:{}", last()), t.into()];
        }
        "key" => {
            let chord: Vec<String> = v["chord"].as_array()?.iter().filter_map(Value::as_str).map(|k| k.to_lowercase()).collect();
            if chord.len() != 1 {
                // a shortcut: pressed for the app in front (keyboard only, the mouse stays yours)
                let ch: Vec<&str> = chord.iter().map(|k| match k.as_str() {
                    "control" => "ctrl",
                    "return" => "enter",
                    "escape" => "esc",
                    "meta" | "super" | "cmd" => "win",
                    "pageup" => "pageup",
                    o => o,
                }).collect();
                if is_risky_keys(&ch) && !confirm(&format!("Zahra wants to press {} in \u{201C}{}\u{201D}.", ch.join("+"), title(last())), &ch.join("+")) {
                    return Some(text("The user refused this. Do not try it another way; ask them what to do.", true));
                }
                return Some(match crate::quick::press_keys(&ch) {
                    Ok(()) => text("Pressed (keyboard only).", false),
                    Err(e) => text(&format!("Could not press the keys: {e}"), true),
                });
            }
            cmd = vec!["key".into(), "-w".into(), format!("hwnd:{}", last()), key_name(&chord[0])];
        }
        _ => return None,
    }
    let (code, out) = run(&cmd);
    Some(match code {
        0 => text(&format!("Done in the background (the user's mouse was not used): {out}"), false),
        3 => text(
            &format!("This app ignored background input ({out}). Do not retry blindly; tell the user, and ask before using their real mouse. Keyboard shortcuts or opening things with semantic_action may still work."),
            true,
        ),
        4 => text(&format!("Nothing with that name was found in the window: {out}. Look at the screen and click a point instead."), true),
        5 => text("Stopped: the user stopped the orb.", true),
        6 => text("Refused: that is a password or sensitive field. Ask the user to type it themselves.", true),
        _ => text(&format!("Background input failed ({code}): {out}"), true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `BG_X`/`BG_Y` = a screen point inside a test window: click there, type, and check the real
    /// pointer never moved. `cargo test bg_click_types -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bg_click_types() {
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN) as f64, GetSystemMetrics(SM_CYSCREEN) as f64) };
        let x: f64 = std::env::var("BG_X").unwrap().parse().unwrap();
        let y: f64 = std::env::var("BG_Y").unwrap().parse().unwrap();
        let mut before = POINT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut before);
        }
        let r = act(&json!({"action": {"click": {"target": {"point": {"x": x / sw, "y": y / sh}}, "button": "left", "count": 1}}})).unwrap();
        println!("click: {r}");
        let r = act(&json!({"action": {"text": "typed in the background by the orb"}})).unwrap();
        println!("type: {r}");
        let mut after = POINT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut after);
        }
        println!("pointer before {:?} after {:?}", (before.x, before.y), (after.x, after.y));
        assert_eq!((before.x, before.y), (after.x, after.y));
    }
}
