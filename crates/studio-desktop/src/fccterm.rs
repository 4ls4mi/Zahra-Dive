//! The FCC terminal: an FCC client (`fcc-claude.exe`, `fcc-codex.exe`, ...) running in a Windows
//! pseudoconsole inside the chat area, instead of a console window of its own.
//!
//! The engine decides what runs (`/api/fcc/terminal`: the same launcher, workspace and stripped
//! environment as the FCC hub's console launch). This module only hosts it: ConPTY pipes, a
//! `vt100` grid, and a calm rendering: soft background, no pure black or white, muted ANSI
//! colours and a still cursor. One terminal per chat tab; it stops when the tab closes, and every
//! process it started sits in a kill-on-close job, so nothing outlives the app.

use crate::theme;
use crate::{Action, Page};
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// The FCC clients, as `fcc_hub._CLIENTS` lists them (the engine checks the choice again).
pub const CLIENTS: &[(&str, &str)] = &[
    ("claude", "Claude Code"),
    ("codex", "Codex CLI"),
    ("opencode", "OpenCode"),
    ("pi", "Pi"),
    ("agy", "Antigravity CLI"),
    ("cline", "Cline CLI"),
    ("hermes", "Hermes Agent"),
    ("dsh", "DeepSeek Harness"),
    ("grok", "Grok Build"),
    ("muse", "Muse Code"),
    ("aider", "Aider"),
];

/// The FCC hub's ink.
const INK: Color32 = Color32::from_rgb(0xBD, 0xA9, 0xFF);
const SCROLLBACK: usize = 5000;

enum Phase {
    Starting,
    Failed { msg: String, missing: bool },
    Live(Pty),
}

struct Term {
    client: String,
    title: String,
    shown: bool,
    phase: Phase,
    /// rows, cols of the panel as last drawn
    grid: (u16, u16),
    sel: Option<((u16, u16), (u16, u16))>,
    wheel: f32,
    focused_once: bool,
    serial: u64,
}

static TERMS: LazyLock<Mutex<HashMap<u64, Term>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static PENDING: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
static SERIAL: AtomicU32 = AtomicU32::new(1);

fn title_of(client: &str) -> String {
    CLIENTS.iter().find(|c| c.0 == client).map(|c| c.1.to_string()).unwrap_or_else(|| client.to_string())
}

/// Ask for `client` in chat `local` (started on the next frame, where the engine is reachable).
pub fn open(local: u64, client: &str) {
    let mut terms = TERMS.lock();
    if let Some(t) = terms.get_mut(&local)
        && t.client == client
        && matches!(&t.phase, Phase::Live(p) if !p.exited.load(Ordering::SeqCst))
    {
        t.shown = true;
        return;
    }
    PENDING.lock().push((local, client.to_string()));
}

/// Is the terminal what this chat shows now?
pub fn shown(local: u64) -> bool {
    TERMS.lock().get(&local).is_some_and(|t| t.shown) || PENDING.lock().iter().any(|p| p.0 == local)
}

/// The chat tab closed: stop its terminal (the job ends the client and everything it started).
pub fn close(local: u64) {
    let gone = TERMS.lock().remove(&local);
    drop(gone);
}

/// The picker's "FCC terminal" section, under the models. `chip_id` is the composer's `chip{local}`.
/// True when a choice was made (the picker closes).
pub fn picker(ui: &mut egui::Ui, chip_id: &str) -> bool {
    let Some(local) = chip_id.strip_prefix("chip").and_then(|s| s.parse::<u64>().ok()) else {
        return false;
    };
    let current = TERMS.lock().get(&local).map(|t| (t.client.clone(), t.shown));
    let key_id = egui::Id::new("fccterm-client");
    let mut client: String = current
        .as_ref()
        .map(|c| c.0.clone())
        .or_else(|| ui.ctx().data_mut(|d| d.get_persisted::<String>(key_id)))
        .filter(|c| CLIENTS.iter().any(|x| x.0 == c))
        .unwrap_or_else(|| "claude".into());
    let before = client.clone();
    let mut chosen = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("FCC terminal").size(11.5).color(INK))
            .on_hover_text("Run an FCC client in a calm terminal inside this chat. It stops when the chat closes.");
        egui::ComboBox::from_id_salt(("fccterm-client", local))
            .selected_text(RichText::new(title_of(&client)).size(12.5))
            .width(150.0)
            .show_ui(ui, |ui| {
                for (key, title) in CLIENTS {
                    ui.selectable_value(&mut client, key.to_string(), *title);
                }
            });
        let running = current.as_ref().is_some_and(|c| c.0 == client);
        let label = match current {
            Some((ref c, true)) if *c == client => "Shown",
            _ if running => "Show",
            _ => "Open",
        };
        let r = ui.add_enabled(label != "Shown", egui::Button::new(RichText::new(label).size(12.5).color(INK)).corner_radius(CornerRadius::same(9)));
        let r = r.on_hover_text(if running { format!("Show the {} terminal of this chat", title_of(&client)) } else { format!("Open {} through FCC here, instead of a console window", title_of(&client)) });
        if r.clicked() {
            if running {
                if let Some(t) = TERMS.lock().get_mut(&local) {
                    t.shown = true;
                }
            } else {
                open(local, &client);
            }
            chosen = true;
        }
    });
    if client != before {
        ui.ctx().data_mut(|d| d.insert_persisted(key_id, client));
    }
    ui.add_space(2.0);
    ui.separator();
    ui.add_space(2.0);
    chosen
}

/// Start what was asked for. `current` is the chat shown now (for the `STUDIO_TERM_DEMO` check).
pub fn pump(net: &crate::net::Net, ctx: &egui::Context, current: u64) {
    if let Ok(demo) = std::env::var("STUDIO_TERM_DEMO") {
        static ONCE: std::sync::Once = std::sync::Once::new();
        // `fcc` goes the real way: the engine's launcher, workspace and environment
        ONCE.call_once(|| if demo == "fcc" { open(current, "claude") } else { demo_open(ctx, current, &demo) });
    }
    let asks = std::mem::take(&mut *PENDING.lock());
    for (local, client) in asks {
        let serial = SERIAL.fetch_add(1, Ordering::SeqCst) as u64;
        let grid = TERMS.lock().get(&local).map(|t| t.grid).unwrap_or((30, 110));
        TERMS.lock().insert(local, Term {
            title: title_of(&client),
            client: client.clone(),
            shown: true,
            phase: Phase::Starting,
            grid,
            sel: None,
            wheel: 0.0,
            focused_once: false,
            serial,
        });
        let (http, base, ctx) = (net.http.clone(), net.base.clone(), ctx.clone());
        net.rt.spawn(async move {
            let reply = async {
                let r = http
                    .post(format!("{base}/api/fcc/terminal"))
                    .header("X-Studio-Action", "interactive-fcc")
                    .json(&json!({"client": client}))
                    .timeout(Duration::from_secs(40))
                    .send()
                    .await
                    .ok()?;
                r.json::<Value>().await.ok()
            }
            .await;
            let phase = match reply {
                Some(v) if v["ok"] == true => {
                    let (exe, cwd) = (v["exe"].as_str().unwrap_or_default().to_string(), v["cwd"].as_str().unwrap_or_default().to_string());
                    let env = v["env"].as_object().cloned();
                    let ctx2 = ctx.clone();
                    tokio::task::spawn_blocking(move || {
                        let cmd = quote(&exe);
                        match Pty::spawn(&exe, &cmd, &cwd, env.as_ref(), grid, ctx2) {
                            Ok(p) => {
                                // debugging: type this into the client after it starts (no Enter, nothing is sent)
                                if let (Ok(text), Some(tx)) = (std::env::var("STUDIO_TERM_TYPE"), p.input.clone()) {
                                    std::thread::spawn(move || {
                                        std::thread::sleep(Duration::from_secs(12));
                                        let _ = tx.send(text.into_bytes());
                                    });
                                }
                                Phase::Live(p)
                            }
                            Err(e) => Phase::Failed { msg: format!("Could not start the terminal: {e}"), missing: false },
                        }
                    })
                    .await
                    .unwrap_or(Phase::Failed { msg: "Could not start the terminal.".into(), missing: false })
                }
                Some(v) => Phase::Failed {
                    msg: v["error"].as_str().filter(|s| !s.is_empty()).unwrap_or("FCC could not prepare the terminal.").to_string(),
                    missing: v["missing"].is_string(),
                },
                None => Phase::Failed { msg: "The Studio engine did not answer. Check that it is running, then try again.".into(), missing: false },
            };
            if let Some(t) = TERMS.lock().get_mut(&local)
                && t.serial == serial
            {
                t.phase = phase;
            }
            ctx.request_repaint();
        });
    }
}

/// `STUDIO_TERM_DEMO=sample` shows a canned session; `=cmd` runs cmd.exe in a real pseudoconsole
/// (for `--shot` checks of the drawing and the ConPTY path without FCC); `=missing` the install
/// card; a `-light` suffix the light look; `=fcc` opens Claude Code through FCC for real.
fn demo_open(ctx: &egui::Context, local: u64, how: &str) {
    let mut t = Term {
        client: "claude".into(),
        title: "Claude Code".into(),
        shown: true,
        phase: Phase::Starting,
        grid: (30, 110),
        sel: None,
        wheel: 0.0,
        focused_once: false,
        serial: 0,
    };
    let how = match how.strip_suffix("-light") {
        Some(base) => {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("fccterm-light"), 1u8));
            base
        }
        None => how,
    };
    if how == "cmd" || how.starts_with("run:") {
        let comspec = std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
        let cmd = if let Some(line) = how.strip_prefix("run:") { format!("{} /k \"{line}\"", quote(&comspec)) } else { format!("{} /k \"echo FCC terminal ConPTY check & ver & dir /b %WINDIR%\\System32\\drivers\\etc\"", quote(&comspec)) };
        let cwd = std::env::temp_dir().to_string_lossy().to_string();
        t.title = "cmd (demo)".into();
        t.phase = match Pty::spawn(&comspec, &cmd, &cwd, None, t.grid, ctx.clone()) {
            Ok(p) => Phase::Live(p),
            Err(e) => Phase::Failed { msg: format!("Could not start the terminal: {e}"), missing: false },
        };
    } else if let Some(file) = how.strip_prefix("replay:") {
        // bytes recorded from a real pseudoconsole (STUDIO_TERM_DUMP), through the live parser and drawing
        let p = Pty::detached(t.grid);
        p.parser.lock().process(&std::fs::read(file).unwrap_or_default());
        t.title = "replay (demo)".into();
        t.phase = Phase::Live(p);
    } else if how == "missing" {
        t.phase = Phase::Failed { msg: "Claude Code is not installed. Install it and its fcc-claude launcher, then try again.".into(), missing: true };
    } else {
        let p = Pty::detached(t.grid);
        p.parser.lock().process(SAMPLE.as_bytes());
        t.phase = Phase::Live(p);
    }
    TERMS.lock().insert(local, t);
}

const SAMPLE: &str = "\x1b[38;5;174m\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}\x1b[0m\r\n\
\x1b[38;5;174m\u{2502}\x1b[0m \x1b[1m\u{273b} Welcome to Claude Code\x1b[0m (through FCC)           \x1b[38;5;174m\u{2502}\x1b[0m\r\n\
\x1b[38;5;174m\u{2502}\x1b[0m   \x1b[2mcwd: app-data\\fcc-terminal\x1b[0m                 \x1b[38;5;174m\u{2502}\x1b[0m\r\n\
\x1b[38;5;174m\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}\x1b[0m\r\n\r\n\
\x1b[1m> \x1b[0msummarize the changes in src/\r\n\r\n\
\x1b[32m\u{25cf}\x1b[0m Read(\x1b[1msrc/main.rs\x1b[0m)\r\n\
  \x1b[2m\u{23bf}  Read 2028 lines\x1b[0m\r\n\
\x1b[32m\u{25cf}\x1b[0m Update(\x1b[1msrc/fccterm.rs\x1b[0m)\r\n\
  \x1b[2m\u{23bf}  Updated with \x1b[0m\x1b[32m42 additions\x1b[0m\x1b[2m and \x1b[0m\x1b[31m3 removals\x1b[0m\r\n\
     \x1b[48;5;22m\x1b[32m+  let look = Look::of(light);           \x1b[0m\r\n\
     \x1b[48;5;52m\x1b[31m-  let bg = Color32::BLACK;               \x1b[0m\r\n\r\n\
\x1b[33mwarning\x1b[0m: unused variable `x` \x1b[34m--> src/lib.rs:12\x1b[0m\r\n\
\x1b[35mmagenta\x1b[0m \x1b[36mcyan\x1b[0m \x1b[91mbright red\x1b[0m \x1b[92mbright green\x1b[0m \x1b[94mbright blue\x1b[0m \x1b[7m inverse \x1b[0m \x1b[4munderline\x1b[0m \x1b[38;2;255;0;0mtruecolor red\x1b[0m\r\n\r\n\
The changes add an embedded terminal. \u{2014} \u{00e9}\u{00e8} \u{4e2d}\u{6587} \u{0645}\u{0631}\u{062d}\u{0628}\u{0627}\r\n\r\n\
\x1b[1m> \x1b[0m\u{0627}\u{0647}\u{0644}\u{0627} \u{0628}\u{0643} \u{2014} \u{0644}\u{062f}\u{064a} 3 \u{0645}\u{0644}\u{0641}\u{0627}\u{062a} (\u{0633}\u{0644}\u{0627}\u{0645}) in src/\r\n\r\n\x1b[2m? for shortcuts\x1b[0m\r\n\
\x1b[38;5;246m\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\x1b[0m\r\n\
> ";

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', ""))
}

// ---------------------------------------------------------------------------------------------
// The pseudoconsole

struct Pty {
    parser: Arc<Mutex<vt100::Parser>>,
    input: Option<std::sync::mpsc::Sender<Vec<u8>>>,
    /// HPCON, job: 0 for a detached (demo) grid
    hpc: isize,
    job: usize,
    exited: Arc<AtomicBool>,
    code: Arc<AtomicU32>,
    size: (u16, u16),
}

fn nz(v: u16) -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(v.max(1)).unwrap_or(std::num::NonZeroU16::MIN)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A Unicode environment block: `k=v\0` sorted by name, then `\0`.
fn env_block(env: &Map<String, Value>) -> Vec<u16> {
    let mut pairs: Vec<(String, String)> = env
        .iter()
        .filter(|(k, _)| !k.is_empty() && !k.contains('=') && !k.contains('\0'))
        .filter_map(|(k, v)| v.as_str().filter(|v| !v.contains('\0')).map(|v| (k.clone(), v.to_string())))
        .collect();
    pairs.sort_by_key(|p| p.0.to_uppercase());
    let mut out = Vec::new();
    for (k, v) in pairs {
        out.extend(format!("{k}={v}").encode_utf16());
        out.push(0);
    }
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

impl Pty {
    fn detached(size: (u16, u16)) -> Pty {
        Pty {
            parser: Arc::new(Mutex::new(vt100::Parser::new(nz(size.0), nz(size.1), SCROLLBACK))),
            input: None,
            hpc: 0,
            job: 0,
            exited: Arc::new(AtomicBool::new(false)),
            code: Arc::new(AtomicU32::new(0)),
            size,
        }
    }

    fn spawn(app: &str, cmdline: &str, cwd: &str, env: Option<&Map<String, Value>>, size: (u16, u16), ctx: egui::Context) -> Result<Pty, String> {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::Console::{COORD, CreatePseudoConsole, HPCON};
        use windows::Win32::System::JobObjects::*;
        use windows::Win32::System::Pipes::CreatePipe;
        use windows::Win32::System::Threading::*;
        use windows::core::{PCWSTR, PWSTR};
        if !std::path::Path::new(app).is_file() {
            return Err("the launcher is missing".into());
        }
        unsafe {
            let (mut in_r, mut in_w, mut out_r, mut out_w) = (HANDLE::default(), HANDLE::default(), HANDLE::default(), HANDLE::default());
            CreatePipe(&mut in_r, &mut in_w, None, 0).map_err(|e| e.message())?;
            if let Err(e) = CreatePipe(&mut out_r, &mut out_w, None, 0) {
                let _ = CloseHandle(in_r);
                let _ = CloseHandle(in_w);
                return Err(e.message());
            }
            let hpc = CreatePseudoConsole(COORD { X: size.1.max(2) as i16, Y: size.0.max(2) as i16 }, in_r, out_w, 0);
            // the pseudoconsole holds its own ends now
            let _ = CloseHandle(in_r);
            let _ = CloseHandle(out_w);
            let hpc: HPCON = match hpc {
                Ok(h) => h,
                Err(e) => {
                    let _ = CloseHandle(in_w);
                    let _ = CloseHandle(out_r);
                    return Err(e.message());
                }
            };
            let fail = |msg: String| -> Result<Pty, String> {
                let _ = CloseHandle(in_w);
                let _ = CloseHandle(out_r);
                windows::Win32::System::Console::ClosePseudoConsole(hpc);
                Err(msg)
            };
            let mut bytes = 0usize;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut bytes);
            let mut buf = vec![0u8; bytes.max(64)];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr() as _);
            if let Err(e) = InitializeProcThreadAttributeList(Some(list), 1, None, &mut bytes) {
                return fail(e.message());
            }
            const PSEUDOCONSOLE: usize = 0x0002_0016;
            if let Err(e) = UpdateProcThreadAttribute(list, 0, PSEUDOCONSOLE, Some(hpc.0 as *const std::ffi::c_void), std::mem::size_of::<HPCON>(), None, None) {
                DeleteProcThreadAttributeList(list);
                return fail(e.message());
            }
            let mut si = STARTUPINFOEXW::default();
            si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            si.lpAttributeList = list;
            // the child's stdio is the pseudoconsole, never this app's own handles (when Studio was
            // started from a console or with redirected pipes, the child would print there instead)
            si.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
            si.StartupInfo.hStdInput = windows::Win32::Foundation::INVALID_HANDLE_VALUE;
            si.StartupInfo.hStdOutput = windows::Win32::Foundation::INVALID_HANDLE_VALUE;
            si.StartupInfo.hStdError = windows::Win32::Foundation::INVALID_HANDLE_VALUE;
            let mut pi = PROCESS_INFORMATION::default();
            let app_w = wide(app);
            let mut cmd_w = wide(cmdline);
            let cwd_w = wide(cwd);
            let env_w = env.map(env_block);
            let made = CreateProcessW(
                PCWSTR(app_w.as_ptr()),
                Some(PWSTR(cmd_w.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                env_w.as_ref().map(|e| e.as_ptr() as *const std::ffi::c_void),
                if cwd.is_empty() { PCWSTR::null() } else { PCWSTR(cwd_w.as_ptr()) },
                &si.StartupInfo,
                &mut pi,
            );
            DeleteProcThreadAttributeList(list);
            if let Err(e) = made {
                return fail(e.message());
            }
            // the client and everything it starts live in a job that ends with this terminal (or the app)
            let job = CreateJobObjectW(None, PCWSTR::null()).ok();
            if let Some(job) = job {
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const std::ffi::c_void, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
                let _ = AssignProcessToJobObject(job, pi.hProcess);
            }
            ResumeThread(pi.hThread);
            let _ = CloseHandle(pi.hThread);

            let parser = Arc::new(Mutex::new(vt100::Parser::new(nz(size.0), nz(size.1), SCROLLBACK)));
            let exited = Arc::new(AtomicBool::new(false));
            let code = Arc::new(AtomicU32::new(0));
            // output
            {
                let (parser, ctx, out) = (parser.clone(), ctx.clone(), out_r.0 as usize);
                std::thread::Builder::new().name("fccterm-read".into()).spawn(move || {
                    let h = HANDLE(out as *mut std::ffi::c_void);
                    let mut buf = vec![0u8; 16 * 1024];
                    loop {
                        let mut n = 0u32;
                        if windows::Win32::Storage::FileSystem::ReadFile(h, Some(&mut buf), Some(&mut n), None).is_err() || n == 0 {
                            break;
                        }
                        if let Some(path) = std::env::var_os("STUDIO_TERM_DUMP") {
                            // debugging: the raw bytes the pseudoconsole sends
                            use std::io::Write;
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                                let _ = f.write_all(&buf[..n as usize]);
                            }
                            let mut log = std::path::PathBuf::from(path);
                            log.set_extension("log");
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
                                let _ = writeln!(f, "{} read {n}", chrono::Local::now().format("%H:%M:%S%.3f"));
                            }
                        }
                        parser.lock().process(&buf[..n as usize]);
                        ctx.request_repaint();
                    }
                    let _ = CloseHandle(h);
                }).ok();
            }
            // input (its own thread: a busy client never stalls the window)
            let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
            {
                let inp = in_w.0 as usize;
                std::thread::Builder::new().name("fccterm-write".into()).spawn(move || {
                    let h = HANDLE(inp as *mut std::ffi::c_void);
                    for bytes in rx {
                        let mut at = 0;
                        while at < bytes.len() {
                            let mut n = 0u32;
                            if windows::Win32::Storage::FileSystem::WriteFile(h, Some(&bytes[at..]), Some(&mut n), None).is_err() || n == 0 {
                                break;
                            }
                            at += n as usize;
                        }
                    }
                    let _ = CloseHandle(h);
                }).ok();
            }
            // the end
            {
                let (exited, code, proc_h) = (exited.clone(), code.clone(), pi.hProcess.0 as usize);
                std::thread::Builder::new().name("fccterm-wait".into()).spawn(move || {
                    let h = HANDLE(proc_h as *mut std::ffi::c_void);
                    WaitForSingleObject(h, INFINITE);
                    let mut c = 0u32;
                    let _ = GetExitCodeProcess(h, &mut c);
                    code.store(c, Ordering::SeqCst);
                    exited.store(true, Ordering::SeqCst);
                    let _ = CloseHandle(h);
                    ctx.request_repaint();
                }).ok();
            }
            Ok(Pty { parser, input: Some(tx), hpc: hpc.0, job: job.map(|j| j.0 as usize).unwrap_or(0), exited, code, size })
        }
    }

    fn send(&self, bytes: impl Into<Vec<u8>>) {
        if let Some(tx) = &self.input
            && !self.exited.load(Ordering::SeqCst)
        {
            let _ = tx.send(bytes.into());
        }
    }

    fn resize(&mut self, size: (u16, u16)) {
        if size == self.size || size.0 < 2 || size.1 < 2 {
            return;
        }
        self.size = size;
        self.parser.lock().set_size(nz(size.0), nz(size.1));
        if self.hpc != 0 {
            use windows::Win32::System::Console::{COORD, HPCON, ResizePseudoConsole};
            unsafe {
                let _ = ResizePseudoConsole(HPCON(self.hpc), COORD { X: size.1 as i16, Y: size.0 as i16 });
            }
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        self.input = None;
        unsafe {
            if self.job != 0 {
                let job = HANDLE(self.job as *mut std::ffi::c_void);
                let _ = windows::Win32::System::JobObjects::TerminateJobObject(job, 1);
                let _ = CloseHandle(job);
            }
        }
        if self.hpc != 0 {
            // may wait for the output pipe to drain: off the UI thread
            let hpc = self.hpc;
            std::thread::spawn(move || unsafe { windows::Win32::System::Console::ClosePseudoConsole(windows::Win32::System::Console::HPCON(hpc)) });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The look

struct Look {
    bg: Color32,
    /// how far coloured backgrounds step toward `bg`
    bg_soft: f32,
    fg: Color32,
    strong: Color32,
    sel: Color32,
    cursor: Color32,
    ansi: [Color32; 16],
}

fn rgb(h: u32) -> Color32 {
    Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

impl Look {
    fn of(light: bool) -> Look {
        let p = theme::pal();
        let tint = p.accent;
        if light {
            // warm paper, slate ink: no pure white, no pure black
            let bg = crate::fx::blend(rgb(0xEEEAE3), tint, 0.05);
            Look {
                bg,
                bg_soft: 0.72,
                fg: rgb(0x434856),
                strong: rgb(0x2E3340),
                sel: crate::fx::blend(bg, tint, 0.28),
                cursor: crate::fx::blend(tint, rgb(0x434856), 0.25),
                ansi: [
                    rgb(0x5A5F6B), rgb(0xA8646A), rgb(0x5E8A62), rgb(0x9C7E3C), rgb(0x56769F), rgb(0x8068B8), rgb(0x4A8686), rgb(0x8A8E99),
                    rgb(0x6E7380), rgb(0xB8777C), rgb(0x6E9A72), rgb(0xAC8E4E), rgb(0x6886AF), rgb(0x9078C6), rgb(0x5A9696), rgb(0x9DA1AB),
                ],
            }
        } else {
            // a soft dusk grey with the palette's hue in it, text a step below white
            let bg = crate::fx::blend(rgb(0x262833), tint, 0.06);
            Look {
                bg,
                bg_soft: 0.5,
                fg: crate::fx::blend(rgb(0xC9CCD4), tint, 0.05),
                strong: rgb(0xDCDEE4),
                sel: crate::fx::blend(bg, tint, 0.30),
                cursor: crate::fx::blend(tint, rgb(0xC9CCD4), 0.2),
                ansi: [
                    rgb(0x4A4E5A), rgb(0xCF8E8E), rgb(0x9CBE98), rgb(0xD6C08E), rgb(0x8FABD3), rgb(0xBDA9FF), rgb(0x8EC3C1), rgb(0xBFC2CA),
                    rgb(0x60646F), rgb(0xDBA0A0), rgb(0xAECCA9), rgb(0xE0CDA0), rgb(0xA3BCDF), rgb(0xCBBBFF), rgb(0xA2D0CE), rgb(0xD2D4DA),
                ],
            }
        }
    }

    /// Softer than given: a little less saturation and a step toward the background.
    fn calm(&self, c: Color32, by: f32) -> Color32 {
        let l = (c.r() as f32 * 0.3 + c.g() as f32 * 0.59 + c.b() as f32 * 0.11) as u8;
        let grey = Color32::from_rgb(l, l, l);
        // less saturation, a pull toward the text colour, then a step toward the background
        crate::fx::blend(crate::fx::blend(crate::fx::blend(c, grey, 0.4), self.fg, 0.25), self.bg, by)
    }

    fn color(&self, c: vt100::Color, fg: bool) -> Option<Color32> {
        match c {
            vt100::Color::Default => None,
            vt100::Color::Idx(i) if i < 16 => Some(if fg { self.ansi[i as usize] } else { crate::fx::blend(self.ansi[i as usize], self.bg, self.bg_soft.max(0.55)) }),
            vt100::Color::Idx(i) => {
                let raw = if i >= 232 {
                    let v = 8 + (i - 232) * 10;
                    Color32::from_rgb(v, v, v)
                } else {
                    let i = i - 16;
                    let step = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                    Color32::from_rgb(step(i / 36), step((i / 6) % 6), step(i % 6))
                };
                Some(self.calm(raw, if fg { 0.12 } else { self.bg_soft }))
            }
            vt100::Color::Rgb(r, g, b) => Some(self.calm(Color32::from_rgb(r, g, b), if fg { 0.12 } else { self.bg_soft })),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The panel

fn pref_size(ctx: &egui::Context) -> f32 {
    ctx.data_mut(|d| d.get_persisted::<f32>(egui::Id::new("fccterm-font"))).unwrap_or(14.5).clamp(10.0, 26.0)
}

fn pref_light(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.get_persisted::<u8>(egui::Id::new("fccterm-light")))
        .map(|v| v == 1)
        .unwrap_or_else(|| theme::pal().light)
}

/// Draw the terminal of chat `local` in the space left (the chat page skips its conversation and
/// message box while this shows).
pub fn panel(ui: &mut egui::Ui, local: u64, actions: &mut Vec<Action>) {
    let ctx = ui.ctx().clone();
    let mut terms = TERMS.lock();
    let Some(t) = terms.get_mut(&local) else {
        // asked for, starts next frame
        ui.centered_and_justified(|ui| ui.label(RichText::new("Starting the FCC terminal\u{2026}").color(theme::muted())));
        ctx.request_repaint_after(Duration::from_millis(100));
        return;
    };
    let light = pref_light(&ctx);
    let mut size = pref_size(&ctx);
    let look = Look::of(light);
    let mut restart = false;
    let mut stop = false;

    // header: what runs, and the calm controls
    let state = match &t.phase {
        Phase::Starting => ("starting\u{2026}".to_string(), theme::muted()),
        Phase::Failed { .. } => ("not running".to_string(), theme::muted()),
        Phase::Live(p) if p.hpc == 0 => ("preview".to_string(), INK),
        Phase::Live(p) if p.exited.load(Ordering::SeqCst) => (format!("ended \u{b7} exit {}", p.code.load(Ordering::SeqCst) as i32), theme::muted()),
        Phase::Live(_) => ("running".to_string(), crate::fx::blend(rgb(0x9CBE98), theme::muted(), 0.2)),
    };
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(24.0);
        theme::dot(ui, INK);
        ui.label(RichText::new(&t.title).size(14.0).family(theme::bold()));
        ui.label(RichText::new("FCC terminal").size(12.0).color(INK));
        ui.label(RichText::new(state.0).size(11.5).color(state.1));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(24.0);
            if ui.add(egui::Button::new(RichText::new("Back to chat").size(12.5)).corner_radius(CornerRadius::same(10))).on_hover_text("The terminal keeps running. Open it again from the model picker.").clicked() {
                t.shown = false;
            }
            let live = matches!(&t.phase, Phase::Live(p) if p.hpc != 0 && !p.exited.load(Ordering::SeqCst));
            if live {
                if ui.add(egui::Button::new(RichText::new("Stop").size(12.5)).corner_radius(CornerRadius::same(10))).on_hover_text(format!("End {} and everything it started", t.title)).clicked() {
                    stop = true;
                }
            } else if !matches!(t.phase, Phase::Starting)
                && ui.add(egui::Button::new(RichText::new("Restart").size(12.5).color(INK)).corner_radius(CornerRadius::same(10))).clicked()
            {
                restart = true;
            }
            ui.add_space(8.0);
            // light / dark for the terminal alone
            for (on, label) in [(true, "Light"), (false, "Dark")] {
                if ui.add(egui::Button::selectable(light == on, RichText::new(label).size(12.0))).clicked() {
                    ctx.data_mut(|d| d.insert_persisted(egui::Id::new("fccterm-light"), if on { 1u8 } else { 0u8 }));
                }
            }
            ui.add_space(8.0);
            if ui.add(egui::Button::new(RichText::new("A+").size(12.5)).corner_radius(CornerRadius::same(10))).on_hover_text("Larger text").clicked() {
                size = (size + 1.0).min(26.0);
            }
            ui.label(RichText::new(format!("{size:.0}")).size(11.5).color(theme::muted()));
            if ui.add(egui::Button::new(RichText::new("A\u{2212}").size(12.5)).corner_radius(CornerRadius::same(10))).on_hover_text("Smaller text").clicked() {
                size = (size - 1.0).max(10.0);
            }
            ctx.data_mut(|d| d.insert_persisted(egui::Id::new("fccterm-font"), size));
        });
    });
    ui.add_space(6.0);

    // the panel: rounded, soft, a little inset from the edges
    let outer = ui.available_rect_before_wrap();
    let frame_rect = egui::Rect::from_min_max(outer.min + egui::vec2(20.0, 0.0), outer.max - egui::vec2(20.0, 16.0));
    if frame_rect.width() < 80.0 || frame_rect.height() < 60.0 {
        return;
    }
    let painter = ui.painter_at(frame_rect.expand(12.0));
    painter.rect_filled(frame_rect.translate(egui::vec2(0.0, 4.0)), CornerRadius::same(18), theme::shade(if light { 20 } else { 50 }));
    painter.rect_filled(frame_rect, CornerRadius::same(18), look.bg);
    painter.rect_stroke(frame_rect, CornerRadius::same(18), Stroke::new(1.0, crate::fx::blend(look.bg, look.fg, 0.12)), egui::StrokeKind::Inside);
    let inner = frame_rect.shrink2(egui::vec2(18.0, 14.0));
    // the grid keeps its own calm colours: no app-wide text edge or shadow over it
    crate::fx::plain_text(&ctx, frame_rect);
    let id = egui::Id::new(("fccterm", local));
    let resp = ui.interact(inner, id, egui::Sense::click_and_drag());
    ui.allocate_rect(outer, egui::Sense::hover());

    let font = theme::mono(size);
    let cw = ui.fonts_mut(|f| f.glyph_width(&font, 'M')).max(4.0);
    let lh = (size * 1.42).round();
    let grid = (((inner.height() / lh).floor() as u16).max(4), ((inner.width() / cw).floor() as u16).max(20));
    t.grid = grid;

    let pty = match &mut t.phase {
        Phase::Starting => {
            painter.text(inner.center(), egui::Align2::CENTER_CENTER, format!("Starting {} through FCC\u{2026}", t.title), egui::FontId::proportional(14.0), crate::fx::blend(look.fg, look.bg, 0.3));
            ctx.request_repaint_after(Duration::from_millis(250));
            None
        }
        Phase::Failed { msg, missing } => {
            let (msg, missing) = (msg.clone(), *missing);
            let card = egui::Rect::from_center_size(inner.center(), egui::vec2(inner.width().min(460.0), 150.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(if missing { "Not installed yet" } else { "The terminal could not start" }).size(15.0).color(look.strong).family(theme::bold()));
                    ui.add_space(6.0);
                    ui.label(RichText::new(&msg).size(13.0).color(look.fg));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let w = 300.0;
                        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                        if ui.add(egui::Button::new(RichText::new("Open the FCC page").size(12.5).color(INK)).corner_radius(CornerRadius::same(10))).clicked() {
                            actions.push(Action::Open(Page::Providers));
                        }
                        if ui.add(egui::Button::new(RichText::new("Try again").size(12.5)).corner_radius(CornerRadius::same(10))).clicked() {
                            restart = true;
                        }
                        if ui.add(egui::Button::new(RichText::new("Back to chat").size(12.5)).corner_radius(CornerRadius::same(10))).clicked() {
                            t.shown = false;
                        }
                    });
                });
            });
            None
        }
        Phase::Live(p) => Some(p),
    };

    if let Some(p) = pty {
        p.resize(grid);
        let focused = resp.has_focus();
        if !t.focused_once || resp.clicked() || resp.drag_started() {
            t.focused_once = true;
            resp.request_focus();
        }
        if focused {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        }
        let cell_at = |pos: egui::Pos2| -> (u16, u16) {
            let r = ((pos.y - inner.top()) / lh).floor().clamp(0.0, grid.0 as f32 - 1.0) as u16;
            let c = ((pos.x - inner.left()) / cw).round().clamp(0.0, grid.1 as f32) as u16;
            (r, c)
        };
        // selection
        if resp.drag_started()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let at = cell_at(pos);
            t.sel = Some((at, at));
        } else if resp.dragged()
            && let (Some(pos), Some(s)) = (resp.interact_pointer_pos(), t.sel.as_mut())
        {
            s.1 = cell_at(pos);
        } else if resp.clicked() {
            t.sel = None;
        }
        // scrollback with the wheel (keys go to the app in full-screen apps)
        let mut parser = p.parser.lock();
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy != 0.0 {
                t.wheel += dy / lh;
                let lines = t.wheel.trunc() as i32;
                t.wheel -= lines as f32;
                if lines != 0 {
                    if parser.screen().alternate_screen() {
                        let key: &[u8] = if lines > 0 { b"\x1b[A" } else { b"\x1b[B" };
                        p.send(key.repeat(lines.unsigned_abs() as usize));
                    } else {
                        let back = (parser.screen().scrollback() as i64 + lines as i64).max(0) as usize;
                        parser.screen_mut().set_scrollback(back);
                    }
                }
            }
        }
        // keys
        if focused {
            let events = ui.input(|i| i.events.clone());
            let screen = parser.screen();
            let app_cursor = screen.application_cursor();
            let bracketed = screen.bracketed_paste();
            let mut out: Vec<u8> = Vec::new();
            for e in events {
                match e {
                    egui::Event::Text(s) => out.extend(s.as_bytes()),
                    egui::Event::Paste(s) => {
                        let s = s.replace("\r\n", "\r").replace('\n', "\r");
                        if bracketed {
                            out.extend(b"\x1b[200~");
                        }
                        out.extend(s.as_bytes());
                        if bracketed {
                            out.extend(b"\x1b[201~");
                        }
                    }
                    egui::Event::Copy => {
                        // with a selection Ctrl+C copies, without one it interrupts
                        if let Some((a, b)) = t.sel.take().filter(|(a, b)| a != b) {
                            let (a, b) = if a <= b { (a, b) } else { (b, a) };
                            let text = screen.contents_between(a.0, a.1, b.0, b.1);
                            ctx.copy_text(text.trim_end().to_string());
                        } else {
                            out.push(0x03);
                        }
                    }
                    egui::Event::Cut => out.push(0x18),
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        if let Some(bytes) = key_bytes(key, modifiers, app_cursor) {
                            out.extend(bytes);
                        }
                    }
                    _ => {}
                }
            }
            if !out.is_empty() {
                parser.screen_mut().set_scrollback(0);
                t.sel = None;
                p.send(out);
            }
        }
        // the grid
        draw_grid(&painter, parser.screen(), inner, &font, cw, lh, &look, t.sel, focused && p.hpc != 0);
        let back = parser.screen().scrollback();
        drop(parser);
        if back > 0 {
            let pill = egui::Rect::from_min_size(egui::pos2(inner.right() - 220.0, inner.bottom() - 30.0), egui::vec2(214.0, 26.0));
            let r = ui.interact(pill, id.with("back"), egui::Sense::click());
            painter.rect_filled(pill, CornerRadius::same(13), crate::fx::blend(look.bg, look.fg, if r.hovered() { 0.16 } else { 0.10 }));
            painter.text(pill.center(), egui::Align2::CENTER_CENTER, format!("{back} lines up \u{b7} back to the end"), egui::FontId::proportional(12.0), look.fg);
            if r.clicked() {
                p.parser.lock().screen_mut().set_scrollback(0);
            }
        }
        if p.exited.load(Ordering::SeqCst) && p.hpc != 0 {
            let bar = egui::Rect::from_min_size(egui::pos2(inner.left(), inner.bottom() - 30.0), egui::vec2(inner.width().min(420.0), 26.0));
            painter.rect_filled(bar, CornerRadius::same(13), crate::fx::blend(look.bg, INK, 0.16));
            painter.text(bar.left_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, format!("{} ended. Restart from the bar above, or go back to chat.", t.title), egui::FontId::proportional(12.0), look.fg);
        }
    }

    if stop
        && let Phase::Live(p) = &mut t.phase
    {
        // ends the client and its children; the screen stays readable
        if p.job != 0 {
            unsafe {
                let _ = windows::Win32::System::JobObjects::TerminateJobObject(windows::Win32::Foundation::HANDLE(p.job as *mut std::ffi::c_void), 1);
            }
        }
    }
    if restart {
        let client = t.client.clone();
        drop(terms);
        PENDING.lock().push((local, client));
        ctx.request_repaint();
    }
}

fn key_bytes(key: egui::Key, m: egui::Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    use egui::Key as K;
    let csi_mod = |base: &str, end: char| -> Vec<u8> {
        let n = 1 + (m.shift as u8) + 2 * (m.alt as u8) + 4 * (m.ctrl as u8);
        if n > 1 { format!("\x1b[1;{n}{end}").into_bytes() } else { format!("{base}{end}").into_bytes() }
    };
    let arrow = |end: char| -> Vec<u8> {
        if !(m.shift || m.alt || m.ctrl) && app_cursor { format!("\x1bO{end}").into_bytes() } else { csi_mod("\x1b[", end) }
    };
    let tilde = |n: u8| -> Vec<u8> {
        let k = 1 + (m.shift as u8) + 2 * (m.alt as u8) + 4 * (m.ctrl as u8);
        if k > 1 { format!("\x1b[{n};{k}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
    };
    let b = match key {
        K::Enter => if m.shift || m.alt { b"\x1b\r".to_vec() } else { b"\r".to_vec() },
        K::Backspace => if m.ctrl { vec![0x17] } else if m.alt { b"\x1b\x7f".to_vec() } else { vec![0x7f] },
        K::Tab => if m.shift { b"\x1b[Z".to_vec() } else { b"\t".to_vec() },
        K::Escape => b"\x1b".to_vec(),
        K::ArrowUp => arrow('A'),
        K::ArrowDown => arrow('B'),
        K::ArrowRight => arrow('C'),
        K::ArrowLeft => arrow('D'),
        K::Home => arrow('H'),
        K::End => arrow('F'),
        K::Insert => tilde(2),
        K::Delete => tilde(3),
        K::PageUp => tilde(5),
        K::PageDown => tilde(6),
        K::F1 => csi_mod("\x1bO", 'P').into_iter().collect(),
        K::F2 => csi_mod("\x1bO", 'Q'),
        K::F3 => csi_mod("\x1bO", 'R'),
        K::F4 => csi_mod("\x1bO", 'S'),
        K::F5 => tilde(15),
        K::F6 => tilde(17),
        K::F7 => tilde(18),
        K::F8 => tilde(19),
        K::F9 => tilde(20),
        K::F10 => tilde(21),
        K::F11 => tilde(23),
        K::F12 => tilde(24),
        _ => {
            // Ctrl+letter is a control byte; Alt+letter is Escape and the letter (AltGr text arrives as Text)
            let name = key.name();
            let letter = (name.len() == 1).then(|| name.as_bytes()[0]).filter(|c| c.is_ascii_alphanumeric());
            match letter {
                Some(c) if m.ctrl && !m.alt && c.is_ascii_alphabetic() => vec![c.to_ascii_lowercase() & 0x1f],
                Some(c) if m.alt && !m.ctrl => vec![0x1b, if m.shift { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }],
                _ if m.ctrl && key == K::Space => vec![0],
                _ if m.ctrl && key == K::OpenBracket => vec![0x1b],
                _ if m.ctrl && key == K::Backslash => vec![0x1c],
                _ if m.ctrl && key == K::CloseBracket => vec![0x1d],
                _ => return None,
            }
        }
    };
    Some(b)
}

#[allow(clippy::too_many_arguments)]
fn draw_grid(painter: &egui::Painter, screen: &vt100::Screen, inner: egui::Rect, font: &egui::FontId, cw: f32, lh: f32, look: &Look, sel: Option<((u16, u16), (u16, u16))>, focused: bool) {
    let (rows, cols) = screen.size();
    let (rows, cols) = (rows.get(), cols.get());
    let sel = sel.filter(|(a, b)| a != b).map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
    let in_sel = |r: u16, c: u16| sel.is_some_and(|(a, b)| (r, c) >= a && (r, c) < b);
    let cell_rect = |r: u16, c: u16, w: u16| egui::Rect::from_min_size(egui::pos2(inner.left() + c as f32 * cw, inner.top() + r as f32 * lh), egui::vec2(cw * w as f32, lh));
    let text_y = |r: u16| inner.top() + r as f32 * lh + lh / 2.0;
    for r in 0..rows {
        if inner.top() + (r as f32 + 1.0) * lh > inner.bottom() + 1.0 {
            break;
        }
        let mut run = String::new();
        let mut run_at = 0u16;
        let mut run_fg = look.fg;
        let mut run_ul = false;
        let flush = |run: &mut String, at: u16, fg: Color32, ul: bool| {
            if run.trim_end().is_empty() {
                run.clear();
                return;
            }
            let pos = egui::pos2(inner.left() + at as f32 * cw, text_y(r));
            painter.text(pos, egui::Align2::LEFT_CENTER, run.as_str(), font.clone(), fg);
            if ul {
                let w = run.chars().count() as f32 * cw;
                let y = inner.top() + (r as f32 + 1.0) * lh - 3.0;
                painter.line_segment([egui::pos2(pos.x, y), egui::pos2(pos.x + w, y)], Stroke::new(1.0, fg.gamma_multiply(0.7)));
            }
            run.clear();
        };
        // Arabic: joined letter forms, right-to-left runs in visual order (drawing only: the
        // cells, their positions and what goes to the PTY stay as they are)
        let texts: Vec<String> = (0..cols)
            .map(|c| match screen.cell(r, c) {
                Some(x) if x.is_wide() || x.is_wide_continuation() => "W".to_string(),
                Some(x) => x.contents().to_string(),
                None => String::new(),
            })
            .collect();
        let (skip, arabic) = rtl_row(&texts);
        let mut c = 0u16;
        while c < cols {
            let Some(cell) = screen.cell(r, c) else { break };
            if cell.is_wide_continuation() {
                c += 1;
                continue;
            }
            let w = if cell.is_wide() { 2 } else { 1 };
            let (fg, mut bg) = cell_colors(cell, look);
            if in_sel(r, c) {
                bg = Some(look.sel);
            }
            if let Some(bg) = bg {
                painter.rect_filled(cell_rect(r, c, w).expand2(egui::vec2(0.3, 0.0)), 0.0, bg);
            }
            if skip.get(c as usize).copied().unwrap_or(false) {
                flush(&mut run, run_at, run_fg, run_ul);
                c += w;
                continue;
            }
            let s = cell.contents();
            let ul = cell.underline();
            let simple = w == 1 && s.len() == 1 && s.is_ascii();
            if simple && fg == run_fg && ul == run_ul && !run.is_empty() {
                run.push_str(s);
            } else {
                flush(&mut run, run_at, run_fg, run_ul);
                if simple {
                    run.push_str(s);
                    run_at = c;
                    run_fg = fg;
                    run_ul = ul;
                } else if !s.is_empty() {
                    // non-ASCII glyphs one by one, centred in their cells, so fallback fonts never shift the grid
                    let rect = cell_rect(r, c, w);
                    let ch = s.chars().next().unwrap_or(' ');
                    if !draw_box(painter, rect, ch, fg) {
                        // symbols the mono font lacks (\u{273b}, \u{23bf}, ...) come from the UI font's symbol fallbacks
                        let prop = egui::FontId::proportional(font.size);
                        let f = if painter.ctx().fonts_mut(|f| !f.has_glyph(font, ch) && f.has_glyph(&prop, ch)) { prop } else { font.clone() };
                        painter.text(rect.center(), egui::Align2::CENTER_CENTER, s, f, fg);
                    }
                    if ul {
                        painter.line_segment([egui::pos2(rect.left(), rect.bottom() - 3.0), egui::pos2(rect.right(), rect.bottom() - 3.0)], Stroke::new(1.0, fg.gamma_multiply(0.7)));
                    }
                }
            }
            c += w;
        }
        flush(&mut run, run_at, run_fg, run_ul);
        for item in arabic {
            let (fg, _) = screen.cell(r, item.src as u16).map(|x| cell_colors(x, look)).unwrap_or((look.fg, None));
            let rect = cell_rect(r, item.col as u16, item.cols as u16);
            if item.text.trim().is_empty() {
                continue;
            }
            // glyph by glyph, left to right, each one butting against the next so joined forms meet;
            // centred in the word's cells, a little smaller when they would spill out
            let lay = |size: f32| -> Vec<std::sync::Arc<egui::Galley>> {
                item.glyphs
                    .iter()
                    .map(|g| {
                        let ch = g.chars().next().unwrap_or(' ');
                        let f = if painter.ctx().fonts_mut(|f| f.has_glyph(font, ch)) { egui::FontId::new(size, font.family.clone()) } else { egui::FontId::proportional(size) };
                        painter.layout_no_wrap(g.clone(), f, fg)
                    })
                    .collect()
            };
            let mut glyphs = lay(font.size);
            let total: f32 = glyphs.iter().map(|g| g.size().x).sum();
            if total > rect.width() && total > 0.0 {
                glyphs = lay((font.size * rect.width() / total).max(font.size * 0.62));
            }
            let total: f32 = glyphs.iter().map(|g| g.size().x).sum();
            let mut x = rect.center().x - total / 2.0;
            for g in glyphs {
                let w = g.size().x;
                painter.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
                x += w;
            }
        }
    }
    // a still cursor: a soft rounded block with a quiet bar, never blinking
    if !screen.hide_cursor() && screen.scrollback() == 0 {
        let (r, c) = screen.cursor_position();
        if r < rows && c <= cols {
            let rect = cell_rect(r, c.min(cols.saturating_sub(1)), 1).shrink2(egui::vec2(0.0, 2.0));
            if focused {
                painter.rect_filled(rect, CornerRadius::same(3), look.cursor.gamma_multiply(0.32));
                painter.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height())), CornerRadius::same(1), look.cursor.gamma_multiply(0.9));
            } else {
                painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, look.cursor.gamma_multiply(0.55)), egui::StrokeKind::Inside);
            }
        }
    }
}

/// A cell's text and background colours in the calm look.
fn cell_colors(cell: &vt100::Cell, look: &Look) -> (Color32, Option<Color32>) {
    let mut fg = look.color(cell.fgcolor(), true).unwrap_or(if cell.bold() { look.strong } else { look.fg });
    let mut bg = look.color(cell.bgcolor(), false);
    if cell.inverse() {
        let f = fg;
        fg = bg.unwrap_or(look.bg);
        bg = Some(crate::fx::blend(f, look.bg, 0.15));
    }
    if cell.bold() && cell.fgcolor() != vt100::Color::Default {
        fg = crate::fx::blend(fg, look.strong, 0.25);
    }
    if cell.dim() {
        fg = crate::fx::blend(fg, look.bg, 0.42);
    }
    (fg, bg)
}

/// What to draw over some cells of a row: `text` across `cols` cells from `col`, coloured like
/// cell `src`.
#[derive(Debug, PartialEq)]
struct RtlItem {
    col: usize,
    cols: usize,
    /// the glyphs left to right, each drawn on its own (one character and its marks), so egui
    /// has nothing to reorder or reshape; `text` is them joined
    glyphs: Vec<String>,
    text: String,
    src: usize,
}

/// Lam + alef (plain, madda, hamza above, hamza below) as one glyph: (isolated, final) forms.
fn lam_alef(alef: char) -> Option<(char, char)> {
    match alef {
        '\u{0627}' => Some(('\u{FEFB}', '\u{FEFC}')),
        '\u{0622}' => Some(('\u{FEF5}', '\u{FEF6}')),
        '\u{0623}' => Some(('\u{FEF7}', '\u{FEF8}')),
        '\u{0625}' => Some(('\u{FEF9}', '\u{FEFA}')),
        _ => None,
    }
}

/// Arabic in one terminal row (each cell's text, "" when empty): which cells' own text is not
/// drawn, and the joined words drawn over them instead.
///
/// Cells are never reordered, as in Windows Terminal: clients put right-to-left text in display
/// order themselves. Claude Code does (typing "اهلا ما عربي" at its prompt sends
/// " يبرع ام الها"), so turning runs around here showed every word mirrored. What a terminal must
/// add is the joining: each run of Arabic letters is read right to left (typed order), shaped
/// into presentation forms (lam-alef as one glyph), and drawn glyph by glyph over its own cells.
/// egui is never asked to shape or reorder Arabic.
fn rtl_row(cells: &[String]) -> (Vec<bool>, Vec<RtlItem>) {
    let base = |s: &String| s.chars().next().unwrap_or(' ');
    let chars: Vec<char> = cells.iter().map(base).collect();
    let letter = |c: char| crate::rtl::is_rtl_char(c) && !crate::rtl::is_mark(c);
    let mut skip = vec![false; cells.len()];
    let mut items = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !letter(chars[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (letter(chars[i]) || crate::rtl::is_mark(chars[i])) {
            i += 1;
        }
        // the word in typed order is its cells read right to left
        let typed: Vec<char> = chars[start..i].iter().rev().copied().collect();
        let mut shaped = crate::rtl::shape(&typed);
        // lam-alef: the lam gets the ligature, the alef nothing
        for k in 0..typed.len().saturating_sub(1) {
            if typed[k] == '\u{0644}'
                && let Some((iso, fin)) = lam_alef(typed[k + 1])
            {
                shaped[k] = if matches!(shaped[k], '\u{FEE0}' | '\u{FEDE}') { fin } else { iso };
                shaped[k + 1] = '\0';
            }
        }
        let n = i - start;
        let glyphs: Vec<String> = (start..i)
            .filter_map(|col| {
                let g = shaped[n - 1 - (col - start)];
                skip[col] = true;
                (g != '\0').then(|| std::iter::once(g).chain(cells[col].chars().skip(1)).collect())
            })
            .collect();
        let text = glyphs.concat();
        items.push(RtlItem { col: start, cols: n, glyphs, text, src: start });
    }
    (skip, items)
}

/// Box-drawing and block characters as shapes that meet their neighbours exactly (fonts leave
/// gaps between cells). False when `ch` is not one of them.
fn draw_box(painter: &egui::Painter, rect: egui::Rect, ch: char, fg: Color32) -> bool {
    // left, right, up, down, rounded
    let (l, r, u, d, round) = match ch {
        '\u{2500}' | '\u{2501}' => (true, true, false, false, false),
        '\u{2502}' | '\u{2503}' => (false, false, true, true, false),
        '\u{250c}' | '\u{250f}' => (false, true, false, true, false),
        '\u{2510}' | '\u{2513}' => (true, false, false, true, false),
        '\u{2514}' | '\u{2517}' => (false, true, true, false, false),
        '\u{2518}' | '\u{251b}' => (true, false, true, false, false),
        '\u{251c}' | '\u{2523}' => (false, true, true, true, false),
        '\u{2524}' | '\u{252b}' => (true, false, true, true, false),
        '\u{252c}' | '\u{2533}' => (true, true, false, true, false),
        '\u{2534}' | '\u{253b}' => (true, true, true, false, false),
        '\u{253c}' | '\u{254b}' => (true, true, true, true, false),
        '\u{256d}' => (false, true, false, true, true),
        '\u{256e}' => (true, false, false, true, true),
        '\u{2570}' => (false, true, true, false, true),
        '\u{256f}' => (true, false, true, false, true),
        '\u{2580}' | '\u{2584}' | '\u{2588}' | '\u{258c}' | '\u{2590}' => {
            let (x, y) = (rect.center().x, rect.center().y);
            let block = match ch {
                '\u{2580}' => egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), y)),
                '\u{2584}' => egui::Rect::from_min_max(egui::pos2(rect.left(), y), rect.max),
                '\u{258c}' => egui::Rect::from_min_max(rect.min, egui::pos2(x, rect.bottom())),
                '\u{2590}' => egui::Rect::from_min_max(egui::pos2(x, rect.top()), rect.max),
                _ => rect,
            };
            painter.rect_filled(block.expand(0.25), 0.0, fg);
            return true;
        }
        _ => return false,
    };
    let heavy = matches!(ch, '\u{2501}' | '\u{2503}' | '\u{250f}' | '\u{2513}' | '\u{2517}' | '\u{251b}' | '\u{2523}' | '\u{252b}' | '\u{2533}' | '\u{253b}' | '\u{254b}');
    let stroke = Stroke::new(if heavy { 2.2 } else { 1.2 }, fg);
    let c = rect.center();
    if round {
        // a quarter circle joining the two arms
        let rad = (rect.width().min(rect.height()) * 0.5).max(2.0);
        let sx = if r { 1.0 } else { -1.0 };
        let sy = if d { 1.0 } else { -1.0 };
        let edge_x = if r { rect.right() + 0.5 } else { rect.left() - 0.5 };
        let edge_y = if d { rect.bottom() + 0.5 } else { rect.top() - 0.5 };
        let mut pts = Vec::new();
        let centre = egui::pos2(c.x + sx * rad, c.y + sy * rad);
        for k in 0..=8 {
            let a = std::f32::consts::FRAC_PI_2 * k as f32 / 8.0;
            pts.push(egui::pos2(centre.x - sx * rad * a.cos(), centre.y - sy * rad * a.sin()));
        }
        pts.reverse();
        pts.insert(0, egui::pos2(c.x + sx * rad, c.y));
        pts.insert(0, egui::pos2(edge_x, c.y));
        pts.push(egui::pos2(c.x, edge_y));
        pts.dedup();
        painter.add(egui::Shape::line(pts, stroke));
        return true;
    }
    if l {
        painter.line_segment([egui::pos2(rect.left() - 0.5, c.y), c], stroke);
    }
    if r {
        painter.line_segment([c, egui::pos2(rect.right() + 0.5, c.y)], stroke);
    }
    if u {
        painter.line_segment([egui::pos2(c.x, rect.top() - 0.5), c], stroke);
    }
    if d {
        painter.line_segment([c, egui::pos2(c.x, rect.bottom() + 0.5)], stroke);
    }
    if (l || r) && (u || d) {
        painter.circle_filled(c, stroke.width / 2.0, fg);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_to_terminal_bytes() {
        let none = egui::Modifiers::NONE;
        assert_eq!(key_bytes(egui::Key::Enter, none, false).unwrap(), b"\r");
        assert_eq!(key_bytes(egui::Key::ArrowUp, none, false).unwrap(), b"\x1b[A");
        assert_eq!(key_bytes(egui::Key::ArrowUp, none, true).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(egui::Key::ArrowLeft, egui::Modifiers::CTRL, false).unwrap(), b"\x1b[1;5D");
        assert_eq!(key_bytes(egui::Key::D, egui::Modifiers::CTRL, false).unwrap(), vec![4]);
        assert_eq!(key_bytes(egui::Key::Tab, egui::Modifiers::SHIFT, false).unwrap(), b"\x1b[Z");
        assert_eq!(key_bytes(egui::Key::Delete, none, false).unwrap(), b"\x1b[3~");
        assert!(key_bytes(egui::Key::A, none, false).is_none(), "plain letters arrive as text");
    }

    #[test]
    fn env_block_is_sorted_and_double_terminated() {
        let mut m = Map::new();
        m.insert("b".into(), "2".into());
        m.insert("A".into(), "1".into());
        m.insert("bad=name".into(), "x".into());
        let s = String::from_utf16(&env_block(&m)).unwrap();
        assert_eq!(s, "A=1\0b=2\0\0");
        assert_eq!(String::from_utf16(&env_block(&Map::new())).unwrap(), "\0\0");
    }

    #[test]
    fn colours_are_never_pure_black_or_white() {
        for light in [false, true] {
            let l = Look::of(light);
            for c in [l.bg, l.fg, l.strong].into_iter().chain(l.ansi) {
                assert_ne!(c, Color32::BLACK);
                assert_ne!(c, Color32::WHITE);
            }
            let red = l.color(vt100::Color::Rgb(255, 0, 0), true).unwrap();
            assert!(red.g() > 20 && red.r() < 250, "truecolor red is softened: {red:?}");
        }
    }

    #[test]
    fn arabic_is_joined_and_right_to_left() {
        let cells = |s: &str| -> Vec<String> { s.chars().map(|c| c.to_string()).collect() };
        // Claude Code's echo of "اهلا ما عربي" typed at its prompt (recorded through ConPTY): already in
        // display order, so the cells stay where they are and only the letters are joined
        let (skip, items) = rtl_row(&cells(" \u{064A}\u{0628}\u{0631}\u{0639} \u{0627}\u{0645} \u{0627}\u{0644}\u{0647}\u{0627}"));
        assert_eq!(skip, vec![false, true, true, true, true, false, true, true, false, true, true, true, true]);
        let words: Vec<(usize, usize, Vec<&str>)> = items.iter().map(|i| (i.col, i.cols, i.glyphs.iter().map(String::as_str).collect())).collect();
        assert_eq!(
            words,
            vec![
                // عربي: yeh final, beh initial (reh never joins forward), reh final, ain initial
                (1, 4, vec!["\u{FEF2}", "\u{FE91}", "\u{FEAE}", "\u{FECB}"]),
                // ما: alef final, meem initial
                (6, 2, vec!["\u{FE8E}", "\u{FEE3}"]),
                // اهلا: lam-alef final (one glyph over two cells), heh initial, alef isolated
                (9, 4, vec!["\u{FEFC}", "\u{FEEB}", "\u{FE8D}"]),
            ]
        );
        // vowel marks ride with their letter
        let mut marked = cells("\u{0643}\u{0628}");
        marked[1].push('\u{064E}');
        assert_eq!(rtl_row(&marked).1[0].glyphs, vec!["\u{FEDA}", "\u{FE91}\u{064E}"]);
        // lam-alef on its own is the isolated ligature
        assert_eq!(rtl_row(&cells("\u{0627}\u{0644}")).1[0].glyphs, vec!["\u{FEFB}"]);
        // English and other text around it are left alone; no Arabic: nothing changes
        assert_eq!(rtl_row(&cells("ok \u{0628} go")).0, vec![false, false, false, true, false, false, false]);
        assert_eq!(rtl_row(&cells("plain text")), (vec![false; 10], vec![]));
    }

    #[test]
    fn vt_grid_reads_colours_and_text() {
        let p = Pty::detached((5, 20));
        p.parser.lock().process(b"\x1b[31mhi\x1b[0m there");
        let parser = p.parser.lock();
        let s = parser.screen();
        assert_eq!(s.cell(0, 0).unwrap().contents(), "h");
        assert_eq!(s.cell(0, 0).unwrap().fgcolor(), vt100::Color::Idx(1));
        assert_eq!(s.contents_between(0, 0, 0, 8), "hi there");
    }
}
