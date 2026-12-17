//! Shared logic of ALSAMI AI Code Studio: the same files and rules as the Python engine
//! (`app/server.py`), so the Rust and the Python engine can replace each other.

pub mod catalog;
pub mod history;
pub mod jsonc;
pub mod launch;
pub mod logparse;
pub mod paths;
pub mod settings;
pub mod transcript;

pub use paths::Paths;

use std::path::Path;

/// Write a file atomically: a temporary sibling, then a rename over the target.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, text.as_bytes())?;
    std::fs::rename(&tmp, path)
}

/// Pretty JSON with the indentation the Python side writes (`indent`).
pub fn to_json_indent(value: &serde_json::Value, indent: usize) -> String {
    let pad = vec![b' '; indent];
    let mut out = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(&pad);
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    serde::Serialize::serialize(value, &mut ser).expect("JSON values always serialize");
    String::from_utf8(out).expect("serde_json writes UTF-8")
}

/// Seconds since the Unix epoch, as the Python side stores times.
pub fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or_default()
}
