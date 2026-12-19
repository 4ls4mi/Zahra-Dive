//! `models.json`: local model profiles and their memory presets, plus the cloud models the
//! picker offers.

use crate::Paths;
use serde_json::{Map, Value, json};

pub const CLAUDE_MODELS: [(&str, &str); 5] = [
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
    ("claude-haiku-5-5", "Claude Haiku 5.5"),
    ("claude-fable-5-2", "Claude Fable 5.2"),
    ("claude-opus-4-8", "Claude Opus 4.8"),
];

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub fn efforts_by() -> Value {
    json!({"fcc": EFFORTS, "claude": EFFORTS, "chatgpt": ["low", "medium", "high", "xhigh"],
           "local": ["low", "medium", "high", "max"]})
}

pub fn provider_of(model: &str) -> &'static str {
    if model.starts_with("fcc:") {
        "fcc"
    } else if model.starts_with("local:") {
        "local"
    } else if model.starts_with("chatgpt:") {
        "chatgpt"
    } else {
        "claude"
    }
}

/// The `--effort` Claude Code gets: the chosen level when the service offers it, else high.
pub fn cli_effort(model: &str, effort: &str) -> String {
    let prov = provider_of(model);
    let levels = efforts_by();
    let ok = levels[prov].as_array().is_some_and(|l| l.iter().any(|x| x == effort));
    if ok { effort.to_string() } else { "high".into() }
}

pub fn load(p: &Paths) -> anyhow::Result<Value> {
    let text = std::fs::read_to_string(p.models_json())?;
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}'))?)
}

pub fn save(p: &Paths, m: &Value) -> std::io::Result<()> {
    std::fs::write(p.models_json(), crate::to_json_indent(m, 2))
}

pub fn profiles(m: &Value) -> Map<String, Value> {
    m.get("profiles").and_then(Value::as_object).cloned().unwrap_or_default()
}

pub fn active(m: &Value) -> (String, String) {
    (
        m.get("active").and_then(Value::as_str).unwrap_or_default().to_string(),
        m.get("active_preset").and_then(Value::as_str).unwrap_or_default().to_string(),
    )
}

/// The picker list: local profiles with their presets, Claude, and the signed-in ChatGPT models.
pub fn model_list(m: &Value, chatgpt: &[String]) -> Vec<Value> {
    let mut out = Vec::new();
    for (k, v) in profiles(m) {
        let presets: Vec<Value> = v
            .get("presets")
            .and_then(Value::as_object)
            .map(|ps| {
                ps.iter()
                    .map(|(pk, pv)| {
                        json!({"id": pk, "label": pv.get("label"), "detail": pv.get("detail"),
                               "context": pv.get("context")})
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(json!({"id": format!("local:{k}"), "label": v.get("label").and_then(Value::as_str).unwrap_or(&k),
                        "group": "Local", "presets": presets}));
    }
    for (id, label) in CLAUDE_MODELS {
        out.push(json!({"id": id, "label": label, "group": "Claude (your sign-in)"}));
    }
    for name in chatgpt {
        out.push(json!({"id": format!("chatgpt:{name}"), "label": format!("ChatGPT {name}"),
                        "group": "ChatGPT (your sign-in)"}));
    }
    out
}

/// The preset entry of a profile: the named one, else the first.
pub fn preset<'a>(profile: &'a Value, name: &str) -> Option<(&'a String, &'a Value)> {
    let presets = profile.get("presets")?.as_object()?;
    presets.get_key_value(name).or_else(|| presets.iter().next())
}

pub fn port_of(profile: &Value) -> u16 {
    profile.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).unwrap_or(8080)
}

/// Engine options Settings may change in a Basalt config: key, section, kind, help.
pub const LOCAL_OPTS: [(&str, &str, &str, &str); 13] = [
    ("max-context", "models", "int", "Longest conversation the model holds, in tokens"),
    ("kv", "models", "text", "Memory format for the conversation cache (nvfp4 = smallest)"),
    ("kv-resident", "models", "int", "Tokens of the cache kept on the graphics card (rest in RAM)"),
    ("max-running", "models", "int", "Replies generated at the same time (1 = all power to one chat)"),
    ("vision", "models", "text", "Picture input: dynamic (loads only when a picture comes)"),
    ("fit-max-tokens", "models", "bool", "Shorten the reply budget so it always fits in memory"),
    ("expert-cache", "engine", "text", "How many experts stay on the graphics card (auto = as many as fit)"),
    ("adapt-swaps", "engine", "int", "How eagerly experts are swapped to follow the conversation (Q8 512K: 160 measured fastest)"),
    ("vram-reserve-mib", "engine", "int", "Graphics memory always left free for Windows and other apps (MB; 256 = most speed, 1024 = safer)"),
    ("ram-reserve-mib", "engine", "int", "RAM always left free for Windows and other apps (MB)"),
    ("ple-io", "engine", "text", "Where the n-gram table is read from: direct = SSD (no RAM), ram = locked in RAM, faster (Q4 ~11 GB; Q8 ~20 GB, too big for 64 GB)"),
    ("drafter", "engine", "text", "Guesses tokens ahead to speed up replies: dflash2 or mtp (measured 19 Dec 2026: Q4 the same speed, dflash2 reads long prompts ~15% faster; Q8 mtp faster)"),
    ("conversation-cache-mib", "engine", "int", "RAM kept for parked chats so switching back is instant (MB)"),
];

fn config_path(p: &Paths, m: &Value, profile: &str, preset_name: &str) -> anyhow::Result<(std::path::PathBuf, Value)> {
    let profs = profiles(m);
    let (active, _) = active(m);
    let prof = profs.get(profile).or_else(|| profs.get(&active)).ok_or_else(|| anyhow::anyhow!("unknown model profile {profile}"))?;
    let pre = preset(prof, preset_name).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
    let file = pre.get("config").and_then(Value::as_str).unwrap_or("basalt_config.json");
    Ok((p.root.join(file), pre))
}

/// Settings > Local engine: the editable options of one memory preset.
pub fn local_advanced(p: &Paths, profile: &str, preset_name: &str) -> anyhow::Result<Value> {
    let m = load(p)?;
    let (file, pre) = config_path(p, &m, profile, preset_name)?;
    let d = crate::jsonc::parse(&std::fs::read_to_string(&file)?)?;
    let mut vals = Map::new();
    for (k, sec, kind, help) in LOCAL_OPTS {
        let src = if sec == "models" { &d["models"][0] } else { &d["engine"] };
        if let Some(v) = src.get(k) {
            vals.insert(k.into(), json!({"value": v, "kind": kind, "help": help}));
        }
    }
    Ok(json!({"file": file.file_name().map(|f| f.to_string_lossy().to_string()), "options": vals,
              "max_output": pre.get("max_output"), "label": pre.get("label").and_then(Value::as_str).unwrap_or(preset_name)}))
}

pub fn set_local_advanced(p: &Paths, profile: &str, preset_name: &str, values: &Map<String, Value>) -> anyhow::Result<Value> {
    let mut m = load(p)?;
    let (file, _) = config_path(p, &m, profile, preset_name)?;
    let mut text = std::fs::read_to_string(&file)?;
    let backups = p.data.join("config-backups");
    std::fs::create_dir_all(&backups)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    std::fs::write(backups.join(format!("{name}.{stamp}")), &text)?;
    let check = regex::Regex::new(r"^[A-Za-z0-9_.:/ -]{1,80}$").expect("static pattern");
    for (k, v) in values {
        let Some((_, _, kind, _)) = LOCAL_OPTS.iter().find(|o| o.0 == k) else { continue };
        let lit = match *kind {
            "int" => {
                let n = v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
                n.ok_or_else(|| anyhow::anyhow!("{k}: enter a whole number"))?.to_string()
            }
            "bool" => {
                let on = matches!(v, Value::Bool(true)) || matches!(v.as_str(), Some("true" | "True")) || v == 1;
                if on { "true".into() } else { "false".into() }
            }
            _ => {
                let s = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
                if !check.is_match(&s) {
                    return Ok(json!({"error": format!("{k}: unexpected value")}));
                }
                serde_json::to_string(&s)?
            }
        };
        text = crate::jsonc::set_literal(&text, k, &lit).0;
    }
    crate::jsonc::parse(&text)?; // still valid
    std::fs::write(&file, &text)?;
    if let Some(mo) = values.get("max_output").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
        && mo > 0
        && let Some(pv) = m.pointer_mut(&format!("/profiles/{profile}/presets/{preset_name}"))
    {
        pv["max_output"] = mo.into();
        save(p, &m)?;
    }
    Ok(json!({"ok": true, "file": name}))
}
