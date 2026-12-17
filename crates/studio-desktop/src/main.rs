//! ALSAMI AI Code Studio — desktop app in Rust, drawn on the GPU (egui on wgpu: Direct3D 12 or
//! Vulkan). It talks to the Studio engine on 127.0.0.1:8765 and starts the Rust engine when none
//! is running.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bubble;
mod chat;
mod fx;
mod art;
mod bginput;
mod quick;
mod cursor;
mod mcphost;
mod orbtray;
mod overlay;
mod md;
mod net;
mod theme;
mod tray;
mod ui;
mod update;
mod winctl;
mod voice;

use chat::{Item, NoteKind, Tab};
use eframe::egui;
use net::{Msg, Net, Tag};
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Chat,
    History,
    Settings,
}

/// Work the UI asks for; done after drawing so the UI code never fights the borrow checker.
pub enum Action {
    NewChat,
    Send(u64),
    Stop(u64),
    Pause(u64, bool),
    Close(u64),
    Answer { tab: u64, idx: usize, allow: bool, scope: &'static str },
    ChangeOpts { tab: u64, fields: Map<String, Value> },
    PickFolder(u64),
    Attach(u64),
    Export(u64),
    OpenHistory(Value),
    Forget(String),
    LoadModel,
    UnloadModel,
    Clear(u64),
    SideAsk(u64),
    LoadAdvanced,
    SaveAdvanced { reload: bool },
    SaveSettings(Map<String, Value>),
    Auth(&'static str),
    Dictate(u64),
    DeskDive,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

pub struct Studio {
    pub net: Net,
    pub root: Option<std::path::PathBuf>,
    pub engine: String,
    pub engine_ok: bool,
    pub state: Value,
    pub tabs: Vec<Tab>,
    pub current: usize,
    pub next_local: u64,
    pub page: Page,
    pub history: Vec<Value>,
    pub history_filter: String,
    pub actual: Value,
    pub last_poll: Instant,
    pub toasts: Vec<Toast>,
    pub actions: Vec<Action>,
    pub narrow: bool,
    pub adv: Value,
    pub adv_profile: String,
    pub adv_preset: String,
    pub adv_edits: Map<String, Value>,
    pub restored: bool,
    pub selftest: Option<SelfTest>,
    pub textures: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    pub frame_ms: f32,
    pub lights: fx::Lights,
    pub tray: Option<tray::Tray>,
    tray_told: bool,
    /// The brain of the chat in front, as last told to the DeskDive orb.
    told_orb: String,
    /// Dictation into a chat's composer: (tab, live Whisper, text before dictation started).
    pub dictation: Option<(u64, voice::Ear, std::sync::mpsc::Receiver<voice::Heard>, String)>,
}

impl Studio {
    /// The DeskDive orb runs on its own; in Auto it follows the model of the chat open here.
    fn tell_orb(&mut self) {
        let Some(tab) = self.tabs.get(self.current) else { return };
        let model = tab.opts.get("model").and_then(Value::as_str).unwrap_or_default().to_string();
        let brain = if model.starts_with("local:") || model.is_empty() {
            "local"
        } else if model.starts_with("chatgpt:") {
            "chatgpt"
        } else if model.starts_with("fcc:") || model.starts_with("cloud:") {
            "cloud"
        } else {
            "claude"
        };
        if brain == self.told_orb {
            return;
        }
        self.told_orb = brain.to_string();
        if let Some(root) = &self.root {
            let dir = root.join("app-data").join("deskdive");
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("studio-active.json"), json!({"brain": brain, "model": model}).to_string());
        }
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::fonts(&cc.egui_ctx);
        theme::style(&cc.egui_ctx);
        let net = Net::new(cc.egui_ctx.clone());
        let port = net.port;
        let root = studio_core::Paths::discover().map(|p| p.root);
        net.start_engine(root.clone());
        Self {
            net,
            root,
            engine: "Starting the engine\u{2026}".into(),
            engine_ok: false,
            state: Value::Null,
            tabs: Vec::new(),
            current: 0,
            next_local: 1,
            page: if std::env::var("STUDIO_START_PAGE").as_deref() == Ok("settings") { Page::Settings } else { Page::Chat },
            history: Vec::new(),
            history_filter: String::new(),
            actual: Value::Null,
            last_poll: Instant::now() - Duration::from_secs(10),
            toasts: Vec::new(),
            actions: Vec::new(),
            narrow: false,
            adv: Value::Null,
            adv_profile: String::new(),
            adv_preset: String::new(),
            adv_edits: Map::new(),
            restored: false,
            selftest: SelfTest::from_args(),
            textures: Default::default(),
            frame_ms: 0.0,
            lights: fx::Lights::default(),
            tray: if SelfTest::from_args().is_some() { None } else { tray::Tray::start(cc.egui_ctx.clone(), port) },
            tray_told: false,
            told_orb: String::new(),
            dictation: None,
        }
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast { text: text.into(), error, at: Instant::now() });
    }

    pub fn settings(&self) -> &Value {
        &self.state["settings"]
    }

    pub fn tab_mut(&mut self, local: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.local == local)
    }

    fn new_local(&mut self) -> u64 {
        self.next_local += 1;
        self.next_local
    }

    /// A new chat with the saved defaults.
    fn new_chat(&mut self) {
        let st = self.settings().clone();
        let local = self.new_local();
        let mut tab = Tab::new(local, "New chat");
        for k in ["model", "preset", "effort", "mode", "cwd"] {
            if let Some(v) = st.get(k) {
                tab.opts.insert(k.into(), v.clone());
            }
        }
        self.tabs.push(tab);
        self.current = self.tabs.len() - 1;
        self.page = Page::Chat;
        let body = json!({"model": st["model"], "preset": st["preset"], "effort": st["effort"], "mode": st["mode"], "fresh_chat": true});
        self.net.post("/api/session", body, Tag::Created { local });
    }

    fn on_state(&mut self, v: Value) {
        self.state = v;
        if self.restored {
            return;
        }
        self.restored = true;
        let engine_tabs = self.state["tabs"].as_array().cloned().unwrap_or_default();
        if !engine_tabs.is_empty() {
            // Re-attach to chats the engine already runs (the app was restarted).
            for t in engine_tabs {
                let local = self.new_local();
                let mut tab = Tab::new(local, "Chat");
                tab.id = t["id"].as_str().unwrap_or_default().to_string();
                tab.opts = t["opts"].as_object().cloned().unwrap_or_default();
                self.net.stream(tab.id.clone(), 0);
                self.tabs.push(tab);
            }
            return;
        }
        self.net.get("/api/history", Tag::History);
    }

    fn restore_open_chats(&mut self) {
        let open: Vec<Value> = self.history.iter().filter(|c| c.get("open").is_some_and(|v| v == true)).take(12).cloned().collect();
        for c in open.into_iter().rev() {
            self.open_saved(&c, false);
        }
        if self.tabs.is_empty() {
            self.new_chat();
        } else {
            self.current = 0;
        }
    }

    /// Show a saved chat; it starts again with the next message.
    fn open_saved(&mut self, c: &Value, focus: bool) {
        let session = c["session"].as_str().unwrap_or_default().to_string();
        let key = c["key"].as_str().unwrap_or(&session).to_string();
        if let Some(i) = self.tabs.iter().position(|t| t.dormant.as_ref().is_some_and(|d| d.1 == key)) {
            self.current = i;
            self.page = Page::Chat;
            return;
        }
        let local = self.new_local();
        let title = c["title"].as_str().or(c["first"].as_str()).unwrap_or("Saved chat");
        let mut tab = Tab::new(local, &title.chars().take(60).collect::<String>());
        tab.opts = c["opts"].as_object().cloned().unwrap_or_default();
        tab.dormant = Some((session.clone(), key));
        self.tabs.push(tab);
        if focus {
            self.current = self.tabs.len() - 1;
            self.page = Page::Chat;
        }
        let local_q = if c["opts"]["model"].as_str().is_some_and(|m| m.starts_with("local:")) { "&local=1" } else { "" };
        self.net.get(&format!("/api/transcript?session={session}{local_q}"), Tag::Transcript { local });
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Engine(Ok(kind)) => {
                self.engine = kind;
                self.engine_ok = true;
                self.net.get("/api/state", Tag::State);
            }
            Msg::Engine(Err(e)) => {
                self.engine = e.clone();
                self.toast(e, true);
            }
            Msg::Event { tab, ev } => {
                let current = self.tabs.get(self.current).map(|t| t.local);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                    t.apply(&ev);
                    if Some(t.local) == current && self.page == Page::Chat {
                        t.unread = false;
                    }
                    if ev["type"] == "result" {
                        // Keep History fresh for the sidebar titles.
                        self.net.get("/api/history", Tag::Quiet);
                    }
                }
            }
            Msg::Reply { tag, result } => match (tag, result) {
                (Tag::State, Ok(v)) => self.on_state(v),
                (Tag::History, Ok(v)) => {
                    self.history = v["chats"].as_array().cloned().unwrap_or_default();
                    if self.tabs.is_empty() {
                        self.restore_open_chats();
                    }
                }
                (Tag::Quiet, Ok(v)) => {
                    if let Some(c) = v["chats"].as_array() {
                        self.history = c.clone();
                    }
                }
                (Tag::Actual, Ok(v)) => self.actual = v,
                (Tag::Created { local }, Ok(v)) => {
                    let pending = if let Some(t) = self.tab_mut(local) {
                        t.id = v["id"].as_str().unwrap_or_default().to_string();
                        t.opts = v["opts"].as_object().cloned().unwrap_or_default();
                        t.dormant = None;
                        t.pending_send.take().map(|p| (t.id.clone(), p))
                    } else {
                        None
                    };
                    if let Some(id) = self.tab_mut(local).map(|t| t.id.clone()) {
                        self.net.stream(id, 0);
                    }
                    if let Some((id, (text, files))) = pending {
                        self.net.post(&format!("/api/session/{id}/send"), json!({"text": text, "files": files}), Tag::Note(String::new()));
                    }
                }
                (Tag::Created { local }, Err(e)) => {
                    if let Some(t) = self.tab_mut(local) {
                        t.busy = false;
                        t.items.push(Item::Note { kind: NoteKind::Error, text: e.clone() });
                    }
                    self.toast(e, true);
                }
                (Tag::Transcript { local }, Ok(v)) => {
                    if let Some(t) = self.tab_mut(local) {
                        t.load_transcript(v["messages"].as_array().map(Vec::as_slice).unwrap_or_default());
                    }
                }
                (Tag::Advanced, Ok(v)) => {
                    self.adv = v;
                    self.adv_edits.clear();
                }
                (Tag::Saved, Ok(_)) => {
                    self.toast("Saved", false);
                    self.net.get("/api/state", Tag::State);
                }
                (Tag::Export, Ok(v)) => {
                    let p = v["path"].as_str().unwrap_or_default().to_string();
                    self.toast(format!("Saved {p}"), false);
                }
                (Tag::Side { local }, r) => {
                    if let Some(t) = self.tab_mut(local) {
                        t.side.waiting = false;
                        match r {
                            Ok(v) => t.side.items.push((false, v["answer"].as_str().unwrap_or_default().to_string())),
                            Err(e) => t.side.items.push((false, format!("\u{26A0} {e}"))),
                        }
                    }
                }
                (Tag::Note(text), Ok(_)) => {
                    if !text.is_empty() {
                        self.toast(text, false);
                    }
                }
                (Tag::Actual, Err(_)) | (Tag::Quiet, Err(_)) => {}
                (_, Err(e)) => self.toast(e, true),
                _ => {}
            },
        }
    }

    fn run_actions(&mut self) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            self.run(a);
        }
    }

    fn run(&mut self, a: Action) {
        match a {
            Action::NewChat => self.new_chat(),
            Action::Send(local) => {
                let Some(t) = self.tab_mut(local) else { return };
                let text = t.draft.trim().to_string();
                let files = std::mem::take(&mut t.files);
                if text.is_empty() && files.is_empty() {
                    return;
                }
                t.draft.clear();
                t.suggestion = None;
                if t.title == "New chat" || t.title == "Chat" {
                    t.title = text.chars().take(48).collect();
                }
                let (id, busy, is_local) = (t.id.clone(), t.busy, t.is_local());
                if busy && is_local && !id.is_empty() {
                    t.items.push(Item::User { text: text.clone(), files: Vec::new() });
                    self.net.post(&format!("/api/session/{id}/steer"), json!({"text": text}), Tag::Quiet);
                    return;
                }
                t.items.push(Item::User { text: text.clone(), files: files.clone() });
                t.busy = true;
                t.open_text = false;
                t.started = Some(Instant::now());
                t.phase = "Sending".into();
                if id.is_empty() {
                    t.pending_send = Some((text, files));
                    if let Some((session, key)) = t.dormant.clone() {
                        let o = t.opts.clone();
                        let title = t.title.clone();
                        let mut body = json!({"resume": session, "chat_key": key, "title": title, "fresh_chat": false});
                        for k in ["model", "preset", "effort", "mode", "cwd"] {
                            if let Some(v) = o.get(k).filter(|v| !v.is_null()) {
                                body[k] = v.clone();
                            }
                        }
                        t.dormant = None;
                        self.net.post("/api/session", body, Tag::Created { local });
                    }
                } else {
                    self.net.post(&format!("/api/session/{id}/send"), json!({"text": text, "files": files}), Tag::Quiet);
                }
            }
            Action::Stop(local) => {
                if let Some(t) = self.tab_mut(local)
                    && !t.id.is_empty()
                {
                    let id = t.id.clone();
                    self.net.post(&format!("/api/session/{id}/interrupt"), json!({}), Tag::Quiet);
                }
            }
            Action::Pause(local, on) => {
                if let Some(t) = self.tab_mut(local) {
                    t.paused = on;
                    let id = t.id.clone();
                    self.net.post(&format!("/api/session/{id}/pause"), json!({"pause": on}), Tag::Quiet);
                }
            }
            Action::Close(local) => {
                if let Some(i) = self.tabs.iter().position(|t| t.local == local) {
                    let t = self.tabs.remove(i);
                    if !t.id.is_empty() {
                        self.net.post(&format!("/api/session/{}/close", t.id), json!({}), Tag::Quiet);
                    } else if let Some((_, key)) = t.dormant {
                        self.net.post("/api/history/close", json!({"key": key}), Tag::Quiet);
                    }
                    if self.tabs.is_empty() {
                        self.new_chat();
                    }
                    self.current = self.current.min(self.tabs.len() - 1);
                }
            }
            Action::Answer { tab, idx, allow, scope } => {
                let Some(t) = self.tab_mut(tab) else { return };
                if idx >= t.asks.len() {
                    return;
                }
                let ask = t.asks.remove(idx);
                let mut input = ask.input.clone();
                if ask.tool == "AskUserQuestion" && allow {
                    input["answers"] = Value::Object(ask.answers.clone());
                }
                let label = if allow { format!("Allowed {}", ask.tool) } else { format!("Declined {}", ask.tool) };
                t.items.push(Item::Note { kind: NoteKind::Info, text: label });
                t.phase = "Working".into();
                let id = t.id.clone();
                let body = json!({"request_id": ask.request_id, "allow": allow, "input": input, "scope": scope,
                                  "suggestions": ask.suggestions, "tool_name": ask.tool});
                self.net.post(&format!("/api/session/{id}/permission"), body, Tag::Quiet);
            }
            Action::ChangeOpts { tab, fields } => {
                let mut persist = Map::new();
                if let Some(t) = self.tab_mut(tab) {
                    for (k, v) in &fields {
                        t.opts.insert(k.clone(), v.clone());
                        if ["model", "preset", "effort", "mode"].contains(&k.as_str()) {
                            persist.insert(k.clone(), v.clone());
                        }
                    }
                    if !t.id.is_empty() {
                        let id = t.id.clone();
                        self.net.post(&format!("/api/session/{id}/settings"), Value::Object(fields), Tag::Quiet);
                    }
                }
                if !persist.is_empty() {
                    self.net.post("/api/settings", Value::Object(persist), Tag::Quiet);
                }
            }
            Action::PickFolder(tab) => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Choose the chat's folder").pick_folder() {
                    let mut f = Map::new();
                    f.insert("cwd".into(), dir.to_string_lossy().to_string().into());
                    self.run(Action::ChangeOpts { tab, fields: f });
                }
            }
            Action::Attach(tab) => {
                if let Some(files) = rfd::FileDialog::new().set_title("Attach files").pick_files()
                    && let Some(t) = self.tab_mut(tab)
                {
                    t.files.extend(files.into_iter().map(|f| f.to_string_lossy().to_string()));
                }
            }
            Action::Export(tab) => {
                if let Some(t) = self.tab_mut(tab) {
                    if t.id.is_empty() {
                        let md = t.to_markdown();
                        if let Some(f) = rfd::FileDialog::new().set_file_name("chat.md").save_file() {
                            let _ = std::fs::write(&f, md);
                            self.toast(format!("Saved {}", f.display()), false);
                        }
                    } else {
                        let id = t.id.clone();
                        self.net.post(&format!("/api/session/{id}/export"), json!({}), Tag::Export);
                    }
                }
            }
            Action::OpenHistory(c) => self.open_saved(&c, true),
            Action::Forget(key) => {
                self.history.retain(|c| c["key"].as_str() != Some(key.as_str()));
                self.net.post("/api/history/forget", json!({"key": key}), Tag::Quiet);
            }
            Action::LoadModel => {
                let t = self.tabs.get(self.current);
                let model = t.map(|t| t.model()).unwrap_or_default();
                let preset = t.and_then(|t| t.opts.get("preset")).cloned().unwrap_or(Value::Null);
                let body = if model.starts_with("local:") { json!({"model": model, "preset": preset}) } else { json!({"any_local": true}) };
                self.net.post("/api/model/load", body, Tag::Note("Loading the local model\u{2026}".into()));
            }
            Action::UnloadModel => self.net.post("/api/model/unload", json!({}), Tag::Note("Model unloaded".into())),
            Action::Clear(tab) => {
                if let Some(t) = self.tab_mut(tab) {
                    t.items.clear();
                    t.asks.clear();
                    let id = t.id.clone();
                    if !id.is_empty() {
                        self.net.post(&format!("/api/session/{id}/clear"), json!({}), Tag::Quiet);
                    }
                }
            }
            Action::SideAsk(tab) => {
                if let Some(t) = self.tab_mut(tab) {
                    let q = t.side.draft.trim().to_string();
                    if q.is_empty() || t.id.is_empty() {
                        return;
                    }
                    t.side.draft.clear();
                    t.side.items.push((true, q.clone()));
                    t.side.waiting = true;
                    let id = t.id.clone();
                    let rid = format!("side-{}", chrono::Local::now().timestamp_millis());
                    self.net.post(&format!("/api/session/{id}/sidequestion"), json!({"text": q, "request_id": rid}), Tag::Side { local: tab });
                }
            }
            Action::LoadAdvanced => {
                let body = json!({"profile": self.adv_profile, "preset": self.adv_preset});
                self.net.post("/api/local/advanced", body, Tag::Advanced);
            }
            Action::SaveAdvanced { reload } => {
                let body = json!({"profile": self.adv_profile, "preset": self.adv_preset, "values": self.adv_edits});
                self.net.post("/api/local/advanced", body, Tag::Saved);
                self.adv_edits.clear();
                if reload {
                    let body = json!({"model": format!("local:{}", self.adv_profile), "preset": self.adv_preset});
                    let (http, base) = (self.net.http.clone(), self.net.base.clone());
                    self.net.rt.spawn(async move {
                        let _ = http.post(format!("{base}/api/model/unload")).json(&json!({})).send().await;
                        let _ = http.post(format!("{base}/api/model/load")).json(&body).send().await;
                    });
                    self.toast("Reloading the model with the new settings\u{2026}", false);
                }
                self.run(Action::LoadAdvanced);
            }
            Action::SaveSettings(fields) => self.net.post("/api/settings", Value::Object(fields), Tag::Saved),
            Action::Auth(act) => self.net.post("/api/auth", json!({"action": act}), Tag::Note("A sign-in window opened".into())),
            Action::Dictate(tab) => {
                if self.dictation.as_ref().is_some_and(|d| d.0 == tab) {
                    self.dictation = None;
                    return;
                }
                let Some(root) = self.root.clone() else { return };
                let base = self.tab_mut(tab).map(|t| t.draft.clone()).unwrap_or_default();
                let ctx = self.net.ctx.clone();
                match voice::Ear::start(&root, move || ctx.request_repaint()) {
                    Ok((ear, rx)) => {
                        self.dictation = Some((tab, ear, rx, base));
                        self.toast("Listening\u{2026} speak, then click the microphone again", false);
                    }
                    Err(e) => self.toast(e.to_string(), true),
                }
            }
            Action::DeskDive => match std::env::current_exe() {
                Ok(exe) => {
                    let r = std::process::Command::new(exe).arg("--deskdive").env("CODE_STUDIO_PORT", self.net.port.to_string()).spawn();
                    if let Err(e) = r {
                        self.toast(format!("DeskDive did not open: {e}"), true);
                    }
                }
                Err(e) => self.toast(e.to_string(), true),
            },
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let local = self.tabs.get(self.current).map(|t| t.local);
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::N) {
                self.actions.push(Action::NewChat);
            }
            if i.consume_key(Modifiers::COMMAND, Key::B) {
                self.narrow = !self.narrow;
            }
            if let Some(l) = local {
                if i.consume_key(Modifiers::COMMAND, Key::S) {
                    self.actions.push(Action::Export(l));
                }
                if i.consume_key(Modifiers::COMMAND, Key::O) {
                    self.actions.push(Action::Attach(l));
                }
                if self.page == Page::Chat && i.consume_key(Modifiers::NONE, Key::Escape) && self.tabs.get(self.current).is_some_and(|t| t.busy) {
                    self.actions.push(Action::Stop(l));
                }
                if i.consume_key(Modifiers::COMMAND, Key::W) {
                    self.actions.push(Action::Close(l));
                }
            }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K) {
                self.actions.push(Action::UnloadModel);
            }
        });
        // Files and pictures dropped on the window (from Explorer, a browser or another app), or
        // pasted with Ctrl+V, are attached to the chat; with no chat open, a new one starts.
        let mut incoming: Vec<String> = Vec::new();
        let (drops, pasted) = ctx.input(|i| {
            let drops: Vec<(Option<std::path::PathBuf>, String, Option<Vec<u8>>)> = i
                .raw
                .dropped_files
                .iter()
                .map(|f| {
                    let p = f.path().to_path_buf();
                    if p.as_os_str().is_empty() { (None, "dropped".to_string(), f.bytes().ok()) } else { (Some(p), String::new(), None) }
                })
                .collect();
            let pasted = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)) || matches!(e, egui::Event::Key { key: Key::V, pressed: true, modifiers, .. } if modifiers.command));
            (drops, pasted)
        });
        for (path, name, bytes) in drops {
            match (path.filter(|p| !p.as_os_str().is_empty()), bytes) {
                (Some(p), _) => incoming.push(p.to_string_lossy().to_string()),
                (None, Some(b)) => {
                    if let Some(p) = self.save_upload(if name.is_empty() { "dropped" } else { &name }, &b) {
                        incoming.push(p);
                    }
                }
                _ => {}
            }
        }
        if pasted && self.page == Page::Chat {
            incoming.extend(self.paste_files());
        }
        if !incoming.is_empty() {
            if self.page != Page::Chat || self.tabs.get(self.current).is_none() {
                self.new_chat();
            }
            if let Some(t) = self.tabs.get_mut(self.current) {
                for f in incoming {
                    if !t.files.contains(&f) {
                        t.files.push(f);
                    }
                }
            }
        }
        // While files are dragged over the window: a clear place to drop them.
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let n = ctx.input(|i| i.raw.hovered_files.len());
            let screen = ctx.content_rect();
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop-hint")));
            p.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(150));
            let r = screen.shrink(28.0);
            p.rect_stroke(r, egui::CornerRadius::same(22), egui::Stroke::new(2.0, theme::VIOLET), egui::StrokeKind::Inside);
            p.text(r.center(), egui::Align2::CENTER_CENTER, if n > 1 { format!("Drop {n} files to attach them") } else { "Drop to attach".to_string() }, egui::FontId::proportional(26.0), egui::Color32::WHITE);
        }
    }
}

impl Studio {
    /// Keep a dropped or pasted file that has no path of its own (from a browser, a screenshot).
    fn save_upload(&self, name: &str, bytes: &[u8]) -> Option<String> {
        let dir = self.root.as_ref()?.join("app-data").join("uploads");
        std::fs::create_dir_all(&dir).ok()?;
        let clean: String = name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let path = dir.join(format!("{stamp}-{clean}"));
        std::fs::write(&path, bytes).ok()?;
        Some(path.to_string_lossy().to_string())
    }

    /// Ctrl+V: files copied in Explorer, or a picture on the clipboard (a screenshot, a copied image).
    fn paste_files(&self) -> Vec<String> {
        let Ok(mut cb) = arboard::Clipboard::new() else { return Vec::new() };
        if let Ok(list) = cb.get().file_list()
            && !list.is_empty()
        {
            return list.into_iter().map(|p| p.to_string_lossy().to_string()).collect();
        }
        if let Ok(img) = cb.get_image() {
            let (w, h) = (img.width as u32, img.height as u32);
            if let Some(buf) = image::RgbaImage::from_raw(w, h, img.bytes.into_owned()) {
                let mut png = Vec::new();
                if image::DynamicImage::ImageRgba8(buf).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).is_ok()
                    && let Some(p) = self.save_upload("pasted-picture.png", &png)
                {
                    return vec![p];
                }
            }
        }
        Vec::new()
    }
}

/// `--selftest "prompt" [--shot file.png]`: open a new chat, send the prompt, wait for the reply,
/// save a screenshot of the window and quit. Exit code 0 when the reply arrived.
pub struct SelfTest {
    pub prompt: String,
    /// Only show this open tab (0-based) and take the screenshot, without sending.
    pub tab: Option<usize>,
    pub shot: Option<String>,
    pub sent: Option<u64>,
    pub started: Instant,
    pub shooting: bool,
    pub done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl SelfTest {
    fn from_args() -> Option<Self> {
        let args: Vec<String> = std::env::args().collect();
        let at = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
        Some(Self {
            tab: at("--tab").and_then(|t| t.parse().ok()),
            prompt: at("--selftest").or_else(|| at("--tab").map(|_| String::new()))?,
            shot: at("--shot"),
            sent: None,
            started: Instant::now(),
            shooting: false,
            done: Default::default(),
        })
    }
}

impl Studio {
    fn selftest(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.selftest.take() else { return };
        if st.done.load(std::sync::atomic::Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.selftest = Some(st);
            return;
        }
        let timeout = st.started.elapsed() > Duration::from_secs(600);
        if let Some(i) = st.tab
            && !st.shooting
            && self.restored
            && self.tabs.len() > i
        {
            self.current = i;
            if let Some([w, h]) = std::env::args().skip_while(|a| a != "--size").nth(1).and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?]))) {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
            }
            match std::env::args().skip_while(|a| a != "--page").nth(1).as_deref() {
                Some("history") => self.page = Page::History,
                Some("settings") => {
                    if self.page != Page::Settings {
                        self.page = Page::Settings;
                        self.actions.push(Action::LoadAdvanced);
                    }
                }
                _ => {}
            }
            if st.started.elapsed() > Duration::from_secs(5) {
                st.sent = Some(0);
                st.prompt.clear();
                st.tab = None;
                st.started = Instant::now() - Duration::from_secs(601);
                SELFTEST_FAILED.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            ctx.request_repaint_after(Duration::from_millis(200));
            self.selftest = Some(st);
            return;
        }
        match st.sent {
            None if self.restored && !self.tabs.is_empty() && self.engine_ok => {
                self.new_chat();
                if let Some(t) = self.tabs.last_mut() {
                    t.draft = st.prompt.clone();
                    st.sent = Some(t.local);
                    self.actions.push(Action::Send(t.local));
                }
            }
            Some(local) if !st.shooting => {
                let replied = self.tabs.iter().find(|t| t.local == local).is_some_and(|t| t.items.iter().any(|i| matches!(i, Item::Done { .. })));
                if replied || timeout {
                    if !replied && local != 0 {
                        eprintln!("selftest: no reply within 10 minutes");
                        SELFTEST_FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    st.shooting = true;
                    let done = st.done.clone();
                    let shot = st.shot.clone();
                    let ctx2 = ctx.clone();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                        if let Some(path) = shot {
                            let [w, h] = img.size();
                            let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                                let _ = buf.save(&path);
                            }
                        }
                        done.store(true, std::sync::atomic::Ordering::SeqCst);
                        ctx2.request_repaint();
                    })));
                }
            }
            _ => {}
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        self.selftest = Some(st);
    }
}

pub static SELFTEST_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Studio {
    fn poll_dictation(&mut self) {
        let Some((tab, _, rx, base)) = &mut self.dictation else { return };
        let tab = *tab;
        let mut text = None;
        let mut end = None;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                voice::Heard::Partial(t) => text = Some(format!("{base}{}{t}", if base.is_empty() || base.ends_with(' ') { "" } else { " " })),
                voice::Heard::Final(t) => {
                    if !t.is_empty() {
                        if !base.is_empty() && !base.ends_with(' ') {
                            base.push(' ');
                        }
                        base.push_str(&t);
                        base.push(' ');
                    }
                    text = Some(base.clone());
                }
                voice::Heard::Error(e) => end = Some(format!("Speech: {e}")),
                voice::Heard::Closed => end = Some(String::new()),
                voice::Heard::Ready => {}
            }
        }
        if let Some(t) = text
            && let Some(tb) = self.tab_mut(tab)
        {
            tb.draft = t;
        }
        if let Some(e) = end {
            self.dictation = None;
            if !e.is_empty() {
                self.toast(e, true);
            }
        }
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        let ctx = ui.ctx().clone();
        // Closing hides to the tray (setting tray_on_close, on by default); Quit in the tray menu really closes.
        if let Some(tray) = &self.tray {
            if tray.hwnd.load(std::sync::atomic::Ordering::SeqCst) == 0
                && let Some(h) = bubble::frame_handle(frame)
            {
                tray.hwnd.store(h, std::sync::atomic::Ordering::SeqCst);
            }
            let to_tray = self.settings()["tray_on_close"].as_bool().unwrap_or(true);
            if ctx.input(|i| i.viewport().close_requested()) && to_tray && !tray.quitting.load(std::sync::atomic::Ordering::SeqCst) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                tray.hide();
                if !self.tray_told {
                    self.tray_told = true;
                    self.toast("Code Studio is still running in the tray. Click its icon to reopen; right-click it and choose Quit to stop everything.", false);
                }
            }
        }
        while let Ok(m) = self.net.rx.try_recv() {
            self.handle(m);
        }
        if self.engine_ok && self.last_poll.elapsed() > Duration::from_millis(2500) {
            self.last_poll = Instant::now();
            self.net.get("/api/model/actual", Tag::Actual);
        }
        self.shortcuts(&ctx);
        self.poll_dictation();
        self.selftest(&ctx);
        self.draw(ui);
        self.run_actions();
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(if t.error { 9 } else { 4 }));
        // Dark text edges and shadows, and the pointer's shine, over everything drawn this frame.
        fx::deepen_text(&ctx, self.lights.pointer, theme::accent(), self.lights.shine);
        self.tell_orb();
        // The rims travel at 25 frames a second (as the WPF sweep did) while the window is shown.
        let hidden = self.tray.as_ref().is_some_and(|t| t.is_hidden());
        ctx.request_repaint_after(Duration::from_millis(if self.lights.animate && !hidden { 40 } else { 1000 }));
        self.frame_ms = self.frame_ms * 0.9 + t0.elapsed().as_secs_f32() * 1000.0 * 0.1;
    }
}

fn icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon_256.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width: w, height: h })
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--mcp-relay") {
        let port = args.get(i + 1).and_then(|p| p.parse().ok()).unwrap_or(0);
        let token = args.get(i + 2).cloned().unwrap_or_default();
        std::process::exit(mcphost::relay(port, &token));
    }
    if std::env::args().any(|a| a == "--deskdive") {
        let root = studio_core::Paths::discover().map(|p| p.root).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let port = std::env::var("CODE_STUDIO_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8765);
        return bubble::run(root, port);
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ALSAMI AI Code Studio")
        .with_app_id("AlsamiStudio")
        .with_inner_size([1480.0, 880.0])
        .with_min_inner_size([980.0, 560.0]);
    if let Some(i) = icon() {
        viewport = viewport.with_icon(i);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        persist_window: true,
        ..Default::default()
    };
    let r = eframe::run_native("AlsamiStudio", options, Box::new(|cc| Ok(Box::new(Studio::new(cc)))));
    if SELFTEST_FAILED.load(std::sync::atomic::Ordering::SeqCst) {
        std::process::exit(2);
    }
    r
}
