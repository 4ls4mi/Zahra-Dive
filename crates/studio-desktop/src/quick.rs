//! Instant commands: short, common requests done at once, without asking any model.
//!
//! "scroll down", "next tab", "go back", "zoom in", "press ctrl s", "type hello", "open youtube",
//! "open notepad", "again", "a bit more", and the same in Egyptian Arabic ("نزل", "التاب اللي بعده",
//! "ارجع", "كبر", "اكتب ...", "افتح ...", "تاني", "كمان"). They take a few milliseconds instead of a
//! model round trip. Nothing here moves your mouse: keys go to the window in front, scrolling and
//! typing go through background input, links open in your default browser.

use crate::voice::fold_ar;

#[derive(Clone, Debug, PartialEq)]
pub enum Quick {
    Scroll { down: bool, notches: u32 },
    Keys(Vec<&'static str>),
    Type(String),
    OpenUrl(String),
    Launch(String),
    Again,
    More,
}

impl Quick {
    /// A few words for the label under the orb.
    pub fn label(&self) -> String {
        match self {
            Quick::Scroll { down, .. } => format!("Scrolling {}", if *down { "down" } else { "up" }),
            Quick::Keys(k) => format!("Pressing {}", k.join("+")),
            Quick::Type(t) => format!("Typing \u{201C}{}\u{201D}", t.chars().take(22).collect::<String>()),
            Quick::OpenUrl(u) => format!("Opening {}", u.trim_start_matches("https://").trim_start_matches("www.").trim_end_matches('/')),
            Quick::Launch(a) => format!("Opening {a}"),
            Quick::Again => "Again".into(),
            Quick::More => "A bit more".into(),
        }
    }
}

/// Words a quick command can start with: the orb waits for the end of such a phrase instead of
/// starting a model on the first words.
const STARTS: &[&str] = &[
    "scroll", "next", "previous", "prev", "new", "close", "go", "back", "forward", "reload", "refresh", "zoom", "undo", "redo",
    "copy", "paste", "cut", "select", "save", "press", "hit", "type", "write", "open", "launch", "start", "again", "more",
    "page", "switch", "انزل", "نزل", "اطلع", "طلع", "ارجع", "رجع", "كبر", "صغر", "اكتب", "افتح", "شغل", "تاني", "كمان",
    "التاب", "تاب", "حدث", "اعمل", "دوس", "اضغط", "انسخ", "الصق", "احفظ", "حدد",
];

pub fn may_be(text: &str) -> bool {
    let first = text.split_whitespace().next().map(|w| fold_ar(&w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string())).unwrap_or_default();
    STARTS.iter().any(|s| fold_ar(s) == first)
}

/// Well-known sites people name without ".com".
const SITES: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com/"),
    ("يوتيوب", "https://www.youtube.com/"),
    ("google", "https://www.google.com/"),
    ("جوجل", "https://www.google.com/"),
    ("gmail", "https://mail.google.com/"),
    ("جيميل", "https://mail.google.com/"),
    ("facebook", "https://www.facebook.com/"),
    ("فيسبوك", "https://www.facebook.com/"),
    ("فيس بوك", "https://www.facebook.com/"),
    ("github", "https://github.com/"),
    ("twitter", "https://x.com/"),
    ("x", "https://x.com/"),
    ("instagram", "https://www.instagram.com/"),
    ("انستجرام", "https://www.instagram.com/"),
    ("whatsapp", "https://web.whatsapp.com/"),
    ("واتساب", "https://web.whatsapp.com/"),
    ("chatgpt", "https://chatgpt.com/"),
    ("claude", "https://claude.ai/"),
    ("netflix", "https://www.netflix.com/"),
    ("reddit", "https://www.reddit.com/"),
    ("hugging face", "https://huggingface.co/"),
    ("huggingface", "https://huggingface.co/"),
];

/// Apps people name, and what Windows starts for them.
const APPS: &[(&str, &str)] = &[
    ("notepad", "notepad.exe"),
    ("note pad", "notepad.exe"),
    ("النوت باد", "notepad.exe"),
    ("النوتباد", "notepad.exe"),
    ("نوت باد", "notepad.exe"),
    ("calculator", "calc.exe"),
    ("الالة الحاسبة", "calc.exe"),
    ("الحاسبة", "calc.exe"),
    ("paint", "mspaint.exe"),
    ("الرسام", "mspaint.exe"),
    ("file explorer", "explorer.exe"),
    ("explorer", "explorer.exe"),
    ("files", "explorer.exe"),
    ("my files", "explorer.exe"),
    ("الملفات", "explorer.exe"),
    ("settings", "ms-settings:"),
    ("الاعدادات", "ms-settings:"),
    ("task manager", "taskmgr.exe"),
    ("terminal", "wt.exe"),
    ("cmd", "cmd.exe"),
    ("chrome", "chrome.exe"),
    ("كروم", "chrome.exe"),
    ("edge", "msedge.exe"),
    ("ايدج", "msedge.exe"),
    ("browser", "https://www.google.com/"),
    ("المتصفح", "https://www.google.com/"),
    ("word", "winword.exe"),
    ("excel", "excel.exe"),
    ("powerpoint", "powerpnt.exe"),
    ("vs code", "code"),
    ("vscode", "code"),
    ("spotify", "spotify:"),
    ("سبوتيفاي", "spotify:"),
    ("camera", "microsoft.windows.camera:"),
    ("الكاميرا", "microsoft.windows.camera:"),
    ("photos", "ms-photos:"),
    ("الصور", "ms-photos:"),
];

/// Read one short phrase as an instant command, or None if a model should handle it.
pub fn parse(text: &str) -> Option<Quick> {
    let clean: String = text.trim().trim_end_matches(['.', '!', '?', '،', '؟']).to_string();
    let words: Vec<String> = clean.split_whitespace().map(|w| fold_ar(&w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric() && c != '+' && c != '.').to_string())).filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > 8 {
        return None;
    }
    // more than one thing to do: leave it to the model (or the step splitter)
    if words.iter().any(|w| ["and", "then", "و", "ثم", "بعدين", "وبعدين"].contains(&w.as_str())) {
        return None;
    }
    let s = words.join(" ");
    let has = |set: &[&str]| words.iter().any(|w| set.contains(&w.as_str()));
    let start = |set: &[&str]| set.contains(&words[0].as_str());
    let filler = ["please", "now", "شويه", "شوية", "حبه", "بقي", "بقى", "يا", "عم", "لو", "سمحت", "the", "a", "bit", "little", "page", "الصفحه", "لتحت", "لفوق", "تحت", "فوق"];
    let all_filler_after = |n: usize| words[n..].iter().all(|w| filler.contains(&w.as_str()) || w.parse::<u32>().is_ok() || ["down", "up", "more", "lot"].contains(&w.as_str()));

    // scrolling
    let down_ar = ["انزل", "نزل"];
    let up_ar = ["اطلع", "طلع"];
    if start(&["scroll", "page"]) && words.len() <= 5 {
        let n = words.iter().find_map(|w| w.parse::<u32>().ok()).unwrap_or(if has(&["lot"]) { 10 } else if has(&["bit", "little"]) { 2 } else { 5 });
        if has(&["up"]) {
            return Some(Quick::Scroll { down: false, notches: n.clamp(1, 30) });
        }
        if has(&["down"]) || words.len() == 1 {
            return Some(Quick::Scroll { down: true, notches: n.clamp(1, 30) });
        }
    }
    if (start(&down_ar) || start(&up_ar)) && all_filler_after(1) {
        let n = if has(&["شويه", "حبه"]) { 3 } else { 5 };
        return Some(Quick::Scroll { down: start(&down_ar), notches: n });
    }
    // repeat
    if words.len() <= 3 && (s == "again" || s == "do it again" || s == "تاني" || s == "كمان مره" || s == "once more" || s == "مره كمان" || s == "repeat") {
        return Some(Quick::Again);
    }
    if words.len() <= 4 && (s == "more" || s == "a bit more" || s == "a little more" || s == "little more" || s == "كمان" || s == "كمان شويه" || s == "كمان حبه" || s == "keep going") {
        return Some(Quick::More);
    }
    // keys: tabs, history, zoom, editing
    let keys: Option<Vec<&'static str>> = match s.as_str() {
        "next tab" | "switch tab" | "التاب اللي بعده" | "التاب الجاي" | "تاب بعده" => Some(vec!["ctrl", "tab"]),
        "previous tab" | "prev tab" | "last tab" | "التاب اللي قبله" | "التاب اللي فات" | "تاب قبله" => Some(vec!["ctrl", "shift", "tab"]),
        "new tab" | "open a new tab" | "open new tab" | "تاب جديد" | "افتح تاب جديد" => Some(vec!["ctrl", "t"]),
        "close tab" | "close this tab" | "close the tab" | "اقفل التاب" | "اقفل التاب ده" => Some(vec!["ctrl", "w"]),
        "go back" | "back" | "ارجع" | "رجع" | "ارجع ورا" | "ارجع للي قبلها" => Some(vec!["alt", "left"]),
        "go forward" | "forward" | "قدام" | "روح قدام" => Some(vec!["alt", "right"]),
        "reload" | "refresh" | "reload the page" | "refresh the page" | "reload page" | "refresh page" | "حدث" | "حدث الصفحه" | "اعمل ريفريش" | "ريفريش" => Some(vec!["f5"]),
        "zoom in" | "كبر" | "كبر الصفحه" | "كبر شويه" => Some(vec!["ctrl", "plus"]),
        "zoom out" | "صغر" | "صغر الصفحه" | "صغر شويه" => Some(vec!["ctrl", "minus"]),
        "reset zoom" | "actual size" => Some(vec!["ctrl", "0"]),
        "undo" | "undo that" | "تراجع" | "الغي اللي فات" => Some(vec!["ctrl", "z"]),
        "redo" => Some(vec!["ctrl", "y"]),
        "copy" | "copy that" | "copy it" | "انسخ" | "انسخه" | "انسخها" => Some(vec!["ctrl", "c"]),
        "paste" | "paste it" | "الصق" | "الصقه" | "الصقها" => Some(vec!["ctrl", "v"]),
        "cut" | "cut it" => Some(vec!["ctrl", "x"]),
        "select all" | "حدد الكل" | "حدد كله" => Some(vec!["ctrl", "a"]),
        "save" | "save it" | "save this" | "احفظ" | "احفظه" | "احفظها" => Some(vec!["ctrl", "s"]),
        "full screen" | "fullscreen" => Some(vec!["f11"]),
        "find" | "search the page" => Some(vec!["ctrl", "f"]),
        _ => None,
    };
    if let Some(k) = keys {
        return Some(Quick::Keys(k));
    }
    // "press ctrl s", "press enter", "دوس انتر"
    if start(&["press", "hit", "دوس", "اضغط"]) && words.len() <= 5 {
        let mut chord: Vec<&'static str> = Vec::new();
        for w in &words[1..] {
            for part in w.split('+') {
                let k: Option<&'static str> = match part {
                    "control" | "ctrl" | "كنترول" => Some("ctrl"),
                    "shift" | "شيفت" => Some("shift"),
                    "alt" | "الت" => Some("alt"),
                    "windows" | "win" => Some("win"),
                    "enter" | "return" | "انتر" => Some("enter"),
                    "escape" | "esc" | "اسكيب" => Some("esc"),
                    "tab" | "تاب" => Some("tab"),
                    "space" | "spacebar" | "مسافه" | "سبيس" => Some("space"),
                    "backspace" => Some("backspace"),
                    "delete" | "ديليت" => Some("delete"),
                    "up" => Some("up"),
                    "down" => Some("down"),
                    "left" => Some("left"),
                    "right" => Some("right"),
                    "home" => Some("home"),
                    "end" => Some("end"),
                    "plus" => Some("plus"),
                    "minus" => Some("minus"),
                    p if p.len() == 1 && p.chars().all(|c| c.is_ascii_alphanumeric()) => Some(Box::leak(p.to_string().into_boxed_str())),
                    p if p.len() <= 3 && p.starts_with('f') && p[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) => Some(Box::leak(p.to_string().into_boxed_str())),
                    _ => None,
                };
                if let Some(k) = k {
                    chord.push(k);
                }
            }
        }
        if !chord.is_empty() {
            return Some(Quick::Keys(chord));
        }
    }
    // "type hello world", "اكتب ..."
    let raw_words: Vec<&str> = clean.split_whitespace().collect();
    if start(&["type", "write", "اكتب"]) && raw_words.len() >= 2 {
        let what = raw_words[1..].join(" ");
        let what = what.trim_matches(['"', '\u{201C}', '\u{201D}', '«', '»']).to_string();
        // "write an email to..." is a task, not text to type
        if !["an", "a", "the", "me", "رساله", "ايميل"].contains(&words[1].as_str()) {
            return Some(Quick::Type(what));
        }
    }
    // "open youtube", "open notepad", "افتح كروم"
    if start(&["open", "launch", "start", "افتح", "شغل"]) && words.len() >= 2 && words.len() <= 4 {
        let rest = words[1..].iter().filter(|w| !["the", "app", "my", "برنامج", "موقع", "website", "site"].contains(&w.as_str())).cloned().collect::<Vec<_>>().join(" ");
        let rest = rest.trim();
        if let Some((_, url)) = SITES.iter().find(|(n, _)| fold_ar(n) == rest) {
            return Some(Quick::OpenUrl(url.to_string()));
        }
        if let Some((_, exe)) = APPS.iter().find(|(n, _)| fold_ar(n) == rest) {
            return Some(if exe.starts_with("https://") { Quick::OpenUrl(exe.to_string()) } else { Quick::Launch(exe.to_string()) });
        }
        // a web address
        if rest.contains('.') && !rest.contains(' ') {
            let url = if rest.starts_with("http") { rest.to_string() } else { format!("https://{rest}") };
            return Some(Quick::OpenUrl(url));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instant_commands() {
        assert_eq!(parse("scroll down"), Some(Quick::Scroll { down: true, notches: 5 }));
        assert_eq!(parse("Scroll up a bit."), Some(Quick::Scroll { down: false, notches: 2 }));
        assert_eq!(parse("نزل شوية"), Some(Quick::Scroll { down: true, notches: 3 }));
        assert_eq!(parse("اطلع"), Some(Quick::Scroll { down: false, notches: 5 }));
        assert_eq!(parse("next tab"), Some(Quick::Keys(vec!["ctrl", "tab"])));
        assert_eq!(parse("التاب اللي بعده"), Some(Quick::Keys(vec!["ctrl", "tab"])));
        assert_eq!(parse("go back"), Some(Quick::Keys(vec!["alt", "left"])));
        assert_eq!(parse("press ctrl s"), Some(Quick::Keys(vec!["ctrl", "s"])));
        assert_eq!(parse("دوس انتر"), Some(Quick::Keys(vec!["enter"])));
        assert_eq!(parse("type hello world"), Some(Quick::Type("hello world".into())));
        assert_eq!(parse("open YouTube"), Some(Quick::OpenUrl("https://www.youtube.com/".into())));
        assert_eq!(parse("افتح يوتيوب"), Some(Quick::OpenUrl("https://www.youtube.com/".into())));
        assert_eq!(parse("open notepad"), Some(Quick::Launch("notepad.exe".into())));
        assert_eq!(parse("افتح النوت باد"), Some(Quick::Launch("notepad.exe".into())));
        assert_eq!(parse("open github.com"), Some(Quick::OpenUrl("https://github.com".into())));
        assert_eq!(parse("again"), Some(Quick::Again));
        assert_eq!(parse("a little more"), Some(Quick::More));
        assert_eq!(parse("كمان شوية"), Some(Quick::More));
        // tasks for the model
        assert_eq!(parse("open notepad and draw a cat"), None);
        assert_eq!(parse("write an email to my boss"), None);
        assert_eq!(parse("open the report I was working on yesterday"), None);
        assert_eq!(parse("what is on my screen"), None);
        assert!(may_be("scroll down please") && may_be("افتح كروم") && !may_be("draw a cat"));
    }
}

// ------------------------------------------------------------------ running them

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The app window you are working in: the one in front, or the next one if the orb is in front.
pub fn target_window() -> Option<HWND> {
    unsafe {
        let me = std::process::id();
        let mut h = GetForegroundWindow();
        for _ in 0..64 {
            if h.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if pid != me && IsWindowVisible(h).as_bool() && ex & WS_EX_TOOLWINDOW.0 == 0 && !IsIconic(h).as_bool() {
                return Some(h);
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
        None
    }
}

fn vk(k: &str) -> Option<VIRTUAL_KEY> {
    Some(match k {
        "ctrl" => VK_CONTROL,
        "shift" => VK_SHIFT,
        "alt" => VK_MENU,
        "win" => VK_LWIN,
        "enter" => VK_RETURN,
        "esc" => VK_ESCAPE,
        "tab" => VK_TAB,
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "delete" => VK_DELETE,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" | "pgup" => VK_PRIOR,
        "pagedown" | "pgdn" => VK_NEXT,
        "f4" => VK_F4,
        "plus" => VK_OEM_PLUS,
        "minus" => VK_OEM_MINUS,
        f if f.starts_with('f') && f.len() > 1 => VIRTUAL_KEY(VK_F1.0 + f[1..].parse::<u16>().ok()?.checked_sub(1)?),
        c if c.len() == 1 => VIRTUAL_KEY(c.to_ascii_uppercase().as_bytes()[0] as u16),
        _ => return None,
    })
}

/// Press a shortcut in the app in front (the keyboard only; the mouse is not touched).
pub fn press_keys(chord: &[&str]) -> Result<(), String> {
    press(chord)
}

fn press(chord: &[&str]) -> Result<(), String> {
    let keys: Vec<VIRTUAL_KEY> = chord.iter().map(|k| vk(k).ok_or(format!("unknown key {k}"))).collect::<Result<_, _>>()?;
    unsafe {
        // if the orb itself is in front, hand the keys to the app behind it
        let fg = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == std::process::id()
            && let Some(t) = target_window()
        {
            let _ = SetForegroundWindow(t);
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        let mk = |k: VIRTUAL_KEY, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: k, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
        };
        let mut seq: Vec<INPUT> = keys.iter().map(|k| mk(*k, false)).collect();
        seq.extend(keys.iter().rev().map(|k| mk(*k, true)));
        if SendInput(&seq, size_of::<INPUT>() as i32) as usize != seq.len() {
            return Err("Windows did not take the keys".into());
        }
    }
    Ok(())
}

fn shell_open(what: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::core::HSTRING;
    let r = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err(format!("Windows could not open {what}")) }
}

/// Do it now. Scrolling and typing go through background input to the app you are in.
pub fn run(q: &Quick) -> Result<(), String> {
    match q {
        Quick::Keys(k) => press(k),
        Quick::OpenUrl(u) => shell_open(u),
        Quick::Launch(a) => shell_open(a),
        Quick::Scroll { down, notches } => {
            let h = target_window().ok_or("no app window to scroll")?;
            let mut r = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = GetClientRect(h, &mut r);
            }
            crate::bginput::vinput_run(&[
                "scroll".into(),
                "-w".into(),
                format!("hwnd:{}", h.0 as isize),
                ((r.right - r.left) / 2).to_string(),
                ((r.bottom - r.top) / 2).to_string(),
                if *down { "down".into() } else { "up".into() },
                notches.to_string(),
            ])
        }
        Quick::Type(t) => {
            let h = target_window().ok_or("no app window to type in")?;
            crate::bginput::vinput_run(&["type".into(), "-w".into(), format!("hwnd:{}", h.0 as isize), t.clone()])
        }
        Quick::Again | Quick::More => Err("nothing to repeat".into()),
    }
}
