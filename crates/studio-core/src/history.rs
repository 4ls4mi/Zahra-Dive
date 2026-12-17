//! `app-data/chats.json`: every chat that can come back after a restart.

use crate::Paths;
use parking_lot::Mutex;
use serde_json::{Map, Value};

static LOCK: Mutex<()> = Mutex::new(());

pub fn load(p: &Paths) -> Map<String, Value> {
    std::fs::read_to_string(p.chats())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write(p: &Paths, d: &Map<String, Value>) -> std::io::Result<()> {
    let _ = std::fs::create_dir_all(&p.data);
    let text = crate::to_json_indent(&Value::Object(d.clone()), 1);
    let tmp = p.chats().with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p.chats())
}

pub fn save(p: &Paths, key: &str, fields: Map<String, Value>) -> std::io::Result<()> {
    if key.is_empty() {
        return Ok(());
    }
    let _g = LOCK.lock();
    let mut d = load(p);
    let rec = d.entry(key.to_string()).or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(r) = rec {
        r.extend(fields);
        if !r.contains_key("created") {
            let at = r.get("updated").cloned().unwrap_or_else(|| crate::now_secs().into());
            r.insert("created".into(), at);
        }
    }
    write(p, &d)
}

pub fn forget(p: &Paths, key: &str) -> std::io::Result<()> {
    let _g = LOCK.lock();
    let mut d = load(p);
    if d.remove(key).is_some() {
        write(p, &d)?;
    }
    Ok(())
}

/// Newest first, at most 500, each with its `key`.
pub fn list(p: &Paths) -> Vec<Value> {
    let mut items: Vec<Value> = load(p)
        .into_iter()
        .map(|(k, mut v)| {
            if let Value::Object(o) = &mut v {
                o.insert("key".into(), k.into());
            }
            v
        })
        .collect();
    let at = |v: &Value| v.get("updated").and_then(Value::as_f64).unwrap_or(0.0);
    items.sort_by(|a, b| at(b).total_cmp(&at(a)));
    items.truncate(500);
    items
}
