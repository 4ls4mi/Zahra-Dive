//! One chat tab: its Claude Code process (stream-json over stdin/stdout), the event buffer the
//! desktop reads over SSE, and Stop, Pause, Clear and settings changes.

use crate::app::App;
use crate::{model, winproc};
use base64::Engine as _;
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::Duration;
use studio_core::{catalog, history, launch, settings};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const STEER_NOTE: &str = "<studio-steer>The user sent this while you are working on the current task. Do not stop, restart \
or ask for confirmation. Begin your next reply with one short sentence that answers it or says how you will apply it, then \
fold it into the task you are already running and continue.</studio-steer>\n";

const STOPPED_NOTE: &str = "<studio-note>The user pressed Stop (or Kill) on the previous task. That task is CANCELLED: do \
not continue, resume or re-run any of it, and start no background work, unless this message clearly asks for it. Answer \
only this message; if it is unclear whether they want the old task back, ask in one short question.</studio-note>";

#[derive(Default)]
struct Events {
    list: VecDeque<Value>,
    base: u64,
    chars: usize,
}

#[derive(Default)]
pub struct Inner {
    pub opts: Map<String, Value>,
    pub claude_session: String,
    pub chat_key: String,
    pub title: String,
    pub first: String,
    pub busy: bool,
    pub local_pending: bool,
    pub halted: bool,
    pub after_stop: bool,
    pub user_turn: bool,
    pub needs_restart: bool,
    pub restarting: bool,
    pub deferred: bool,
    pub generation: u64,
    pub pid: Option<u32>,
    pub paused: bool,
    pub frozen: Vec<u32>,
    pub turn_text: String,
    pub history: Vec<(String, String)>,
    pub start_error: Option<String>,
    pub resumes: u32,
}

pub struct Session {
    pub id: String,
    app: Weak<App>,
    pub inner: parking_lot::Mutex<Inner>,
    events: parking_lot::Mutex<Events>,
    pub notify: tokio::sync::Notify,
    launch_lock: tokio::sync::Mutex<()>,
    stdin: tokio::sync::Mutex<Option<tokio::process::ChildStdin>>,
    pub closed: std::sync::atomic::AtomicBool,
}

fn s_of<'a>(o: &'a Map<String, Value>, k: &str) -> &'a str {
    o.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// A fresh folder for a new local chat, so it never reuses the last project's files.
pub fn new_workspace(app: &App) -> String {
    let base = app.paths.root.parent().unwrap_or(&app.paths.root).join("Studio-Projects");
    let name = format!("{}{}", chrono::Local::now().format("%Y%m%d-%H%M%S-"), &uuid::Uuid::new_v4().simple().to_string()[..10]);
    let dir = base.join(name);
    let _ = std::fs::create_dir_all(&dir);
    dir.to_string_lossy().into_owned()
}

impl Session {
    pub fn new(app: &Arc<App>, mut opts: Map<String, Value>) -> Arc<Self> {
        let chat_key = opts.remove("chat_key").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let title = opts.remove("title").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let claude_session = s_of(&opts, "resume").to_string();
        let s = Arc::new(Self {
            id: uuid::Uuid::new_v4().simple().to_string()[..10].to_string(),
            app: Arc::downgrade(app),
            inner: parking_lot::Mutex::new(Inner { opts, claude_session, chat_key, title, ..Default::default() }),
            events: parking_lot::Mutex::new(Events::default()),
            notify: tokio::sync::Notify::new(),
            launch_lock: tokio::sync::Mutex::new(()),
            stdin: tokio::sync::Mutex::new(None),
            closed: std::sync::atomic::AtomicBool::new(false),
        });
        s.launch(false);
        s
    }

    fn app(&self) -> Option<Arc<App>> {
        self.app.upgrade()
    }

    pub fn opts(&self) -> Map<String, Value> {
        self.inner.lock().opts.clone()
    }
    pub fn model(&self) -> String {
        s_of(&self.inner.lock().opts, "model").to_string()
    }
    pub fn is_local(&self) -> bool {
        self.model().starts_with("local:")
    }
    pub fn is_busy(&self) -> bool {
        self.inner.lock().busy
    }
    pub fn busy_or_pending(&self) -> bool {
        let i = self.inner.lock();
        i.busy || i.local_pending
    }
    pub fn claude_session(&self) -> String {
        self.inner.lock().claude_session.clone()
    }

    // ------------------------------------------------------------------ events

    pub fn emit(&self, mut ev: Value) {
        let mut e = self.events.lock();
        let seq = e.base + e.list.len() as u64;
        ev["seq"] = seq.into();
        let heavy = matches!(ev.get("type").and_then(Value::as_str), Some("assistant" | "user" | "result" | "studio_review"));
        e.chars += if heavy { ev.to_string().len() } else { 256 };
        e.list.push_back(ev);
        if e.list.len() > 4096 || (e.chars > 12_000_000 && e.list.len() > 1) {
            let trim = (e.list.len() / 2).max(1);
            e.list.drain(..trim);
            e.base += trim as u64;
            e.chars = e
                .list
                .iter()
                .map(|x| {
                    if matches!(x.get("type").and_then(Value::as_str), Some("assistant" | "user" | "result" | "studio_review")) {
                        x.to_string().len()
                    } else {
                        256
                    }
                })
                .sum();
        }
        drop(e);
        self.notify.notify_waiters();
    }

    /// Events from `seq` on; also the sequence number the next read starts at.
    pub fn events_from(&self, seq: u64) -> (Vec<Value>, u64) {
        let e = self.events.lock();
        let seq = seq.max(e.base);
        let start = (seq - e.base) as usize;
        let batch: Vec<Value> = e.list.iter().skip(start).cloned().collect();
        let next = seq + batch.len() as u64;
        (batch, next)
    }

    // ------------------------------------------------------------------ history

    pub fn remember(&self, open: bool) {
        let Some(app) = self.app() else { return };
        let (key, fields) = {
            let mut i = self.inner.lock();
            if i.claude_session.is_empty() {
                return;
            }
            if i.chat_key.is_empty() {
                i.chat_key = i.claude_session.clone();
            }
            let mut opts = Map::new();
            for k in ["model", "preset", "effort", "mode", "cwd", "cloud_target", "remote_host", "remote_port", "remote_workspace"] {
                opts.insert(k.into(), i.opts.get(k).cloned().unwrap_or(Value::Null));
            }
            let mut f = Map::new();
            f.insert("session".into(), i.claude_session.clone().into());
            f.insert("updated".into(), studio_core::now_secs().into());
            f.insert("open".into(), open.into());
            f.insert("opts".into(), Value::Object(opts));
            if !i.title.is_empty() {
                f.insert("title".into(), i.title.clone().into());
            }
            if !i.first.is_empty() {
                f.insert("first".into(), i.first.clone().into());
            }
            (i.chat_key.clone(), f)
        };
        let _ = history::save(&app.paths, &key, fields);
    }

    // ------------------------------------------------------------------ process

    /// Prepare a new worker generation. Only a real message starts the process (`requested`).
    pub fn launch(self: &Arc<Self>, requested: bool) -> u64 {
        let (wgen, local) = {
            let mut i = self.inner.lock();
            i.generation += 1;
            i.deferred = !requested;
            i.start_error = None;
            (i.generation, s_of(&i.opts, "model").starts_with("local:"))
        };
        if !local && let Some(app) = self.app() {
            model::activate_cloud(&app);
        }
        wgen
    }

    fn current(&self, wgen: u64) -> bool {
        self.inner.lock().generation == wgen && !self.closed.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn running(&self) -> bool {
        self.inner.lock().pid.is_some_and(winproc::alive)
    }

    /// Start the CLI for generation `wgen` unless it already runs.
    async fn ensure_running(self: &Arc<Self>, wgen: u64) -> anyhow::Result<()> {
        let _g = self.launch_lock.lock().await;
        if !self.current(wgen) {
            anyhow::bail!("The chat changed while it was starting.");
        }
        if self.running() && !self.inner.lock().deferred {
            return Ok(());
        }
        if let Err(e) = self.start(wgen).await {
            self.inner.lock().start_error = Some(e.to_string());
            return Err(e);
        }
        self.inner.lock().deferred = false;
        Ok(())
    }

    async fn start(self: &Arc<Self>, wgen: u64) -> anyhow::Result<()> {
        let app = self.app().ok_or_else(|| anyhow::anyhow!("engine is closing"))?;
        let (o, resume) = {
            let i = self.inner.lock();
            (i.opts.clone(), i.claude_session.clone())
        };
        let model_id = s_of(&o, "model").to_string();
        let spec = if let Some(profile) = model_id.strip_prefix("local:") {
            self.emit(json!({"type": "app", "text": "Starting the local model (first start can take a minute)..."}));
            let me = Arc::downgrade(self);
            let a2 = app.clone();
            let allowed = move || me.upgrade().is_some_and(|s| s.current(wgen)) && model::local_enabled(&a2);
            model::ensure_local(&app, profile, s_of(&o, "preset"), &allowed).await.map_err(|e| anyhow::anyhow!(e))?;
            if !self.current(wgen) {
                anyhow::bail!("The chat changed while the model was loading.");
            }
            if !app.ensure_fcc().await {
                anyhow::bail!("The local FCC bridge is unavailable. No other model was used.");
            }
            let pin = local_pin(&app, &o).await?;
            launch::local_spec(&app.paths, &o, &pin, &resume, &self.id, app.port)?
        } else {
            if model_id.starts_with("chatgpt:") && !app.ensure_fcc().await {
                anyhow::bail!("ChatGPT bridge unavailable. Check Accounts. Local fallback is disabled.");
            }
            let st = settings::load(&app.paths);
            launch::cloud_spec(&app.paths, &o, &st, &resume, &self.id, app.port)?
        };
        if !self.current(wgen) {
            anyhow::bail!("The chat changed while it was starting.");
        }
        let mut cmd = tokio::process::Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(&spec.cwd)
            .env_clear()
            .envs(&spec.env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(false);
        winproc::no_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("Could not start {}: {e}", spec.program.display()))?;
        let pid = child.id().unwrap_or(0);
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        *self.stdin.lock().await = child.stdin.take();
        self.inner.lock().pid = Some(pid);
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        if let Some(out) = stdout {
            tokio::spawn(self.clone().read_stdout(out, wgen));
        }
        if let Some(err) = stderr {
            tokio::spawn(self.clone().read_stderr(err, wgen));
        }
        self.write_raw(&json!({"type": "control_request", "request_id": format!("init-{}", self.id),
                               "request": {"subtype": "initialize"}}))
            .await?;
        let short = model_id.trim_start_matches("local:");
        self.emit(json!({"type": "app", "text": format!("Ready · {short} · {}", spec.label)}));
        Ok(())
    }

    async fn read_stdout(self: Arc<Self>, out: tokio::process::ChildStdout, wgen: u64) {
        let mut lines = BufReader::with_capacity(1 << 20, out).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if !self.current(wgen) {
                return;
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(j) = serde_json::from_str::<Value>(line) else { continue };
            self.on_event(j).await;
        }
        if !self.current(wgen) {
            return;
        }
        let restarting = {
            let mut i = self.inner.lock();
            i.busy = false;
            i.pid = None;
            let r = i.restarting;
            i.restarting = false;
            if !r {
                i.needs_restart = true;
            }
            r
        };
        if let Some(app) = self.app() {
            model::release_idle(&app);
        }
        if restarting {
            self.emit(json!({"type": "app_stopped", "text": "Chat stopped."}));
        } else {
            self.emit(json!({"type": "app_exit", "text": "The session process ended."}));
        }
    }

    async fn read_stderr(self: Arc<Self>, err: tokio::process::ChildStderr, wgen: u64) {
        let mut lines = BufReader::new(err).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if !self.current(wgen) {
                return;
            }
            let t = line.trim();
            if !t.is_empty() && !t.contains("Warning") {
                self.emit(json!({"type": "stderr", "text": t}));
            }
        }
    }

    async fn on_event(self: &Arc<Self>, j: Value) {
        let t = j.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
        let top = j.get("parent_tool_use_id").is_none_or(Value::is_null);
        if let Some(sid) = j.get("session_id").and_then(Value::as_str)
            && top
            && studio_core::transcript::valid_session(sid)
        {
            let changed = {
                let mut i = self.inner.lock();
                let c = i.claude_session != sid;
                if c {
                    i.claude_session = sid.to_string();
                }
                c
            };
            if changed {
                self.remember(true);
            }
        }
        let (halted, user_turn, local, chat_only) = {
            let i = self.inner.lock();
            let m = s_of(&i.opts, "model");
            (i.halted, i.user_turn, m.starts_with("local:"), !m.starts_with("local:") && s_of(&i.opts, "cloud_target") != "pc")
        };
        if halted && t == "assistant" && !user_turn {
            // Woken by a background task after Stop: stay stopped.
            let _ = self.control(json!({"subtype": "interrupt"})).await;
            return;
        }
        if t == "control_request" && chat_only && j.pointer("/request/subtype").and_then(Value::as_str) == Some("can_use_tool") {
            let rid = j.get("request_id").and_then(Value::as_str).unwrap_or_default().to_string();
            let _ = self.answer_permission(&rid, false, None, "once", None, "", "Local tools are disabled in cloud chat.").await;
            return;
        }
        if t == "assistant" && top {
            let txt: String = j
                .pointer("/message/content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|c| c.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|c| c.get("text").and_then(Value::as_str))
                .collect();
            if !txt.trim().is_empty() {
                let mut i = self.inner.lock();
                let joined = format!("{}\n{txt}", i.turn_text);
                let cut = joined.char_indices().rev().nth(5999).map(|(n, _)| n).unwrap_or(0);
                i.turn_text = joined[cut..].to_string();
            }
        }
        if t == "result" && top {
            self.finish_result(&j, local);
        }
        self.emit(j);
    }

    fn finish_result(self: &Arc<Self>, j: &Value, local: bool) {
        let failed = j.get("is_error").is_some_and(|v| v == true)
            || j.get("subtype").and_then(Value::as_str).is_some_and(|s| s.starts_with("error"));
        let text = j.get("result").and_then(Value::as_str).unwrap_or_default().to_string();
        {
            let mut i = self.inner.lock();
            i.busy = false;
            i.user_turn = false;
            let reply = std::mem::take(&mut i.turn_text);
            i.history.push(("Assistant".into(), reply));
            let n = i.history.len();
            if n > 8 {
                i.history.drain(..n - 8);
            }
        }
        if let Some(app) = self.app() {
            model::release_idle(&app);
            let limit = regex::Regex::new(
                r"(?i)usage limit|limit reached|hit your (usage )?limit|out of (extra )?usage|rate.?limit|quota|insufficient.?(credit|balance)|credit balance is too low|usage_limit_reached|429",
            )
            .unwrap();
            if failed && !local && limit.is_match(&text) {
                let model = self.model();
                let models: Vec<Value> = catalog::model_list(&catalog::load(&app.paths).unwrap_or(Value::Null), &[])
                    .into_iter()
                    .filter_map(|m| m.get("id").cloned())
                    .collect();
                self.emit(json!({"type": "limit", "provider": catalog::provider_of(&model),
                                 "text": text.chars().take(400).collect::<String>(), "models": models}));
            }
        }
        self.remember(true);
        if failed && local {
            self.maybe_resume(&text, j.get("subtype").and_then(Value::as_str).unwrap_or_default());
        }
    }

    /// The local model crashed mid-task (Basalt restarts itself): carry on, at most twice per message.
    fn maybe_resume(self: &Arc<Self>, text: &str, subtype: &str) {
        let crash = regex::Regex::new(r"(?i)API Error|engine|5\d\d|Connection|ECONNRE|socket|terminated|overloaded|stopped unexpectedly").unwrap();
        if !crash.is_match(&format!("{text} {subtype}")) {
            return;
        }
        let tries = {
            let mut i = self.inner.lock();
            if i.halted {
                return;
            }
            i.resumes += 1;
            i.resumes
        };
        if tries > 2 {
            self.emit(json!({"type": "app_note", "text": "The model crashed again: stopped retrying. Send \"continue\" when you want it to go on."}));
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            me.emit(json!({"type": "app_note", "text": "The local model stopped unexpectedly. Waiting for it, then continuing..."}));
            let Some(app) = me.app() else { return };
            for _ in 0..180 {
                let port = catalog::load(&app.paths)
                    .ok()
                    .and_then(|m| {
                        let (a, _) = catalog::active(&m);
                        m.pointer(&format!("/profiles/{a}")).map(catalog::port_of)
                    })
                    .unwrap_or(8080);
                if model::up(&app, port).await {
                    let _ = me.write_user(vec![json!({"type": "text", "text":
                        "<studio-note>The local model restarted after a crash. Continue the task exactly where you stopped.</studio-note>"})]).await;
                    return;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }

    pub async fn write_raw(&self, obj: &Value) -> anyhow::Result<()> {
        let mut g = self.stdin.lock().await;
        let Some(w) = g.as_mut() else { anyhow::bail!("Session closed. Send your message again.") };
        let mut line = obj.to_string();
        line.push('\n');
        w.write_all(line.as_bytes()).await?;
        w.flush().await?;
        Ok(())
    }

    async fn write_user(&self, content: Vec<Value>) -> anyhow::Result<()> {
        self.inner.lock().busy = true;
        self.write_raw(&json!({"type": "user", "message": {"role": "user", "content": content}})).await
    }

    pub async fn control(&self, request: Value) -> anyhow::Result<()> {
        self.write_raw(&json!({"type": "control_request", "request_id": uuid::Uuid::new_v4().simple().to_string(), "request": request})).await
    }

    // ------------------------------------------------------------------ user actions

    pub fn send(self: &Arc<Self>, text: String, files: Vec<String>) -> anyhow::Result<()> {
        let app = self.app().ok_or_else(|| anyhow::anyhow!("engine is closing"))?;
        let local = self.is_local();
        let prepared = attachments(&files, local)?;
        if local {
            app.model.focus.store(true, std::sync::atomic::Ordering::SeqCst);
            self.inner.lock().local_pending = true;
        } else {
            model::activate_cloud(&app);
        }
        let start = {
            let mut i = self.inner.lock();
            let s = i.deferred || i.needs_restart || !i.pid.is_some_and(winproc::alive);
            if s {
                i.needs_restart = false;
                i.restarting = false;
            }
            s
        };
        let wgen = if start { self.launch(true) } else { self.inner.lock().generation };
        let me = self.clone();
        tokio::spawn(async move {
            let r = me.dispatch(wgen, start, text, files, prepared).await;
            if let Err(e) = r
                && me.current(wgen)
            {
                me.inner.lock().busy = false;
                me.emit(json!({"type": "app_error", "text": e.to_string()}));
            }
            if local {
                me.inner.lock().local_pending = false;
                if let Some(app) = me.app() {
                    model::release_idle(&app);
                }
            }
        });
        Ok(())
    }

    async fn dispatch(self: &Arc<Self>, wgen: u64, start: bool, text: String, files: Vec<String>, prepared: Vec<Option<Value>>) -> anyhow::Result<()> {
        let app = self.app().ok_or_else(|| anyhow::anyhow!("engine is closing"))?;
        self.ensure_running(wgen).await?;
        let o = self.opts();
        if let Some(profile) = s_of(&o, "model").strip_prefix("local:")
            && !start
        {
            let m = catalog::load(&app.paths)?;
            let (active, active_preset) = catalog::active(&m);
            let preset = s_of(&o, "preset");
            let has = m.pointer(&format!("/profiles/{profile}/presets/{preset}")).is_some();
            let port = m.pointer(&format!("/profiles/{profile}")).map(catalog::port_of).unwrap_or(8080);
            let lent = app.model.gpu.lock().lent;
            if active != profile || (has && preset != active_preset) || lent || !model::up(&app, port).await {
                self.emit(json!({"type": "app", "text": "Loading the local model..."}));
                let me = Arc::downgrade(self);
                let a2 = app.clone();
                let allowed = move || me.upgrade().is_some_and(|s| s.current(wgen)) && model::local_enabled(&a2);
                model::ensure_local(&app, profile, preset, &allowed).await.map_err(|e| anyhow::anyhow!(e))?;
            }
        }
        if !self.current(wgen) {
            return Ok(());
        }
        self.send_now(text, files, prepared).await
    }

    async fn send_now(&self, text: String, files: Vec<String>, prepared: Vec<Option<Value>>) -> anyhow::Result<()> {
        let local = self.is_local();
        let stopped = {
            let mut i = self.inner.lock();
            let stopped = i.halted || i.after_stop;
            i.after_stop = false;
            i.halted = false;
            i.user_turn = true;
            i.resumes = 0;
            i.history.push(("User".into(), text.clone()));
            let n = i.history.len();
            if n > 8 {
                i.history.drain(..n - 8);
            }
            if i.first.is_empty() && !text.trim().is_empty() {
                i.first = text.trim().chars().take(160).collect();
            }
            i.turn_text.clear();
            stopped
        };
        let mut content: Vec<Value> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        for (f, block) in files.iter().zip(prepared) {
            let p = Path::new(f);
            if let Some(b) = block {
                content.push(b);
            } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) && std::fs::metadata(p).is_ok_and(|m| m.len() < 400_000) {
                notes.push(format!("Attached Markdown file {f} (read it in full; it may be a saved session to continue):"));
                notes.push(std::fs::read_to_string(p).unwrap_or_default());
            } else {
                let video = matches!(p.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(),
                                     Some("mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi"));
                if video {
                    notes.push(format!("Attached video: {f} (use the qwen-video tool or ffmpeg to look at it)"));
                } else {
                    notes.push(format!("Attached file: {f}"));
                }
            }
        }
        if !text.is_empty() {
            notes.push(text.clone());
        }
        let body = notes.join("\n\n");
        content.push(json!({"type": "text", "text": if body.is_empty() { if local { "(see attachment)".into() } else { "See attached files.".to_string() } } else { body }}));
        if stopped && local {
            content.push(json!({"type": "text", "text": STOPPED_NOTE}));
        }
        self.write_user(content).await
    }

    /// A message during a running task: into the running turn, no interruption.
    pub async fn steer(&self, text: &str) -> anyhow::Result<&'static str> {
        let text = text.trim();
        if text.is_empty() {
            anyhow::bail!("Write a message first.");
        }
        if text.chars().count() > 8000 {
            anyhow::bail!("Please shorten the message to 8,000 characters.");
        }
        {
            let i = self.inner.lock();
            if !i.busy || i.halted || !i.pid.is_some_and(winproc::alive) {
                return Ok("idle");
            }
        }
        self.write_raw(&json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": format!("{STEER_NOTE}{text}")}]}}))
            .await?;
        {
            let mut i = self.inner.lock();
            i.history.push(("User".into(), text.to_string()));
        }
        self.emit(json!({"type": "studio_steer", "text": text, "stage": "delivered"}));
        Ok("delivered")
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn answer_permission(&self, request_id: &str, allow: bool, input: Option<Value>, scope: &str,
                                   suggestions: Option<Vec<Value>>, tool_name: &str, message: &str) -> anyhow::Result<()> {
        let (local, on_pc) = {
            let i = self.inner.lock();
            (s_of(&i.opts, "model").starts_with("local:"), launch::on_pc(&i.opts))
        };
        let mut scope = scope;
        let mut allow = allow;
        if !local {
            scope = "once";
            let pc_on = self.app().is_some_and(|a| settings::str_of(&settings::load(&a.paths), "cloud_target") == "pc");
            allow = allow && on_pc && pc_on;
        }
        let mut resp = if allow {
            json!({"behavior": "allow", "updatedInput": input.unwrap_or_else(|| json!({}))})
        } else {
            json!({"behavior": "deny", "message": if message.is_empty() { "The user denied this in Code Studio." } else { message }})
        };
        if allow && (scope == "session" || scope == "always") {
            let dest = if scope == "session" { "session" } else { "userSettings" };
            let mut ups: Vec<Value> = suggestions
                .unwrap_or_default()
                .into_iter()
                .map(|mut u| {
                    u["destination"] = dest.into();
                    u
                })
                .collect();
            if ups.is_empty() && !tool_name.is_empty() {
                ups.push(json!({"type": "addRules", "rules": [{"toolName": tool_name}], "behavior": "allow", "destination": dest}));
            }
            resp["updatedPermissions"] = Value::Array(ups);
        }
        self.write_raw(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": request_id, "response": resp}}))
            .await
    }

    /// Freeze or unfreeze the chat, everything it started and (when only this chat uses it) the
    /// local model's generation.
    pub fn pause(&self, on: bool) -> bool {
        let Some(pid) = self.inner.lock().pid.filter(|p| winproc::alive(*p)) else { return false };
        if on {
            let mut pids = winproc::tree(pid);
            if self.is_local()
                && let Some(app) = self.app()
            {
                let others = app.all().iter().any(|x| x.id != self.id && x.is_local() && x.is_busy() && !x.inner.lock().paused);
                if !others {
                    pids.extend(app.model.children());
                }
            }
            for p in &pids {
                winproc::suspend(*p, true);
            }
            let mut i = self.inner.lock();
            i.frozen = pids;
            i.paused = true;
        } else {
            let frozen = std::mem::take(&mut self.inner.lock().frozen);
            let list = if frozen.is_empty() { vec![pid] } else { frozen };
            for p in list.iter().rev() {
                winproc::suspend(*p, false);
            }
            self.inner.lock().paused = false;
        }
        on
    }

    async fn close_child(&self) {
        let pid = self.inner.lock().pid.take();
        *self.stdin.lock().await = None; // closing stdin asks the CLI to end
        let Some(pid) = pid else { return };
        let tree = winproc::tree(pid);
        for _ in 0..30 {
            if !winproc::alive(pid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if winproc::alive(pid) {
            winproc::kill_tree(pid).await;
        }
        let rest: Vec<u32> = tree.into_iter().skip(1).filter(|p| winproc::alive(*p)).collect();
        winproc::kill_pids(&rest).await;
    }

    pub async fn stop(self: &Arc<Self>) {
        let paused = {
            let mut i = self.inner.lock();
            i.generation += 1;
            i.busy = false;
            i.local_pending = false;
            i.paused
        };
        if paused {
            self.pause(false);
        }
        self.close_child().await;
        if let Some(app) = self.app() {
            model::release_idle(&app);
        }
    }

    /// Stop button: end the reply and everything the task started. The chat and the model stay.
    pub async fn halt(self: &Arc<Self>) {
        {
            let mut i = self.inner.lock();
            i.halted = true;
            i.after_stop = true;
            i.user_turn = false;
            i.needs_restart = true;
        }
        if self.inner.lock().paused {
            self.pause(false);
        }
        if self.running() {
            let _ = self.control(json!({"subtype": "interrupt"})).await;
        }
        self.stop().await;
        self.inner.lock().needs_restart = true;
        self.emit(json!({"type": "app_stopped", "text": "Stopped this chat and its background tasks."}));
    }

    /// Send now: end only the current reply; the process and the conversation keep running.
    pub async fn redirect(&self) {
        if self.inner.lock().paused {
            self.pause(false);
        }
        if self.running() {
            let _ = self.control(json!({"subtype": "interrupt"})).await;
        }
    }

    pub async fn clear(self: &Arc<Self>) {
        self.remember(false);
        {
            let mut i = self.inner.lock();
            i.chat_key.clear();
            i.first.clear();
            i.history.clear();
            i.turn_text.clear();
            i.after_stop = false;
            i.halted = false;
        }
        self.stop().await;
        let app = self.app();
        {
            let mut i = self.inner.lock();
            i.claude_session.clear();
            i.opts.insert("resume".into(), "".into());
            i.opts.insert("fresh_chat".into(), true.into());
            if s_of(&i.opts, "model").starts_with("local:")
                && let Some(app) = &app
            {
                i.opts.insert("cwd".into(), new_workspace(app).into());
            }
        }
        self.launch(false);
    }

    /// Change model, preset, effort, mode or folder: the next message starts a new worker.
    pub async fn restart(self: &Arc<Self>, mut opts: Map<String, Value>) -> anyhow::Result<()> {
        if let Some(m) = opts.get("mode")
            && !settings::valid_mode(m)
        {
            anyhow::bail!("Choose a listed permission mode.");
        }
        let cur = self.opts();
        if opts.len() == 1 && opts.get("mode").is_some_and(|m| cur.get("mode") == Some(m)) {
            return Ok(());
        }
        let old_model = s_of(&cur, "model").to_string();
        let new_model = opts.get("model").and_then(Value::as_str).unwrap_or(&old_model).to_string();
        if opts.contains_key("model") || opts.contains_key("fast") {
            opts.insert("fast".into(), (opts.get("fast").is_some_and(|v| v == true) && new_model.starts_with("chatgpt:")).into());
        }
        let was_local = old_model.starts_with("local:");
        let now_local = new_model.starts_with("local:");
        let changed = catalog::provider_of(&old_model) != catalog::provider_of(&new_model);
        if changed && !self.claude_session().is_empty() {
            self.remember(false);
            self.emit(json!({"type": "app_note", "text": "Started a separate provider session. Your previous conversation is in History."}));
        }
        if changed {
            let mut i = self.inner.lock();
            i.history.clear();
            i.first.clear();
            i.claude_session.clear();
            i.chat_key.clear();
        }
        self.stop().await;
        let app = self.app();
        if !was_local && now_local && cur.get("fresh_chat").is_some_and(|v| v == true)
            && let Some(app) = &app
        {
            opts.insert("cwd".into(), new_workspace(app).into());
            opts.insert("fresh_chat".into(), true.into());
        }
        if changed && now_local {
            opts.insert("cloud_target".into(), "chat".into());
        }
        if was_local && !now_local {
            opts.insert("cloud_target".into(), "chat".into());
            if let Some(app) = &app
                && settings::str_of(&settings::load(&app.paths), "cloud_target") == "pc"
            {
                opts.insert("cloud_target".into(), "pc".into());
                opts.insert("mode".into(), "default".into());
                opts.insert("cwd".into(), new_workspace(app).into());
                opts.insert("fresh_chat".into(), true.into());
            }
        }
        let mut merged = cur.clone();
        merged.extend(opts);
        if launch::on_pc(&merged) {
            merged.insert("mode".into(), "default".into());
        }
        {
            let mut i = self.inner.lock();
            merged.insert("resume".into(), i.claude_session.clone().into());
            i.opts = merged;
            i.needs_restart = false;
            i.restarting = false;
        }
        self.launch(false);
        Ok(())
    }

    pub async fn close(self: &Arc<Self>) {
        self.remember(false);
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.stop().await;
        self.notify.notify_waiters();
    }
}

/// FCC's pinned local model: `llamacpp/<alias>`, after checking FCC talks to our loopback server.
async fn local_pin(app: &App, o: &Map<String, Value>) -> anyhow::Result<String> {
    let m = catalog::load(&app.paths)?;
    let key = s_of(o, "model").trim_start_matches("local:");
    let (active, active_preset) = catalog::active(&m);
    if key != active {
        anyhow::bail!("The active local model changed. Load the selected model again.");
    }
    let prof = m.pointer(&format!("/profiles/{key}")).cloned().unwrap_or(Value::Null);
    let presets = prof.get("presets").and_then(Value::as_object).cloned().unwrap_or_default();
    let chosen = s_of(o, "preset");
    if (!presets.is_empty() && !presets.contains_key(&active_preset)) || (presets.contains_key(chosen) && chosen != active_preset) {
        anyhow::bail!("The active local preset changed. Load the selected preset again.");
    }
    let alias = prof.get("alias").and_then(Value::as_str).unwrap_or_default().to_string();
    let ok = regex::Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9_./:-]{0,200}$").unwrap().is_match(&alias)
        && !alias.split('/').any(|p| p.is_empty() || p == "." || p == "..");
    if !ok {
        anyhow::bail!("The local profile has an invalid model alias or port. Check models.json.");
    }
    let port = catalog::port_of(&prof);
    if let Ok(cfg) = app.fcc("/config", reqwest::Method::GET, None, 5).await {
        let values = cfg.get("values").unwrap_or(&cfg);
        let uri = values.get("LLAMACPP_BASE_URL").and_then(Value::as_str).unwrap_or("http://localhost:8080/v1");
        let uri = if uri.is_empty() { "http://localhost:8080/v1" } else { uri };
        let allowed = [format!("http://127.0.0.1:{port}/v1"), format!("http://localhost:{port}/v1")];
        let proxy = values.get("LLAMACPP_PROXY").and_then(Value::as_str).unwrap_or_default();
        if !allowed.iter().any(|a| uri.trim_end_matches('/') == a) || !proxy.is_empty() {
            anyhow::bail!("FCC must use the selected local model's loopback address without a proxy. Check LLaMA.cpp in FCC Admin.");
        }
    }
    Ok(format!("llamacpp/{alias}"))
}

const IMAGE_LIMIT: u64 = 3_500_000;
const TOTAL_LIMIT: u64 = 12_000_000;

fn image_mime(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Inline image blocks for attached pictures (read once, byte exact). Other files stay paths.
pub fn attachments(files: &[String], local: bool) -> anyhow::Result<Vec<Option<Value>>> {
    if !local && files.len() > 12 {
        anyhow::bail!("Attach at most 12 files at once.");
    }
    let mut out = Vec::new();
    let mut total = 0u64;
    for f in files {
        let p = Path::new(f);
        if f.is_empty() {
            anyhow::bail!("Choose a file to attach.");
        }
        if !local && (f.starts_with("\\\\") || f.starts_with("//") || !p.is_file()) {
            anyhow::bail!("Only explicitly selected files on this device can be attached.");
        }
        let raw = std::fs::read(p).ok();
        let mime = raw.as_deref().and_then(|r| image_mime(&r[..r.len().min(32)]));
        match (raw, mime) {
            (Some(raw), Some(mime)) => {
                let size = raw.len() as u64;
                if size > IMAGE_LIMIT {
                    anyhow::bail!("{} is over 3.5 MB. Crop it or attach a smaller PNG or JPEG.", p.file_name().unwrap_or_default().to_string_lossy());
                }
                total += size;
                if !local && total > TOTAL_LIMIT {
                    anyhow::bail!("Attachments are over 12 MB in total. Send fewer pictures at once.");
                }
                let data = base64::engine::general_purpose::STANDARD.encode(raw);
                out.push(Some(json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": data}})));
            }
            (Some(raw), None) if !local => {
                let text = String::from_utf8(raw).map_err(|_| anyhow::anyhow!("{f} is not a picture or a text file."))?;
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                let clipped: String = text.chars().take(200_000).collect();
                out.push(Some(json!({"type": "text", "text": format!("Attached file {name}:\n{clipped}")})));
            }
            _ => out.push(None),
        }
    }
    Ok(out)
}
