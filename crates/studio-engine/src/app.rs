//! Shared engine state.

use crate::model::Model;
use crate::session::Session;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};
use studio_core::Paths;

pub struct App {
    pub paths: Paths,
    pub port: u16,
    pub http: reqwest::Client,
    pub sessions: parking_lot::Mutex<Vec<Arc<Session>>>,
    pub model: Model,
    pub parent: AtomicU32,
    /// Every app that uses this engine (the one that started it and each that adopted it).
    pub users: parking_lot::Mutex<Vec<u32>>,
    pub legacy: crate::legacy::Legacy,
    auth: parking_lot::Mutex<(Option<Instant>, Value, bool)>,
    gpt: parking_lot::Mutex<(Option<Instant>, Vec<String>)>,
}

pub const FCC_ADMIN: &str = "http://127.0.0.1:8082/admin/api";

impl App {
    pub fn new(paths: Paths, port: u16) -> Arc<Self> {
        Arc::new(Self {
            legacy: crate::legacy::Legacy::new(&paths, port),
            paths,
            port,
            http: reqwest::Client::builder().no_proxy().build().expect("HTTP client"),
            sessions: parking_lot::Mutex::new(Vec::new()),
            model: Model::default(),
            parent: AtomicU32::new(0),
            users: parking_lot::Mutex::new(Vec::new()),
            auth: parking_lot::Mutex::new((None, json!({}), false)),
            gpt: parking_lot::Mutex::new((None, Vec::new())),
        })
    }

    /// Add an app to the ones this engine lives for. True for the first one (start watching then).
    pub fn add_user(&self, pid: u32) -> bool {
        let mut users = self.users.lock();
        let first = users.is_empty();
        if !users.contains(&pid) {
            users.push(pid);
        }
        first
    }

    pub fn session(&self, id: &str) -> Option<Arc<Session>> {
        self.sessions.lock().iter().find(|s| s.id == id).cloned()
    }

    pub fn all(&self) -> Vec<Arc<Session>> {
        self.sessions.lock().clone()
    }

    pub fn local_busy(&self) -> bool {
        self.local_busy_except(None)
    }

    pub fn local_busy_except(&self, skip: Option<&str>) -> bool {
        self.all().iter().any(|s| Some(s.id.as_str()) != skip && s.is_local() && s.busy_or_pending())
    }

    pub fn busy_local_sessions(&self) -> Vec<Arc<Session>> {
        self.all().into_iter().filter(|s| s.is_local() && s.is_busy()).collect()
    }

    pub async fn fcc(&self, path: &str, method: reqwest::Method, body: Option<Value>, secs: u64) -> anyhow::Result<Value> {
        if !crate::model::port_open(8082, 250).await {
            anyhow::bail!("Free Claude Code is not running");
        }
        let mut req = self
            .http
            .request(method, format!("{FCC_ADMIN}{path}"))
            .header("Origin", "http://127.0.0.1:8082")
            .timeout(Duration::from_secs(secs));
        if let Some(b) = body {
            req = req.json(&b);
        }
        let r = req.send().await?.error_for_status()?;
        Ok(r.json().await.unwrap_or(json!({})))
    }

    /// Start Free Claude Code (port 8082) when it is not running. No model is started.
    pub async fn ensure_fcc(&self) -> bool {
        if self.fcc("/status", reqwest::Method::GET, None, 2).await.is_ok() {
            return true;
        }
        let scripts = self.paths.fcc_claude().parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let server = scripts.join("fcc-server.exe");
        let mut cmd = if server.is_file() {
            tokio::process::Command::new(server)
        } else {
            let mut c = tokio::process::Command::new(scripts.join("fcc.exe"));
            c.arg("serve");
            c
        };
        cmd.current_dir(&self.paths.root).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).stdin(std::process::Stdio::null());
        crate::winproc::no_window(&mut cmd);
        if cmd.spawn().is_err() {
            return false;
        }
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if self.fcc("/status", reqwest::Method::GET, None, 2).await.is_ok() {
                return true;
            }
        }
        false
    }

    /// The ChatGPT models of the signed-in account (cached 5 minutes).
    pub async fn chatgpt_models(&self) -> Vec<String> {
        {
            let g = self.gpt.lock();
            if g.0.is_some_and(|t| t.elapsed() < Duration::from_secs(300)) {
                return g.1.clone();
            }
        }
        let mut names = Vec::new();
        let connected = self
            .fcc("/providers/openai/auth", reqwest::Method::GET, None, 3)
            .await
            .ok()
            .and_then(|v| v.get("connected").and_then(Value::as_bool))
            .unwrap_or(false);
        if connected && let Ok(v) = self.fcc("/models", reqwest::Method::GET, None, 8).await {
            names = v["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|m| m.strip_prefix("openai/"))
                .map(str::to_string)
                .collect();
        }
        *self.gpt.lock() = (Some(Instant::now()), names.clone());
        names
    }

    pub fn forget_chatgpt_cache(&self) {
        self.gpt.lock().0 = None;
    }

    /// Claude sign-in state; asking takes up to 2 s, so it runs in the background (1 minute cache).
    pub fn auth_status(self: &Arc<Self>) -> Value {
        let mut g = self.auth.lock();
        if !g.2 && g.0.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            g.2 = true;
            let app = self.clone();
            tokio::spawn(async move {
                let mut cmd = tokio::process::Command::new(studio_core::launch::claude_exe());
                cmd.args(["auth", "status"]).stdin(std::process::Stdio::null());
                crate::winproc::no_window(&mut cmd);
                let out = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await;
                let v = out
                    .ok()
                    .and_then(Result::ok)
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .and_then(|s| s.find('{').and_then(|i| serde_json::from_str::<Value>(&s[i..]).ok()))
                    .unwrap_or(json!({}));
                *app.auth.lock() = (Some(Instant::now()), v, false);
            });
        }
        g.1.clone()
    }

    pub fn forget_auth(&self) {
        self.auth.lock().0 = None;
    }
}
