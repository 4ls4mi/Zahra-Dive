//! Updates from GitHub: Zahra checks the latest release of the public repository now and then,
//! tells you when a newer one is out, and installs it when you say so.
//!
//! Network calls go through Windows' own `curl.exe`, so nothing extra is linked in.

use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// The public repository whose releases carry the installer.
pub const REPO: &str = "4ls4mi/Zahra-Dive";

/// This build's version, e.g. "0.1.0".
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// A newer release: its version, the installer's download link, and its page.
#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub page: String,
}

/// "v1.2.3" or "1.2" as numbers, for comparing.
fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn newer(theirs: &str, ours: &str) -> bool {
    let (mut a, mut b) = (parts(theirs), parts(ours));
    a.resize(3, 0);
    b.resize(3, 0);
    a > b
}

fn curl() -> Command {
    let mut c = Command::new("curl.exe");
    crate::voice::no_window(&mut c);
    c
}

/// Ask GitHub for the latest release. `None` when there is no newer one or it can't be reached.
pub fn check() -> Option<Release> {
    let out = curl()
        .args(["-sfL", "--max-time", "20", "-H", "Accept: application/vnd.github+json", "-H", "User-Agent: Zahra-updater"])
        .arg(format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let j: Value = serde_json::from_slice(&out.stdout).ok()?;
    let tag = j["tag_name"].as_str()?;
    if j["draft"].as_bool() == Some(true) || j["prerelease"].as_bool() == Some(true) || !newer(tag, current()) {
        return None;
    }
    let url = j["assets"]
        .as_array()?
        .iter()
        .filter_map(|a| a["browser_download_url"].as_str())
        .find(|u| u.to_lowercase().ends_with("setup.exe") || u.to_lowercase().ends_with(".exe"))?
        .to_string();
    Some(Release { version: tag.trim_start_matches(['v', 'V']).to_string(), url, page: j["html_url"].as_str().unwrap_or_default().to_string() })
}

/// Check in the background: soon after start, then every six hours. Newer releases are sent once each.
pub fn watch(tx: Sender<Option<Release>>, ctx: eframe::egui::Context) {
    if std::env::var("ZAHRA_NO_UPDATE").is_ok() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(25));
        let mut told = String::new();
        loop {
            if let Some(r) = check()
                && r.version != told
            {
                told = r.version.clone();
                if tx.send(Some(r)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            std::thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
}

/// Download the installer and start it quietly. It closes Zahra, puts the new files in place and
/// starts her again. Returns an error to show if something went wrong before it started.
pub fn install(r: &Release) -> Result<(), String> {
    let dir = std::env::temp_dir().join("zahra-update");
    let _ = std::fs::create_dir_all(&dir);
    let file: PathBuf = dir.join(format!("Zahra-Setup-{}.exe", r.version));
    let ok = curl().args(["-sfL", "--max-time", "600", "-o"]).arg(&file).arg(&r.url).status().map(|s| s.success()).unwrap_or(false);
    if !ok || std::fs::metadata(&file).map(|m| m.len() < 100_000).unwrap_or(true) {
        return Err("The update could not be downloaded.".into());
    }
    Command::new(&file)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/UPDATE=1"])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("The installer did not start: {e}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_compare() {
        assert!(super::newer("v0.2.0", "0.1.0"));
        assert!(super::newer("1.0", "0.9.9"));
        assert!(!super::newer("v0.1.0", "0.1.0"));
        assert!(!super::newer("0.0.9", "0.1.0"));
        assert!(super::newer("v0.1.10", "0.1.9"));
    }
}
