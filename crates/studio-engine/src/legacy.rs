//! Features not yet in the Rust engine (media generation, plan usage, sign-in, FCC hub, voice
//! scan, usage report, transcription) are answered by the classic Python engine, started on
//! demand on the next port and stopped with this engine.

use axum::body::Body;
use axum::http::{HeaderMap, Method, Response, StatusCode};
use std::time::Duration;
use studio_core::Paths;

pub struct Legacy {
    pub port: u16,
    root: std::path::PathBuf,
    start: tokio::sync::Mutex<Option<tokio::process::Child>>,
    http: reqwest::Client,
}

impl Legacy {
    pub fn new(paths: &Paths, port: u16) -> Self {
        Self {
            port: port + 1,
            root: paths.root.clone(),
            start: tokio::sync::Mutex::new(None),
            http: reqwest::Client::builder().no_proxy().build().expect("HTTP client"),
        }
    }

    async fn up(&self) -> bool {
        tokio::net::TcpStream::connect(("127.0.0.1", self.port)).await.is_ok()
    }

    async fn ensure(&self) -> anyhow::Result<()> {
        if self.up().await {
            return Ok(());
        }
        let mut g = self.start.lock().await;
        if self.up().await {
            return Ok(());
        }
        let paths = Paths::new(self.root.clone());
        let py = paths.python().ok_or_else(|| anyhow::anyhow!("The classic engine's Python is missing."))?;
        let mut cmd = tokio::process::Command::new(py);
        cmd.arg("-I")
            .arg(paths.app.join("server.py"))
            .args(["--no-window", "--parent", &std::process::id().to_string()])
            .env("CODE_STUDIO_PORT", self.port.to_string())
            .current_dir(&paths.root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        crate::winproc::no_window(&mut cmd);
        *g = Some(cmd.spawn()?);
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if self.up().await {
                return Ok(());
            }
        }
        anyhow::bail!("The classic engine did not start.")
    }

    pub async fn stop(&self) {
        if let Some(mut c) = self.start.lock().await.take() {
            if let Some(pid) = c.id() {
                crate::winproc::kill_tree(pid).await;
            }
            let _ = c.kill().await;
        }
    }

    /// Forward one request and stream the answer back.
    pub async fn forward(&self, method: Method, path_and_query: &str, headers: &HeaderMap, body: bytes::Bytes) -> Response<Body> {
        if let Err(e) = self.ensure().await {
            return json_error(StatusCode::SERVICE_UNAVAILABLE, &e.to_string());
        }
        let url = format!("http://127.0.0.1:{}{}", self.port, path_and_query);
        let m = reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);
        let mut req = self.http.request(m, url).timeout(Duration::from_secs(900));
        for name in ["content-type", "accept", "x-studio-action", "x-name", "x-ext"] {
            if let Some(v) = headers.get(name).and_then(|v| v.to_str().ok()) {
                req = req.header(name, v);
            }
        }
        if !body.is_empty() || method == Method::POST {
            req = req.body(body);
        }
        match req.send().await {
            Ok(r) => {
                let status = StatusCode::from_u16(r.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
                let ctype = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("application/json").to_string();
                Response::builder()
                    .status(status)
                    .header("content-type", ctype)
                    .body(Body::from_stream(r.bytes_stream()))
                    .unwrap_or_else(|_| json_error(StatusCode::BAD_GATEWAY, "bad reply"))
            }
            Err(e) => json_error(StatusCode::BAD_GATEWAY, &format!("Classic engine: {e}")),
        }
    }
}

pub fn json_error(code: StatusCode, msg: &str) -> Response<Body> {
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(Body::from(serde_json::json!({"error": msg}).to_string()))
        .expect("static response")
}
