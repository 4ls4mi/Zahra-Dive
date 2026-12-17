//! Saved conversations: Claude Code's `~/.claude/projects/*/<id>.jsonl` and the Studio's own
//! `app-data/cloud-chat/<id>.jsonl`. Shows a chat as the user saw it.

use crate::Paths;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static SESSION_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-fA-F0-9-]{16,64}$").unwrap());
static MEDIA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)[A-Za-z]:[\\/][^\n"<>|*?`]+?\.(?:png|jpe?g|gif|webp|bmp|mp4|webm|mov|mkv|avi|m4v)"#).unwrap()
});

pub fn valid_session(id: &str) -> bool {
    SESSION_ID.is_match(id)
}

pub fn path(p: &Paths, session: &str) -> Option<PathBuf> {
    if !valid_session(session) {
        return None;
    }
    let remote = p.cloud_chat.join(format!("{session}.jsonl"));
    if remote.is_file() {
        return Some(remote);
    }
    let name = format!("{session}.jsonl");
    let base = PathBuf::from(crate::settings::home()).join(".claude").join("projects");
    walkdir::WalkDir::new(base)
        .max_depth(3)
        .into_iter()
        .flatten()
        .find(|e| e.file_type().is_file() && e.file_name().to_string_lossy() == name)
        .map(|e| e.into_path())
}

fn parts_of(msg: &Value) -> Vec<Value> {
    match msg.get("content") {
        Some(Value::String(s)) => vec![json!({"type": "text", "text": s})],
        Some(Value::Array(a)) => a.iter().filter(|x| x.is_object()).cloned().collect(),
        _ => Vec::new(),
    }
}

fn text_of(part: &Value) -> Option<&str> {
    (part.get("type")? == "text").then(|| part.get("text")?.as_str()).flatten()
}

/// Ordinary conversations as they are. In a managed (planned and reviewed) turn only the final
/// worker revision is shown.
pub fn visible(file: &Path) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
    let mut out = Vec::new();
    let (mut held, mut managed): (Option<Value>, bool) = (None, false);
    for raw in text.lines() {
        let Ok(Value::Object(event)) = serde_json::from_str::<Value>(raw) else { continue };
        if event.get("isMeta").is_some_and(|v| v == true) || event.get("isSidechain").is_some_and(|v| v == true) {
            continue;
        }
        let role = event.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
        if role != "user" && role != "assistant" {
            continue;
        }
        let msg = event.get("message").cloned().unwrap_or(Value::Object(Map::new()));
        let mut parts = parts_of(&msg);
        if role == "user" {
            let texts: Vec<&str> = parts.iter().filter_map(text_of).collect();
            if texts.iter().any(|t| t.starts_with("<studio-note>Independent review requires a correction.")) {
                held = None;
                continue;
            }
            let started = texts.iter().any(|t| t.starts_with("<studio-note>Worker handoff."));
            if started || texts.iter().any(|t| !t.trim().is_empty() && !t.trim_start().starts_with('<')) {
                if let Some(h) = held.take() {
                    out.push(h);
                }
                managed = started;
            }
            parts.retain(|x| {
                !text_of(x).is_some_and(|t| {
                    t.starts_with("<studio-note>") || t.starts_with("<studio-skills>") || t.starts_with("<user-intent-brief>")
                })
            });
        } else if managed {
            let prose: Vec<Value> = parts.iter().filter(|x| text_of(x).is_some_and(|t| !t.is_empty())).cloned().collect();
            if !prose.is_empty() {
                let mut e = event.clone();
                let mut m = msg.clone();
                m["content"] = Value::Array(prose);
                e.insert("message".into(), m);
                held = Some(Value::Object(e));
            }
            parts.retain(|x| x.get("type").and_then(Value::as_str) != Some("text"));
        }
        if !parts.is_empty() {
            let mut e = event.clone();
            let mut m = msg;
            if m.is_object() {
                m["content"] = Value::Array(parts);
            }
            e.insert("message".into(), m);
            out.push(Value::Object(e));
        }
    }
    if let Some(h) = held {
        out.push(h);
    }
    out
}

fn work_media(p: &Paths, block: &Value, stamp: Option<&str>) -> Vec<String> {
    let Some(when) = stamp.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()) else { return Vec::new() };
    let when = when.timestamp() as f64;
    let parts = match block.get("content") {
        Some(Value::String(s)) => vec![json!({"type": "text", "text": s})],
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    let mtime = |f: &Path| -> Option<f64> {
        let t = std::fs::metadata(f).ok()?.modified().ok()?;
        Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64())
    };
    let mut found: Vec<String> = Vec::new();
    for part in parts {
        match part.get("type").and_then(Value::as_str) {
            Some("text") => {
                for m in MEDIA.find_iter(part.get("text").and_then(Value::as_str).unwrap_or_default()) {
                    let f = m.as_str().trim().to_string();
                    if let Some(t) = mtime(Path::new(&f))
                        && when - 180.0 <= t
                        && t <= when + 5.0
                        && !found.contains(&f)
                    {
                        found.push(f);
                    }
                }
            }
            Some("image") => {
                let best = std::fs::read_dir(p.data.join("shots"))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("view-"))
                    .filter_map(|e| Some((e.path(), (mtime(&e.path())? - when).abs())))
                    .filter(|(_, d)| *d <= 6.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((f, _)) = best {
                    let f = f.to_string_lossy().to_string();
                    if !found.contains(&f) {
                        found.push(f);
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// The conversation as the user saw it: messages, replies and folded tool names.
pub fn messages(p: &Paths, session: &str, limit: usize, allow_media: bool) -> Vec<Value> {
    let Some(file) = path(p, session) else { return Vec::new() };
    let mut out: Vec<Map<String, Value>> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for j in visible(&file) {
        let role = j["type"].as_str().unwrap_or_default().to_string();
        let msg = &j["message"];
        for b in parts_of(msg) {
            let kind = b.get("type").and_then(Value::as_str).unwrap_or_default();
            if kind == "tool_result" && role == "user" {
                if allow_media {
                    for f in work_media(p, &b, j.get("timestamp").and_then(Value::as_str)) {
                        if seen.insert(f.clone()) {
                            out.push(json!({"role": "media", "path": f}).as_object().unwrap().clone());
                        }
                    }
                }
                continue;
            }
            if kind == "tool_use" && role == "assistant" {
                let name = b.get("name").and_then(Value::as_str).unwrap_or("tool");
                out.push(json!({"role": "tool", "text": name}).as_object().unwrap().clone());
                continue;
            }
            let Some(text) = text_of(&b).map(str::trim) else { continue };
            if text.is_empty() || (role == "user" && (text.starts_with('<') || text.starts_with("Caveat:"))) {
                continue;
            }
            let id = msg.get("id").or_else(|| j.get("uuid")).map(|v| v.to_string()).unwrap_or_default();
            let key = format!("{id}\u{1}{}", text.chars().take(80).collect::<String>());
            if !seen.insert(key) {
                continue;
            }
            let model = msg.get("model").and_then(Value::as_str).unwrap_or_default();
            let model = (role == "assistant"
                && ["openai/", "gpt-", "claude-", "local:"].iter().any(|p| model.starts_with(p)))
            .then(|| model.to_string());
            if let Some(last) = out.last_mut()
                && last["role"] == "assistant"
                && role == "assistant"
                && last.get("model").and_then(Value::as_str).map(str::to_string) == model
            {
                let joined = format!("{}\n\n{text}", last["text"].as_str().unwrap_or_default());
                last.insert("text".into(), joined.into());
            } else {
                out.push(json!({"role": role, "text": text, "model": model}).as_object().unwrap().clone());
            }
        }
    }
    // Fold runs of tool names into one line ("used Bash, Read ×3").
    let mut folded: Vec<Map<String, Value>> = Vec::new();
    let mut names: Vec<Vec<String>> = Vec::new();
    for m in out {
        if m["role"] == "tool" {
            let n = m["text"].as_str().unwrap_or_default().to_string();
            if folded.last().is_some_and(|l| l["role"] == "tool") {
                names.last_mut().unwrap().push(n);
                continue;
            }
            names.push(vec![n]);
        }
        folded.push(m);
    }
    let mut runs = names.into_iter();
    for m in folded.iter_mut().filter(|m| m["role"] == "tool") {
        let run = runs.next().unwrap_or_default();
        let mut counts: Vec<(String, usize)> = Vec::new();
        for n in run {
            match counts.iter_mut().find(|(k, _)| *k == n) {
                Some((_, c)) => *c += 1,
                None => counts.push((n, 1)),
            }
        }
        let text = counts
            .iter()
            .map(|(n, c)| if *c > 1 { format!("{n} \u{d7}{c}") } else { n.clone() })
            .collect::<Vec<_>>()
            .join(", ");
        m.insert("text".into(), format!("used {text}").into());
    }
    let skip = folded.len().saturating_sub(limit);
    folded.into_iter().skip(skip).map(Value::Object).collect()
}

/// A Markdown copy of the chat that can be dropped back into the Studio to continue it.
pub fn export_md(p: &Paths, session: &str, model: &str, effort: &str, cwd: &str) -> std::io::Result<PathBuf> {
    let now = chrono::Local::now();
    let mut lines = vec![
        format!("# Session {}", now.format("%Y-%m-%d %H:%M")),
        String::new(),
        format!("- model: {model}  effort: {effort}  folder: {cwd}"),
        format!("- claude session id: {session}"),
        String::new(),
        "To continue: drag this file into Code Studio (new tab, or an open chat).".into(),
        String::new(),
    ];
    let mut seen = HashSet::new();
    for j in path(p, session).map(|f| visible(&f)).unwrap_or_default() {
        let role = j["type"].as_str().unwrap_or_default();
        let msg = &j["message"];
        let id = msg.get("id").or_else(|| j.get("uuid")).map(|v| v.to_string()).unwrap_or_default();
        for b in parts_of(msg) {
            if let Some(t) = text_of(&b).filter(|t| !t.trim().is_empty()) {
                if !seen.insert(format!("{id}\u{1}{}", t.chars().take(80).collect::<String>())) {
                    continue;
                }
                let who = if role == "user" { "You" } else { "Assistant" };
                lines.extend([format!("## {who}"), String::new(), t.trim().to_string(), String::new()]);
            } else if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                let input: String = b.get("input").map(|v| v.to_string()).unwrap_or_default().chars().take(300).collect();
                let name = b.get("name").and_then(Value::as_str).unwrap_or_default();
                lines.extend([format!("> tool `{name}`: {input}"), String::new()]);
            }
        }
    }
    std::fs::create_dir_all(&p.exports)?;
    let out = p.exports.join(format!("session-{}.md", now.format("%Y%m%d-%H%M%S")));
    std::fs::write(&out, lines.join("\n"))?;
    Ok(out)
}
