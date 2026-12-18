//! Zahra's own notification-area icon. Its right-click menu holds everything the bubble's
//! right-click menu has: start or stop, the brain and model, how she answers, speed, listening,
//! languages, and quitting. Left click shows or hides the bubble.
//!
//! Menu items carry string ids ("brain:local", "pick:claude:<model>", "lang:ar", ...). Clicks are
//! queued for the bubble, which applies them and then calls `sync` so the ticks match.

use eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};

/// What the menu should show; the bubble fills this in each frame.
#[derive(Clone, PartialEq, Default)]
pub struct TrayState {
    pub on: bool,
    pub paused: bool,
    pub auto: bool,
    pub brain: String,
    pub pick: String,
    /// (brain, models as (id, label), text when empty)
    pub models: Vec<(String, Vec<(String, String)>, String)>,
    pub mic: bool,
    pub speak: bool,
    pub careful: bool,
    pub wake: bool,
    pub named_only: bool,
    /// "screen", "voice" or "both"
    pub ask_by: String,
    /// "auto" or "ar,en"
    pub langs: String,
}

pub struct OrbTray {
    _icon: TrayIcon,
    pub hwnd: Arc<AtomicIsize>,
    /// Set by the menu, taken by the orb: start or stop.
    pub toggle: Arc<AtomicBool>,
    /// 0 = nothing new, 1 = text chosen, 2 = voice chosen.
    pub mode: Arc<AtomicU8>,
    /// Other menu clicks, by item id, waiting for the bubble.
    pub clicks: Arc<Mutex<Vec<String>>>,
    /// Right-click on the icon: where (screen pixels). The bubble opens its own themed menu there.
    pub popup: Arc<Mutex<Option<(f64, f64)>>>,
    last: Mutex<Option<TrayState>>,
    start_stop: MenuItem,
    resume: MenuItem,
    auto: CheckMenuItem,
    local: CheckMenuItem,
    brains: Vec<(String, &'static str, Submenu)>,
    brain_checks: Mutex<Vec<(String, CheckMenuItem)>>,
    mic: CheckMenuItem,
    text: CheckMenuItem,
    voice: CheckMenuItem,
    fast: CheckMenuItem,
    careful: CheckMenuItem,
    wake: CheckMenuItem,
    any_lang: CheckMenuItem,
    langs: Vec<(String, CheckMenuItem)>,
    langs_menu: Submenu,
    everything: CheckMenuItem,
    named: CheckMenuItem,
    ask: [CheckMenuItem; 3],
    new_claude: MenuItem,
}

fn flip(h: isize, force_show: bool) {
    if h == 0 {
        return;
    }
    let hwnd = HWND(h as *mut _);
    unsafe {
        if force_show || !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

fn check(id: &str, text: &str, on: bool) -> CheckMenuItem {
    CheckMenuItem::with_id(MenuId::new(id), text, true, on, None)
}

fn item(id: &str, text: &str) -> MenuItem {
    MenuItem::with_id(MenuId::new(id), text, true, None)
}

impl OrbTray {
    pub fn start(ctx: egui::Context, speak: bool, languages: &[(&str, &str)]) -> Option<Self> {
        let img = image::load_from_memory(include_bytes!("../assets/zahra.png")).ok()?.resize(32, 32, image::imageops::FilterType::Lanczos3).into_rgba8();
        let (w, h) = img.dimensions();
        let icon = Icon::from_rgba(img.into_raw(), w, h).ok()?;
        let sep = PredefinedMenuItem::separator;

        let show = item("show", "Show or hide the bubble");
        let start_stop = item("startstop", "Start Zahra");
        let resume = MenuItem::with_id(MenuId::new("resume"), "Resume", false, None);
        let auto = check("auto", "Auto: follow the app I\u{2019}m using", false);
        let local = check("brain:local", "Local Qwen (this PC)", false);
        let brains: Vec<(String, &'static str, Submenu)> = [("claude", "Claude (your sign-in)"), ("chatgpt", "ChatGPT (your sign-in)"), ("cloud", "Cloud through FCC")]
            .into_iter()
            .map(|(b, t)| (b.to_string(), t, Submenu::new(t, true)))
            .collect();
        let refresh = item("refresh", "Refresh the model lists");
        let brain_menu = Submenu::new("Brain", true);
        brain_menu.append(&local).ok()?;
        for (_, _, s) in &brains {
            brain_menu.append(s).ok()?;
        }
        brain_menu.append_items(&[&sep(), &refresh]).ok()?;

        let mic = check("mic", "Listen with the microphone", true);
        let text = check("speak:0", "Answer with text on the desktop", !speak);
        let voice = check("speak:1", "Answer with voice", speak);
        let fast = check("careful:0", "Speed: fast", true);
        let careful = check("careful:1", "Speed: careful (thinks more)", false);
        let wake = check("wake", "Wake when I say \u{201C}Zahra, come to me\u{201D}", false);
        let any_lang = check("lang:auto", "Any language (slower)", false);
        let langs: Vec<(String, CheckMenuItem)> = languages.iter().map(|(c, n)| (c.to_string(), check(&format!("lang:{c}"), n, false))).collect();
        let langs_menu = Submenu::new("Languages she hears", true);
        langs_menu.append_items(&[&any_lang, &sep()]).ok()?;
        for (_, l) in &langs {
            langs_menu.append(l).ok()?;
        }
        let everything = check("named:0", "Hear everything I say", true);
        let named = check("named:1", "Only when I say Zahra", false);
        let new_claude = item("newclaude", "New conversation");
        let ask = [
            check("askby:screen", "On screen: click Allow or Don\u{2019}t allow", true),
            check("askby:voice", "By voice: say yes or no", false),
            check("askby:both", "Both: whichever I answer first", false),
        ];
        let ask_menu = Submenu::new("Ask me before risky steps", true);
        ask_menu.append_items(&[&ask[0], &ask[1], &ask[2]]).ok()?;
        let clear = item("clear", "Clear drawings from the desktop");
        let quit = item("quit", "Quit Zahra");

        let menu = Menu::new();
        let (s1, s2, s3, s4, s5) = (sep(), sep(), sep(), sep(), sep());
        let parts: [&dyn IsMenuItem; 23] = [
            &show, &start_stop, &resume, &s1,
            &auto, &brain_menu, &new_claude, &s2,
            &mic, &text, &voice, &s3,
            &fast, &careful, &s4,
            &wake, &langs_menu, &everything, &named, &ask_menu, &s5,
            &clear, &quit,
        ];
        menu.append_items(&parts).ok()?;
        // No Windows menu: right-click opens Zahra's own menu, in the app's theme.
        let _menu = menu;
        let tray = TrayIconBuilder::new().with_tooltip("Zahra").with_icon(icon).build().ok()?;
        let popup: Arc<Mutex<Option<(f64, f64)>>> = Arc::new(Mutex::new(None));
        let hwnd = Arc::new(AtomicIsize::new(0));
        let toggle = Arc::new(AtomicBool::new(false));
        let mode = Arc::new(AtomicU8::new(0));
        let clicks = Arc::new(Mutex::new(Vec::new()));
        {
            let (hwnd, ctx, popup) = (hwnd.clone(), ctx.clone(), popup.clone());
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                match e {
                    TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                        flip(hwnd.load(Ordering::SeqCst), false);
                        ctx.request_repaint();
                    }
                    TrayIconEvent::Click { button: MouseButton::Right, button_state: MouseButtonState::Up, position, .. } => {
                        *popup.lock().unwrap() = Some((position.x, position.y));
                        ctx.request_repaint();
                    }
                    _ => {}
                }
            }));
        }
        {
            let (hwnd, toggle, mode, clicks) = (hwnd.clone(), toggle.clone(), mode.clone(), clicks.clone());
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
                match e.id.0.as_str() {
                    "show" => flip(hwnd.load(Ordering::SeqCst), false),
                    "startstop" => {
                        flip(hwnd.load(Ordering::SeqCst), true);
                        toggle.store(true, Ordering::SeqCst);
                    }
                    "speak:0" => mode.store(1, Ordering::SeqCst),
                    "speak:1" => mode.store(2, Ordering::SeqCst),
                    "quit" => {
                        flip(hwnd.load(Ordering::SeqCst), true);
                        { crate::crash_log(concat!("CLOSE sent by orbtray.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
                    }
                    other => clicks.lock().unwrap().push(other.to_string()),
                }
                ctx.request_repaint();
            }));
        }
        Some(Self {
            _icon: tray,
            hwnd,
            toggle,
            mode,
            clicks,
            popup,
            last: Mutex::new(None),
            start_stop,
            resume,
            auto,
            local,
            brains,
            brain_checks: Mutex::new(Vec::new()),
            mic,
            text,
            voice,
            fast,
            careful,
            wake,
            any_lang,
            langs,
            langs_menu,
            everything,
            named,
            ask,
            new_claude,
        })
    }

    /// Keep the two answer choices ticked to match the orb.
    pub fn show_mode(&self, speak: bool) {
        self.text.set_checked(!speak);
        self.voice.set_checked(speak);
    }

    /// Make the menu match the bubble. Cheap when nothing changed.
    pub fn sync(&self, s: &TrayState) {
        let mut last = self.last.lock().unwrap();
        if last.as_ref() == Some(s) {
            return;
        }
        let models_changed = last.as_ref().is_none_or(|l| l.models != s.models);
        self.start_stop.set_text(if s.on { "Stop Zahra" } else { "Start Zahra" });
        self.resume.set_enabled(s.paused);
        self.auto.set_checked(s.auto);
        self.local.set_checked(s.brain == "local");
        if models_changed {
            let mut checks = self.brain_checks.lock().unwrap();
            checks.clear();
            for (b, _, sub) in &self.brains {
                while sub.remove_at(0).is_some() {}
                let Some((_, models, empty)) = s.models.iter().find(|m| &m.0 == b) else { continue };
                if models.is_empty() {
                    let _ = sub.append(&MenuItem::new(empty, false, None));
                }
                for (id, label) in models {
                    let c = check(&format!("pick:{b}:{id}"), label, false);
                    let _ = sub.append(&c);
                    checks.push((format!("{b}:{id}"), c));
                }
                if b == "cloud" {
                    let _ = sub.append(&item("cloudconnect", "Connect a provider (Qwen, Anthropic key\u{2026})"));
                }
            }
        }
        let now = format!("{}:{}", s.brain, s.pick);
        for (key, c) in self.brain_checks.lock().unwrap().iter() {
            c.set_checked(*key == now);
        }
        for (b, title, sub) in &self.brains {
            sub.set_text(if &s.brain == b { format!("\u{2713}  {title}") } else { title.to_string() });
        }
        self.new_claude.set_enabled(s.brain == "claude");
        self.mic.set_checked(s.mic);
        self.show_mode(s.speak);
        self.fast.set_checked(!s.careful);
        self.careful.set_checked(s.careful);
        self.wake.set_checked(s.wake);
        let any = s.langs == "auto";
        self.any_lang.set_checked(any);
        let picked: Vec<&str> = s.langs.split(',').map(str::trim).collect();
        let mut names = Vec::new();
        for (code, c) in &self.langs {
            let on = !any && picked.contains(&code.as_str());
            c.set_checked(on);
            if on {
                names.push(c.text());
            }
        }
        self.langs_menu.set_text(if any { "Languages she hears: any".to_string() } else { format!("Languages she hears: {}", names.join(" + ")) });
        self.everything.set_checked(!s.named_only);
        self.named.set_checked(s.named_only);
        for (c, v) in self.ask.iter().zip(["screen", "voice", "both"]) {
            c.set_checked(s.ask_by == v);
        }
        *last = Some(s.clone());
    }
}
