//! One DeskDive desktop helper (`deskdive mcp`) for the whole orb session.
//!
//! Claude starts its tools fresh for every turn, and DeskDive's canvas lives inside that helper,
//! so a drawing vanished the moment Claude answered. The orb now keeps a single helper running and
//! each Claude turn reaches it through `AlsamiStudio --mcp-relay <port> <token>`, a tiny pipe. The
//! helper is set up (initialize) once; the host answers each turn's own initialize from that, and
//! gives every request a fresh id so answers go back to the right turn. Drawings stay until they are
//! cleared or the orb closes.
//!
//! The relay port listens on 127.0.0.1 only and every connection must first send the session's
//! random token, so no other program can drive the desktop through it.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Shared {
    stdin: Mutex<ChildStdin>,
    /// host id -> (connection, the id that connection used, the method)
    pending: Mutex<HashMap<u64, (u64, Value, String)>>,
    art: Mutex<std::sync::mpsc::Sender<crate::art::Cmd>>,
    cursor: Mutex<std::sync::mpsc::Sender<crate::cursor::Cmd>>,
    conns: Mutex<HashMap<u64, TcpStream>>,
    next: AtomicU64,
    init: Value,
}

pub struct McpHost {
    pub port: u16,
    pub token: String,
    child: Arc<Mutex<Child>>,
    art: std::sync::mpsc::Sender<crate::art::Cmd>,
    stdin: Arc<Shared>,
}

impl Drop for McpHost {
    fn drop(&mut self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
        }
    }
}

fn send_line(w: &mut impl Write, v: &Value) -> bool {
    writeln!(w, "{v}").and_then(|_| w.flush()).is_ok()
}

impl McpHost {
    /// Call one of DeskDive's own tools from the orb (the answer is not needed).
    fn call(&self, tool: &str) {
        let id = (1u64 << 60) + self.stdin.next.fetch_add(1, Ordering::SeqCst);
        let v = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": {}}});
        if let Ok(mut i) = self.stdin.stdin.lock() {
            send_line(&mut *i, &v);
        }
    }

    /// Freeze whatever DeskDive is doing on the desktop right now (moves, clicks, held keys).
    pub fn stop_actions(&self) {
        self.call("session_stop");
        crate::bginput::set_stopped(true);
        if let Ok(tx) = self.stdin.cursor.lock() {
            let _ = tx.send(crate::cursor::Cmd::Hide);
        }
    }

    /// Let DeskDive act again (before the next turn).
    pub fn resume_actions(&self) {
        self.call("session_resume");
        crate::bginput::set_stopped(false);
    }

    /// Show an action with the orb's cursor only (tests).
    #[allow(dead_code)]
    pub fn show_action(&self, args: Value) {
        if let Ok(tx) = self.stdin.cursor.lock() {
            let _ = tx.send(crate::cursor::Cmd::Act(args));
        }
    }

    /// Remove every drawing from the desktop.
    pub fn clear_drawings(&self) {
        let _ = self.art.send(crate::art::Cmd::Clear(None));
    }

    pub fn alive(&self) -> bool {
        self.child.lock().ok().and_then(|mut c| c.try_wait().ok()).flatten().is_none()
    }

    pub fn start(deskdive: &Path) -> Option<Self> {
        let mut cmd = Command::new(deskdive);
        cmd.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        crate::voice::no_window(&mut cmd);
        let mut child = cmd.spawn().ok()?;
        let mut stdin = child.stdin.take()?;
        let mut out = BufReader::new(child.stdout.take()?);
        // Set the helper up once.
        let hello = json!({"jsonrpc": "2.0", "id": "orb-init", "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "alsami-orb", "version": "1"}}});
        if !send_line(&mut stdin, &hello) {
            let _ = child.kill();
            return None;
        }
        let mut init = Value::Null;
        let mut line = String::new();
        for _ in 0..50 {
            line.clear();
            if out.read_line(&mut line).ok()? == 0 {
                break;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && v["id"] == "orb-init"
            {
                init = v["result"].clone();
                break;
            }
        }
        if init.is_null() {
            let _ = child.kill();
            return None;
        }
        send_line(&mut stdin, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        let token = format!("{:032x}", rand_u128());
        let art = crate::art::Art::start();
        let art_tx = art.tx.clone();
        let shared = Arc::new(Shared { stdin: Mutex::new(stdin), pending: Mutex::new(HashMap::new()), conns: Mutex::new(HashMap::new()), next: AtomicU64::new(1), init, art: Mutex::new(art.tx), cursor: Mutex::new(crate::cursor::Cursor::start().tx) });

        // Helper -> the turn that asked.
        {
            let shared = shared.clone();
            std::thread::spawn(move || {
                for l in out.lines().map_while(Result::ok) {
                    let Ok(mut v) = serde_json::from_str::<Value>(&l) else { continue };
                    if let Some(hid) = v["id"].as_u64() {
                        let Some((conn, orig, method)) = shared.pending.lock().ok().and_then(|mut p| p.remove(&hid)) else { continue };
                        v["id"] = orig;
                        if method == "tools/list"
                            && let Some(tools) = v.pointer_mut("/result/tools").and_then(Value::as_array_mut)
                        {
                            // DeskDive's basic shapes are replaced by the art tools.
                            tools.retain(|t| t["name"] != "overlay_annotate");
                            tools.extend(art_tools());
                        }
                        if let Some(s) = shared.conns.lock().ok().and_then(|mut c| c.get_mut(&conn).and_then(|s| s.try_clone().ok())) {
                            let mut s = s;
                            send_line(&mut s, &v);
                        }
                    } else if v.get("id").is_none() {
                        // a notification: every connected turn gets it
                        if let Ok(mut c) = shared.conns.lock() {
                            for s in c.values_mut() {
                                send_line(s, &v);
                            }
                        }
                    }
                }
            });
        }
        // Turns connecting through the relay.
        {
            let (shared, token) = (shared.clone(), token.clone());
            std::thread::spawn(move || {
                let mut ids = 0u64;
                for s in listener.incoming().map_while(Result::ok) {
                    ids += 1;
                    let (shared, token, conn) = (shared.clone(), token.clone(), ids);
                    std::thread::spawn(move || serve(shared, s, conn, &token));
                }
            });
        }
        // DeskDive's own control strip: Zahra shows the state and asks for permission herself
        hide_strip(child.id());
        Some(Self { port, token, child: Arc::new(Mutex::new(child)), art: art_tx, stdin: shared })
    }
}

fn serve(shared: Arc<Shared>, s: TcpStream, conn: u64, token: &str) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(w) = s.try_clone() else { return };
    let mut lines = BufReader::new(s);
    let mut first = String::new();
    if lines.read_line(&mut first).is_err() || first.trim() != token {
        return;
    }
    let _ = lines.get_ref().set_read_timeout(None);
    if let Ok(mut c) = shared.conns.lock() {
        c.insert(conn, w);
    }
    let reply = |v: &Value| {
        if let Some(mut s) = shared.conns.lock().ok().and_then(|mut c| c.get_mut(&conn).and_then(|s| s.try_clone().ok())) {
            send_line(&mut s, v);
        }
    };
    for l in lines.lines().map_while(Result::ok) {
        let Ok(mut v) = serde_json::from_str::<Value>(&l) else { continue };
        let method = v["method"].as_str().unwrap_or_default().to_string();
        let Some(orig) = v.get("id").cloned() else { continue }; // notifications stay here
        if method.is_empty() {
            continue; // an answer to a request the helper never sent
        }
        if method == "initialize" {
            reply(&json!({"jsonrpc": "2.0", "id": orig, "result": shared.init}));
            continue;
        }
        if method == "ping" {
            reply(&json!({"jsonrpc": "2.0", "id": orig, "result": {}}));
            continue;
        }
        if method == "tools/call" {
            let name = v.pointer("/params/name").and_then(Value::as_str).unwrap_or_default().to_string();
            let args = v.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
            // the orb's own cursor shows where each action lands
            let cmd = match name.as_str() {
                "desktop_act" => Some(crate::cursor::Cmd::Act(args.clone())),
                "desktop_observe" => Some(crate::cursor::Cmd::Look),
                "session_stop" => Some(crate::cursor::Cmd::Hide),
                _ => None,
            };
            if let (Some(c), Ok(tx)) = (cmd, shared.cursor.lock()) {
                let _ = tx.send(c);
            }
            // actions run in the background: the user's own mouse pointer never moves
            if name == "desktop_act"
                && let Some(result) = crate::bginput::act(&args)
            {
                reply(&json!({"jsonrpc": "2.0", "id": orig, "result": result}));
                continue;
            }
            if let Some(result) = art_call(&shared, &name, &args) {
                reply(&json!({"jsonrpc": "2.0", "id": orig, "result": result}));
                continue;
            }
        }
        let hid = shared.next.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut p) = shared.pending.lock() {
            p.insert(hid, (conn, orig.clone(), method.clone()));
        }
        v["id"] = json!(hid);
        let ok = shared.stdin.lock().map(|mut i| send_line(&mut *i, &v)).unwrap_or(false);
        if !ok {
            reply(&json!({"jsonrpc": "2.0", "id": orig, "error": {"code": -32000, "message": "DeskDive helper stopped"}}));
        }
    }
    if let Ok(mut c) = shared.conns.lock() {
        c.remove(&conn);
    }
    if let Ok(mut p) = shared.pending.lock() {
        p.retain(|_, (c, _, _)| *c != conn);
    }
}

/// The art tools Claude sees in place of DeskDive's shapes.
fn art_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "desktop_draw",
            "description": "Draw artwork on the user's desktop like an artist: a complete SVG document (with a viewBox) rendered on a see-through layer over the screen and drawn in element by element. Use the full power of SVG for detailed, beautiful work: many <path> brush strokes with stroke-linecap/linejoin round and varied widths, smooth cubic curves, layered fills, linear/radial gradients, opacity, feGaussianBlur for soft shading, shadows and highlights, hatching, text. Build the picture in drawing order (big shapes and base colours first, then shading, then fine detail and outlines last) as separate top-level elements so it appears stroke by stroke. Drawings stay on screen until cleared; several can be shown at once.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "svg": {"type": "string", "description": "A complete <svg ...viewBox=...>...</svg> document."},
                    "x": {"type": "number", "minimum": 0, "maximum": 1, "description": "Left edge, as a fraction of the screen width. Default: centred."},
                    "y": {"type": "number", "minimum": 0, "maximum": 1, "description": "Top edge, as a fraction of the screen height. Default: centred."},
                    "width": {"type": "number", "minimum": 0.02, "maximum": 1, "description": "Width as a fraction of the screen width (height follows the viewBox). Default 0.35."},
                    "id": {"type": "string", "description": "A name, to replace or remove this drawing later."},
                    "reveal_seconds": {"type": "number", "minimum": 0, "maximum": 30, "description": "How long the drawing-in takes. Default 4; 0 shows it at once."},
                    "animations": {
                        "type": "array",
                        "description": "Continuous movement after it is drawn. Give the moving parts ids in the SVG (a tail, ears, eyelids, a paw, whiskers; wrap a part in <g id=...> if needed) and animate them here, e.g. a tail wagging: {target:'tail', rotate:[-15,20], origin:[x,y where the tail joins the body], period:1.2}; blinking eyelids: {target:'lids', scale:[[1,0.1],[1,1]], origin:[...], period:3}; breathing: {target:'body', scale:[[1,1],[1.03,1.03]], origin:[...], period:2.5}.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "target": {"type": "string", "description": "id of the SVG element to move"},
                                "rotate": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "[from, to] degrees"},
                                "translate": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 2, "description": "[[x,y] from, [x,y] to] in viewBox units"},
                                "scale": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 2, "description": "[[sx,sy] from, [sx,sy] to]"},
                                "opacity": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "[from, to], 0..1"},
                                "origin": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "pivot point [x,y] in viewBox units"},
                                "period": {"type": "number", "description": "seconds for one full cycle (default 1.5)"},
                                "delay": {"type": "number", "description": "seconds before it starts"},
                                "loop": {"type": "string", "enum": ["pingpong", "repeat"], "description": "pingpong (default): smooth back and forth. repeat: from→to then jump back, e.g. rotate [0,360] to spin"}
                            },
                            "required": ["target"]
                        }
                    },
                    "frames": {"type": "array", "items": {"type": "string"}, "description": "Flipbook animation: several complete SVG documents (same viewBox) shown in a loop, e.g. walk-cycle poses. Use instead of svg's single picture when the shape itself changes."},
                    "fps": {"type": "number", "description": "Frames per second for frames (default 8)."},
                    "move_to": {"type": "object", "description": "The whole drawing travels across the screen: to x,y (fractions of the screen) over period seconds, back and forth (pingpong) or starting over (repeat).",
                        "properties": {"x": {"type": "number"}, "y": {"type": "number"}, "period": {"type": "number"}, "loop": {"type": "string", "enum": ["pingpong", "repeat"]}}, "required": ["x", "y"]}
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "window_arrange",
            "description": "Move, resize, snap, maximize, minimize, restore or raise a window, without the user's mouse (it works on every app, where dragging an edge with background input does not). Use this whenever the user asks to make a window bigger or smaller, drag it from a corner, move it, put it on one side, fill the screen, hide it or bring it up. The window glides there and the orb's pointer shows the grab and pull.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": {"type": "string", "description": "Part of the window's title or its app name (e.g. \"Notepad\"); \"active\" for the one in front (default)."},
                    "action": {"type": "string", "enum": ["resize", "scale", "move", "bounds", "center", "snap_left", "snap_right", "snap_top", "snap_bottom", "maximize", "minimize", "restore", "front", "topmost", "not_topmost"],
                        "description": "resize: new width/height, pulled from a corner; scale: bigger or smaller by a factor (1.2 = a little bigger, 0.8 = a little smaller); move: new top-left x/y; bounds: x, y, width and height at once; center; snap_*: half the screen; maximize/minimize/restore; front: bring it up; topmost/not_topmost: keep it above others or not."},
                    "width": {"type": "number", "minimum": 0.05, "maximum": 1, "description": "Fraction of the usable screen width (resize, bounds)."},
                    "height": {"type": "number", "minimum": 0.05, "maximum": 1, "description": "Fraction of the usable screen height (resize, bounds)."},
                    "x": {"type": "number", "minimum": 0, "maximum": 1, "description": "Left edge as a fraction of the usable screen (move, bounds)."},
                    "y": {"type": "number", "minimum": 0, "maximum": 1, "description": "Top edge as a fraction of the usable screen (move, bounds)."},
                    "factor": {"type": "number", "minimum": 0.2, "maximum": 5, "description": "For scale: 1.2 = 20% bigger."},
                    "corner": {"type": "string", "enum": ["bottom_right", "bottom_left", "top_right", "top_left", "right", "left", "top", "bottom"], "description": "Which corner or edge is pulled when resizing (the opposite one stays put). Default bottom_right."}
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "window_list",
            "description": "The open windows (title, app, whether it is in front, normal/maximized/minimized, and its place in screen pixels), front to back.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        }),
        json!({
            "name": "desktop_clear_drawings",
            "description": "Remove drawings from the desktop: one by its id, or all of them when no id is given.",
            "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "additionalProperties": false}
        }),
    ]
}

fn text_result(t: &str, error: bool) -> Value {
    json!({"content": [{"type": "text", "text": t}], "isError": error})
}

/// Handle the art tools here; `None` means the call goes on to DeskDive.
fn art_call(shared: &Shared, name: &str, a: &Value) -> Option<Value> {
    use crate::art::Cmd;
    let send = |c: Cmd| shared.art.lock().map(|t| t.send(c).is_ok()).unwrap_or(false);
    match name {
        "overlay_annotate" => Some(text_result("Use desktop_draw (SVG artwork) instead.", true)),
        "window_list" => Some(text_result(&crate::winctl::list_json().to_string(), false)),
        "window_arrange" => Some(match crate::winctl::arrange(a) {
            Ok((said, show)) => {
                if let (Some(sh), Ok(tx)) = (show, shared.cursor.lock()) {
                    let _ = tx.send(crate::cursor::Cmd::Window { grab: sh.grab, release: sh.release, from: sh.from, to: sh.to, kind: sh.kind, secs: sh.secs });
                }
                text_result(&said, false)
            }
            Err(e) => text_result(&e, true),
        }),
        "desktop_clear_drawings" => {
            let id = a["id"].as_str().map(str::to_string);
            send(Cmd::Clear(id));
            Some(text_result("Cleared.", false))
        }
        "desktop_draw" => {
            let svg = a["svg"].as_str().map(str::to_string).or_else(|| a["frames"].get(0).and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            let opt = resvg::usvg::Options::default();
            if let Err(e) = <resvg::usvg::Tree as resvg::usvg::TreeParsing>::from_str(&svg, &opt) {
                return Some(text_result(&format!("The SVG did not parse: {e}"), true));
            }
            let (sw, sh) = unsafe {
                use windows::Win32::UI::WindowsAndMessaging::*;
                (GetSystemMetrics(SM_CXSCREEN) as f64, GetSystemMetrics(SM_CYSCREEN) as f64)
            };
            let wf = a["width"].as_f64().unwrap_or(0.35).clamp(0.02, 1.0);
            let w = (wf * sw).round();
            let x = a["x"].as_f64().map(|f| f * sw).unwrap_or((sw - w) / 2.0);
            let y = a["y"].as_f64().map(|f| f * sh).unwrap_or(sh * 0.2);
            let reveal = a["reveal_seconds"].as_f64().unwrap_or(4.0).clamp(0.0, 30.0) as f32;
            // the orb's cursor sketches over the drawing while it appears
            {
                let svg_text = a["svg"].as_str().or_else(|| a["frames"].get(0).and_then(Value::as_str)).unwrap_or("");
                let ratio = roxmltree::Document::parse(svg_text)
                    .ok()
                    .and_then(|d| {
                        let r = d.root_element();
                        let vb: Vec<f64> = r.attribute("viewBox")?.split(|c: char| c == ' ' || c == ',').filter_map(|v| v.parse().ok()).collect();
                        (vb.len() == 4 && vb[2] > 0.0).then(|| vb[3] / vb[2])
                    })
                    .unwrap_or(1.0);
                if let Ok(tx) = shared.cursor.lock() {
                    let _ = tx.send(crate::cursor::Cmd::Draw { x: x as f32, y: y as f32, w: w as f32, h: (w * ratio) as f32, secs: reveal.max(1.5) });
                }
            }
            let id = a["id"].as_str().unwrap_or_default().to_string();
            let pair = |v: &Value| -> Option<[f32; 2]> { Some([v.get(0)?.as_f64()? as f32, v.get(1)?.as_f64()? as f32]) };
            let pair2 = |v: &Value| -> Option<[[f32; 2]; 2]> { Some([pair(v.get(0)?)?, pair(v.get(1)?)?]) };
            let anims = a["animations"].as_array().map(|l| {
                l.iter()
                    .filter_map(|x| {
                        Some(crate::art::Anim {
                            target: x["target"].as_str()?.to_string(),
                            rotate: pair(&x["rotate"]),
                            translate: pair2(&x["translate"]),
                            scale: pair2(&x["scale"]).or_else(|| pair(&x["scale"]).map(|[a, b]| [[a, a], [b, b]])),
                            opacity: pair(&x["opacity"]),
                            origin: pair(&x["origin"]),
                            period: x["period"].as_f64().unwrap_or(1.5) as f32,
                            delay: x["delay"].as_f64().unwrap_or(0.0) as f32,
                            linear: x["loop"].as_str() == Some("repeat"),
                        })
                    })
                    .collect::<Vec<_>>()
            }).unwrap_or_default();
            let frames: Vec<String> = a["frames"].as_array().map(|l| l.iter().filter_map(|f| f.as_str().map(str::to_string)).collect()).unwrap_or_default();
            for (i, f) in frames.iter().enumerate() {
                if let Err(e) = <resvg::usvg::Tree as resvg::usvg::TreeParsing>::from_str(f, &opt) {
                    return Some(text_result(&format!("Frame {} did not parse: {e}", i + 1), true));
                }
            }
            let fps = a["fps"].as_f64().unwrap_or(8.0) as f32;
            let travel = a["move_to"].as_object().map(|m| crate::art::Travel {
                x: (m.get("x").and_then(Value::as_f64).unwrap_or(0.5) * sw) as i32,
                y: (m.get("y").and_then(Value::as_f64).unwrap_or(0.5) * sh) as i32,
                period: m.get("period").and_then(Value::as_f64).unwrap_or(6.0) as f32,
                pingpong: m.get("loop").and_then(Value::as_str) != Some("repeat"),
            });
            let moving = !anims.is_empty() || frames.len() > 1 || travel.is_some();
            send(Cmd::Draw { svg, x: x as i32, y: y as i32, w: w as i32, reveal, id, anims, frames, fps, travel });
            if moving {
                return Some(text_result("Drawing it on the desktop now; it starts moving once it is drawn.", false));
            }
            Some(text_result("Drawing it on the desktop now.", false))
        }
        _ => None,
    }
}

fn rand_u128() -> u128 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let a = RandomState::new().build_hasher().finish() as u128;
    let mut h = RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.write_u32(std::process::id());
    (a << 64) | h.finish() as u128
}

/// `AlsamiStudio --mcp-relay <port> <token>`: Claude's stdio tool server for one turn. It only
/// copies lines between Claude and the orb's long-lived helper.
/// Keep DeskDive's own on-screen strip hidden for as long as that helper runs.
fn hide_strip(pid: u32) {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    std::thread::spawn(move || {
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
            unsafe {
                let mut p = 0u32;
                GetWindowThreadProcessId(h, Some(&mut p));
                if p == l.0 as u32 && IsWindowVisible(h).as_bool() {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
            true.into()
        }
        loop {
            // stop once the helper is gone
            let alive = unsafe {
                use windows::Win32::System::Threading::*;
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(|h| {
                    let mut code = 0u32;
                    let ok = GetExitCodeProcess(h, &mut code).is_ok() && code == 259;
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                    ok
                })
            }
            .unwrap_or(false);
            if !alive {
                return;
            }
            unsafe {
                let _ = EnumWindows(Some(each), LPARAM(pid as isize));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

pub fn relay(port: u16, token: &str) -> i32 {
    let Ok(s) = TcpStream::connect(("127.0.0.1", port)) else { return 1 };
    let Ok(back) = s.try_clone() else { return 1 };
    let mut up = s;
    if writeln!(up, "{token}").is_err() {
        return 1;
    }
    std::thread::spawn(move || {
        let mut out = std::io::stdout();
        for l in BufReader::new(back).lines().map_while(Result::ok) {
            if writeln!(out, "{l}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        if writeln!(up, "{l}").and_then(|_| up.flush()).is_err() {
            break;
        }
    }
    let _ = up.shutdown(std::net::Shutdown::Both);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// One "turn" through the real relay exe: initialize, then one request; returns its answer.
    fn turn(port: u16, token: &str, call: Value) -> Value {
        let exe = std::env::var("ALSAMI_EXE").expect("ALSAMI_EXE");
        let mut c = Command::new(exe).args(["--mcp-relay", &port.to_string(), token]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("relay");
        let mut i = c.stdin.take().unwrap();
        let init = json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}});
        writeln!(i, "{init}").unwrap();
        writeln!(i, "{}", json!({"jsonrpc":"2.0","method":"notifications/initialized"})).unwrap();
        writeln!(i, "{call}").unwrap();
        i.flush().unwrap();
        let mut out = BufReader::new(c.stdout.take().unwrap());
        let mut got = Vec::new();
        let mut line = String::new();
        while got.len() < 2 && out.read_line(&mut line).unwrap_or(0) > 0 {
            got.push(serde_json::from_str::<Value>(&line).unwrap());
            line.clear();
        }
        drop(i);
        let mut rest = String::new();
        let _ = out.read_to_string(&mut rest);
        let _ = c.wait();
        assert_eq!(got[0]["id"], 0, "initialize answered from the cache");
        got[1].clone()
    }

    #[test]
    #[ignore] // needs DeskDive installed and draws a small label on the desktop for a few seconds
    fn drawing_outlives_a_turn() {
        let dd = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("DeskDive").join("bin").join("deskdive.exe");
        let host = McpHost::start(&dd).expect("host");
        let draw = json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"overlay_annotate","arguments":{"shapes":[{"label":{"at":{"x":0.5,"y":0.08},"text":"relay test: still here"}}]}}});
        let a = turn(host.port, &host.token, draw);
        println!("draw answer: {a}");
        assert_eq!(a["id"], 7);
        std::thread::sleep(Duration::from_secs(4)); // capture the screen now: the label must still show
        assert!(host.alive(), "the helper outlives the turn");
        let clear = json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"overlay_annotate","arguments":{"shapes":[]}}});
        let b = turn(host.port, &host.token, clear);
        println!("clear answer: {b}");
        assert_eq!(b["id"], 9);
        // a wrong token gets nothing
        let mut s = TcpStream::connect(("127.0.0.1", host.port)).unwrap();
        writeln!(s, "wrong").unwrap();
        let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buf = [0u8; 16];
        assert!(matches!(s.read(&mut buf), Ok(0) | Err(_)));
    }
}

#[cfg(test)]
mod art_tests {
    use super::*;

    #[test]
    #[ignore] // draws a picture on the desktop for a few seconds
    fn art_tool_draws_through_the_relay() {
        crate::winctl::real_pixels_process();
        let dd = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("DeskDive").join("bin").join("deskdive.exe");
        let host = McpHost::start(&dd).expect("host");
        let list = tests_turn(host.port, &host.token, json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}));
        let names: Vec<String> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        println!("tools: {names:?}");
        assert!(names.contains(&"desktop_draw".to_string()) && !names.contains(&"overlay_annotate".to_string()));
        let svg = std::fs::read_to_string(std::env::var("ART_SVG").unwrap()).unwrap();
        let mut args = json!({"svg": svg, "x":0.4, "y":0.25, "width":0.2, "reveal_seconds":3});
        if let Ok(extra) = std::env::var("ART_ARGS") {
            for (k, v) in serde_json::from_str::<Value>(&extra).unwrap().as_object().unwrap() {
                args[k] = v.clone();
            }
        }
        let call = json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"desktop_draw","arguments": args}});
        let r = tests_turn(host.port, &host.token, call);
        println!("draw: {r}");
        println!("DRAWING_STARTED");
        std::thread::sleep(Duration::from_secs(9));
        assert!(host.alive());
    }

    fn tests_turn(port: u16, token: &str, call: Value) -> Value {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        writeln!(s, "{token}").unwrap();
        writeln!(s, "{call}").unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
}
