//! The HTTP API: the same routes, fields and answers as the Python engine, so both desktops
//! work with it. Anything not handled here goes to the classic engine.

use crate::app::App;
use crate::legacy::json_error;
use crate::session::{Session, new_workspace};
use crate::{model, side};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, Response, StatusCode, Uri};
use serde_json::{Map, Value, json};
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use studio_core::{catalog, history, launch, settings, transcript};

fn ok(v: Value) -> Response<Body> {
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/json")
        .body(Body::from(v.to_string()))
        .expect("static response")
}

fn query(uri: &Uri) -> Map<String, Value> {
    let mut out = Map::new();
    for pair in uri.query().unwrap_or_default().split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.insert(decode(k), decode(v).into());
    }
    out
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(x);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn ok_origin(app: &App, path: &str, h: &HeaderMap) -> bool {
    let header = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let strict = path.starts_with("/api/media/") || path.starts_with("/api/fcc/") || path.starts_with("/api/cloud/")
        || path.ends_with("/sidequestion") || path.ends_with("/sidecancel");
    if strict {
        let host = header("host");
        let name = host.rsplit_once(':').map(|(n, _)| n).unwrap_or(&host);
        if !(name == "127.0.0.1" || name == "localhost") || header("sec-fetch-site") == "cross-site" {
            return false;
        }
    }
    let origin = header("origin");
    origin.is_empty() || origin == format!("http://127.0.0.1:{}", app.port) || origin == format!("http://localhost:{}", app.port)
}

/// Everything goes through here.
pub async fn handle(State(app): State<Arc<App>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response<Body> {
    let path = uri.path().to_string();
    let r = if method == Method::GET {
        get(&app, &path, &uri, &headers).await
    } else if method == Method::POST {
        if !ok_origin(&app, &path, &headers) {
            return json_error(StatusCode::FORBIDDEN, "bad origin");
        }
        post(&app, &path, &uri, &headers, body.clone()).await
    } else {
        Ok(None)
    };
    match r {
        Ok(Some(resp)) => resp,
        Ok(None) => app.legacy.forward(method, uri.path_and_query().map(|p| p.as_str()).unwrap_or("/"), &headers, body).await,
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

type Out = anyhow::Result<Option<Response<Body>>>;

async fn get(app: &Arc<App>, path: &str, uri: &Uri, headers: &HeaderMap) -> Out {
    let q = query(uri);
    let qs = |k: &str| q.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    match path {
        "/api/state" => {
            let st = settings::load(&app.paths);
            let m = catalog::load(&app.paths)?;
            let gpt = app.chatgpt_models().await;
            let auth = app.auth_status();
            let mut a = Map::new();
            for k in ["loggedIn", "authMethod", "email", "subscriptionType", "loginExpiresAt", "error"] {
                a.insert(k.into(), auth.get(k).cloned().unwrap_or(Value::Null));
            }
            let modes: Vec<Value> = settings::MODES.iter().map(|(id, l)| json!({"id": id, "label": l})).collect();
            let tabs: Vec<Value> = app.all().iter().map(|s| json!({"id": s.id, "opts": s.opts(), "claude_session": s.claude_session()})).collect();
            let (active, active_preset) = catalog::active(&m);
            Ok(Some(ok(json!({"isolation_version": 1, "engine": "rust", "settings": st,
                "models": catalog::model_list(&m, &gpt), "efforts": catalog::EFFORTS, "efforts_by": catalog::efforts_by(),
                "chatgpt_catalog": {}, "modes": modes, "auth": a, "active_local": active,
                "active_preset": active_preset, "tabs": tabs}))))
        }
        "/api/history" => Ok(Some(ok(json!({"chats": history::list(&app.paths)})))),
        "/api/transcript" => {
            let msgs = transcript::messages(&app.paths, &qs("session"), 120, qs("local") == "1");
            Ok(Some(ok(json!({"messages": msgs}))))
        }
        "/api/running" => {
            let chats = app.all().iter().filter(|s| s.is_busy()).count();
            Ok(Some(ok(json!({"chats": chats, "media": 0}))))
        }
        "/api/model/actual" => Ok(Some(ok(model::actual(app).await))),
        "/api/engine" => Ok(Some(ok(json!({"engine": "rust", "version": env!("CARGO_PKG_VERSION"), "port": app.port, "root": app.paths.root.to_string_lossy(),
                                           "legacy_port": app.legacy.port, "pid": std::process::id()})))),
        _ => {
            if let Some(id) = path.strip_prefix("/api/session/").and_then(|r| r.strip_suffix("/events")) {
                let Some(s) = app.session(id) else { return Ok(Some(json_error(StatusCode::NOT_FOUND, "no such tab"))) };
                let seq: u64 = qs("from").parse().unwrap_or(0);
                return Ok(Some(sse(s, seq)));
            }
            if path.starts_with("/api/") {
                return Ok(None);
            }
            Ok(Some(static_file(app, path, headers)))
        }
    }
}

fn sse(s: Arc<Session>, seq: u64) -> Response<Body> {
    let stream = futures_util::stream::unfold((s, seq), |(s, mut seq)| async move {
        let chunk = loop {
            if s.closed.load(Ordering::SeqCst) {
                return None;
            }
            let notified = s.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let (batch, next) = s.events_from(seq);
            if !batch.is_empty() {
                let mut buf = String::new();
                for ev in batch {
                    buf.push_str("data: ");
                    buf.push_str(&ev.to_string());
                    buf.push_str("\n\n");
                }
                seq = next;
                break Bytes::from(buf);
            }
            tokio::select! {
                _ = &mut notified => continue,
                _ = tokio::time::sleep(Duration::from_secs(15)) => break Bytes::from_static(b": ping\n\n"),
            }
        };
        Some((Ok::<_, Infallible>(chunk), (s, seq)))
    });
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-cache")
        .body(Body::from_stream(stream))
        .expect("static response")
}

fn static_file(app: &App, path: &str, _h: &HeaderMap) -> Response<Body> {
    let web = app.paths.app.join("web");
    let rel = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
    let file = web.join(rel);
    let inside = file.canonicalize().ok().zip(web.canonicalize().ok()).is_some_and(|(f, w)| f.starts_with(w));
    if !inside || !file.is_file() {
        return json_error(StatusCode::NOT_FOUND, "not found");
    }
    let ctype = match file.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "html" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "json" => "application/json",
        _ => "text/plain",
    };
    Response::builder()
        .header("content-type", format!("{ctype}; charset=utf-8"))
        .body(Body::from(std::fs::read(file).unwrap_or_default()))
        .expect("static response")
}

fn s<'a>(b: &'a Value, k: &str) -> &'a str {
    b.get(k).and_then(Value::as_str).unwrap_or_default()
}

async fn post(app: &Arc<App>, path: &str, uri: &Uri, headers: &HeaderMap, raw: Bytes) -> Out {
    let header = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    if path == "/api/upload" {
        let name: String = header("x-name")
            .chars()
            .map(|c| if c.is_alphanumeric() || "_.- ".contains(c) { c } else { '_' })
            .collect();
        let name = if name.is_empty() { "file".to_string() } else { name };
        let name: String = name.chars().rev().take(120).collect::<Vec<_>>().into_iter().rev().collect();
        std::fs::create_dir_all(&app.paths.uploads)?;
        let out = app.paths.uploads.join(format!("{}-{name}", &uuid::Uuid::new_v4().simple().to_string()[..6]));
        std::fs::write(&out, &raw)?;
        return Ok(Some(ok(json!({"path": out.to_string_lossy()}))));
    }
    if path == "/api/transcribe" {
        return Ok(None);
    }
    let body: Value = if raw.is_empty() { json!({}) } else { serde_json::from_slice(&raw).unwrap_or(json!({})) };
    if (path == "/api/session" || path == "/api/settings" || path.ends_with("/settings"))
        && (!body.is_object() || body.get("mode").is_some_and(|m| !settings::valid_mode(m)))
    {
        return Ok(Some(json_error(StatusCode::BAD_REQUEST, "Choose a listed permission mode.")));
    }
    let _ = uri;
    // Zahra on her own (no Code Studio, so no classic engine): she thinks with Claude Code.
    if path == "/api/deskdive/route" && app.paths.python().is_none() {
        return Ok(Some(ok(zahra_route(app, &body).await)));
    }
    // Zahra on her own: open the page of her own FCC where people add providers, API keys and subscriptions.
    if path == "/api/zahra/providers" && app.paths.python().is_none() {
        let r = if fcc_exe(app).is_none() {
            json!({"ok": false, "error": "Model providers are not installed. Run the Zahra installer again and tick \u{201C}Model providers (FCC)\u{201D}."})
        } else if ensure_fcc(app).await {
            json!({"ok": true, "url": format!("{}/admin", fcc())})
        } else {
            json!({"ok": false, "error": format!("FCC did not start on port {}. Try again in a moment.", fcc_port())})
        };
        return Ok(Some(ok(r)));
    }
    match path {
        "/api/adopt" => {
            let pid = body.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
            if pid != 0 {
                app.parent.store(pid, Ordering::SeqCst);
                if app.add_user(pid) {
                    crate::watch_parent(app.clone());
                }
            }
            Ok(Some(ok(json!({"ok": true, "parent": app.parent.load(Ordering::SeqCst)}))))
        }
        "/api/compacting" => {
            let sid = s(&body, "session_id");
            let how = if s(&body, "trigger") == "manual" { "you asked for it" } else { "the chat is near the model's memory limit" };
            let hit: Vec<_> = app.all().into_iter().filter(|x| !sid.is_empty() && x.claude_session() == sid).collect();
            for x in &hit {
                x.emit(json!({"type": "app_note", "text": format!("Compacting the conversation ({how}): older messages are being summarized so the chat can go on. This can take a minute.")}));
                x.emit(json!({"type": "app", "text": "compacting the conversation\u{2026}"}));
            }
            Ok(Some(ok(json!({"ok": !hit.is_empty()}))))
        }
        "/api/cloud/activate" => {
            model::activate_cloud(app);
            Ok(Some(ok(json!({"ok": true, "local_busy": app.local_busy()}))))
        }
        "/api/settings" => {
            if let Some(prefs) = body.get("picker_defaults") {
                let valid = prefs.is_object()
                    && prefs.get("values").is_none_or(Value::is_object)
                    && prefs.get("model").is_none_or(|m| m.is_string() || m.is_null())
                    && prefs.get("values").and_then(Value::as_object).is_none_or(|vals| {
                        vals.values().all(|row| {
                            row.as_object().is_some_and(|r| {
                                r.iter().all(|(k, v)| (k == "effort" || k == "preset") && (v.is_null() || v.is_string()))
                            })
                        })
                    });
                if !valid {
                    anyhow::bail!("Invalid model defaults.");
                }
            }
            if body.get("model").and_then(Value::as_str).is_some_and(|m| !m.is_empty() && !m.starts_with("local:")) {
                model::activate_cloud(app);
            }
            let defaults = settings::defaults();
            let fields: Map<String, Value> = body
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(k, v)| defaults.contains_key(*k) && !settings::CLOUD_KEYS.contains(&k.as_str()) && !(*k == "cwd" && v.as_str().is_none_or(str::is_empty)))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            Ok(Some(ok(Value::Object(settings::update(&app.paths, fields)?))))
        }
        "/api/local/advanced" => {
            let (profile, preset) = (s(&body, "profile"), s(&body, "preset"));
            if let Some(vals) = body.get("values").and_then(Value::as_object).filter(|v| !v.is_empty()) {
                return Ok(Some(ok(catalog::set_local_advanced(&app.paths, profile, preset, vals)?)));
            }
            Ok(Some(ok(catalog::local_advanced(&app.paths, profile, preset)?)))
        }
        "/api/cloud/configure" => {
            let route = match s(&body, "cloud_target") {
                r @ ("chat" | "pc" | "ssh") => r.to_string(),
                "" => "chat".into(),
                _ => anyhow::bail!("Choose Chat only, This PC or a remote workspace in Settings."),
            };
            let mut st = Map::new();
            if route == "ssh" {
                for k in ["remote_host", "remote_workspace", "remote_port"] {
                    st.insert(k.into(), body.get(k).cloned().unwrap_or(Value::Null));
                }
            }
            st.insert("cloud_target".into(), route.clone().into());
            let st = settings::update(&app.paths, st)?;
            if route != "pc" {
                for x in app.all() {
                    if launch::on_pc(&x.opts()) {
                        x.stop().await;
                        x.inner.lock().needs_restart = true;
                        x.emit(json!({"type": "app_stopped", "text": "This PC access was turned off."}));
                    }
                }
            }
            Ok(Some(ok(json!({"ok": true, "settings": st}))))
        }
        "/api/chatgpt" => {
            app.forget_chatgpt_cache();
            Ok(None)
        }
        "/api/auth" => {
            let cmd = if s(&body, "action") == "login" { "login" } else { "logout" };
            let exe = launch::claude_exe();
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "Claude sign-in", "cmd", "/k"])
                .arg(exe)
                .args(["auth", cmd])
                .spawn();
            app.forget_auth();
            Ok(Some(ok(json!({"ok": true}))))
        }
        "/api/kill" => {
            let mut n = 0;
            for x in app.all() {
                if x.is_busy() {
                    n += 1;
                }
                x.halt().await;
            }
            Ok(Some(ok(json!({"ok": true, "chats": n}))))
        }
        "/api/model/load" => {
            let st = settings::load(&app.paths);
            let mut m = s(&body, "model").to_string();
            if m.is_empty() {
                m = settings::str_of(&st, "model").to_string();
            }
            if body.get("any_local").is_some_and(|v| v == true) && !m.starts_with("local:") {
                let active = catalog::load(&model::model_paths(app)).map(|c| catalog::active(&c).0).unwrap_or_default();
                m = format!("local:{}", if active.is_empty() { "qwen4-nvfp4" } else { &active });
            }
            let Some(profile) = m.strip_prefix("local:").map(str::to_string) else { return Ok(Some(ok(json!({"ok": true})))) };
            app.model.focus.store(true, Ordering::SeqCst);
            let preset = s(&body, "preset").to_string();
            let a = app.clone();
            // Zahra waits for the answer: ready, or the reason it did not start
            if body.get("wait").is_some_and(|v| v == true) {
                let a2 = a.clone();
                let allowed = move || model::local_enabled(&a2);
                return Ok(Some(ok(match model::ensure_local(&a, &profile, &preset, &allowed).await {
                    Ok(()) => json!({"ok": true}),
                    Err(e) => json!({"ok": false, "error": e}),
                })));
            }
            tokio::spawn(async move {
                let a2 = a.clone();
                let allowed = move || model::local_enabled(&a2);
                if let Err(e) = model::ensure_local(&a, &profile, &preset, &allowed).await {
                    tracing::warn!("model load: {e}");
                }
            });
            Ok(Some(ok(json!({"ok": true}))))
        }
        "/api/model/unload" => {
            if app.local_busy() {
                return Ok(Some(ok(json!({"ok": false, "error": "A chat is still answering with the local model."}))));
            }
            app.model.focus.store(false, Ordering::SeqCst);
            app.model.gpu.lock().restore = false;
            let _g = app.model.start.lock().await;
            if !model::local_enabled(app) {
                let port = app.model.port();
                model::stop(app, port).await;
            }
            Ok(Some(ok(json!({"ok": true}))))
        }
        "/api/gpu/borrow" => Ok(Some(ok(model::gpu_borrow(app).await))),
        "/api/gpu/return" => Ok(Some(ok(model::gpu_return(app).await))),
        "/api/history/forget" => {
            history::forget(&app.paths, s(&body, "key"))?;
            Ok(Some(ok(json!({"ok": true}))))
        }
        "/api/history/close" => {
            let k = s(&body, "key");
            if history::load(&app.paths).contains_key(k) {
                let mut f = Map::new();
                f.insert("open".into(), false.into());
                history::save(&app.paths, k, f)?;
            }
            Ok(Some(ok(json!({"ok": true}))))
        }
        "/api/session" => new_session(app, &body).map(|v| Some(ok(v))),
        _ => {
            if let Some(rest) = path.strip_prefix("/api/session/")
                && let Some((id, act)) = rest.split_once('/')
            {
                let Some(sess) = app.session(id) else { return Ok(Some(json_error(StatusCode::NOT_FOUND, "no such tab"))) };
                return session_action(app, &sess, act, &body, headers).await;
            }
            Ok(None)
        }
    }
}

fn new_session(app: &Arc<App>, body: &Value) -> anyhow::Result<Value> {
    let st = settings::load(&app.paths);
    if body.get("model").is_some() && s(body, "model").is_empty() {
        anyhow::bail!("Select a model before starting this chat.");
    }
    let mut opts = Map::new();
    for k in ["model", "preset", "effort", "mode", "cwd"] {
        let v = body.get(k).filter(|v| v.as_str().is_some_and(|x| !x.is_empty())).cloned().or_else(|| st.get(k).cloned()).unwrap_or(Value::Null);
        opts.insert(k.into(), v);
    }
    let model_id = opts["model"].as_str().unwrap_or_default().to_string();
    opts.insert("chrome".into(), st.get("chrome").is_some_and(|v| v == true).into());
    opts.insert("resume".into(), s(body, "resume").into());
    opts.insert("chat_key".into(), s(body, "chat_key").into());
    opts.insert("title".into(), s(body, "title").into());
    opts.insert("fork".into(), body.get("fork").is_some_and(|v| v == true).into());
    let fresh = s(body, "resume").is_empty() && s(body, "chat_key").is_empty();
    opts.insert("fast".into(), (body.get("fast").is_some_and(|v| v == true) && model_id.starts_with("chatgpt:")).into());
    if !model_id.starts_with("local:") {
        let saved = if fresh {
            st.clone()
        } else {
            history::load(&app.paths)
                .get(s(body, "chat_key"))
                .and_then(|c| c.get("opts"))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        };
        let defaults = settings::defaults();
        for k in settings::CLOUD_KEYS {
            let v = saved.get(k).filter(|v| !v.is_null() && v.as_str() != Some("")).cloned().unwrap_or_else(|| defaults[k].clone());
            opts.insert(k.into(), v);
        }
        opts.insert("chrome".into(), false.into());
    }
    // scope_session: a new local or This-PC chat gets its own fresh folder.
    let fresh_chat = fresh && body.get("fresh_chat").is_none_or(|v| v != false);
    opts.insert("fresh_chat".into(), fresh_chat.into());
    if launch::on_pc(&opts) {
        opts.insert("mode".into(), "default".into());
    }
    if fresh_chat && (model_id.starts_with("local:") || launch::on_pc(&opts)) && body.get("use_picked_folder").is_none_or(|v| v != true) {
        opts.insert("cwd".into(), new_workspace(app).into());
    }
    let sess = Session::new(app, opts.clone());
    app.sessions.lock().push(sess.clone());
    if fresh {
        let mut f = Map::new();
        for k in ["model", "preset", "effort", "mode", "cwd"] {
            if k != "mode" || !launch::on_pc(&opts) {
                f.insert(k.into(), opts.get(k).cloned().unwrap_or(Value::Null));
            }
        }
        settings::update(&app.paths, f)?;
    }
    Ok(json!({"id": sess.id, "opts": sess.opts()}))
}

async fn session_action(app: &Arc<App>, sess: &Arc<Session>, act: &str, body: &Value, headers: &HeaderMap) -> Out {
    let done = || Ok(Some(ok(json!({"ok": true}))));
    match act {
        "send" => {
            let files: Vec<String> = body
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|f| f.as_str().map(str::to_string))
                .collect();
            sess.send(s(body, "text").to_string(), files)?;
            done()
        }
        "permission" => {
            let sugg = body.get("suggestions").and_then(Value::as_array).cloned();
            let scope = if s(body, "scope").is_empty() { "once" } else { s(body, "scope") };
            sess.answer_permission(s(body, "request_id"), body.get("allow").is_some_and(|v| v == true), body.get("input").cloned(),
                                   scope, sugg, s(body, "tool_name"), s(body, "message")).await?;
            done()
        }
        "pause" => Ok(Some(ok(json!({"paused": sess.pause(body.get("pause").is_some_and(|v| v == true))})))),
        "clear" => {
            sess.clear().await;
            Ok(Some(ok(json!({"ok": true, "cwd": sess.opts().get("cwd")}))))
        }
        "interrupt" => {
            sess.halt().await;
            done()
        }
        "redirect" => {
            sess.redirect().await;
            done()
        }
        "steer" => Ok(Some(ok(json!({"stage": sess.steer(s(body, "text")).await?})))),
        "settings" => {
            if body.get("checkpoint").is_some_and(|v| v == true) {
                anyhow::bail!("Wait for the active step to finish, then change the settings.");
            }
            let keys: Vec<&String> = body.as_object().map(|o| o.keys().collect()).unwrap_or_default();
            if keys.len() == 1 && keys[0] == "mode" && !sess.is_local() {
                return Ok(Some(json_error(StatusCode::CONFLICT, "Permission mode can only be changed in a local chat.")));
            }
            let mut o = Map::new();
            for k in ["model", "preset", "effort", "mode", "cwd"] {
                if let Some(v) = body.get(k).filter(|v| v.as_str().is_some_and(|x| !x.is_empty())) {
                    o.insert(k.into(), v.clone());
                }
            }
            if let Some(f) = body.get("fast") {
                o.insert("fast".into(), (f == true).into());
            }
            sess.restart(o).await?;
            if body.get("continue").is_some_and(|v| v == true) {
                sess.send("Continue the task exactly where you stopped (the app switched the model because the previous provider's usage ran out).".into(), Vec::new())?;
            }
            let o = sess.opts();
            Ok(Some(ok(json!({"ok": true, "mode": o.get("mode").and_then(Value::as_str).unwrap_or("default"),
                              "cwd": o.get("cwd"), "cloud_target": o.get("cloud_target").and_then(Value::as_str).unwrap_or("chat")}))))
        }
        "export" => {
            let o = sess.opts();
            let g = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            let p = transcript::export_md(&app.paths, &sess.claude_session(), &g("model"), &g("effort"), &g("cwd"))?;
            Ok(Some(ok(json!({"path": p.to_string_lossy()}))))
        }
        "title" => {
            sess.inner.lock().title = s(body, "title").chars().take(200).collect();
            sess.remember(true);
            done()
        }
        "close" => {
            sess.close().await;
            app.sessions.lock().retain(|x| x.id != sess.id);
            done()
        }
        "plan" => Ok(Some(ok(json!({"ask": false})))),
        "sidecancel" => Ok(Some(ok(json!({"cancelled": false})))),
        "sidequestion" => {
            let ndjson = headers.get("accept").and_then(|v| v.to_str().ok()).is_some_and(|a| a.to_lowercase().contains("application/x-ndjson"));
            let reply = side::ask(app, sess, body).await;
            if ndjson {
                let line = match reply {
                    Ok(v) => v,
                    Err(e) => json!({"request_id": s(body, "request_id"), "error": e.to_string()}),
                };
                return Ok(Some(
                    Response::builder()
                        .header("content-type", "application/x-ndjson")
                        .body(Body::from(format!("{line}\n")))
                        .expect("static response"),
                ));
            }
            Ok(Some(ok(reply?)))
        }
        "learning" | "questionexamples" => Ok(Some(json_error(StatusCode::NOT_IMPLEMENTED,
            "Project learning and online question examples run in the classic engine."))),
        _ => Ok(Some(json_error(StatusCode::NOT_FOUND, "not found"))),
    }
}

/// FCC's port: 8082, or ZAHRA_FCC_PORT (for a second copy, tests and screenshots).
fn fcc_port() -> u16 {
    std::env::var("ZAHRA_FCC_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8082)
}

fn fcc() -> String {
    format!("http://127.0.0.1:{}", fcc_port())
}

/// Zahra's own copy of Free Claude Code (installed by her setup), or the Studio's.
fn fcc_exe(app: &Arc<App>) -> Option<std::path::PathBuf> {
    // her own copy, else the one ALSAMI AI Code Studio already installed on this PC
    let studio = studio_core::paths::Paths::studio_root().map(|r| r.join("free-claude-code"));
    [Some(app.paths.root.join("tools").join("fcc")), Some(app.paths.root.join("free-claude-code")), studio]
        .into_iter()
        .flatten()
        .map(|d| d.join(".venv").join("Scripts").join("fcc-server.exe"))
        .find(|p| p.is_file())
}

async fn fcc_admin(path: &str, secs: u64) -> Option<Value> {
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(secs)).build().ok()?;
    let base = fcc();
    let r = client.get(format!("{base}/admin/api{path}")).header("Origin", base.as_str()).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.json::<Value>().await.ok()
}

/// Start FCC (port 8082 unless ZAHRA_FCC_PORT says otherwise) when it is not running. Its own settings (~/.fcc) stay its own: only the
/// address and "do not open a browser" are given, for this run.
async fn ensure_fcc(app: &Arc<App>) -> bool {
    if fcc_admin("/status", 2).await.is_some() {
        return true;
    }
    let Some(exe) = fcc_exe(app) else { return false };
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.env("HOST", "127.0.0.1").env("PORT", fcc_port().to_string()).env("FCC_OPEN_BROWSER", "false")
        .current_dir(exe.parent().unwrap_or(&app.paths.root))
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::winproc::no_window(&mut cmd);
    if cmd.spawn().is_err() {
        return false;
    }
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if fcc_admin("/status", 2).await.is_some() {
            return true;
        }
    }
    false
}

/// The models connected in FCC, as "fcc:provider/model" with a readable label.
async fn fcc_models() -> Vec<Value> {
    let Some(v) = fcc_admin("/models", 8).await else { return Vec::new() };
    let mut rows: Vec<Value> = v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|m| {
            let (provider, name) = m.split_once('/')?;
            if provider.contains('~') || name.is_empty() || m.len() > 200 {
                return None;
            }
            let title = match provider {
                "openai" => "ChatGPT".to_string(),
                "anthropic" => "Anthropic".to_string(),
                "openrouter" | "open_router" => "OpenRouter".to_string(),
                "openai_api" | "openai_chat" | "openai_responses" => "OpenAI".to_string(),
                "openai_codex" => "ChatGPT (Codex)".to_string(),
                "deepseek" => "DeepSeek".to_string(),
                "github_copilot" => "GitHub Copilot".to_string(),
                "google_openai" => "Google".to_string(),
                "alibaba_cloud" => "Alibaba Cloud".to_string(),
                "opencode" => "OpenCode".to_string(),
                "nvidia_nim" => "NVIDIA NIM".to_string(),
                "lmstudio" => "LM Studio".to_string(),
                "llamacpp" => "llama.cpp".to_string(),
                p => {
                    let mut c = p.replace('_', " ");
                    if let Some(f) = c.get_mut(0..1) {
                        f.make_ascii_uppercase();
                    }
                    c
                }
            };
            Some(json!({"id": format!("fcc:{m}"), "label": format!("{title} \u{b7} {name}")}))
        })
        .collect();
    rows.sort_by(|a, b| a["label"].as_str().cmp(&b["label"].as_str()));
    rows
}

/// The brain for the Zahra bubble when the classic engine is not installed: Claude through
/// Claude Code (your own sign-in stays inside it), or any model connected in her own FCC.
async fn zahra_route(app: &Arc<App>, body: &Value) -> Value {
    let claudes: Vec<Value> = catalog::CLAUDE_MODELS
        .iter()
        .map(|(id, label)| json!({"id": id, "label": format!("Claude \u{b7} {}", label.trim_start_matches("Claude "))}))
        .collect();
    let want = body.get("brain").and_then(Value::as_str).filter(|b| ["local", "cloud", "chatgpt", "claude"].contains(b)).unwrap_or("claude");
    let has_fcc = fcc_exe(app).is_some();
    // the local models on this PC (her own, or Code Studio's) with their speed and memory presets
    let cat = catalog::load(&model::model_paths(app)).unwrap_or(Value::Null);
    let (active, active_preset) = catalog::active(&cat);
    let locals: Vec<Value> = catalog::profiles(&cat)
        .iter()
        .map(|(id, p)| {
            let presets: Vec<Value> = p.get("presets").and_then(Value::as_object).map(|o| {
                o.iter().map(|(k, v)| json!({"id": k, "label": v.get("label").and_then(Value::as_str).unwrap_or(k), "detail": v.get("detail").and_then(Value::as_str).unwrap_or("")})).collect()
            }).unwrap_or_default();
            json!({"id": format!("local:{id}"), "label": p.get("label").and_then(Value::as_str).unwrap_or(id), "alias": p.get("alias").and_then(Value::as_str).unwrap_or("qwen4-local"),
                   "port": catalog::port_of(p), "presets": presets, "active_preset": if *id == active { active_preset.clone() } else { String::new() }})
        })
        .collect();
    // the model list needs FCC running: start it when she is set to use it (or it already runs)
    let clouds = if has_fcc && (want != "claude" || fcc_admin("/status", 1).await.is_some()) && ensure_fcc(app).await { fcc_models().await } else { Vec::new() };
    let base = json!({"endpoint": format!("{}/v1", fcc()), "key": "studio-fcc", "cloud_models": clouds, "chatgpt_models": [],
                      "claude_models": claudes, "local_models": locals, "runner": "deskdive", "standalone": true, "fcc": has_fcc});
    let with = |extra: Value| {
        let mut b = base.clone();
        if let (Some(o), Some(e)) = (b.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        b
    };
    if want == "local" {
        if locals.is_empty() {
            return with(json!({"ok": false, "brain": "local", "error": "No local model on this PC. Set one up in Code Studio, or pick another brain."}));
        }
        if !has_fcc || !ensure_fcc(app).await {
            return with(json!({"ok": false, "brain": "local", "error": "The model server (FCC) is not installed or did not start. Run the Zahra installer and tick \u{201C}Model providers (FCC)\u{201D}."}));
        }
        let asked = body.get("model").and_then(Value::as_str).unwrap_or_default();
        let pick = locals.iter().find(|m| m["id"] == asked).or_else(|| locals.iter().find(|m| m["id"] == format!("local:{active}"))).unwrap_or(&locals[0]).clone();
        let presets: Vec<String> = pick["presets"].as_array().map(|a| a.iter().filter_map(|p| p["id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
        let want_preset = body.get("preset").and_then(Value::as_str).unwrap_or_default();
        let preset = if presets.iter().any(|p| p == want_preset) { want_preset.to_string() } else if !pick["active_preset"].as_str().unwrap_or_default().is_empty() { pick["active_preset"].as_str().unwrap_or_default().to_string() } else { presets.first().cloned().unwrap_or_default() };
        return with(json!({"ok": true, "brain": "local", "local": true, "own_model": true, "id": pick["id"], "preset": preset,
                           "model": format!("llamacpp/{}", pick["alias"].as_str().unwrap_or("qwen4-local")), "port": pick["port"], "label": format!("Local \u{b7} {}", pick["label"].as_str().unwrap_or_default())}));
    }
    if want != "claude" {
        if !has_fcc {
            return with(json!({"ok": false, "brain": want,
                "error": "Model providers are not installed. Run the Zahra installer again and tick \u{201C}Model providers (FCC)\u{201D}, or pick Claude in her menu."}));
        }
        let ids: Vec<String> = clouds.iter().filter_map(|m| m["id"].as_str().map(str::to_string)).collect();
        if ids.is_empty() {
            return with(json!({"ok": false, "brain": "cloud",
                "error": "No model is connected yet. Open her menu, Brain, \u{201C}Add a model provider\u{2026}\u{201D}, connect one, then refresh."}));
        }
        let asked = body.get("model").and_then(Value::as_str).unwrap_or_default().to_string();
        let id = if ids.contains(&asked) { asked } else { ids[0].clone() };
        let label = clouds.iter().find(|m| m["id"].as_str() == Some(id.as_str())).and_then(|m| m["label"].as_str()).unwrap_or(&id).to_string();
        let model = id.trim_start_matches("fcc:").to_string();
        // the Studio's local model through FCC's llama.cpp provider: it has to be loaded before she asks it anything
        let local = model.starts_with("llamacpp/") || model.starts_with("llamacpp~");
        return with(json!({"ok": true, "brain": "cloud", "local": local, "port": 8080, "own_model": local && !locals.is_empty(), "studio_model": local, "id": id, "model": model, "label": label}));
    }
    let exe = launch::claude_exe();
    if !exe.is_file() {
        return with(json!({"ok": false, "brain": "claude",
            "error": "Claude Code is not installed. Install it from claude.ai/code, sign in once, then try again."}));
    }
    let picked = std::fs::read_to_string(app.paths.settings())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v["model"].as_str().map(str::to_string))
        .unwrap_or_default();
    let ids: Vec<&str> = catalog::CLAUDE_MODELS.iter().map(|(id, _)| *id).collect();
    let asked = body.get("model").and_then(Value::as_str).unwrap_or_default();
    let model = if ids.contains(&asked) { asked.to_string() } else if ids.contains(&picked.as_str()) { picked } else { "claude-sonnet-5-5".into() };
    let label = catalog::CLAUDE_MODELS.iter().find(|(id, _)| *id == model).map(|(_, l)| format!("Claude \u{b7} {}", l.trim_start_matches("Claude "))).unwrap_or_default();
    with(json!({"ok": true, "brain": "claude", "runner": "claude", "local": false, "id": model, "model": model, "label": label,
                "exe": exe.to_string_lossy()}))
}
