//! ALSAMI AI Code Studio — desktop app in Rust, drawn on the GPU (egui on wgpu: Direct3D 12 or
//! Vulkan). It talks to the Studio engine on 127.0.0.1:8765 and starts the Rust engine when none
//! is running.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bubble;
mod hang;
mod sfx;
mod menu;
mod chat;
mod fx;
mod art;
mod bginput;
mod quick;
mod cursor;
mod cursorwatch;
mod mcphost;
mod orbtray;
mod overlay;
mod md;
mod net;
mod theme;
mod tray;
mod ui;
mod chat_view;
mod cinema;
mod composer;
mod settings_page;
mod sidebar;
mod guide;
mod guide_art;
mod rtl;
mod viewer;
mod zahra_link;
mod page_dashboard;
mod page_media;
mod media_create;
mod media_trim;
mod page_providers;
mod update;
mod studio_update;
mod shots;
mod filecard;
mod files_panel;
mod winctl;
mod anim;
mod palette;
mod notify;
mod msg_style;
mod liquid;
mod tasks;
mod tips;
mod icons;
mod titlebar;
mod notewin;
mod settings_more;
mod voice;
mod voice_ui;
mod cards;
mod learning;
mod fccterm;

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
    /// Live work: phase, queue, activity, files (Ctrl+Shift+D).
    Dashboard,
    /// Images, video and music: jobs, models, memory.
    Media,
    /// Model providers (Free Claude Code): providers, models, free models.
    Providers,
}

/// Work the UI asks for; done after drawing so the UI code never fights the borrow checker.
pub enum Action {
    NewChat,
    Send(u64),
    /// Send now (Ctrl+Enter): while a task runs, end the current reply and start with this message
    SendNow(u64),
    /// a waiting message: send it now (ending the current reply), add it to the running local task, or remove it
    QueuedNow { tab: u64, id: u64 },
    QueuedJoin { tab: u64, id: u64 },
    QueuedRemove { tab: u64, id: u64 },
    /// every waiting message, together, now
    QueuedAll(u64),
    /// send these words in that chat (Retry, Explain), leaving its message box as it is
    Say { tab: u64, text: String },
    Stop(u64),
    Pause(u64, bool),
    Close(u64),
    Answer { tab: u64, idx: usize, allow: bool, scope: &'static str },
    ChangeOpts { tab: u64, fields: Map<String, Value> },
    PickFolder(u64),
    Attach(u64),
    /// put this file in the chat's message box as an attachment
    AttachPath { tab: u64, path: String },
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
    /// show a page (Settings from the mic's menu)
    Open(Page),
    /// pick the Whisper model folder for dictation
    PickSpeechModel,
    /// give a chat a new title
    Rename(u64, String),
    /// a new chat that carries on from this one (a fork of its session)
    Continue(u64),
    /// the whole chat as Markdown on the clipboard
    CopyChat(u64),
    /// open a saved .md chat in a new chat
    OpenMd,
    /// stop every running chat
    KillAll,
    /// save where cloud chats run (chat only, this PC, SSH)
    CloudConfigure(Map<String, Value>),
    /// put a quote of a message at the end of the message box
    Quote { tab: u64, text: String },
    /// your last message back in the message box, to change and send again
    EditAgain { tab: u64, text: String },
    /// the provider's usage ran out: switch this chat to another model and carry on
    SwitchAndContinue { tab: u64, model: String },
    /// ChatGPT through the local bridge: "login" (then wait for it), "logout" or "status"
    ChatGpt(&'static str),
    /// ask for the plan usage of Claude and ChatGPT again (Refresh)
    Limits { force: bool },
    /// the PC is short of memory: end this program (asked to close first)
    RamEnd { tab: u64, name: String },
    /// …or end nothing and let the task wait for memory by itself
    RamWait(u64),
    RamDismiss(u64),
    /// a short message at the bottom (Saved…, Copied…)
    Toast(String),
    /// send a request reviewed in the side chat to the main chat
    SendToMain { tab: u64, text: String },
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

pub struct Studio {
    /// for Zahra's pointer hints from outside a frame
    pub ctx: egui::Context,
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
    /// when the last frame ended (the frame pacer)
    pub paced: Instant,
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
    /// what the notification window shows
    notes: Vec<notewin::Note>,
    /// The brain of the chat in front, as last told to the DeskDive orb.
    told_orb: String,
    /// Dictation into a chat's composer: (tab, live Whisper, text before dictation started).
    /// tokens used (the Dashboard), and when it was asked for
    pub usage: Value,
    pub usage_at: Option<Instant>,
    pub dictation: Option<(u64, voice::Ear, std::sync::mpsc::Receiver<voice::Heard>, String)>,
    /// replies kept by name (Tag::Data): "limits", "chatgpt", …
    pub data: std::collections::HashMap<String, Value>,
}

impl Studio {

    /// Starts a reply for a message already shown in the chat (a new message, a steer that found the task
    /// finished, or the message waiting for the running reply to end).
    fn send_now(&mut self, local: u64, text: String, files: Vec<String>) {
        let Some(t) = self.tab_mut(local) else { return };
        let id = t.id.clone();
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

    /// Ends the running reply and starts with this message (already shown in the chat) once it has ended.
    fn redirect_with(&mut self, local: u64, text: String, files: Vec<String>) {
        let Some(t) = self.tab_mut(local) else { return };
        let id = t.id.clone();
        t.after_turn = Some((text, files));
        t.phase = "Updating your request".into();
        t.items.push(Item::Note { kind: NoteKind::Info, text: "Ending the current reply to start with this message\u{2026}".into() });
        self.net.post(&format!("/api/session/{id}/redirect"), json!({}), Tag::Quiet);
    }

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
        if brain == self.told_orb || demo_mode() {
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
        titlebar::round_corners(cc);
        titlebar::accept_drops(cc);
        theme::fonts(&cc.egui_ctx);
        theme::style(&cc.egui_ctx);
        let net = Net::new(cc.egui_ctx.clone());
        let port = net.port;
        let root = studio_core::Paths::discover().map(|p| p.root);
        if !demo_mode() {
            net.start_engine(root.clone());
            if SelfTest::from_args().is_none() && std::env::var_os("STUDIO_NO_UPDATE").is_none() {
                studio_update::start_check(root.clone(), cc.egui_ctx.clone(), true);
            }
        }
        Self {
            ctx: cc.egui_ctx.clone(),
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
            paced: Instant::now(),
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
            notes: Vec::new(),
            told_orb: String::new(),
            dictation: None,
            usage: Value::Null,
            usage_at: None,
            data: Default::default(),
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
        // the starred defaults of the model picker win: model, and its effort and memory preset
        let stars = &st["picker_defaults"];
        let known = |id: &str| self.state["models"].as_array().is_some_and(|a| a.iter().any(|m| m["id"].as_str() == Some(id)));
        if let Some(m) = stars["model"].as_str().filter(|m| known(m)) {
            tab.opts.insert("model".into(), m.into());
        }
        let model = tab.opts.get("model").and_then(Value::as_str).unwrap_or_default().to_string();
        for k in ["effort", "preset"] {
            if let Some(v) = stars["values"][model.as_str()][k].as_str() {
                tab.opts.insert(k.into(), v.into());
            }
        }
        let o = tab.opts.clone();
        self.tabs.push(tab);
        self.current = self.tabs.len() - 1;
        self.page = Page::Chat;
        let body = json!({"model": o.get("model"), "preset": o.get("preset"), "effort": o.get("effort"), "mode": st["mode"], "fresh_chat": true});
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
        tab.claude = session.clone();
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
                crate::guide::point_at(&self.ctx, "engine", crate::guide::Spot::Fix, "The engine didn\u{2019}t start \u{2014} see Settings \u{25B8} Engine");
                self.toast(e, true);
            }
            Msg::Event { tab, ev } => {
                let mut note_out: Vec<(u64, Option<String>, Option<(String, bool)>)> = Vec::new();
                let current = self.tabs.get(self.current).map(|t| t.local);
                let focused = self.ctx.input(|i| i.focused);
                let sounds = self.settings()["sounds"].as_bool().unwrap_or(true);
                let flash = self.settings()["notify"].as_bool().unwrap_or(true);
                let page_chat = self.page == Page::Chat;
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                    let asks_before = t.asks.len();
                    let helpers_before = t.helpers();
                    let had_text = t.items.iter().rev().take_while(|i| !matches!(i, crate::chat::Item::User { .. })).any(|i| matches!(i, crate::chat::Item::Assistant { text, .. } if !text.is_empty()));
                    t.apply(&ev);
                    let here = Some(t.local) == current && page_chat;
                    // the sound feedback, as the old Studio played it
                    {
                        let kind = ev["type"].as_str().unwrap_or_default();
                        let inner = ev["event"]["type"].as_str().unwrap_or_default();
                        let delta = ev["event"]["delta"]["type"].as_str().unwrap_or_default();
                        let top = ev.get("parent_tool_use_id").is_none_or(Value::is_null);
                        if kind == "stream_event" && top && here {
                            if inner == "content_block_delta" && matches!(delta, "text_delta" | "input_json_delta") {
                                sfx::typing();
                            }
                            if inner == "content_block_start" && ev["event"]["content_block"]["type"] == "tool_use" {
                                sfx::play("step", 400);
                            }
                        }
                        if kind == "stream_event" && top && here && inner == "content_block_delta" && delta == "text_delta" && !had_text {
                            sfx::play("receive", 800);
                        }
                        let failed = ev["is_error"] == true || ev["subtype"].as_str().is_some_and(|s| s.starts_with("error"));
                        if kind == "result" {
                            sfx::play(if failed { "error" } else { "done" }, 800);
                        } else if kind == "app_error" || kind == "limit" {
                            sfx::play("error", 800);
                        }
                        if t.asks.len() > asks_before {
                            sfx::play("permission", 600);
                        }
                        match ev["subtype"].as_str().unwrap_or_default() {
                            "task_started" if kind == "system" => sfx::play("agent-start", 500),
                            "task_notification" if kind == "system" && !matches!(ev["status"].as_str(), Some("running" | "pending")) => sfx::play("agent-done", 500),
                            _ => {}
                        }
                    }
                    if here {
                        t.unread = false;
                    }
                    // tell you when it finished or needs you, unless you are watching this chat
                    if !here || !focused {
                        let kind = ev["type"].as_str().unwrap_or_default();
                        let failed = ev["is_error"] == true || ev["subtype"].as_str().is_some_and(|s| s.starts_with("error"));
                        let cue = if helpers_before > 0 && t.helpers() == 0 && !t.busy {
                            Some(notify::Cue::Agents)
                        } else if t.asks.len() > asks_before || kind == "ram_low" {
                            Some(notify::Cue::Needs)
                        } else if kind == "result" {
                            Some(if failed { notify::Cue::Error } else { notify::Cue::Done })
                        } else if kind == "app_error" || kind == "limit" {
                            Some(notify::Cue::Error)
                        } else {
                            None
                        };
                        if let Some(c) = cue {
                            notify::cue(c, false && sounds, flash, focused);
                            t.notes += 1;
                        }
                        // the notification window: a finished reply, or each new prompt
                        if kind == "result" {
                            let last = t.items.iter().rev().find_map(|i| match i {
                                crate::chat::Item::Assistant { text, .. } if !text.trim().is_empty() => Some(text.clone()),
                                _ => None,
                            });
                            let text = last.unwrap_or_else(|| ev["result"].as_str().unwrap_or_default().to_string());
                            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
                            let mut preview: String = flat.chars().take(220).collect();
                            if flat.chars().count() > 220 {
                                preview.push('\u{2026}');
                            }
                            note_out.push((t.local, None, Some((preview, failed))));
                        }
                        for a in t.asks.iter().skip(asks_before) {
                            note_out.push((t.local, Some(a.request_id.clone()), None));
                        }
                    }
                    if ev["type"] == "result" {
                        if Some(t.local) != current || self.page != Page::Chat {
                            let title: String = t.title.chars().take(28).collect();
                            crate::guide::point_at(&self.ctx, &format!("tab-{}", t.local), crate::guide::Spot::Finished, &format!("Finished: {title}"));
                        }
                        // Keep History fresh for the sidebar titles.
                        self.net.get("/api/history", Tag::Quiet);
                    }
                }
                for (local, ask, reply) in note_out {
                    if let Some(id) = ask {
                        self.note_ask(local, id);
                    }
                    if let Some((preview, failed)) = reply {
                        self.note_reply(local, preview, failed);
                    }
                }
                // the reply ended: the message that was waiting for it goes out now
                let waiting = self.tabs.iter_mut().find(|t| t.id == tab && !t.busy).and_then(|t| t.after_turn.take().map(|m| (t.local, m)));
                if let Some((local, (text, files))) = waiting {
                    self.send_now(local, text, files);
                } else if let Some(local) = self.tabs.iter().find(|t| t.id == tab && !t.busy && !t.hold_queue && !t.queued.is_empty()).map(|t| t.local) {
                    // the task finished: the messages that waited for it go out, together
                    self.run(Action::QueuedAll(local));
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
                (Tag::Usage, Ok(v)) => self.usage = v,
                (Tag::Usage, Err(e)) => self.usage = json!({"error": e}),
                (Tag::RamEnd { local, name }, r) => {
                    if let Some(ram) = self.tab_mut(local).and_then(|t| t.ram.as_mut()) {
                        match r {
                            Ok(v) if v["ok"] == true => {
                                ram.status = format!(
                                    "Ended {name}: {} MB freed, {:.1} GB free now. The task continues by itself.",
                                    v["freed"].as_u64().unwrap_or(0),
                                    v["free"].as_u64().unwrap_or(0) as f64 / 1024.0
                                );
                            }
                            Ok(v) => {
                                ram.settled = false;
                                ram.status = v["error"].as_str().unwrap_or("It could not be ended.").to_string();
                            }
                            Err(e) => {
                                ram.settled = false;
                                ram.status = e;
                            }
                        }
                    }
                }
                (Tag::Data(k), Ok(v)) => {
                    self.data.insert(k, v);
                }
                (Tag::Data(k), Err(e)) => {
                    self.data.insert(k, json!({"error": e}));
                }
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
                (Tag::Steer { local, text }, r) => match r {
                    // the task ended just before the message arrived: send it as a new message
                    Ok(v) if v["stage"] == "idle" => {
                        if self.tab_mut(local).is_some_and(|t| !t.busy) {
                            self.send_now(local, text, Vec::new());
                        } else if let Some(t) = self.tab_mut(local) {
                            t.after_turn = Some((text, Vec::new()));
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if let Some(t) = self.tab_mut(local) {
                            t.items.push(Item::Note { kind: NoteKind::Error, text: format!("Update not sent. {e}") });
                            if t.draft.trim().is_empty() {
                                t.draft = text;
                            }
                        }
                    }
                },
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
                (Tag::SidePartial { local }, Ok(v)) => {
                    if let Some(t) = self.tab_mut(local)
                        && t.side.waiting
                    {
                        t.side.partial = v["partial"].as_str().map(str::to_string);
                    }
                }
                (Tag::Side { local }, r) => {
                    let page_chat = self.page == Page::Chat;
                    let here = self.tabs.get(self.current).map(|t| t.local) == Some(local);
                    if let Some(t) = self.tab_mut(local) {
                        t.side.waiting = false;
                        t.side.partial = None;
                        let (q, model, for_main) = t.side.pending.take().unwrap_or_default();
                        match r {
                            Ok(v) => {
                                let a = v["answer"].as_str().unwrap_or_default().to_string();
                                t.side.items.push((false, a.clone()));
                                t.side.log.push((model, q, a.clone()));
                                if t.side.log.len() > 12 {
                                    t.side.log.remove(0);
                                }
                                if for_main && !a.trim().is_empty() {
                                    t.side.for_main = Some(a);
                                }
                            }
                            Err(e) => {
                                t.side.items.push((false, format!("\u{26A0} {e}")));
                                if t.side.draft.is_empty() {
                                    t.side.draft = q;
                                }
                            }
                        }
                        if !(here && page_chat && t.side.open) {
                            self.toast("Side answer ready", false);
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
        let force = matches!(a, Action::SendNow(_));
        let a = if let Action::SendNow(local) = a { Action::Send(local) } else { a };
        match a {
            Action::NewChat => self.new_chat(),
            Action::Say { tab, text } => {
                let Some(t) = self.tab_mut(tab) else { return };
                let draft = std::mem::replace(&mut t.draft, text);
                let files = std::mem::take(&mut t.files);
                self.run(Action::Send(tab));
                if let Some(t) = self.tab_mut(tab) {
                    t.draft = draft;
                    t.files = files;
                }
            }
            Action::Send(local) => {
                sfx::play("send", 120);
                let shift = force || self.ctx.input(|i| i.modifiers.shift);
                // fix-it hints: what will stop this message from working
                let local_model = self.tabs.iter().find(|t| t.local == local).is_some_and(|t| t.is_local());
                let model_state = self.actual["state"].as_str().unwrap_or_default().to_string();
                if !self.engine_ok {
                    crate::guide::point_at(&self.ctx, "engine", crate::guide::Spot::Fix, "The engine isn\u{2019}t running yet \u{2014} it starts here");
                } else if local_model && !model_state.is_empty() && !matches!(model_state.as_str(), "ready" | "loading") {
                    crate::guide::point_at(&self.ctx, "run-pill", crate::guide::Spot::Fix, "Local model not loaded \u{2014} right-click here to load it");
                }
                // a command the app knows (/model, /effort, /side…) runs here instead of being sent
                let typed = self.tabs.iter().find(|t| t.local == local).map(|t| t.draft.trim().to_string()).unwrap_or_default();
                if typed.starts_with('/') && !typed.contains('\n') && self.slash(local, &typed) {
                    if let Some(t) = self.tab_mut(local) {
                        t.draft.clear();
                    }
                    return;
                }
                let Some(t) = self.tab_mut(local) else { return };
                let text = t.draft.trim().to_string();
                let files = std::mem::take(&mut t.files);
                if text.is_empty() && files.is_empty() {
                    return;
                }
                t.draft.clear();
                t.suggestion = None;
                t.ideas.clear();
                t.new_from = None;
                t.limit = None;
                if t.title == "New chat" || t.title == "Chat" {
                    t.title = text.chars().take(48).collect();
                }
                let (id, busy, is_local) = (t.id.clone(), t.busy, t.is_local());
                let _ = is_local;
                if busy && !id.is_empty() {
                    if shift {
                        // Ctrl+Enter (or Shift): end the current reply and start with this message
                        t.items.push(Item::User { text: text.clone(), files: files.clone() });
                        self.redirect_with(local, text, files);
                    } else {
                        // it waits until the task finishes; the notice by the message box lists it
                        t.next_queued += 1;
                        let qid = t.next_queued;
                        t.queued.push(crate::chat::Queued { id: qid, text, files });
                    }
                    return;
                }
                t.hold_queue = false;
                t.items.push(Item::User { text: text.clone(), files: files.clone() });
                self.send_now(local, text, files);
            }
            // turned into Send (with force) above
            Action::SendNow(_) => {}
            Action::QueuedNow { tab, id } | Action::QueuedJoin { tab, id } | Action::QueuedRemove { tab, id } => {
                let join = matches!(a, Action::QueuedJoin { .. });
                let remove = matches!(a, Action::QueuedRemove { .. });
                let Some(t) = self.tab_mut(tab) else { return };
                let Some(at) = t.queued.iter().position(|q| q.id == id) else { return };
                let q = t.queued.remove(at);
                if remove {
                    if t.draft.trim().is_empty() {
                        t.draft = q.text; // back in the message box, in case you want to change it
                    }
                    return;
                }
                t.items.push(Item::User { text: q.text.clone(), files: q.files.clone() });
                let (busy, sid) = (t.busy, t.id.clone());
                if busy && join && q.files.is_empty() && !sid.is_empty() {
                    self.net.post(&format!("/api/session/{sid}/steer"), json!({"text": q.text}), Tag::Steer { local: tab, text: q.text });
                } else if busy {
                    self.redirect_with(tab, q.text, q.files);
                } else {
                    self.send_now(tab, q.text, q.files);
                }
            }
            Action::QueuedAll(tab) => {
                let Some(t) = self.tab_mut(tab) else { return };
                if t.queued.is_empty() {
                    return;
                }
                let all = std::mem::take(&mut t.queued);
                t.hold_queue = false;
                let text = all.iter().map(|q| q.text.as_str()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n\n");
                let files: Vec<String> = all.into_iter().flat_map(|q| q.files).collect();
                t.items.push(Item::User { text: text.clone(), files: files.clone() });
                if t.busy {
                    self.redirect_with(tab, text, files);
                } else {
                    self.send_now(tab, text, files);
                }
            }
            Action::Stop(local) => {
                sfx::play("stop", 120);
                if let Some(t) = self.tab_mut(local) {
                    t.hold_queue = true; // stopped on purpose: the waiting messages wait for you
                }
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
                sfx::play("close", 120);
                crate::fccterm::close(local);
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
                let question = ask.tool == "AskUserQuestion";
                if question {
                    input["answers"] = Value::Object(ask.answers.clone());
                }
                let label = if question {
                    if allow {
                        let lines: Vec<String> = ask.answers.iter().map(|(q, a)| format!("{}: {}", q.chars().take(80).collect::<String>(), a.as_str().unwrap_or_default())).collect();
                        format!("Answered:\n{}", lines.join("\n"))
                    } else {
                        "Skipped the questions: the AI decides".to_string()
                    }
                } else if allow {
                    format!("Allowed {}", ask.tool)
                } else {
                    format!("Declined {}", ask.tool)
                };
                t.items.push(Item::Note { kind: NoteKind::Info, text: label });
                t.phase = "Working".into();
                let id = t.id.clone();
                let mut body = json!({"request_id": ask.request_id, "allow": allow, "input": input, "scope": scope,
                                  "suggestions": ask.suggestions, "tool_name": ask.tool});
                if question && !allow {
                    body["message"] = "The user skipped the questions: decide these yourself with common sense, say what you chose, and go on.".into();
                }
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
            Action::AttachPath { tab, path } => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.local == tab)
                    && !t.files.contains(&path)
                {
                    t.files.push(path);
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
                sfx::play("send", 120);
                let Some(t) = self.tab_mut(tab) else { return };
                let mut q = t.side.draft.trim().to_string();
                if q.eq_ignore_ascii_case("/main") {
                    // fold the side chat and go back to the main one
                    t.side.draft.clear();
                    t.side.open = false;
                    self.ctx.memory_mut(|m| m.request_focus(egui::Id::new(("composer", tab))));
                    return;
                }
                if q.is_empty() || t.id.is_empty() {
                    return;
                }
                if t.side.waiting {
                    self.toast("A side answer is pending. Draft kept.", false);
                    return;
                }
                if q.chars().count() > 8000 {
                    self.toast("Shorten the question to 8,000 characters.", true);
                    return;
                }
                let draft_main = chat::wants_main_draft(&q);
                if draft_main && q.to_lowercase().starts_with("/main ") {
                    q = q[6..].trim().to_string();
                }
                let model = t.model();
                let keep = if draft_main { 12 } else { 2 };
                let mine: Vec<&(String, String, String)> = t.side.log.iter().filter(|l| l.0 == model).collect();
                let hist: Vec<Value> = mine[mine.len().saturating_sub(keep)..].iter().map(|l| json!({"question": l.1, "answer": l.2})).collect();
                t.side.draft.clear();
                t.side.items.push((true, q.clone()));
                t.side.waiting = true;
                t.side.partial = None;
                t.side.for_main = None;
                t.side.pending = Some((q.clone(), model.clone(), draft_main));
                let (id, local_chat) = (t.id.clone(), t.is_local());
                let rid = format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
                let body = json!({"text": q, "request_id": rid, "model": model, "history": hist, "draft_main": draft_main});
                let (http, base, tx, ctx) = (self.net.http.clone(), self.net.base.clone(), self.net.tx.clone(), self.net.ctx.clone());
                // local chats stream the answer as it is written (NDJSON); others answer at once
                self.net.rt.spawn(async move {
                    use futures_util::StreamExt;
                    let mut req = http.post(format!("{base}/api/session/{id}/sidequestion")).json(&body).timeout(Duration::from_secs(if local_chat { 260 } else { 100 }));
                    if local_chat {
                        req = req.header("Accept", "application/x-ndjson");
                    }
                    let result: Result<Value, String> = async {
                        let resp = req.send().await.map_err(|e| if e.is_timeout() { "Side reply timed out. Your main task was left running.".to_string() } else { e.to_string() })?;
                        let ndjson = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.contains("ndjson"));
                        if !ndjson {
                            let v: Value = resp.json().await.map_err(|e| e.to_string())?;
                            return match v["error"].as_str() {
                                Some(e) => Err(e.to_string()),
                                None => Ok(v),
                            };
                        }
                        let mut body = resp.bytes_stream();
                        let mut buf: Vec<u8> = Vec::new();
                        while let Some(chunk) = body.next().await {
                            buf.extend_from_slice(&chunk.map_err(|e| e.to_string())?);
                            while let Some(nl) = buf.iter().position(|b| *b == b'\n') {
                                let line: Vec<u8> = buf.drain(..=nl).collect();
                                let Ok(row) = serde_json::from_slice::<Value>(&line) else { continue };
                                if let Some(e) = row["error"].as_str() {
                                    return Err(e.to_string());
                                }
                                if row["answer"].is_string() {
                                    return Ok(row);
                                }
                                if let Some(p) = row["partial"].as_str().filter(|p| !p.is_empty()) {
                                    let _ = tx.send(Msg::Reply { tag: Tag::SidePartial { local: tab }, result: Ok(json!({"partial": p})) });
                                    ctx.request_repaint();
                                }
                            }
                        }
                        Err("The side reply ended early. Your question is saved.".into())
                    }
                    .await;
                    let _ = tx.send(Msg::Reply { tag: Tag::Side { local: tab }, result });
                    ctx.request_repaint();
                });
            }
            Action::SendToMain { tab, text } => {
                let text = text.trim().to_string();
                if text.is_empty() || text.starts_with('/') || text.chars().count() > 32000 {
                    return;
                }
                if let Some(t) = self.tab_mut(tab) {
                    t.side.for_main = None;
                }
                self.run(Action::Say { tab, text });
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
            Action::SaveSettings(fields) => {
                // show the change at once; the engine's copy follows
                if !self.state["settings"].is_object() {
                    self.state["settings"] = json!({});
                }
                if let Some(s) = self.state["settings"].as_object_mut() {
                    for (k, v) in &fields {
                        s.insert(k.clone(), v.clone());
                    }
                }
                self.net.post("/api/settings", Value::Object(fields), Tag::Saved)
            }
            Action::Auth(act) => self.net.post("/api/auth", json!({"action": act}), Tag::Note("A sign-in window opened".into())),
            // the recogniser, microphone, model and languages chosen in the mic's menu (voice_ui.rs)
            Action::Dictate(tab) => self.dictate(tab),
            Action::Open(page) => {
                if page == Page::Settings && self.page != Page::Settings {
                    self.actions.push(Action::LoadAdvanced);
                }
                self.page = page;
            }
            Action::PickSpeechModel => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Choose a Whisper model folder (it has a model.bin)").pick_folder() {
                    if dir.join("model.bin").is_file() {
                        let mut f = Map::new();
                        f.insert("dictation_model".into(), dir.to_string_lossy().to_string().into());
                        self.run(Action::SaveSettings(f));
                    } else {
                        self.toast("That folder has no model.bin. Choose the folder of a Whisper model (for example large-v3-turbo).", true);
                    }
                }
            }
            Action::Rename(tab, title) => {
                let title: String = title.trim().chars().take(200).collect();
                if title.is_empty() {
                    return;
                }
                if let Some(t) = self.tab_mut(tab) {
                    t.title = title.clone();
                    let id = t.id.clone();
                    if !id.is_empty() {
                        self.net.post(&format!("/api/session/{id}/title"), json!({"title": title}), Tag::Quiet);
                    }
                }
            }
            Action::Continue(tab) => {
                let Some(src) = self.tabs.iter().find(|t| t.local == tab) else { return };
                if src.claude.is_empty() {
                    self.toast("This chat has nothing to continue from yet.", true);
                    return;
                }
                let (session, opts, title) = (src.claude.clone(), src.opts.clone(), src.title.clone());
                let local_model = opts.get("model").and_then(Value::as_str).is_some_and(|m| m.starts_with("local:"));
                let local = self.new_local();
                let title = format!("{} (continued)", title.chars().take(48).collect::<String>());
                let mut t = Tab::new(local, &title);
                t.opts = opts.clone();
                t.claude = session.clone();
                self.tabs.push(t);
                self.current = self.tabs.len() - 1;
                self.page = Page::Chat;
                // the earlier messages, then a fork of the session that picks up where it ended
                let local_q = if local_model { "&local=1" } else { "" };
                self.net.get(&format!("/api/transcript?session={session}{local_q}"), Tag::Transcript { local });
                let mut body = json!({"resume": session, "fork": true, "title": title, "fresh_chat": false});
                for k in ["model", "preset", "effort", "mode", "cwd"] {
                    if let Some(v) = opts.get(k).filter(|v| !v.is_null()) {
                        body[k] = v.clone();
                    }
                }
                self.net.post("/api/session", body, Tag::Created { local });
            }
            Action::CopyChat(tab) => {
                if let Some(t) = self.tabs.iter().find(|t| t.local == tab) {
                    let md = t.to_markdown();
                    self.ctx.copy_text(md);
                    self.toast("Copied the whole chat", false);
                }
            }
            Action::OpenMd => {
                if let Some(f) = rfd::FileDialog::new().set_title("Open a saved chat").add_filter("Markdown", &["md", "markdown", "txt"]).pick_file() {
                    self.new_chat();
                    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    if let Some(t) = self.tabs.last_mut() {
                        t.title = format!("Saved: {}", name.chars().take(40).collect::<String>());
                        t.files.push(f.to_string_lossy().to_string());
                        t.draft = "Read this saved session, then tell me where it left off and what is still to do.".into();
                    }
                }
            }
            Action::Quote { tab, text } => {
                let quoted: String = text.trim().chars().take(800).collect();
                let quoted = quoted.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n");
                if let Some(t) = self.tab_mut(tab) {
                    if !t.draft.is_empty() && !t.draft.ends_with('\n') {
                        t.draft.push('\n');
                    }
                    t.draft.push_str(&format!("{quoted}\n\n"));
                }
                self.ctx.memory_mut(|m| m.request_focus(egui::Id::new(("composer", tab))));
            }
            Action::EditAgain { tab, text } => {
                if let Some(t) = self.tab_mut(tab) {
                    t.draft = text;
                }
                self.ctx.memory_mut(|m| m.request_focus(egui::Id::new(("composer", tab))));
            }
            Action::CloudConfigure(fields) => {
                if let Some(s) = self.state["settings"].as_object_mut() {
                    for (k, v) in &fields {
                        s.insert(k.clone(), v.clone());
                    }
                }
                self.net.post("/api/cloud/configure", Value::Object(fields), Tag::Saved)
            }
            Action::KillAll => {
                self.net.post("/api/kill", json!({}), Tag::Note("Stopped every running chat".into()));
                for t in &mut self.tabs {
                    if t.busy {
                        t.paused = false;
                    }
                }
            }
            Action::SwitchAndContinue { tab, model } => {
                let mut f = Map::new();
                f.insert("model".into(), model.clone().into());
                if let Some(t) = self.tab_mut(tab) {
                    t.limit = None;
                    t.opts.insert("model".into(), model.clone().into());
                    if !t.id.is_empty() {
                        t.busy = true;
                        t.started = Some(Instant::now());
                        t.phase = "Switching model".into();
                        t.items.push(Item::Note { kind: NoteKind::Info, text: format!("Switched to {model} and carrying on") });
                        let id = t.id.clone();
                        self.net.post(&format!("/api/session/{id}/settings"), json!({"model": model, "continue": true}), Tag::Quiet);
                    }
                }
                self.net.post("/api/settings", Value::Object(f), Tag::Quiet);
            }
            Action::RamEnd { tab, name } => {
                if let Some(r) = self.tab_mut(tab).and_then(|t| t.ram.as_mut()) {
                    r.settled = true;
                    r.status = format!("Ending {name}\u{2026} (it is asked to close first, so it can save)");
                }
                self.net.post("/api/ram/end", json!({"name": name}), Tag::RamEnd { local: tab, name });
            }
            Action::Toast(t) => self.toast(t, false),
            Action::RamWait(tab) => {
                if let Some(r) = self.tab_mut(tab).and_then(|t| t.ram.as_mut()) {
                    r.settled = true;
                    r.status = "OK: nothing is ended. The task waits and goes on by itself when enough memory is free (closing any program yourself also helps).".into();
                }
            }
            Action::RamDismiss(tab) => {
                if let Some(t) = self.tab_mut(tab) {
                    t.ram = None;
                }
            }
            Action::Limits { force } => {
                self.data.insert("limits".into(), json!({"loading": true}));
                self.net.post("/api/limits", json!({"force": force}), Tag::Data("limits".into()));
            }
            Action::ChatGpt(act) if act == "login" => {
                // the sign-in page opens in the browser; check every 2 s (up to 3 minutes) until it is connected
                let (http, base, tx, ctx) = (self.net.http.clone(), self.net.base.clone(), self.net.tx.clone(), self.net.ctx.clone());
                self.toast("ChatGPT sign-in is opening in your browser. When it says you\u{2019}re signed in, its models appear in the model menu.", false);
                self.net.rt.spawn(async move {
                    let post = |act: &'static str| {
                        let (http, base) = (http.clone(), base.clone());
                        async move {
                            match http.post(format!("{base}/api/chatgpt")).json(&json!({"action": act})).send().await {
                                Ok(r) => r.json::<Value>().await.unwrap_or_default(),
                                Err(e) => json!({"error": e.to_string()}),
                            }
                        }
                    };
                    let r = post("login").await;
                    if let Some(e) = r["error"].as_str() {
                        let _ = tx.send(Msg::Reply { tag: Tag::Data("chatgpt".into()), result: Err(format!("ChatGPT sign-in: {e}")) });
                        ctx.request_repaint();
                        return;
                    }
                    for _ in 0..90 {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        let st = post("status").await;
                        if st["connected"] == true {
                            let who = st["email"].as_str().map(|e| format!(" as {e}")).unwrap_or_default();
                            let _ = tx.send(Msg::Reply { tag: Tag::Data("chatgpt".into()), result: Ok(st) });
                            let _ = tx.send(Msg::Reply { tag: Tag::Note(format!("ChatGPT connected{who}.")), result: Ok(json!({})) });
                            if let Ok(r) = http.get(format!("{base}/api/state")).send().await
                                && let Ok(v) = r.json::<Value>().await
                            {
                                let _ = tx.send(Msg::Reply { tag: Tag::State, result: Ok(v) });
                            }
                            ctx.request_repaint();
                            return;
                        }
                    }
                });
            }
            Action::ChatGpt(act) => {
                if act == "logout" {
                    self.data.insert("chatgpt".into(), json!({"connected": false, "loading": true}));
                }
                self.net.post("/api/chatgpt", json!({"action": act}), Tag::Data("chatgpt".into()));
                if act == "logout" {
                    self.net.get("/api/state", Tag::State);
                }
            }
            Action::DeskDive => match crate::zahra_link::toggle(self.net.port) {
                Ok(m) => self.toast(m, false),
                Err(e) => self.toast(e, true),
            },
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let local = self.tabs.get(self.current).map(|t| t.local);
        let mut focus = None;
        let mut palette = false;
        ctx.input_mut(|i| {
            if self.page != Page::Chat && !crate::page_media::dialog_open() && i.consume_key(Modifiers::NONE, Key::Escape) {
                self.page = Page::Chat;
            }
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
                // Esc in the side chat goes back to the main chat; it never stops the task
                if self.page == Page::Chat && self.tabs.get(self.current).is_some_and(|t| t.side.open) && i.consume_key(Modifiers::NONE, Key::Escape) {
                    if let Some(t) = self.tabs.get_mut(self.current) {
                        t.side.open = false;
                    }
                    focus = Some(egui::Id::new(("composer", l)));
                }
                if self.page == Page::Chat && i.consume_key(Modifiers::NONE, Key::Escape) && self.tabs.get(self.current).is_some_and(|t| t.busy) {
                    self.actions.push(Action::Stop(l));
                }
                if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C) {
                    self.actions.push(Action::CopyChat(l));
                }
                if i.consume_key(Modifiers::COMMAND, Key::L) {
                    self.page = Page::Chat;
                    focus = Some(egui::Id::new(("composer", l)));
                }
                if i.consume_key(Modifiers::COMMAND, Key::M) {
                    self.actions.push(Action::Dictate(l));
                }
                if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::D) {
                    self.page = if self.page == Page::Dashboard { Page::Chat } else { Page::Dashboard };
                }
                if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::P) {
                    palette = true;
                }
                if i.consume_key(Modifiers::COMMAND, Key::W) {
                    self.actions.push(Action::Close(l));
                }
            }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K) {
                self.actions.push(Action::UnloadModel);
            }
        });
        if let Some(id) = focus {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        if palette {
            crate::palette::open(ctx);
        }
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
            let pasted = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_)) || matches!(e, egui::Event::Key { key: Key::V, pressed: true, modifiers, .. } if modifiers.command));
            (drops, pasted)
        });
        // Ctrl+V with only files (or nothing as text) on the clipboard sends the toolkit no event at
        // all, so the keys themselves are read here; the menu's "Paste" asks for the same
        let ctrl_v = {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
            static WAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            let down = ctx.input(|i| i.focused) && unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 && GetAsyncKeyState(b'V' as i32) < 0 };
            down && !WAS.swap(down, std::sync::atomic::Ordering::SeqCst) || { WAS.store(down, std::sync::atomic::Ordering::SeqCst); false }
        };
        let asked = ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("paste-files-now"))).unwrap_or(false);
        let pasted = pasted || ctrl_v || asked;
        incoming.extend(titlebar::take_drops());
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
        // files dropped on the sidebar start a new chat, named after the first one (as in the WPF Studio)
        let sidebar_w = if self.narrow { 66.0 } else { 260.0 } + 9.0;
        let over_sidebar = || notify::cursor_in_window().is_some_and(|(x, _)| x / ctx.pixels_per_point() < sidebar_w);
        let dropped_new = !incoming.is_empty() && over_sidebar();
        if pasted && self.page == Page::Chat {
            incoming.extend(self.paste_files());
        }
        if !incoming.is_empty() {
            if dropped_new || self.page != Page::Chat || self.tabs.get(self.current).is_none() {
                self.new_chat();
                if dropped_new
                    && let Some(t) = self.tabs.get_mut(self.current)
                    && let Some(name) = std::path::Path::new(&incoming[0]).file_name()
                {
                    t.title = name.to_string_lossy().chars().take(48).collect();
                }
            }
            if let Some(t) = self.tabs.get_mut(self.current) {
                for f in incoming {
                    // a pasted path became an attachment: it does not stay in the message as text
                    for form in [f.clone(), format!("\"{f}\"")] {
                        if t.draft.contains(&form) {
                            t.draft = t.draft.replacen(&form, "", 1).trim().to_string();
                        }
                    }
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
            // two places: the sidebar starts a new chat, the rest attaches to this one
            let side = egui::Rect::from_min_max(screen.min, egui::pos2(screen.min.x + sidebar_w, screen.max.y)).shrink(10.0);
            let r = egui::Rect::from_min_max(egui::pos2(screen.min.x + sidebar_w, screen.min.y), screen.max).shrink(28.0);
            let on_side = over_sidebar();
            let (hot, cold) = (egui::Stroke::new(2.5, theme::VIOLET), egui::Stroke::new(1.0, theme::VIOLET.gamma_multiply(0.5)));
            p.rect_stroke(r, egui::CornerRadius::same(22), if on_side { cold } else { hot }, egui::StrokeKind::Inside);
            // an animated frame: dashes marching round the drop area, a bouncing arrow, and the
            // names of the files on their way (notes in .md are read by the AI as text)
            let t = ctx.input(|i| i.time) as f32;
            if !on_side {
                let inner = r.shrink(8.0);
                let pts = [inner.left_top(), inner.right_top(), inner.right_bottom(), inner.left_bottom(), inner.left_top()];
                let (dash, gap) = (14.0_f32, 10.0_f32);
                let mut off = (t * 40.0) % (dash + gap);
                for w in pts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let len = a.distance(b);
                    let dir = (b - a) / len.max(1.0);
                    let mut d = -off;
                    while d < len {
                        let s0 = d.max(0.0);
                        let s1 = (d + dash).min(len);
                        if s1 > s0 {
                            p.line_segment([a + dir * s0, a + dir * s1], egui::Stroke::new(2.0, theme::accent2().gamma_multiply(0.7)));
                        }
                        d += dash + gap;
                    }
                    off = (off + len) % (dash + gap);
                }
                let bounce = (t * 5.0).sin().abs() * 14.0;
                let arrow = egui::pos2(r.center().x, r.center().y - 70.0 - bounce);
                p.circle_filled(arrow, 30.0, theme::VIOLET.gamma_multiply(0.25));
                p.text(arrow, egui::Align2::CENTER_CENTER, "\u{2B07}", egui::FontId::proportional(30.0), egui::Color32::WHITE);
            }
            p.text(r.center(), egui::Align2::CENTER_CENTER, if n > 1 { format!("Drop {n} files to attach them") } else { "Drop to attach".to_string() }, egui::FontId::proportional(26.0), egui::Color32::WHITE);
            let names: Vec<String> = ctx.input(|i| i.raw.hovered_files.iter().filter_map(|f| f.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string())).collect());
            if !on_side && !names.is_empty() {
                let md = names.iter().filter(|n| { let l = n.to_lowercase(); l.ends_with(".md") || l.ends_with(".markdown") }).count();
                let mut line = names.iter().take(4).map(|n| { let short: String = n.chars().take(32).collect(); if crate::filecard::is_image(n) { format!("\u{1F5BC} {short}") } else if n.to_lowercase().ends_with(".md") { format!("\u{1F4DD} {short}") } else { format!("\u{1F4C4} {short}") } }).collect::<Vec<_>>().join("    ");
                if names.len() > 4 {
                    line.push_str(&format!("    +{}", names.len() - 4));
                }
                p.text(r.center() + egui::vec2(0.0, 38.0), egui::Align2::CENTER_CENTER, line, egui::FontId::proportional(15.0), egui::Color32::from_white_alpha(220));
                if md > 0 {
                    let note = if md == 1 { "Markdown note: the AI reads it as text".to_string() } else { format!("{md} Markdown notes: the AI reads them as text") };
                    p.text(r.center() + egui::vec2(0.0, 64.0), egui::Align2::CENTER_CENTER, note, egui::FontId::proportional(13.5), theme::accent2());
                }
            }
            if on_side {
                p.rect_filled(side, egui::CornerRadius::same(16), theme::VIOLET.gamma_multiply(0.18));
            }
            p.rect_stroke(side, egui::CornerRadius::same(16), if on_side { hot } else { cold }, egui::StrokeKind::Inside);
            let galley = p.layout(if self.narrow { "New\nchat".into() } else { "Drop here to start\na new chat".into() }, egui::FontId::proportional(if self.narrow { 13.0 } else { 17.0 }), egui::Color32::WHITE, side.width() - 12.0);
            p.galley(side.center() - galley.size() / 2.0, galley, egui::Color32::WHITE);
            ctx.request_repaint_after(Duration::from_millis(16));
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
        // a copied path (or several) to pictures or videos on this PC ("Copy as path" in Explorer)
        if let Ok(text) = cb.get_text() {
            const MEDIA: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv"];
            let paths: Vec<String> = text
                .lines()
                .map(|l| l.trim().trim_matches('"').to_string())
                .filter(|l| !l.is_empty())
                .collect();
            if !paths.is_empty()
                && paths.iter().all(|p| {
                    let path = std::path::Path::new(p);
                    path.is_file() && path.extension().and_then(|e| e.to_str()).is_some_and(|e| MEDIA.contains(&e.to_lowercase().as_str()))
                })
            {
                return paths;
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
            { crate::crash_log(concat!("CLOSE sent by main.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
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
            // `STUDIO_SHOT_TABS=1`: chats in every state (working, waiting, error, finished unread) for the sidebar shot;
            // `STUDIO_SHOT_NARROW=1` the thin sidebar; `STUDIO_SHOT_TABMENU=1` the first chat's right-click menu
            if std::env::var_os("STUDIO_SHOT_TABS").is_some() && !self.tabs.iter().any(|t| t.title.starts_with("Recreate my desk")) {
                for (k, title) in ["Recreate my desk setup as a walkable 3D room with every detail", "بناء لعبة منصات ثلاثية الأبعاد", "Fix the build error in the audio exporter", "Storyboard for the 30 second trailer"].iter().enumerate() {
                    let local = self.new_local();
                    let mut t = Tab::new(local, title);
                    match k {
                        0 => { t.busy = true; t.status = "Writing scene.html".into(); }
                        1 => t.asks.push(crate::chat::Ask { request_id: "shot".into(), tool: "AskUserQuestion".into(), input: json!({}), suggestions: Vec::new(), answers: Default::default() }),
                        2 => t.items.push(Item::Note { kind: crate::chat::NoteKind::Error, text: "failed".into() }),
                        _ => { t.items.push(Item::Done { secs: 1.0, tps: None, out_tokens: 1, cost: None, subtype: "success".into(), in_tokens: 1 }); t.unread = true; }
                    }
                    self.tabs.push(t);
                }
            }
            if std::env::var_os("STUDIO_SHOT_NARROW").is_some() {
                self.narrow = true;
            }
            if std::env::var_os("STUDIO_SHOT_TABMENU").is_some()
                && let Some(t) = self.tabs.get(1)
            {
                let at = egui::pos2(if self.narrow { 50.0 } else { 150.0 }, 220.0);
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(("tab-menu", t.local)), at));
            }
            // `STUDIO_SHOT_MSG=<file>`: show that text as your message in the shot (layout checks)
            if let Some(text) = std::env::var("STUDIO_SHOT_MSG").ok().and_then(|f| std::fs::read_to_string(f).ok())
                && let Some(t) = self.tabs.get_mut(i)
                && !t.items.iter().any(|x| matches!(x, Item::User { text: had, .. } if *had == text.replace("\r\n", "\n")))
            {
                t.items.push(Item::User { text: text.replace("\r\n", "\n"), files: Vec::new() });
            }
            // `STUDIO_SHOT_ASK=<json file>`: a waiting questionnaire (AskUserQuestion input) in the shot
            if let Some(input) = std::env::var("STUDIO_SHOT_ASK").ok().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|j| serde_json::from_str::<Value>(&j).ok())
                && let Some(t) = self.tabs.get_mut(i)
                && t.asks.is_empty()
            {
                t.asks.push(crate::chat::Ask { request_id: "studio-clarify-shot".into(), tool: "AskUserQuestion".into(), input, suggestions: Vec::new(), answers: Default::default() });
            }
            // `STUDIO_SHOT_QUEUED=<file>`: a running task with these messages waiting (one per line)
            if let Some(text) = std::env::var("STUDIO_SHOT_QUEUED").ok().and_then(|f| std::fs::read_to_string(f).ok())
                && let Some(t) = self.tabs.get_mut(i)
                && t.queued.is_empty()
            {
                t.busy = true;
                t.started.get_or_insert_with(Instant::now);
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    t.next_queued += 1;
                    t.queued.push(crate::chat::Queued { id: t.next_queued, text: line.to_string(), files: Vec::new() });
                }
                if std::env::var_os("STUDIO_SHOT_QUEUED_OPEN").is_some() {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new(("queued-open", t.local)), true));
                }
                if std::env::var_os("STUDIO_SHOT_QUEUED_GOTO").is_some() {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new(("queued-goto", t.local)), 1u64));
                }
            }
            // `STUDIO_SHOT_NOTE=<file>`: a long error note (layout checks)
            if let Some(text) = std::env::var("STUDIO_SHOT_NOTE").ok().and_then(|f| std::fs::read_to_string(f).ok())
                && let Some(t) = self.tabs.get_mut(i)
            {
                t.items.push(Item::Note { kind: crate::chat::NoteKind::Error, text: text.replace("\r\n", "\n") });
            }
            // `STUDIO_SHOT_REPLY=<file>`: a reply from the AI (link and button checks)
            if let Some(text) = std::env::var("STUDIO_SHOT_REPLY").ok().and_then(|f| std::fs::read_to_string(f).ok())
                && let Some(t) = self.tabs.get_mut(i)
            {
                t.items.push(Item::Assistant { text: text.replace("\r\n", "\n"), thinking: String::new(), cache: None, model: None });
            }
            // `STUDIO_SHOT_BRAIN=1`: run the brain check, for the Settings shot
            if std::env::var_os("STUDIO_SHOT_BRAIN").is_some() && !self.data.contains_key("brain-health") {
                self.data.insert("brain-health".into(), json!({"pending": true}));
                self.net.get("/api/brain/health", crate::net::Tag::Data("brain-health".into()));
            }
            // `STUDIO_SHOT_DONE=1`: a finished reply with its numbers, for the stats line
            if std::env::var_os("STUDIO_SHOT_DONE").is_some()
                && let Some(t) = self.tabs.get_mut(i)
            {
                t.items.push(Item::Done { secs: 48.3, tps: Some(71.0), out_tokens: 3420, cost: None, subtype: "success".into(), in_tokens: 18_950 });
            }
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
    /// STUDIO_GUIDE_DEMO=<an image>: a local, unsaved demo chat (no engine) whose new reply, image
    /// and permission card arrive a few seconds apart, to watch Zahra's pointer visit each.
    fn guide_demo(&mut self, ctx: &egui::Context) {
        let Some(image) = guide_demo_image() else { return };
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let secs = START.get_or_init(Instant::now).elapsed().as_secs_f32();
        let step_id = egui::Id::new("guide-demo-step");
        let step = ctx.data(|d| d.get_temp::<u32>(step_id)).unwrap_or(0);
        ctx.request_repaint_after(Duration::from_millis(200));
        let due = [0.5, 9.0, 13.0, 17.0, 21.0, 25.0, 29.0, 33.0];
        if step as usize >= due.len() || secs < due[step as usize] {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(step_id, step + 1));
        match step {
            0 => {
                let local = self.new_local();
                let mut t = Tab::new(local, "Zahra pointer demo");
                t.items.push(Item::User { text: "Make me a poster and tell me where it is.".into(), files: Vec::new() });
                self.tabs.push(t);
                self.current = self.tabs.len() - 1;
                self.page = Page::Chat;
            }
            1 => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.title == "Zahra pointer demo") {
                    t.items.push(Item::Assistant {
                        text: "Done. The poster is saved at `C:\\Users\\Public\\Pictures\\poster.png`, and the font came from [Google Fonts](https://fonts.google.com).".into(),
                        thinking: String::new(),
                        cache: None,
                        model: None,
                    });
                }
            }
            2 => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.title == "Zahra pointer demo") {
                    t.items.push(Item::Media { path: image });
                }
            }
            4 => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.title == "Zahra pointer demo") {
                    t.items.push(Item::Tool { id: "d1".into(), name: "Edit".into(), input: r#"{"file_path": "C:\\src\\poster.rs", "old_string": "a"}"#.into(), result: Some("ok".into()), error: false, agent: false });
                }
            }
            5 => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.title == "Zahra pointer demo") {
                    t.items.push(Item::Note { kind: NoteKind::Error, text: "The image tool stopped: out of GPU memory.".into() });
                }
            }
            6 => {
                let local = self.new_local();
                let mut t = Tab::new(local, "Background chat");
                t.items.push(Item::User { text: "Summarise the log".into(), files: Vec::new() });
                self.tabs.push(t);
                crate::guide::point_at(ctx, &format!("tab-{local}"), crate::guide::Spot::Finished, "Finished: Background chat");
            }
            7 => crate::guide::point_at(ctx, "engine", crate::guide::Spot::Fix, "The engine isn\u{2019}t running yet \u{2014} it starts here"),
            _ => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.title == "Zahra pointer demo") {
                    t.asks.push(chat::Ask {
                        request_id: "guide-demo".into(),
                        tool: "Bash".into(),
                        input: json!({"command": "del poster-draft.png", "description": "Delete the draft poster"}),
                        suggestions: Vec::new(),
                        answers: Map::new(),
                    });
                }
            }
        }
    }

    /// STUDIO_ANIM_DEMO=<folder>: every activity animation in a gallery, over a busy chat scrolled
    /// to the top (so the floating status and its arrow show). Saves `anim-1.png`, `anim-2.png`.
    fn anim_demo(&mut self, ctx: &egui::Context) {
        let Some(dir) = std::env::var("STUDIO_ANIM_DEMO").ok().filter(|p| !p.is_empty()) else { return };
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let secs = START.get_or_init(Instant::now).elapsed().as_secs_f32();
        // the gallery, drawn each frame
        egui::Area::new(egui::Id::new("anim-gallery")).order(egui::Order::Tooltip).fixed_pos(egui::pos2(330.0, 70.0)).show(ctx, |ui| {
            egui::Frame::new().fill(fx::rgb(0x14161B)).corner_radius(14).inner_margin(14).show(ui, |ui| {
                egui::Grid::new("anim-grid").spacing(egui::vec2(18.0, 10.0)).show(ui, |ui| {
                    for (i, a) in anim::Activity::ALL.iter().enumerate() {
                        ui.vertical_centered(|ui| {
                            anim::show(ui, *a, 48.0, egui::Color32::TRANSPARENT);
                            ui.label(egui::RichText::new(a.label()).size(11.0).color(theme::muted()));
                        });
                        if i % 6 == 5 {
                            ui.end_row();
                        }
                    }
                });
            });
        });
        let step_id = egui::Id::new("anim-demo-step");
        let step = ctx.data(|d| d.get_temp::<u32>(step_id)).unwrap_or(0);
        ctx.request_repaint_after(Duration::from_millis(50));
        let due = [0.5, 3.0, 3.7, 5.0];
        if step as usize >= due.len() || secs < due[step as usize] {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(step_id, step + 1));
        let shot = |name: &str| {
            let path = std::path::Path::new(&dir).join(name);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size();
                let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    let _ = buf.save(&path);
                }
            })));
        };
        match step {
            0 => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1400.0, 900.0)));
                let local = self.new_local();
                let mut t = Tab::new(local, "Animations");
                for k in 0..14 {
                    t.items.push(Item::User { text: format!("Step {k}: please carry on"), files: Vec::new() });
                    t.items.push(Item::Assistant { text: "Working on it. ".repeat(30), thinking: String::new(), cache: None, model: None });
                }
                t.items.push(Item::Tool { id: "1".into(), name: "PowerShell".into(), input: r#"{"command":"Invoke-WebRequest https://example.com/model.bin -OutFile model.bin"}"#.into(), result: None, error: false, agent: false });
                t.busy = true;
                t.started = Some(Instant::now());
                self.tabs.push(t);
                self.current = self.tabs.len() - 1;
                self.page = Page::Chat;
            }
            1 => shot("anim-1.png"),
            2 => shot("anim-2.png"),
            _ => { crate::crash_log(concat!("CLOSE sent by main.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) },
        }
    }

    /// STUDIO_FEATURE_DEMO=<folder>: the usage-limit card, command hints, the palette and the
    /// rename box, on a local unsaved chat (no engine). Saves `limit.png`, `palette.png`, `rename.png`.
    fn feature_demo(&mut self, ctx: &egui::Context) {
        let Some(dir) = std::env::var("STUDIO_FEATURE_DEMO").ok().filter(|p| !p.is_empty()) else { return };
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let secs = START.get_or_init(Instant::now).elapsed().as_secs_f32();
        let step_id = egui::Id::new("feature-demo-step");
        let step = ctx.data(|d| d.get_temp::<u32>(step_id)).unwrap_or(0);
        ctx.request_repaint_after(Duration::from_millis(100));
        let due = [0.5, 2.5, 3.0, 4.5, 5.0, 6.5, 7.0, 9.0, 10.0];
        if step as usize >= due.len() || secs < due[step as usize] {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(step_id, step + 1));
        let shot = |name: &str| {
            let path = std::path::Path::new(&dir).join(name);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size();
                let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    let _ = buf.save(&path);
                }
            })));
        };
        match step {
            0 => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1400.0, 900.0)));
                self.state["models"] = json!([
                    {"id": "claude:opus", "label": "Claude Opus 5.5", "group": "Claude"},
                    {"id": "chatgpt:gpt-5", "label": "GPT-5", "group": "ChatGPT"},
                    {"id": "local:qwen4-nvfp4", "label": "Qwen4 35B A3B NVFP4", "group": "This PC"}
                ]);
                let other = self.new_local();
                let mut o = Tab::new(other, "Background build");
                o.busy = true;
                self.tabs.push(o);
                let local = self.new_local();
                let mut t = Tab::new(local, "Refactor the parser");
                t.opts.insert("model".into(), "claude:opus".into());
                t.items.push(Item::User { text: "Refactor the parser into smaller functions".into(), files: Vec::new() });
                t.items.push(Item::Note { kind: NoteKind::Error, text: "Usage limit reached: your plan's limit resets at 18:00".into() });
                t.limit = Some("Your plan's limit resets at 18:00.".into());
                t.draft = "/re".into();
                self.tabs.push(t);
                self.current = self.tabs.len() - 1;
                self.page = Page::Chat;
            }
            1 => shot("limit.png"),
            2 => {
                crate::palette::open(ctx);
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("palette-filter"), "mo".to_string()));
            }
            3 => shot("palette.png"),
            4 => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("palette-open"), false));
                let local = self.tabs[self.current].local;
                crate::sidebar::ask_rename(ctx, local, "Refactor the parser".into());
            }
            5 => shot("rename.png"),
            6 => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("rename-chat"), None::<(u64, String)>));
                if let Some(o) = self.tabs.first_mut() {
                    o.items.push(Item::Tool { id: "w".into(), name: "Write".into(), input: format!(r#"{{"file_path":"{}"}}"#, std::env::current_exe().map(|p| p.display().to_string().replace('\\', "/")).unwrap_or_default()), result: Some("ok".into()), error: false, agent: false });
                    o.items.push(Item::Tool { id: "g".into(), name: "Grep".into(), input: r#"{"pattern":"fn main"}"#.into(), result: None, error: false, agent: false });
                    o.phase = "Searching the code".into();
                    o.started = Some(Instant::now());
                }
                self.usage = json!({"compare_with": "Claude Sonnet", "prices_per_mtok": {"in": 3, "out": 15}, "periods": {"today": {"total_tokens": 1250000, "replies": 42, "local_replies": 30, "sessions": 5, "input_tokens": 900000, "output_tokens": 350000, "cache_read_tokens": 2000000, "cache_write_tokens": 120000, "claude_cost_usd": 8.4}, "all": {"total_tokens": 98000000, "replies": 5400, "local_replies": 3900, "sessions": 310, "input_tokens": 70000000, "output_tokens": 28000000, "cache_read_tokens": 150000000, "cache_write_tokens": 9000000, "claude_cost_usd": 612.5}}});
                self.usage_at = Some(Instant::now());
                self.page = Page::Dashboard;
            }
            7 => shot("dash.png"),
            _ => { crate::crash_log(concat!("CLOSE sent by main.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) },
        }
    }

    /// STUDIO_STYLE_DEMO=<folder>: one short conversation in every message style, a picture each
    /// (`<style>.png`). STUDIO_THEME_DEMO picks the look.
    fn style_demo(&mut self, ctx: &egui::Context) {
        let Some(dir) = std::env::var("STUDIO_STYLE_DEMO").ok().filter(|p| !p.is_empty()) else { return };
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let secs = START.get_or_init(Instant::now).elapsed().as_secs_f32();
        let step_id = egui::Id::new("style-demo-step");
        let step = ctx.data(|d| d.get_temp::<u32>(step_id)).unwrap_or(0) as usize;
        ctx.request_repaint_after(Duration::from_millis(100));
        let styles = crate::msg_style::STYLES;
        if secs < 0.6 + step as f32 * 0.7 {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(step_id, step as u32 + 1));
        if step == 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1300.0, 860.0)));
            let local = self.new_local();
            self.state["models"] = json!([{"id": "claude:opus", "label": "Claude Opus 5.5", "group": "Claude"}, {"id": "claude:sonnet", "label": "Claude Sonnet 5.5", "group": "Claude"}, {"id": "local:qwen4-nvfp4", "label": "Qwen4 35B A3B NVFP4", "group": "This PC"}]);
            self.state["efforts_by"] = json!({"claude": ["low", "medium", "high", "xhigh", "max"]});
            let mut t = Tab::new(local, "Soften the chair design");
            t.opts.insert("model".into(), "claude:opus".into());
            t.opts.insert("effort".into(), std::env::var("STUDIO_EFFORT_DEMO").unwrap_or_else(|_| "high".into()).into());
            t.items.push(Item::Done { secs: 12.0, tps: Some(84.0), out_tokens: 1260, cost: None, subtype: "success".into(), in_tokens: 21_400 });
            t.items.push(Item::User { text: "Can we soften the chair design?".into(), files: Vec::new() });
            t.items.push(Item::Assistant { text: "Round the backrest and wrap it in **mint bouclé**. Keep the legs in pale oak, and lower the seat by 2 cm so it feels deeper.".into(), thinking: String::new(), cache: None, model: Some("claude-opus-5-5".into()) });
            t.items.push(Item::User { text: "ممكن نخلي اللون أدفى شوية؟".into(), files: Vec::new() });
            t.items.push(Item::Assistant { text: "أكيد. جرّب **بيج كريمي** مع خشب أفتح، وسيب الأرجل زي ما هي.".into(), thinking: String::new(), cache: None, model: Some("claude-opus-5-5".into()) });
            self.tabs.push(t);
            self.current = self.tabs.len() - 1;
            self.page = Page::Chat;
            if let Ok(q) = std::env::var("STUDIO_SETTINGS_DEMO") {
                self.page = Page::Settings;
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("settings-search"), q));
            }
            if let Ok(kind) = std::env::var("STUDIO_FORM_DEMO") {
                if let Some(t) = self.tabs.last_mut() {
                    t.opts.insert("cloud_target".into(), "pc".into());
                }
                crate::tasks::open(ctx, &kind, local);
            }
            return;
        }
        let k = step - 1;
        if k >= styles.len() * 2 {
            { crate::crash_log(concat!("CLOSE sent by main.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
            return;
        }
        let id = styles[k / 2].0;
        if k % 2 == 0 {
            if let Some(s) = self.state.get_mut("settings").and_then(Value::as_object_mut) {
                s.insert("message_layout".into(), id.into());
            } else {
                self.state["settings"] = json!({"message_layout": id});
            }
        } else {
            let path = std::path::Path::new(&dir).join(format!("{id}.png"));
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size();
                let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    let _ = buf.save(&path);
                }
            })));
        }
    }

    /// STUDIO_SIDEBOX_SHOTS=<folder>: a chat with the side chat open, one picture per message-box
    /// look (`side0.png` .. `side6.png`), then closes.
    fn sidebox_demo(&mut self, ctx: &egui::Context) {
        let Some(dir) = std::env::var("STUDIO_SIDEBOX_SHOTS").ok().filter(|p| !p.is_empty()) else { return };
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let secs = START.get_or_init(Instant::now).elapsed().as_secs_f32();
        let step_id = egui::Id::new("sidebox-demo-step");
        let step = ctx.data(|d| d.get_temp::<u32>(step_id)).unwrap_or(0) as usize;
        ctx.request_repaint_after(Duration::from_millis(50));
        if secs < 0.8 + step as f32 * 0.9 {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(step_id, step as u32 + 1));
        if step == 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1300.0, 860.0)));
            let local = self.new_local();
            self.state["models"] = json!([{"id": "local:swift-qwen4-mxfp8", "label": "Swift Qwen4 35B", "group": "This PC"}]);
            let mut t = Tab::new(local, "Build the landing page");
            t.opts.insert("model".into(), "local:swift-qwen4-mxfp8".into());
            t.items.push(Item::User { text: "Build a landing page for the bakery with a menu section.".into(), files: Vec::new() });
            t.items.push(Item::Assistant { text: "I made **index.html** with a hero, the menu in three columns and an order button. Styles are in **site.css**.".into(), thinking: String::new(), cache: None, model: Some("swift-qwen4".into()) });
            t.side.open = true;
            t.side.items.push((true, "Why three columns and not two?".into()));
            t.side.items.push((false, "Three fit the bread, cakes and drinks groups, and they fold to one column on phones.".into()));
            t.side.draft = "Could the menu use photos?".into();
            // with STUDIO_SHOT_QUEUED: the main chat runs and has messages waiting (list open)
            if let Some(text) = std::env::var("STUDIO_SHOT_QUEUED").ok().and_then(|f| std::fs::read_to_string(f).ok()) {
                t.busy = true;
                t.started = Some(Instant::now());
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    t.next_queued += 1;
                    t.queued.push(crate::chat::Queued { id: t.next_queued, text: line.to_string(), files: Vec::new() });
                }
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(("queued-open", local)), std::env::var_os("STUDIO_SHOT_QUEUED_OPEN").is_some()));
            }
            self.tabs.push(t);
            self.current = self.tabs.len() - 1;
            self.page = Page::Chat;
            crate::composer::SIDEBOX.store(0, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        let k = step - 1;
        if k >= 8 * 2 {
            { crate::crash_log(concat!("CLOSE sent by main.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
            return;
        }
        if k % 2 == 0 {
            crate::composer::SIDEBOX.store((k / 2).min(6) as u8, std::sync::atomic::Ordering::Relaxed);
            // the last picture: the main chat's own box, side chat closed
            if k / 2 == 7 && let Some(t) = self.tabs.last_mut() {
                t.side.open = false;
                t.draft = "Make the order button bigger".into();
            }
        } else {
            let name = if k / 2 == 7 { "main.png".to_string() } else { format!("side{}.png", k / 2) };
            let path = std::path::Path::new(&dir).join(name);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size();
                let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    let _ = buf.save(&path);
                }
            })));
        }
    }

    /// STUDIO_RTL_DEMO=<folder>: a local, unsaved Arabic chat (no engine). Saves `wide.png` and
    /// `narrow.png` of this window into the folder, then closes.
    fn rtl_demo(&mut self, ctx: &egui::Context) {
        let Some(dir) = std::env::var("STUDIO_RTL_DEMO").ok().filter(|p| !p.is_empty()) else { return };
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let secs = START.get_or_init(Instant::now).elapsed().as_secs_f32();
        let step_id = egui::Id::new("rtl-demo-step");
        let step = ctx.data(|d| d.get_temp::<u32>(step_id)).unwrap_or(0);
        ctx.request_repaint_after(Duration::from_millis(100));
        let due = [0.5, 1.0, 4.0, 5.0, 8.0, 8.5, 9.5, 10.0, 11.0, 12.0];
        if step as usize >= due.len() || secs < due[step as usize] {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(step_id, step + 1));
        let shot = |name: &str| {
            let path = std::path::Path::new(&dir).join(name);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size();
                let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    let _ = buf.save(&path);
                }
            })));
        };
        match step {
            0 => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1400.0, 900.0)));
                let local = self.new_local();
                let mut t = Tab::new(local, "شرح ملف الإعدادات في Code Studio");
                t.items.push(Item::User { text: "ممكن تشرح لي ملف config.toml؟ وإيه أحسن إعداد للسرعة (Q8)؟".into(), files: Vec::new() });
                t.items.push(Item::Assistant {
                    text: "## ملف الإعدادات\n\nالملف `config.toml` بيحدد الموديل والسرعة. افتحه من `C:\\Users\\Public\\config.toml` أو اقرأ [الشرح الكامل](https://example.com/docs) قبل ما تغيّر حاجة.\n\n\
                           أهم الإعدادات (بالترتيب):\n\n1. **الموديل**: اختار Qwen أو Gemma حسب الذاكرة (VRAM).\n2. **السياق**: 32768 كفاية لأغلب الشغل.\n3. **الطبقات على الكارت**: خليها كلها لو الذاكرة تسمح.\n\n\
                           - ملاحظة قصيرة\n- English item inside an Arabic list\n\n\
                           | الإعداد | القيمة | ليه |\n|---|---|---|\n| threads | 16 | عدد أنوية المعالج |\n| batch | 512 | أسرع في القراءة |\n\n\
                           ```toml\n# الموديل الأساسي\nmodel = \"qwen4-nvfp4\"  # أسرع واحد\n```\n\n\
                           This paragraph is in English, so it stays left to right as before."
                        .into(),
                    thinking: "المستخدم عايز يعرف الإعدادات. I will list the key options first.".into(),
                    cache: None,
                    model: None,
                });
                t.draft = "اكتب لي سكريبت (Python) يقيس السرعة".into();
                self.tabs.push(t);
                self.current = self.tabs.len() - 1;
                self.page = Page::Chat;
            }
            1 => {
                // the caret at the end of the Arabic draft, which sits on the left
                let id = egui::Id::new(("composer", self.tabs[self.current].local));
                ctx.memory_mut(|m| m.request_focus(id));
                let n = self.tabs[self.current].draft.chars().count();
                let mut st = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text_selection::CCursorRange::one(egui::text::CCursor::new(n))));
                st.store(ctx, id);
            }
            2 => shot("wide.png"),
            3 => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(980.0, 900.0))),
            4 => shot("narrow.png"),
            5 | 7 => {
                // 5: the word «سكريبت» selected; 7: the caret inside «Python», after «Pyt»
                let id = egui::Id::new(("composer", self.tabs[self.current].local));
                ctx.memory_mut(|m| m.request_focus(id));
                let mut st = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
                let range = if step == 5 {
                    egui::text_selection::CCursorRange::two(egui::text::CCursor::new(8), egui::text::CCursor::new(14))
                } else {
                    egui::text_selection::CCursorRange::one(egui::text::CCursor::new(19))
                };
                st.cursor.set_char_range(Some(range));
                st.store(ctx, id);
            }
            6 => shot("select.png"),
            8 => shot("caret.png"),
            _ => { crate::crash_log(concat!("CLOSE sent by main.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) },
        }
    }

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
                voice::Heard::Ready | voice::Heard::Speech => {}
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
    fn on_exit(&mut self) {
        crate::zahra_link::on_exit();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        notify::set_window(crate::bubble::frame_handle(frame));
        let t0 = Instant::now();
        step(0);
        FRAME_AT.store(STARTED.get().map(|s| s.elapsed().as_millis() as u64).unwrap_or(0).max(1), std::sync::atomic::Ordering::Relaxed);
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
        step(1);
        while let Ok(m) = self.net.rx.try_recv() {
            self.handle(m);
        }
        // a Studio update: tell once when one is found, close when the installer helper took over
        {
            let st = studio_update::status();
            if let Some(r) = &st.offer
                && self.data.get("update-told").and_then(Value::as_str) != Some(r.version.as_str())
            {
                self.data.insert("update-told".into(), r.version.clone().into());
                self.toast(format!("Code Studio {} is available \u{2014} Settings \u{25B8} About to install it", r.version), false);
            }
            if st.quit {
                if let Some(t) = &self.tray {
                    t.quitting.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                { crate::crash_log(concat!("CLOSE sent by main.rs:", line!())); ctx.send_viewport_cmd(egui::ViewportCommand::Close) };
            }
        }
        step(2);
        if self.engine_ok && self.last_poll.elapsed() > Duration::from_millis(2500) {
            self.last_poll = Instant::now();
            self.net.get("/api/model/actual", Tag::Actual);
        }
        step(3);
        self.shortcuts(&ctx);
        step(4);
        self.poll_dictation();
        step(5);
        self.selftest(&ctx);
        self.guide_demo(&ctx);
        self.rtl_demo(&ctx);
        self.anim_demo(&ctx);
        self.feature_demo(&ctx);
        self.style_demo(&ctx);
        self.sidebox_demo(&ctx);
        step(6);
        self.palette(&ctx);
        step(7);
        self.learning(&ctx);
        crate::sidebar::rename_dialog(&ctx, &mut self.actions);
        step(8);
        self.notifications(&ctx);
        // the taskbar badge: new replies and prompts you have not seen yet
        step(9);
        notify::set_badge(self.tabs.iter().map(|t| t.notes as usize).sum());
        // the quick-action forms (open a website, summarize a video)
        let target = self.settings()["cloud_target"].as_str().unwrap_or("chat").to_string();
        let tabs: Vec<(u64, bool, String)> = self.tabs.iter().map(|t| (t.local, t.is_local(), t.opts.get("cloud_target").and_then(Value::as_str).unwrap_or(&target).to_string())).collect();
        step(10);
        crate::tasks::show(&ctx, |id| {
            let (local, route) = tabs.iter().find(|t| t.0 == id).map(|t| (t.1, t.2.clone())).unwrap_or((false, target.clone()));
            (local || route == "pc", !local && route == "ssh")
        }, &mut self.actions);
        crate::guide::set_enabled(self.settings().get("zahra_pointer").and_then(Value::as_bool).unwrap_or(true));
        // the model picker reads its starred defaults and the ChatGPT catalog (fast mode) from here
        {
            let stars = self.settings()["picker_defaults"].clone();
            let cat = self.state["chatgpt_catalog"].clone();
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("picker-stars"), stars);
                d.insert_temp(egui::Id::new("gpt-catalog"), cat);
            });
        }
        step(11);
        self.draw(ui);
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("picker-stars-changed"))).unwrap_or(false) {
            let stars = ctx.data(|d| d.get_temp::<Value>(egui::Id::new("picker-stars"))).unwrap_or_default();
            let mut f = Map::new();
            f.insert("picker_defaults".into(), stars);
            self.actions.push(Action::SaveSettings(f));
        }
        step(12);
        self.run_actions();
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(if t.error { 9 } else { 4 }));
        // Dark text edges and shadows, and the pointer's shine, over everything drawn this frame.
        step(13);
        fx::deepen_text(&ctx, self.lights.pointer, theme::accent(), self.lights.shine);
        step(14);
        self.tell_orb();
        // The rims travel at 25 frames a second (as the WPF sweep did) while the window is shown.
        let hidden = self.tray.as_ref().is_some_and(|t| t.is_hidden());
        ctx.request_repaint_after(Duration::from_millis(if self.lights.animate && !hidden { if self.lights.all_still() { 200 } else { 40 } } else { 1000 }));
        self.frame_ms = self.frame_ms * 0.9 + t0.elapsed().as_secs_f32() * 1000.0 * 0.1;
        step(15);
        sfx::configure(self.settings()["sounds"].as_bool().unwrap_or(true), self.settings()["sound_volume"].as_f64().unwrap_or(0.6) as f32);
        sfx::ui_feedback(&ctx);
        self.pace(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            QUIT_ASKED.store(true, std::sync::atomic::Ordering::Relaxed); crash_log("the window was asked to close");
        }
        // the frame is done: the freeze watch waits for the next one
        FRAME_AT.store(0, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Studio {
    /// Frames only as fast as they're needed. While you move the mouse over the window, type,
    /// scroll or click: full speed. Animations alone: 40 a second in front, 12 in the background,
    /// 4 minimized. Without this, one spinning ring kept a whole CPU core and the compositor busy,
    /// which made the mouse pointer stutter everywhere on a GPU already loaded by the local model.
    fn pace(&mut self, ctx: &egui::Context) {
        let (input, focused, minimized) = ctx.input(|i| {
            let input = !i.events.is_empty() || i.pointer.is_moving() || i.pointer.any_down() || i.smooth_scroll_delta != egui::Vec2::ZERO;
            (input, i.viewport().focused.unwrap_or(true), i.viewport().minimized.unwrap_or(false))
        });
        let hidden = self.tray.as_ref().is_some_and(|t| t.is_hidden());
        let every = if minimized || hidden { 0.25 } else if input { 0.0 } else if focused { 1.0 / 40.0 } else { 1.0 / 12.0 };
        let since = self.paced.elapsed().as_secs_f64();
        if every > since {
            std::thread::sleep(Duration::from_secs_f64((every - since).min(0.25)));
        }
        self.paced = Instant::now();
    }
}

fn icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon_256.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width: w, height: h })
}

/// Where the Studio writes what went wrong: internal errors (with the file and line) and frames
/// that froze, so a crash or "Not responding" can be traced. `app-data\studio-crash.log`.
fn crash_log(line: &str) {
    if let Some(p) = studio_core::Paths::discover() {
        let f = p.data.join("studio-crash.log");
        if std::fs::metadata(&f).is_ok_and(|m| m.len() > 512 * 1024) {
            let _ = std::fs::rename(&f, p.data.join("studio-crash.old.log"));
        }
        use std::io::Write;
        if let Ok(mut h) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = writeln!(h, "[{now}] {line}");
        }
    }
}

/// The time the last frame started, for the freeze watch (milliseconds since start; 0 = not yet).
/// Someone asked the app to close (the X with the tray off, Quit, an update): a normal end.
static QUIT_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Which step of the frame is running, for the freeze log.
static STEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const STEPS: [&str; 16] = ["start", "engine messages", "engine poll", "shortcuts", "dictation", "demos", "palette", "learning", "notifications", "taskbar badge", "task forms", "draw", "actions", "text shading", "orb", "pacer"];
fn step(n: usize) {
    STEP.store(n, std::sync::atomic::Ordering::Relaxed);
}
/// A finer "where", inside draw: a static text (pointer and length), read by the freeze watch.
static AT_PTR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static AT_LEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(crate) fn at(s: &'static str) {
    AT_LEN.store(0, std::sync::atomic::Ordering::SeqCst);
    AT_PTR.store(s.as_ptr() as usize, std::sync::atomic::Ordering::SeqCst);
    AT_LEN.store(s.len(), std::sync::atomic::Ordering::SeqCst);
}
fn at_now() -> &'static str {
    let (p, n) = (AT_PTR.load(std::sync::atomic::Ordering::SeqCst), AT_LEN.load(std::sync::atomic::Ordering::SeqCst));
    if p == 0 || n == 0 {
        return "";
    }
    // SAFETY: p and n always come from one &'static str (n is cleared before p changes)
    unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(p as *const u8, n)) }
}
static FRAME_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn watch_for_crashes() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        crash_log(&format!("CRASH at {at}: {msg} (thread {})", std::thread::current().name().unwrap_or("?")));
        prev(info);
    }));
    STARTED.get_or_init(Instant::now);
    // a frame that takes more than 4 seconds: the window shows "Not responding"
    std::thread::spawn(|| {
        let mut told = 0u64;
        loop {
            std::thread::sleep(Duration::from_millis(1000));
            let at = FRAME_AT.load(std::sync::atomic::Ordering::Relaxed);
            let now = STARTED.get().map(|s| s.elapsed().as_millis() as u64).unwrap_or(0);
            if at > 0 && now.saturating_sub(at) > 4000 && told != at {
                told = at;
                crash_log(&format!("FREEZE: stuck {:.1} s in \"{}\" / \"{}\"", (now - at) as f64 / 1000.0, STEPS.get(STEP.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(&"?"), at_now()));
                crash_log(&format!("where the window is stuck:\n{}", hang::ui_stack()));
            }
        }
    });
}

fn main() -> eframe::Result {
    hang::mark_ui_thread();
    watch_for_crashes(); crash_log(&format!("STARTED {:?}", std::env::args().skip(1).collect::<Vec<_>>()));
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--mcp-relay") {
        let port = args.get(i + 1).and_then(|p| p.parse().ok()).unwrap_or(0);
        let token = args.get(i + 2).cloned().unwrap_or_default();
        std::process::exit(mcphost::relay(port, &token));
    }
    let demo = demo_mode();
    // Frees the owner's cursor if a program the Studio started confines it, and logs what else does.
    // Zahra (--deskdive) uses the PC too, so she runs the same guard.
    if !demo && let Some(p) = studio_core::Paths::discover() {
        cursorwatch::start(p.root);
    }
    if std::env::args().any(|a| a == "--deskdive") {
        let root = studio_core::Paths::discover().map(|p| p.root).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        // opened on her own (not from the Studio): connect to the Studio's engine, run her own, or ask
        let link = bubble::link_mode(&root);
        let port = if link == "own" { bubble::OWN_PORT } else { std::env::var("CODE_STUDIO_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8765) };
        // SAFETY: set before any thread reads the environment.
        unsafe {
            std::env::set_var("ZAHRA_LINK_MODE", link);
            std::env::set_var("CODE_STUDIO_PORT", port.to_string());
            if link == "own" {
                std::env::set_var("ZAHRA_OWN", "1");
            } else {
                std::env::remove_var("ZAHRA_OWN");
            }
        }
        return bubble::run(root, port);
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ALSAMI AI Code Studio")
        .with_app_id("AlsamiStudio")
        .with_inner_size([1480.0, 880.0])
        .with_min_inner_size([980.0, 560.0])
        // the Studio draws its own title bar
        .with_decorations(false);
    if let Some(i) = icon() {
        viewport = viewport.with_icon(i);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        // Never wait for the screen's refresh: with the local model filling the GPU, waiting there
        // froze the window ("Not responding"). The frame pacer keeps the rate down instead. A lost or
        // timed-out frame is skipped or rebuilt rather than ending the app.
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            surface: eframe::egui_wgpu::SurfaceConfig::LOW_LATENCY,
            ..Default::default()
        },
        // smooth edges on the lights and shapes, and no banding in soft gradients
        multisampling: 4,
        dithering: true,
        persist_window: !demo,
        persistence_path: if demo { Some(std::env::temp_dir().join("alsami-guide-demo")) } else { None },
        ..Default::default()
    };
    let r = eframe::run_native("AlsamiStudio", options, Box::new(|cc| Ok(Box::new(Studio::new(cc)))));
    match &r {
        Err(e) => crash_log(&format!("ENDED with an error: {e}")),
        Ok(()) if !QUIT_ASKED.load(std::sync::atomic::Ordering::Relaxed) => crash_log("ENDED: the window went away without anyone closing it"),
        Ok(()) => {}
    }
    if SELFTEST_FAILED.load(std::sync::atomic::Ordering::SeqCst) {
        std::process::exit(2);
    }
    r
}

/// A demo runs: no engine, nothing saved.
fn demo_mode() -> bool {
    guide_demo_image().is_some() || std::env::var_os("STUDIO_RTL_DEMO").is_some() || std::env::var_os("STUDIO_ANIM_DEMO").is_some() || std::env::var_os("STUDIO_FEATURE_DEMO").is_some() || std::env::var_os("STUDIO_STYLE_DEMO").is_some()
}

/// The image for the pointer demo (STUDIO_GUIDE_DEMO), when that is set.
fn guide_demo_image() -> Option<String> {
    std::env::var("STUDIO_GUIDE_DEMO").ok().filter(|p| !p.is_empty())
}
