//! Talking to the engine on 127.0.0.1:8765: starts or adopts it, sends requests on a background
//! runtime and streams each chat's events (SSE). Results come back to the UI as messages.

use eframe::egui;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub enum Msg {
    Reply { tag: Tag, result: Result<Value, String> },
    Event { tab: String, ev: Value },
    Engine(Result<String, String>),
}

/// Two spellings of one folder (case, slashes, a trailing slash).
fn same_folder(a: &str, b: &std::path::Path) -> bool {
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(&b.to_string_lossy())
}

/// What a reply belongs to.
#[derive(Clone, Debug)]
pub enum Tag {
    State,
    History,
    Actual,
    Created { local: u64 },
    Transcript { local: u64 },
    Advanced,
    Saved,
    Export,
    Side { local: u64 },
    /// part of a side answer, still being written
    SidePartial { local: u64 },
    Usage,
    Limits,
    /// a reply kept as it is under this name in `Studio::data` (errors as {"error": …})
    Data(String),
    /// the answer to ending a program for memory (the RAM card)
    RamEnd { local: u64, name: String },
    Quiet,
    Note(String),
    /// a message sent into a running task: "idle" means the task had just ended, so it is sent normally
    Steer { local: u64, text: String },
}

pub struct Net {
    pub rt: tokio::runtime::Runtime,
    pub http: reqwest::Client,
    pub base: String,
    pub port: u16,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub ctx: egui::Context,
}

/// Python and the Studio folder for the full engine, unless the user chose the Rust engine
/// (`"engine": "rust"` in settings, or `STUDIO_ENGINE=rust`) or Python or server.py is missing.
fn brain_engine(root: Option<&std::path::Path>) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let root = root?.to_path_buf();
    let paths = studio_core::Paths::new(root.clone());
    let chosen = std::env::var("STUDIO_ENGINE").ok().or_else(|| {
        let text = std::fs::read_to_string(paths.data.join("settings.json")).ok()?;
        serde_json::from_str::<Value>(&text).ok()?.get("engine")?.as_str().map(str::to_string)
    });
    if chosen.as_deref() == Some("rust") || !root.join("app").join("server.py").is_file() {
        return None;
    }
    Some((paths.python()?, root))
}

impl Net {
    pub fn new(ctx: egui::Context) -> Self {
        let port: u16 = std::env::var("CODE_STUDIO_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8765);
        let (tx, rx) = channel();
        Self {
            rt: tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().expect("runtime"),
            http: reqwest::Client::builder().no_proxy().build().expect("HTTP client"),
            base: format!("http://127.0.0.1:{port}"),
            port,
            tx,
            rx,
            ctx,
        }
    }

    /// Use a running engine (taking it over) or start the Rust engine next to this app. With Code Studio
    /// on this PC, Zahra runs on the Studio's own engine (its local models, chats and settings), as the
    /// Studio's orb always did. An engine that serves another folder is never adopted.
    pub fn start_engine(&self, root: Option<std::path::PathBuf>) {
        let (http, base, port, tx, ctx) = (self.http.clone(), self.base.clone(), self.port, self.tx.clone(), self.ctx.clone());
        // Zahra on her own: her own Rust engine on her own port, never the Studio's folder or engine
        let own = std::env::var_os("ZAHRA_OWN").is_some();
        let studio = if own { None } else { studio_core::Paths::studio_root() };
        let studio_engine = studio.as_ref().map(|r| r.join("app").join("rust").join("dist").join("studio-engine.exe")).filter(|e| e.is_file());
        let root = studio.or(root);
        self.rt.spawn(async move {
            let open = |p: u16| async move {
                tokio::time::timeout(Duration::from_millis(200), tokio::net::TcpStream::connect(("127.0.0.1", p))).await.is_ok_and(|r| r.is_ok())
            };
            let me = std::process::id();
            if open(port).await {
                if let Some(want) = &root {
                    let have = match http.get(format!("{base}/api/engine")).send().await {
                        Ok(r) => r.json::<Value>().await.ok().and_then(|v| v.get("root").and_then(Value::as_str).map(str::to_string)),
                        Err(_) => None,
                    };
                    if let Some(have) = have.filter(|h| !same_folder(h, want)) {
                        let _ = tx.send(Msg::Engine(Err(format!(
                            "Port {port} is taken by the engine of another copy ({have}). Close that app, then reopen this one."
                        ))));
                        ctx.request_repaint();
                        return;
                    }
                }
            } else if let Some((py, r)) = (!own).then(|| brain_engine(root.as_deref())).flatten() {
                // The full engine (server.py): planner and questionnaire, brief, blueprint, skills and
                // agents, review and test loop. The Rust engine answers chats without any of that, so it
                // runs only when Python is missing or the user picks it ("engine": "rust").
                let mut cmd = std::process::Command::new(py);
                cmd.arg("-I").arg(r.join("app").join("server.py"))
                    .args(["--no-window", "--parent", &me.to_string()])
                    .env("CODE_STUDIO_PORT", port.to_string())
                    .env("CODE_STUDIO_ROOT", &r)
                    .current_dir(&r)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                if let Err(e) = cmd.spawn() {
                    let _ = tx.send(Msg::Engine(Err(format!("Could not start the engine: {e}"))));
                    ctx.request_repaint();
                    return;
                }
                for _ in 0..300 {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if open(port).await {
                        break;
                    }
                }
            } else {
                let exe = studio_engine.or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("studio-engine.exe"))));
                let Some(exe) = exe.filter(|e| e.is_file()) else {
                    let _ = tx.send(Msg::Engine(Err("studio-engine.exe was not found next to the app.".into())));
                    ctx.request_repaint();
                    return;
                };
                let mut cmd = std::process::Command::new(exe);
                cmd.args(["--port", &port.to_string(), "--parent", &me.to_string()]);
                if let Some(r) = root {
                    cmd.env("CODE_STUDIO_ROOT", &r).current_dir(&r);
                }
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                if let Err(e) = cmd.spawn() {
                    let _ = tx.send(Msg::Engine(Err(format!("Could not start the engine: {e}"))));
                    ctx.request_repaint();
                    return;
                }
                for _ in 0..100 {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if open(port).await {
                        break;
                    }
                }
            }
            let _ = http.post(format!("{base}/api/adopt")).json(&json!({"pid": me})).send().await;
            let kind = match http.get(format!("{base}/api/engine")).send().await {
                Ok(r) if r.status().is_success() => "Rust engine".to_string(),
                _ => "full engine".to_string(),
            };
            let _ = tx.send(Msg::Engine(Ok(kind)));
            ctx.request_repaint();
        });
    }

    fn deliver(tx: &Sender<Msg>, ctx: &egui::Context, tag: Tag, r: Result<reqwest::Response, reqwest::Error>) -> impl std::future::Future<Output = ()> + use<> {
        let (tx, ctx) = (tx.clone(), ctx.clone());
        async move {
            let result = match r {
                Ok(resp) => {
                    let ok = resp.status().is_success();
                    match resp.json::<Value>().await {
                        Ok(v) if ok && v.get("error").is_none() => Ok(v),
                        Ok(v) => Err(v.get("error").and_then(Value::as_str).unwrap_or("Request failed").to_string()),
                        Err(e) => Err(e.to_string()),
                    }
                }
                Err(e) => Err(if e.is_connect() { "The engine is not running.".into() } else { e.to_string() }),
            };
            let _ = tx.send(Msg::Reply { tag, result });
            ctx.request_repaint();
        }
    }

    pub fn get(&self, path: &str, tag: Tag) {
        let (http, url, tx, ctx) = (self.http.clone(), format!("{}{}", self.base, path), self.tx.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let r = http.get(url).timeout(Duration::from_secs(120)).send().await;
            Self::deliver(&tx, &ctx, tag, r).await;
        });
    }

    pub fn post(&self, path: &str, body: Value, tag: Tag) {
        let (http, url, tx, ctx) = (self.http.clone(), format!("{}{}", self.base, path), self.tx.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let r = http.post(url).json(&body).timeout(Duration::from_secs(900)).send().await;
            Self::deliver(&tx, &ctx, tag, r).await;
        });
    }

    /// Stream a chat's events from `from` on, reconnecting until the chat is gone.
    pub fn stream(&self, tab: String, from: u64) {
        let (http, base, tx, ctx) = (self.http.clone(), self.base.clone(), self.tx.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let mut seq = from;
            loop {
                let url = format!("{base}/api/session/{tab}/events?from={seq}");
                let resp = match http.get(&url).send().await {
                    Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => return,
                    Ok(r) => r,
                    Err(_) => {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                };
                let mut body = resp.bytes_stream();
                let mut buf: Vec<u8> = Vec::new();
                while let Some(Ok(chunk)) = body.next().await {
                    buf.extend_from_slice(&chunk);
                    while let Some(pos) = find(&buf, b"\n\n") {
                        let frame: Vec<u8> = buf.drain(..pos + 2).collect();
                        let text = String::from_utf8_lossy(&frame);
                        for line in text.lines() {
                            if let Some(data) = line.strip_prefix("data: ")
                                && let Ok(ev) = serde_json::from_str::<Value>(data)
                            {
                                if let Some(s) = ev.get("seq").and_then(Value::as_u64) {
                                    seq = s + 1;
                                }
                                let _ = tx.send(Msg::Event { tab: tab.clone(), ev });
                            }
                        }
                        ctx.request_repaint();
                    }
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }

    /// Upload a dropped or pasted file and attach the saved copy.
    pub fn upload(&self, name: String, bytes: Vec<u8>, tag: Tag) {
        let (http, url, tx, ctx) = (self.http.clone(), format!("{}/api/upload", self.base), self.tx.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let r = http.post(url).header("X-Name", name).body(bytes).send().await;
            Self::deliver(&tx, &ctx, tag, r).await;
        });
    }
}

fn r_dir(cmd: &std::process::Command) -> std::path::PathBuf {
    cmd.get_envs()
        .find(|(k, _)| *k == "CODE_STUDIO_ROOT")
        .and_then(|(_, v)| v.map(std::path::PathBuf::from))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
