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
    Usage,
    Limits,
    Quiet,
    Note(String),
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

    /// Use a running engine (taking it over) or start the Rust engine next to this app.
    pub fn start_engine(&self, root: Option<std::path::PathBuf>) {
        let (http, base, port, tx, ctx) = (self.http.clone(), self.base.clone(), self.port, self.tx.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let open = |p: u16| async move {
                tokio::time::timeout(Duration::from_millis(200), tokio::net::TcpStream::connect(("127.0.0.1", p))).await.is_ok_and(|r| r.is_ok())
            };
            let me = std::process::id();
            if !open(port).await {
                let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("studio-engine.exe")));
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
                _ => "classic engine".to_string(),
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
