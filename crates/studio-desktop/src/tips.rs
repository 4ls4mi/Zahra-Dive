//! Remembers whether a quick action (look at my screen, open a website, summarize a video) has
//! been used yet, in `app-data\\tips.json`: until then their icons pulse to be noticed.

use serde_json::{Value, json};
use std::sync::Mutex;

#[derive(Clone, Default)]
struct State {
    loaded: bool,
    quick_used: bool,
}

static STATE: Mutex<State> = Mutex::new(State { loaded: false, quick_used: false });

fn file() -> Option<std::path::PathBuf> {
    studio_core::Paths::discover().map(|p| p.data.join("tips.json"))
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !s.loaded {
        s.loaded = true;
        if let Some(v) = file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
            s.quick_used = v["quick_used"].as_bool().unwrap_or(false);
        }
    }
    f(&mut s)
}

/// The quick actions should still catch the eye (nobody has used one yet).
pub fn quick_needs_attention() -> bool {
    !with(|s| s.quick_used)
}

/// A quick action was used: stop drawing attention to them.
pub fn quick_used() {
    with(|s| {
        if !s.quick_used {
            s.quick_used = true;
            if let Some(p) = file() {
                let _ = std::fs::create_dir_all(p.parent().unwrap_or(std::path::Path::new(".")));
                let _ = std::fs::write(p, json!({"quick_used": true}).to_string());
            }
        }
    });
}
