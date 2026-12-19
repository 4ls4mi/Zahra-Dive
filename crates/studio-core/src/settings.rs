//! `app-data/settings.json`: the same defaults and rules as the Python engine.

use crate::Paths;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};

pub const MODES: [(&str, &str); 5] = [
    ("default", "Ask before actions"),
    ("acceptEdits", "Accept edits"),
    ("plan", "Plan only"),
    ("auto", "Auto"),
    ("bypassPermissions", "Bypass (no prompts)"),
];

pub const CLOUD_KEYS: [&str; 4] = ["cloud_target", "remote_host", "remote_workspace", "remote_port"];

static LOCK: Mutex<()> = Mutex::new(());

pub fn valid_mode(v: &Value) -> bool {
    v.as_str().is_some_and(|m| MODES.iter().any(|(id, _)| *id == m))
}

pub fn home() -> String {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| "C:\\".into())
}

pub fn defaults() -> Map<String, Value> {
    let v = json!({
        "picker_defaults": {}, "parallel_side_questions": false, "concise_replies": true, "ai_browser_headless": true, "message_layout": "violet",
        "model": "local:qwen4-nvfp4", "preset": "max512", "effort": "high", "mode": "default",
        "cwd": home(), "whisper_python": "", "whisper_model": "", "theme": "cream",
        "sounds": true, "notify": true, "dictation_model": "", "dictation_langs": "ar,en", "zahra_pointer": true,
        "studio_speed_style": "silk", "studio_composer_style": "comet", "studio_sidebar_style": "comet",
        "studio_pointer": 78, "jelly_tone": 0, "jelly_pointer": 74, "translate": true, "chrome": false,
        "voice": "live", "mic": -1, "voice_lang": "auto", "side_narrow": false, "tray_on_close": true,
        "profiles": {}, "until_good": false, "until_good_rounds": 8,
        "cloud_target": "chat", "remote_host": "", "remote_workspace": "", "remote_port": 22
    });
    match v {
        Value::Object(m) => m,
        _ => unreachable!(),
    }
}

pub fn load(p: &Paths) -> Map<String, Value> {
    let mut s = defaults();
    if let Ok(text) = std::fs::read_to_string(p.settings())
        && let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
    {
        s.extend(saved);
    }
    if !s.get("mode").is_some_and(valid_mode) {
        s.insert("mode".into(), "default".into());
    }
    let cwd = s.get("cwd").and_then(Value::as_str).unwrap_or_default().to_string();
    let local = s.get("model").and_then(Value::as_str).is_some_and(|m| m.starts_with("local:"));
    if cwd.is_empty() || (local && !std::path::Path::new(&cwd).is_dir()) {
        s.insert("cwd".into(), home().into());
    }
    s
}

pub fn save(p: &Paths, s: &Map<String, Value>) -> std::io::Result<()> {
    let _g = LOCK.lock();
    let _ = std::fs::create_dir_all(&p.data);
    crate::write_atomic(&p.settings(), &crate::to_json_indent(&Value::Object(s.clone()), 2))
}

/// Merge fields into the saved settings and return the result.
pub fn update(p: &Paths, fields: Map<String, Value>) -> anyhow::Result<Map<String, Value>> {
    if let Some(mode) = fields.get("mode")
        && !valid_mode(mode)
    {
        anyhow::bail!("Choose a listed permission mode.");
    }
    let _g = LOCK.lock();
    let mut s = load(p);
    s.extend(fields);
    let _ = std::fs::create_dir_all(&p.data);
    crate::write_atomic(&p.settings(), &crate::to_json_indent(&Value::Object(s.clone()), 2))?;
    Ok(s)
}

pub fn str_of<'a>(s: &'a Map<String, Value>, k: &str) -> &'a str {
    s.get(k).and_then(Value::as_str).unwrap_or_default()
}
