//! Pictures the AI's tools return (screenshots of a page, of the screen) and files it shares in
//! its answers, shown in the chat as file cards, as the WPF Studio did (Screenshots.cs, SharedFiles).

use serde_json::Value;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Where inline screenshots are kept: app-data\shots.
fn shots_dir() -> Option<PathBuf> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| studio_core::Paths::discover().map(|p| p.root)).as_ref().map(|r| r.join("app-data").join("shots"))
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

/// Inline images in a tool result (base64 PNG or JPEG), saved once each by content. Inline images
/// may come from a remote provider, so only their bytes are used, never a path or URL in them.
pub fn inline(content: &Value) -> Vec<String> {
    let parts: Vec<&Value> = match content {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![content],
        _ => Vec::new(),
    };
    let Some(dir) = shots_dir() else { return Vec::new() };
    let mut out = Vec::new();
    for p in parts.into_iter().filter(|p| p["type"] == "image").take(12) {
        let src = if p["source"].is_object() { &p["source"] } else { p };
        let Some(data) = src["data"].as_str().filter(|d| d.len() <= 16_000_000) else { continue };
        let Some(bytes) = b64(data) else { continue };
        let ext = if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
            "png"
        } else if bytes.starts_with(&[255, 216, 255]) {
            "jpg"
        } else {
            continue;
        };
        let Ok((w, h)) = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().map_err(|_| ()).and_then(|r| r.into_dimensions().map_err(|_| ())) else { continue };
        if w < 1 || h < 1 || w > 32768 || h > 32768 || (w as u64) * (h as u64) > 64_000_000 {
            continue;
        }
        use std::hash::{Hash, Hasher};
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hs);
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join(format!("view-{:016x}{:08x}.{ext}", hs.finish(), bytes.len()));
        if !file.is_file() && std::fs::write(&file, &bytes).is_err() {
            continue;
        }
        out.push(file.to_string_lossy().to_string());
    }
    out
}

/// Files a reply or a tool shares: `[[FILE: path]]`, Markdown pictures `![](path)`, and plain paths
/// of pictures and clips, when they exist on this PC.
pub fn shared_files(text: &str) -> Vec<String> {
    static FILE: OnceLock<regex::Regex> = OnceLock::new();
    static PIC: OnceLock<regex::Regex> = OnceLock::new();
    let file = FILE.get_or_init(|| regex::Regex::new(r"\[\[FILE:\s*([^\]]+?)\s*\]\]").unwrap());
    let pic = PIC.get_or_init(|| regex::Regex::new(r#"(?i)!\[[^\]]*\]\(([^)]+)\)|([A-Za-z]:[\\/][^\n"<>|*?`]+?\.(?:png|jpe?g|gif|webp|bmp|mp4|webm|mov|mkv|avi|m4v))"#).unwrap());
    let ok = |p: &str| {
        let b = p.as_bytes();
        b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && std::path::Path::new(p).is_file()
    };
    let mut seen: Vec<String> = Vec::new();
    for c in file.captures_iter(text) {
        let p = c[1].trim().to_string();
        if ok(&p) && !seen.iter().any(|s| s.eq_ignore_ascii_case(&p)) {
            seen.push(p);
        }
    }
    for c in pic.captures_iter(text) {
        let p = c.get(1).or(c.get(2)).map(|m| m.as_str()).unwrap_or_default().trim().trim_matches('`').to_string();
        if ok(&p) && !seen.iter().any(|s| s.eq_ignore_ascii_case(&p)) {
            seen.push(p);
        }
    }
    seen
}

/// Every existing file a reply names by full path (`D:\\x\\scene.html`, in backticks, links or plain
/// text), deliverables first (pages, documents, programs), at most `max`.
pub fn work_files(text: &str, max: usize) -> Vec<String> {
    static PATH: OnceLock<regex::Regex> = OnceLock::new();
    let re = PATH.get_or_init(|| regex::Regex::new(r#"(?i)(?:file:///)?([A-Za-z]:[\\/][^\n"<>|*?`\])]*?\.[A-Za-z0-9]{1,6})(?:[:#][0-9L:]*)?(?:[`"'\s)\],;]|$)"#).unwrap());
    let mut seen: Vec<String> = Vec::new();
    for c in re.captures_iter(text) {
        let p = c[1].replace("%20", " ").trim().to_string();
        if !seen.iter().any(|s| s.eq_ignore_ascii_case(&p)) && std::path::Path::new(&p).is_file() {
            seen.push(p);
        }
    }
    let rank = |p: &String| {
        let l = p.to_lowercase();
        if [".html", ".htm", ".exe", ".pdf", ".apk", ".zip"].iter().any(|e| l.ends_with(e)) { 0 } else if is_picture_or_clip(p) { 1 } else { 2 }
    };
    seen.sort_by_key(rank);
    seen.truncate(max);
    seen
}

pub fn is_picture_or_clip(p: &str) -> bool {
    let l = p.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".mp4", ".webm", ".mov", ".mkv", ".avi", ".m4v"].iter().any(|e| l.ends_with(e))
}

/// Pictures and clips a tool on this PC just wrote (a browser screenshot, a render): shared paths
/// changed in the last 3 minutes, or one standing at the start of the output.
pub fn tool_files(text: &str) -> Vec<String> {
    let text: String = text.chars().take(32768).collect();
    shared_files(&text)
        .into_iter()
        .filter(|f| is_picture_or_clip(f))
        .filter(|f| {
            let fresh = std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() < 180);
            fresh || text.to_lowercase().starts_with(&f.to_lowercase()) || text.contains("[[FILE:")
        })
        .take(8)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_base64() {
        assert_eq!(super::b64("aGVsbG8=").unwrap(), b"hello");
    }
}

#[cfg(test)]
mod work_files_tests {
    #[test]
    fn finds_deliverables_named_in_a_reply() {
        let dir = std::env::temp_dir().join("studio work files");
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("scene.html");
        let note = dir.join("notes.md");
        std::fs::write(&page, "x").unwrap();
        std::fs::write(&note, "x").unwrap();
        let text = format!("Notes at `{}` and the deliverable stands at `{}` \u{2014} done. Missing: D:\\nope\\x.html", note.display(), page.display());
        let got = super::work_files(&text, 3);
        assert_eq!(got, vec![page.display().to_string(), note.display().to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
