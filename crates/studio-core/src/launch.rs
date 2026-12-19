//! The command line of one chat's Claude Code process, for every provider: the same flags,
//! environment and system prompts as the Python engine.

use crate::Paths;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
struct Prompts {
    #[serde(rename = "STUDIO_FORMAT")]
    studio_format: String,
    #[serde(rename = "CHAT_PROMPT")]
    chat: String,
    #[serde(rename = "PC_PROMPT")]
    pc: String,
    #[serde(rename = "REMOTE_PROMPT")]
    remote: String,
}

static PROMPTS: LazyLock<Prompts> =
    LazyLock::new(|| serde_json::from_str(include_str!("prompts.json")).expect("bundled prompts are valid"));

pub fn studio_format() -> &'static str {
    &PROMPTS.studio_format
}

/// Local models (setting "concise_replies", on by default): brief thinking and short replies, the biggest
/// speed-up there is. Same text as server.py's BRIEF_FORMAT.
pub const BRIEF_FORMAT: &str = "Be brief, it makes you faster. Think in short keyword notes only: key facts, the plan, the decision; never restate the question, draft the reply in your thinking or repeat a check. Replies: the answer first, only what the user needs, no preamble, recap or filler; short lists over paragraphs. Go longer only when the user asks for detail or the task needs the full code, file or content. Brevity never skips the work, tests or checks.";

/// What to run, where and with which environment.
#[derive(Debug, Clone)]
pub struct Spec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: HashMap<String, String>,
    pub label: String,
}

fn s<'a>(o: &'a Map<String, Value>, k: &str) -> &'a str {
    o.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// The cloud route of a chat: chat (no tools), pc (tools on this PC) or ssh (remote workspace).
pub fn target(o: &Map<String, Value>) -> anyhow::Result<&str> {
    match o.get("cloud_target").and_then(Value::as_str).unwrap_or("chat") {
        r @ ("chat" | "pc" | "ssh") => Ok(r),
        _ => anyhow::bail!("Choose Chat only, This PC or a remote workspace in Settings."),
    }
}

pub fn on_pc(o: &Map<String, Value>) -> bool {
    s(o, "cloud_target") == "pc" && ["claude-", "chatgpt:", "fcc:"].iter().any(|p| s(o, "model").starts_with(p))
}

pub fn claude_exe() -> PathBuf {
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in ["claude.exe", "claude.cmd", "claude"] {
                let f = dir.join(name);
                if f.is_file() {
                    return f;
                }
            }
        }
    }
    PathBuf::from(crate::settings::home()).join(".local").join("bin").join("claude.exe")
}

/// Tools the AI uses: Studio's `tools\bin`, Node, ffmpeg and Blender on PATH, plus its browsers.
pub fn tool_env(p: &Paths, engine_port: u16) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    let tools = p.root.join("tools");
    let mut extra = vec![tools.join("bin")];
    if let Ok(rd) = std::fs::read_dir(&tools) {
        extra.extend(rd.flatten().map(|e| e.path()).filter(|d| {
            let n = d.file_name().unwrap_or_default().to_string_lossy().to_string();
            n.starts_with("node-v") && n.ends_with("-win-x64")
        }));
    }
    if let Some(ff) = walkdir::WalkDir::new(tools.join("ffmpeg"))
        .max_depth(4)
        .into_iter()
        .flatten()
        .find(|e| e.file_name().eq_ignore_ascii_case("ffmpeg.exe"))
    {
        extra.push(ff.path().parent().unwrap_or(Path::new(".")).to_path_buf());
    }
    let old = env.get("PATH").or_else(|| env.get("Path")).cloned().unwrap_or_default();
    let mut path = std::env::join_paths(extra).map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    path.push(';');
    path.push_str(&old);
    if let Some(blender) = blender_dir()
        && !old.to_lowercase().contains(&blender.to_string_lossy().to_lowercase())
    {
        path.push(';');
        path.push_str(&blender.to_string_lossy());
    }
    env.remove("Path");
    env.insert("PATH".into(), path);
    env.insert("PLAYWRIGHT_BROWSERS_PATH".into(), tools.join("playwright").to_string_lossy().into());
    // The AI's own tests, screenshots and clips run headless (no window); "browse show" opens one when asked.
    if crate::settings::load(p).get("ai_browser_headless").and_then(Value::as_bool).unwrap_or(true) {
        env.insert("STUDIO_BROWSER_HEADLESS".into(), "1".into());
    } else {
        env.remove("STUDIO_BROWSER_HEADLESS");
    }
    // Every Playwright browser the AI's own scripts start fakes pointer lock (a real one traps the owner's cursor,
    // in invisible borders when headless) and opens visible in the middle of the screen.
    let guard = tools.join("bin").join("studio-playwright.cjs");
    let opts = env.get("NODE_OPTIONS").cloned().unwrap_or_default();
    if guard.exists() {
        // Forward slashes: Node reads a backslash in NODE_OPTIONS as an escape, so a Windows path falls apart
        // and every node tool (scene-kit, previews) fails to start. An older entry for the guard is replaced.
        let rest = node_options_without_guard(&opts);
        let path = guard.to_string_lossy().replace('\\', "/");
        env.insert("NODE_OPTIONS".into(), format!("{rest} --require \"{path}\"").trim().to_string());
    }
    env.insert("CODE_STUDIO_ENGINE".into(), format!("http://127.0.0.1:{engine_port}"));
    env
}

fn blender_dir() -> Option<PathBuf> {
    let base = std::env::var("ProgramW6432").or_else(|_| std::env::var("ProgramFiles")).ok()?;
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for e in std::fs::read_dir(Path::new(&base).join("Blender Foundation")).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(ver) = name.strip_prefix("Blender ") else { continue };
        let v: Vec<u32> = ver.split('.').filter_map(|x| x.parse().ok()).collect();
        if !v.is_empty() && e.path().join("blender.exe").is_file() && best.as_ref().is_none_or(|(b, _)| v > *b) {
            best = Some((v, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

fn specialist_plugins(p: &Paths) -> Vec<String> {
    let names = ["agent-skills", "motion-studio", "app-studio", "craft-studio", "three-d-studio", "design-studio"];
    names
        .iter()
        .map(|n| p.root.join("plugins").join(n))
        .filter(|d| d.is_dir())
        .flat_map(|d| ["--plugin-dir".to_string(), d.to_string_lossy().into()])
        .collect()
}

fn strip_env(env: &mut HashMap<String, String>, prefixes: &[&str], names: &[&str]) {
    env.retain(|k, _| {
        let u = k.to_uppercase();
        !prefixes.iter().any(|p| u.starts_with(p)) && !names.contains(&u.as_str())
    });
}

/// A local Qwen chat: Free Claude Code's Claude Code wrapper pinned to the loaded profile.
pub fn local_spec(p: &Paths, o: &Map<String, Value>, pin: &str, resume: &str, tab: &str, engine_port: u16) -> anyhow::Result<Spec> {
    let mut env = tool_env(p, engine_port);
    strip_env(&mut env, &["CLAUDE_CODE_USE_", "ANTHROPIC_"], &["MODEL", "MODEL_FALLBACKS", "LLAMACPP_BASE_URL", "LLAMACPP_PROXY"]);
    let fresh = o.get("fresh_chat").is_some_and(|v| v == true) && resume.is_empty();
    for (k, v) in [
        ("STUDIO_FRESH_CHAT", if fresh { "1" } else { "0" }),
        ("APPCTL_AGENT", "Qwen"),
        ("APPCTL_COLOR", "#A78BFA"),
        ("BROWSE_SESSION", tab),
        ("CODE_STUDIO_SESSION", tab),
        ("CLAUDE_CODE_SUBAGENT_MODEL", pin),
        ("CLAUDE_CODE_ATTRIBUTION_HEADER", "0"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ] {
        env.insert(k.into(), v.into());
    }
    let path = |x: PathBuf| x.to_string_lossy().to_string();
    let mut args: Vec<String> = vec![
        "--model".into(), pin.into(),
        "--settings".into(), path(p.root.join("qwen-settings.json")),
        "--plugin-dir".into(), path(p.plugin()),
        "--add-dir".into(), path(p.root.join("agent-memory")),
        "-p".into(), "--input-format".into(), "stream-json".into(), "--output-format".into(), "stream-json".into(),
        "--verbose".into(), "--include-partial-messages".into(), "--prompt-suggestions".into(), "false".into(),
        "--effort".into(), crate::catalog::cli_effort(s(o, "model"), s(o, "effort")),
        "--permission-mode".into(), if s(o, "mode").is_empty() { "default".into() } else { s(o, "mode").into() },
        "--permission-prompts".into(), "host".into(), "--permission-prompt-tool".into(), "stdio".into(),
        "--add-dir".into(), path(p.uploads.clone()),
        "--plugin-dir".into(), path(p.app.join("studio-plugin")),
    ];
    args.extend(specialist_plugins(p));
    let brief = crate::settings::load(p).get("concise_replies").and_then(Value::as_bool).unwrap_or(true);
    let format = if brief { format!("{} {}", studio_format(), BRIEF_FORMAT) } else { studio_format().to_string() };
    args.extend(["--append-system-prompt".into(), format]);
    if o.get("chrome").is_some_and(|v| v == true) {
        args.push("--chrome".into());
    }
    if !resume.is_empty() {
        args.extend(["--resume".into(), resume.into()]);
        if o.get("fork").is_some_and(|v| v == true) {
            args.push("--fork-session".into());
        }
    }
    let cwd = PathBuf::from(if s(o, "cwd").is_empty() { crate::settings::home() } else { s(o, "cwd").into() });
    if !cwd.is_dir() {
        anyhow::bail!("This project folder is missing. Choose a folder before continuing.");
    }
    Ok(Spec { program: p.fcc_claude(), args, cwd, env, label: s(o, "mode").to_string() })
}

/// A Claude or ChatGPT chat in the cloud: chat only (no tools) or This PC (tools, asks first).
pub fn cloud_spec(p: &Paths, o: &Map<String, Value>, settings: &Map<String, Value>, resume: &str, tab: &str, engine_port: u16) -> anyhow::Result<Spec> {
    let model = s(o, "model");
    let gpt = model.starts_with("chatgpt:");
    if model.starts_with("fcc:") {
        anyhow::bail!("FCC gateway models run in the classic engine for now. Pick Claude, ChatGPT or a local model.");
    }
    let ident = model.strip_prefix("chatgpt:").unwrap_or(model);
    let id_ok = regex::Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,100}$").unwrap().is_match(ident);
    if !id_ok || !(gpt || ident.starts_with("claude-")) {
        anyhow::bail!("Unknown cloud model. Select a listed ChatGPT or Claude model.");
    }
    let route = target(o)?;
    if route == "ssh" {
        anyhow::bail!("Remote (SSH) workspaces run in the classic engine for now. Choose Chat only or This PC.");
    }
    let pc = route == "pc";
    let effort = crate::catalog::cli_effort(model, s(o, "effort"));
    let program = if gpt { p.fcc_claude() } else { claude_exe() };
    let mut args: Vec<String> = vec![
        "--model".into(), if gpt { format!("openai/{ident}") } else { ident.to_string() },
        "-p".into(), "--input-format".into(), "stream-json".into(), "--output-format".into(), "stream-json".into(),
        "--include-partial-messages".into(), "--verbose".into(), "--effort".into(), effort,
        "--prompt-suggestions".into(), "false".into(), "--no-chrome".into(), "--strict-mcp-config".into(),
        "--system-prompt-snapshot".into(), "off".into(),
    ];
    if !pc {
        args.extend(["--safe-mode".into(), "--disable-slash-commands".into()]);
    }
    let mut env: HashMap<String, String> = std::env::vars().collect();
    strip_env(&mut env, &["CLAUDE_CODE_USE_", "ANTHROPIC_BASE_URL", "ANTHROPIC_CUSTOM_HEADERS", "CODE_STUDIO_ENGINE", "APPCTL_", "BROWSE_SESSION"], &[]);
    env.insert("DISABLE_AUTOUPDATER".into(), "1".into());
    env.insert("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(), "1".into());
    if !resume.is_empty() {
        args.extend(["--resume".into(), resume.into()]);
        if o.get("fork").is_some_and(|v| v == true) {
            args.push("--fork-session".into());
        }
    }
    let mut options = serde_json::json!({"disableAllHooks": true});
    if o.get("fast").is_some_and(|v| v == true) {
        if gpt {
            env.insert("ANTHROPIC_CUSTOM_HEADERS".into(), "x-studio-service-tier: priority".into());
        } else {
            options["fastMode"] = true.into();
        }
    }
    args.extend(["--settings".into(), options.to_string()]);
    let cwd;
    let label;
    if pc {
        if target(settings)? != "pc" {
            anyhow::bail!("This PC access is off. Select This PC in Cloud workspace and start a new chat.");
        }
        let folder = PathBuf::from(s(o, "cwd"));
        if !folder.is_absolute() || !folder.is_dir() || s(o, "cwd").starts_with("\\\\") {
            anyhow::bail!("Select an existing project folder on this PC.");
        }
        args.extend([
            "--permission-mode".into(), "default".into(), "--permission-prompts".into(), "host".into(),
            "--permission-prompt-tool".into(), "stdio".into(),
            "--plugin-dir".into(), p.app.join("studio-plugin").to_string_lossy().into(),
            "--append-system-prompt".into(), PROMPTS.pc.clone(),
        ]);
        let tools = tool_env(p, engine_port);
        for k in ["PATH", "PLAYWRIGHT_BROWSERS_PATH", "NODE_OPTIONS"] {
            if let Some(v) = tools.get(k) {
                env.insert(k.into(), v.clone());
            }
        }
        env.insert("APPCTL_AGENT".into(), if gpt { "ChatGPT".into() } else { "Claude".into() });
        env.insert("BROWSE_SESSION".into(), tab.into());
        env.insert("CODE_STUDIO_SESSION".into(), tab.into());
        cwd = folder;
        label = "This PC · ask before actions".to_string();
    } else {
        args.extend([
            "--restricted".into(), "--tools".into(), String::new(), "--disallowedTools".into(), "mcp__*".into(),
            "--permission-mode".into(), "dontAsk".into(), "--system-prompt".into(), PROMPTS.chat.clone(),
        ]);
        let _ = std::fs::create_dir_all(&p.cloud_chat);
        cwd = p.cloud_chat.clone();
        label = "Cloud chat · local tools off".to_string();
    }
    let _ = &PROMPTS.remote;
    Ok(Spec { program, args, cwd, env, label })
}

/// NODE_OPTIONS without any `--require` of studio-playwright.cjs (quoted or not).
fn node_options_without_guard(opts: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut words = Vec::new();
    let (mut cur, mut quoted) = (String::new(), false);
    for ch in opts.chars() {
        match ch {
            '"' => { quoted = !quoted; cur.push(ch); }
            c if c.is_whitespace() && !quoted => { if !cur.is_empty() { words.push(std::mem::take(&mut cur)); } }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() { words.push(cur); }
    let mut i = 0;
    while i < words.len() {
        if words[i] == "--require" && words.get(i + 1).is_some_and(|w| w.contains("studio-playwright.cjs")) {
            i += 2;
            continue;
        }
        out.push(words[i].clone());
        i += 1;
    }
    out.join(" ")
}

#[cfg(test)]
mod node_options_tests {
    #[test]
    fn old_guard_entries_are_removed() {
        let o = r#"--max-old-space-size=4096 --require "D:\a b\studio-playwright.cjs" --require x.cjs"#;
        assert_eq!(super::node_options_without_guard(o), "--max-old-space-size=4096 --require x.cjs");
        assert_eq!(super::node_options_without_guard(""), "");
    }
}
