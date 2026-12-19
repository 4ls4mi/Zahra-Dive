//! The local model server (Basalt or llama.cpp through `Start-Model.ps1`): load, switch, unload,
//! lend the graphics card, and live numbers from its log.

use crate::app::App;
use crate::winproc;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use studio_core::{Paths, catalog};

/// Where the local models live. Zahra's own folder has none, so on a PC with Code Studio she uses the
/// Studio's models (models.json, Start-Model.ps1, Basalt) directly: no Studio app has to be open.
pub fn model_paths(app: &App) -> Paths {
    let has = |p: &Paths| catalog::load(p).is_ok_and(|m| !catalog::profiles(&m).is_empty());
    if has(&app.paths) {
        return app.paths.clone();
    }
    if let Some(root) = Paths::studio_root() {
        let p = Paths::new(root);
        if has(&p) && p.root.join("Start-Model.ps1").is_file() {
            return p;
        }
    }
    app.paths.clone()
}

#[derive(Default)]
pub struct Runner {
    pub pid: u32,
    pub port: u16,
    pub profile: String,
    pub child: Option<tokio::process::Child>,
}

#[derive(Default)]
pub struct Gpu {
    pub lent: bool,
    pub restore: bool,
}

pub struct Model {
    /// Only one start or stop at a time.
    pub start: tokio::sync::Mutex<()>,
    pub runner: parking_lot::Mutex<Option<Runner>>,
    pub running: AtomicBool,
    pub focus: AtomicBool,
    pub gpu: parking_lot::Mutex<Gpu>,
    pub shutting_down: AtomicBool,
    actual: parking_lot::Mutex<(Option<Instant>, Value)>,
    pub suggest_at: parking_lot::Mutex<Option<Instant>>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            start: tokio::sync::Mutex::new(()),
            runner: parking_lot::Mutex::new(None),
            running: AtomicBool::new(false),
            focus: AtomicBool::new(false),
            gpu: parking_lot::Mutex::new(Gpu::default()),
            shutting_down: AtomicBool::new(false),
            actual: parking_lot::Mutex::new((None, Value::Null)),
            suggest_at: parking_lot::Mutex::new(None),
        }
    }
}

/// A quick TCP check first: on Windows a refused loopback connection takes about a second.
pub async fn port_open(port: u16, ms: u64) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_millis(ms), tokio::net::TcpStream::connect(("127.0.0.1", port))).await,
        Ok(Ok(_))
    )
}

pub async fn up(app: &App, port: u16) -> bool {
    if !port_open(port, 250).await {
        return false;
    }
    app.http
        .get(format!("http://127.0.0.1:{port}/v1/models"))
        .timeout(Duration::from_secs(1))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

/// Basalt's readiness and reply capacity: (loaded, slots).
pub async fn basalt_status(app: &App, port: u16) -> Option<(bool, Option<u64>)> {
    if !port_open(port, 250).await {
        return None;
    }
    let r = app
        .http
        .get(format!("http://127.0.0.1:{port}/v1/status"))
        .timeout(Duration::from_millis(750))
        .send()
        .await
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    let v: Value = r.json().await.ok()?;
    let loaded = v.get("loaded")?.as_bool()?;
    let slots = v.pointer("/concurrency/serving").and_then(Value::as_u64).filter(|s| (1..=64).contains(s));
    Some((loaded, slots.filter(|_| loaded)))
}

impl Model {
    pub fn owns(&self) -> bool {
        self.runner.lock().as_ref().is_some_and(|r| winproc::alive(r.pid))
    }
    pub fn port(&self) -> u16 {
        self.runner.lock().as_ref().map(|r| r.port).unwrap_or(0)
    }
    pub fn invalidate(&self) {
        *self.actual.lock() = (None, Value::Null);
    }
    pub fn children(&self) -> Vec<u32> {
        match self.runner.lock().as_ref() {
            Some(r) => winproc::tree(r.pid).into_iter().skip(1).filter(|p| {
                winproc::table().get(p).is_some_and(|(_, n)| n == "basalt.exe" || n == "llama-server.exe")
            }).collect(),
            None => Vec::new(),
        }
    }
}

/// Stop the model server this engine started on `port`. Never touches a server it did not start.
pub async fn stop(app: &App, port: u16) -> bool {
    let runner = {
        let mut g = app.model.runner.lock();
        match g.as_ref() {
            Some(r) if r.port == port => g.take(),
            _ => None,
        }
    };
    let Some(mut r) = runner else { return false };
    if winproc::alive(r.pid) {
        winproc::kill_tree(r.pid).await;
    }
    if let Some(c) = r.child.as_mut() {
        let _ = tokio::time::timeout(Duration::from_secs(10), c.wait()).await;
    }
    app.model.running.store(false, Ordering::SeqCst);
    app.model.invalidate();
    true
}

pub fn local_enabled(app: &App) -> bool {
    !app.model.shutting_down.load(Ordering::SeqCst) && (app.model.focus.load(Ordering::SeqCst) || app.local_busy())
}

/// A finished local turn with no local focus left: unload, so cloud chats get the RAM back.
pub fn release_idle(app: &Arc<App>) {
    if local_enabled(app) || app.model.runner.lock().is_none() {
        return;
    }
    let app = app.clone();
    tokio::spawn(async move {
        let _g = app.model.start.lock().await;
        if !local_enabled(&app) {
            let port = app.model.port();
            stop(&app, port).await;
        }
    });
}

pub fn activate_cloud(app: &Arc<App>) {
    app.model.focus.store(false, Ordering::SeqCst);
    release_idle(app);
}

/// Make the profile and preset active and the server ready. Returns an error text for the chat.
pub async fn ensure_local(app: &Arc<App>, profile: &str, preset: &str, allowed: &(dyn Fn() -> bool + Send + Sync)) -> Result<(), String> {
    if !allowed() {
        return Err("Local model request cancelled.".into());
    }
    for _ in 0..900 {
        if !app.model.gpu.lock().lent || !allowed() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let _g = app.model.start.lock().await;
    if !allowed() {
        return Err("Local model request cancelled.".into());
    }
    if app.model.gpu.lock().lent {
        return Err("The graphics card is being used by the media engine.".into());
    }
    let mp = model_paths(app);
    let mut m = catalog::load(&mp).map_err(|e| format!("Could not read models.json. {e}"))?;
    let profs = catalog::profiles(&m);
    let Some(p) = profs.get(profile) else { return Err(format!("unknown model profile {profile}")) };
    let presets = p.get("presets").and_then(Value::as_object).cloned().unwrap_or_default();
    let (active, active_preset) = catalog::active(&m);
    let preset = if presets.contains_key(preset) {
        preset.to_string()
    } else if presets.contains_key(&active_preset) {
        active_preset.clone()
    } else {
        presets.keys().next().cloned().unwrap_or_default()
    };
    let changed = active != profile || active_preset != preset;
    if changed && app.local_busy_except(None) {
        return Err("A local chat is still working. Finish its turn before changing the local model.".into());
    }
    let backend = p.get("backend").and_then(Value::as_str).unwrap_or("basalt").to_string();
    let port = catalog::port_of(p);
    let already_up = backend != "openai" && up(app, port).await;
    if changed && already_up && (!app.model.owns() || app.model.port() != port) {
        return Err(format!("Port {port} is already used by a server outside Studio. It was left running."));
    }
    if changed {
        m["active"] = profile.into();
        m["active_preset"] = preset.clone().into();
        catalog::save(&mp, &m).map_err(|e| e.to_string())?;
    }
    if let Some(py) = mp.python() {
        let mut cmd = tokio::process::Command::new(py);
        cmd.arg("-I").arg(mp.root.join("fcc_guard.py")).current_dir(&mp.root)
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        winproc::no_window(&mut cmd);
        let _ = cmd.status().await;
    }
    if !allowed() {
        return Err("Local model request cancelled.".into());
    }
    if backend == "openai" || (already_up && !changed) {
        app.model.running.store(true, Ordering::SeqCst);
        return Ok(());
    }
    let old = app.model.port();
    stop(app, old).await;
    if !allowed() {
        return Err("Local model request cancelled.".into());
    }
    let settings = studio_core::settings::load(&mp);
    let mut cmd = tokio::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(mp.root.join("Start-Model.ps1"))
        .args(["-Profile", profile, "-Preset", &preset])
        .current_dir(&mp.root)
        .env_remove("STUDIO_QWEN_EFFORT")
        .env_remove("STUDIO_SIDE_SLOTS");
    let qwen4 = backend == "basalt" && (profile == "qwen4-nvfp4" || profile == "qwen4-mxfp8-abliterated");
    if qwen4 {
        cmd.env("STUDIO_QWEN_EFFORT", "1");
        if settings.get("side_slot").and_then(Value::as_bool).unwrap_or(true) {
            cmd.env("STUDIO_SIDE_SLOTS", "2");
        }
        let mib = settings.get("conversation_cache_mib").and_then(Value::as_i64).unwrap_or(3072);
        if (256..=65536).contains(&mib) {
            cmd.env("STUDIO_CONVERSATION_CACHE_MIB", mib.to_string());
        }
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open(mp.model_log()).map_err(|e| e.to_string())?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;
    cmd.stdout(log).stderr(log2).stdin(std::process::Stdio::null());
    winproc::no_window(&mut cmd);
    let child = cmd.spawn().map_err(|e| format!("Could not start the model: {e}"))?;
    let pid = child.id().unwrap_or(0);
    *app.model.runner.lock() = Some(Runner { pid, port, profile: profile.to_string(), child: Some(child) });
    app.model.invalidate();
    for _ in 0..900 {
        if !allowed() {
            stop(app, port).await;
            return Err("Local model request cancelled.".into());
        }
        if !winproc::alive(pid) {
            stop(app, port).await;
            return Err("the model server stopped while loading; see basalt.log".into());
        }
        if up(app, port).await {
            if backend == "basalt" && basalt_status(app, port).await.is_some_and(|(loaded, _)| !loaded) {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            app.model.running.store(true, Ordering::SeqCst);
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    stop(app, port).await;
    Err("the model server did not start in 15 minutes; see basalt.log".into())
}

/// What really serves the local port: profile, loading or ready, and the last reply's speed.
pub async fn actual(app: &App) -> Value {
    {
        let a = app.model.actual.lock();
        if a.0.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) && !a.1.is_null() {
            return a.1.clone();
        }
    }
    let lent = app.model.gpu.lock().lent;
    let mut out = json!({"id": "", "label": "", "state": if lent { "paused" } else { "stopped" }, "tps": 0.0});
    let m = catalog::load(&model_paths(app)).unwrap_or(Value::Null);
    let owned = app.model.runner.lock().as_ref().filter(|r| winproc::alive(r.pid)).map(|r| r.profile.clone());
    // A server this engine did not start but that serves the active profile (for example after
    // switching from the classic engine) is reported too, so the picker shows the truth.
    let prof = owned.or_else(|| Some(catalog::active(&m).0).filter(|p| !p.is_empty()));
    if let Some(prof) = prof
        && let Some(p) = m.pointer(&format!("/profiles/{prof}"))
    {
        let port = catalog::port_of(p);
        let is_up = up(app, port).await;
        if is_up || app.model.owns() {
            out["id"] = format!("local:{prof}").into();
            out["label"] = p.get("label").cloned().unwrap_or_else(|| prof.clone().into());
            out["state"] = if is_up { "ready" } else { "loading" }.into();
            if is_up && p.get("backend").and_then(Value::as_str) == Some("basalt") {
                match basalt_status(app, port).await {
                    Some((false, _)) => out["state"] = "loading".into(),
                    Some((true, Some(s))) => out["slots"] = s.into(),
                    _ => {}
                }
            }
            out["tps"] = last_tps(app).into();
        }
    }
    *app.model.actual.lock() = (Some(Instant::now()), out.clone());
    out
}

fn last_tps(app: &App) -> f64 {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(model_paths(app).model_log()) else { return 0.0 };
    let len = f.seek(SeekFrom::End(0)).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(20_000)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    studio_core::logparse::last_tps(&String::from_utf8_lossy(&buf))
}

/// Follow the model log and send live numbers to every local chat that is working.
pub async fn tail_log(app: Arc<App>) {
    let file = model_paths(&app).model_log();
    let size = |f: &std::path::Path| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
    let mut pos = size(&file);
    let mut was_running = false;
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let running = app.model.running.load(Ordering::SeqCst);
        if running && !was_running {
            pos = size(&file);
        }
        was_running = running;
        let busy = app.busy_local_sessions();
        let now = size(&file);
        if now < pos {
            pos = 0;
        }
        if now == pos {
            continue;
        }
        let chunk = {
            use std::io::{Read, Seek, SeekFrom};
            let mut buf = Vec::new();
            if let Ok(mut f) = std::fs::File::open(&file) {
                let _ = f.seek(SeekFrom::Start(pos));
                let _ = f.read_to_end(&mut buf);
            }
            pos = now;
            String::from_utf8_lossy(&buf).into_owned()
        };
        if busy.is_empty() {
            continue;
        }
        if let Some(free) = studio_core::logparse::ram_stop(&chunk) {
            for s in &busy {
                s.emit(json!({"type": "app_note", "text": format!(
                    "The model paused this reply: only {free} MB of RAM was free. Close a big program, then send \"continue\".")}));
            }
        }
        let recent = app.model.suggest_at.lock().is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        for ev in studio_core::logparse::stats_events(&chunk, recent) {
            for s in &busy {
                s.emit(ev.clone());
            }
        }
    }
}

/// Lend the graphics card (media tools): stop the model and remember to bring it back.
pub async fn gpu_borrow(app: &Arc<App>) -> Value {
    for _ in 0..600 {
        if !app.local_busy() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let _g = app.model.start.lock().await;
    let was = app.model.owns();
    let port = app.model.port();
    stop(app, port).await;
    let mut gpu = app.model.gpu.lock();
    gpu.lent = true;
    gpu.restore = gpu.restore || was;
    json!({"ok": true, "stopped": was})
}

pub async fn gpu_return(app: &Arc<App>) -> Value {
    let restore = {
        let mut gpu = app.model.gpu.lock();
        let r = gpu.lent && gpu.restore;
        gpu.lent = false;
        gpu.restore = false;
        r
    };
    if restore && local_enabled(app) {
        let (profile, preset) = catalog::load(&model_paths(app)).map(|m| catalog::active(&m)).unwrap_or_default();
        let app2 = app.clone();
        tokio::spawn(async move {
            let a = app2.clone();
            let _ = ensure_local(&app2, &profile, &preset, &move || local_enabled(&a)).await;
        });
    }
    json!({"ok": true, "restarting": restore})
}
