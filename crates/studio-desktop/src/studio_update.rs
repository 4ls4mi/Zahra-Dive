//! Code Studio updates from the private releases repository (as the WPF Studio did): a GitHub
//! sign-in (the GitHub CLI's, `gh auth token`) reads the latest stable release, its notes and the
//! installer's checksum; "Install and restart" downloads the installer, checks it, closes the
//! Studio and runs it, then starts the Studio again.
//!
//! Network calls go through Windows' own `curl.exe` (as `update.rs` does), so nothing extra is linked in.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const REPO: &str = "4ls4mi/code-studio-releases";

fn releases() -> String {
    format!("https://api.github.com/repos/{REPO}/releases/")
}

/// A newer stable release.
#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub asset_id: u64,
    pub size: u64,
    /// SHA-256 of the installer, from the release notes (lower case hex)
    pub checksum: String,
}

impl Release {
    pub fn file_name(&self) -> String {
        format!("ALSAMI-AI-Code-Studio-Setup-{}.exe", self.version)
    }
}

pub fn current() -> &'static str {
    // the Studio release (CodeStudio.csproj), not Zahra's crate version
    match option_env!("STUDIO_VERSION") {
        Some(v) => v,
        None => env!("CARGO_PKG_VERSION"),
    }
}

fn no_window(c: &mut Command) {
    crate::voice::no_window(c);
}

/// Why this copy can't update itself, if it can't.
pub fn check_location(root: Option<&Path>) -> Option<String> {
    let Some(root) = root else { return Some("Studio could not locate the app folder.".into()) };
    if root.join(".git").exists() {
        return Some("This is the developer copy. Open the standalone installation to update it.".into());
    }
    if !root.join("models.json").is_file() || !root.join("app").join("server.py").is_file() {
        return Some("Open the installed copy of Studio to update it.".into());
    }
    None
}

/// A GitHub token that can read the private update channel: the GitHub CLI's own sign-in.
pub fn token() -> Option<String> {
    let mut c = Command::new("gh");
    c.args(["auth", "token"]);
    no_window(&mut c);
    let out = c.output().ok()?;
    let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && t.len() > 20).then_some(t)
}

/// Run curl with the token as a header read from stdin (never on the command line); returns (HTTP status, body).
fn get(token: &str, url: &str, extra: &[&str], timeout: u32) -> Result<(u16, Vec<u8>), String> {
    use std::io::Write;
    let mut c = Command::new("curl.exe");
    no_window(&mut c);
    c.args(["-sL", "-H", "User-Agent: CodeStudio-Updater", "-H", "Accept: application/vnd.github+json", "-K", "-"]);
    c.args(["--max-time", &timeout.to_string(), "-w", "\n%{http_code}"]).args(extra).arg(url);
    c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = c.spawn().map_err(|_| "Could not reach GitHub. Check your connection and retry.".to_string())?;
    if let Some(mut si) = child.stdin.take() {
        let _ = writeln!(si, "header = \"Authorization: Bearer {token}\"");
    }
    let out = child.wait_with_output().map_err(|_| "Could not reach GitHub. Check your connection and retry.".to_string())?;
    let mut body = out.stdout;
    let cut = body.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    let code = String::from_utf8_lossy(&body[cut..]).trim().parse().unwrap_or(0);
    body.truncate(cut);
    if code == 0 {
        return Err("Could not reach GitHub. Check your connection and retry.".into());
    }
    Ok((code, body))
}

fn parts(v: &str) -> Option<[u64; 3]> {
    let p: Vec<u64> = v.split('.').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    (p.len() == 3).then(|| [p[0], p[1], p[2]])
}

/// The latest stable release when it is newer than this build; errors are ready to show.
pub fn check(root: Option<&Path>) -> Result<Option<Release>, String> {
    if let Some(issue) = check_location(root) {
        return Err(issue);
    }
    let token = token().ok_or("Sign in to GitHub to get updates. Install GitHub CLI and run \u{201C}gh auth login\u{201D} with an account the owner invited, then check again.")?;
    let (code, body) = get(&token, &format!("{}latest", releases()), &[], 45)?;
    if code == 404 {
        let (lc, _) = get(&token, &format!("{}?per_page=1", releases().trim_end_matches('/')), &[], 30)?;
        return Err(match lc {
            200 => "Connected to the private channel. No stable update has been published yet.".into(),
            401 | 403 | 404 => format!("GitHub could not open the private update channel. Check access to {REPO}."),
            c => format!("GitHub could not verify the release list (HTTP {c}). Try again later."),
        });
    }
    if code != 200 {
        return Err(if code == 401 || code == 403 { "GitHub denied access to the private update channel. Check your sign-in.".into() } else { format!("GitHub returned HTTP {code}. Try again later.") });
    }
    let r: Value = serde_json::from_slice(&body).map_err(|_| "Studio could not verify the release information. Please try again later.".to_string())?;
    parse(&r)
}

/// Check a release the way the WPF Studio did: stable tag vX.Y.Z, one checksum line, one uploaded installer.
fn parse(r: &Value) -> Result<Option<Release>, String> {
    let stable_err = || "The update channel did not return a stable version.".to_string();
    let tag = r["tag_name"].as_str().ok_or_else(stable_err)?;
    if r["draft"] != false || r["prerelease"] != false || !tag.starts_with('v') {
        return Err(stable_err());
    }
    let version = &tag[1..];
    let v = parts(version).ok_or_else(stable_err)?;
    let ours = parts(current()).unwrap_or([0, 0, 0]);
    if v <= ours {
        return Ok(None);
    }
    let notes = r["body"].as_str().unwrap_or_default().to_string();
    let re = regex::Regex::new(r"(?im)^SHA256(?: of the installer)?\s*:\s*`([a-f0-9]{64})`[ \t]*\r?$").unwrap();
    let hashes: Vec<String> = re.captures_iter(&notes).map(|c| c[1].to_lowercase()).collect();
    let expected = format!("ALSAMI-AI-Code-Studio-Setup-{version}.exe");
    if hashes.len() != 1 {
        return Err(format!("The release needs exactly one checksum for {expected}."));
    }
    let assets: Vec<&Value> = r["assets"].as_array().into_iter().flatten().filter(|a| a["name"].as_str() == Some(expected.as_str())).collect();
    let bad = || format!("The required update asset is missing or invalid. Expected {expected}.");
    let [a] = assets.as_slice() else { return Err(bad()) };
    let id = a["id"].as_u64().filter(|i| *i > 0).ok_or_else(bad)?;
    let size = a["size"].as_u64().filter(|s| *s > 0 && *s <= 2 * 1024 * 1024 * 1024).ok_or_else(bad)?;
    if a["state"] != "uploaded" || a["url"].as_str() != Some(format!("{}assets/{id}", releases()).as_str()) {
        return Err(bad());
    }
    if let Some(d) = a["digest"].as_str()
        && !d.eq_ignore_ascii_case(&format!("sha256:{}", hashes[0]))
    {
        return Err("The release and GitHub asset checksums disagree.".into());
    }
    Ok(Some(Release { version: version.to_string(), notes, asset_id: id, size, checksum: hashes[0].clone() }))
}

fn sha256(path: &Path) -> Option<String> {
    let mut c = Command::new("certutil.exe");
    no_window(&mut c);
    let out = c.arg("-hashfile").arg(path).arg("SHA256").output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().replace(' ', "").to_lowercase()).find(|l| l.len() == 64 && l.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Download and check the installer, then hand over to a helper that waits for the Studio to close,
/// installs, and starts it again. On success the caller closes the Studio.
pub fn install(root: &Path, r: &Release) -> Result<(), String> {
    if let Some(issue) = check_location(Some(root)) {
        return Err(issue);
    }
    let token = token().ok_or("Sign in to GitHub to install the update.")?;
    let stage: PathBuf = root.join("app-data").join("updates").join(format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    std::fs::create_dir_all(&stage).map_err(|e| format!("Could not update Studio. {e}"))?;
    let file = stage.join(r.file_name());
    *DOWNLOAD.lock() = Some((file.clone(), r.size));
    let out = file.to_string_lossy().to_string();
    let (code, _) = get(&token, &format!("{}assets/{}", releases(), r.asset_id), &["-H", "Accept: application/octet-stream", "-o", &out], 1200)?;
    let fail = |m: String| {
        let _ = std::fs::remove_dir_all(&stage);
        Err(m)
    };
    match code {
        200 => {}
        401 | 403 => return fail("GitHub denied the update download. Check private channel access and sign in again.".into()),
        404 => return fail("This release asset is no longer available. Check for updates again.".into()),
        c => return fail(format!("Update download returned HTTP {c}. Please retry.")),
    }
    if std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0) != r.size {
        return fail("The update size does not match the release.".into());
    }
    if sha256(&file).as_deref() != Some(r.checksum.as_str()) {
        return fail("The downloaded installer does not match the release checksum. Nothing was installed.".into());
    }
    let exe = std::env::current_exe().map_err(|e| format!("Could not update Studio. {e}"))?;
    let script = stage.join("apply-update.ps1");
    std::fs::write(&script, APPLY).map_err(|e| format!("Could not update Studio. {e}"))?;
    let shell = std::env::var("SystemRoot").map(|s| PathBuf::from(s).join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe")).unwrap_or_else(|_| "powershell.exe".into());
    let mut c = Command::new(shell);
    no_window(&mut c);
    c.current_dir(&stage)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg(std::process::id().to_string())
        .arg(&r.version)
        .arg(r.checksum.to_uppercase())
        .arg(root)
        .arg(&exe);
    c.spawn().map(|_| ()).map_err(|_| "Could not start the update helper.".to_string())
}

/// What Settings ▸ About shows: a check running, its answer, an offer, an install running.
#[derive(Default, Clone)]
pub struct Status {
    pub checking: bool,
    pub message: String,
    pub offer: Option<Release>,
    pub installing: bool,
    /// set when the helper took over: the Studio should close now
    pub quit: bool,
}

/// The installer being downloaded and its full size, for the progress bar.
static DOWNLOAD: parking_lot::Mutex<Option<(PathBuf, u64)>> = parking_lot::Mutex::new(None);

/// How far the download is (0..1), while one runs.
pub fn progress() -> Option<f32> {
    let g = DOWNLOAD.lock();
    let (file, total) = g.as_ref()?;
    let have = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    (*total > 0).then(|| (have as f32 / *total as f32).clamp(0.0, 1.0))
}

pub static STATUS: parking_lot::Mutex<Option<Status>> = parking_lot::Mutex::new(None);

pub fn status() -> Status {
    STATUS.lock().clone().unwrap_or_default()
}

fn set(f: impl FnOnce(&mut Status)) {
    let mut g = STATUS.lock();
    f(g.get_or_insert_with(Status::default));
}

/// Check now (the button), or quietly at start (`quiet`: only an offer is kept, never an error).
pub fn start_check(root: Option<PathBuf>, ctx: eframe::egui::Context, quiet: bool) {
    if status().checking || status().installing {
        return;
    }
    if !quiet {
        set(|s| {
            s.checking = true;
            s.message = "Checking\u{2026}".into();
            s.offer = None;
        });
    }
    std::thread::spawn(move || {
        if quiet {
            std::thread::sleep(std::time::Duration::from_secs(25));
            if check_location(root.as_deref()).is_some() {
                return;
            }
        }
        let r = check(root.as_deref());
        set(|s| {
            s.checking = false;
            match r {
                Ok(Some(rel)) => {
                    s.message.clear();
                    s.offer = Some(rel);
                }
                Ok(None) if !quiet => s.message = "You have the newest version.".into(),
                Err(e) if !quiet => s.message = e,
                _ => {}
            }
        });
        ctx.request_repaint();
    });
}

pub fn start_install(root: PathBuf, r: Release, ctx: eframe::egui::Context) {
    if status().installing {
        return;
    }
    set(|s| {
        s.installing = true;
        s.message = "Downloading\u{2026}".into();
    });
    std::thread::spawn(move || {
        let res = install(&root, &r);
        set(|s| {
            s.installing = false;
            match res {
                Ok(()) => {
                    s.message = "Installing\u{2026} Studio will restart automatically.".into();
                    s.quit = true;
                }
                Err(e) => s.message = e,
            }
        });
        ctx.request_repaint();
    });
}

/// The helper: waits for the Studio to close, checks the installer again, installs it into the
/// Studio folder and starts the Studio again. A failure is shown in a message box.
const APPLY: &str = r#"param([int]$OwnerId, [string]$Version, [string]$Expected, [string]$Root, [string]$App)
$ErrorActionPreference = 'Stop'
$installer = Join-Path $PSScriptRoot "ALSAMI-AI-Code-Studio-Setup-$Version.exe"
try {
    $owner = Get-Process -Id $OwnerId -ErrorAction SilentlyContinue
    if ($owner -and !$owner.WaitForExit(120000)) { throw 'Studio did not close. Try again after closing Studio.' }
    if (Test-Path -LiteralPath (Join-Path $Root '.git')) { throw 'Unexpected Studio folder.' }
    $lock = [IO.File]::Open($installer, 'Open', 'Read', 'Read')
    try {
        $sha = [Security.Cryptography.SHA256]::Create()
        try { $actual = [BitConverter]::ToString($sha.ComputeHash($lock)).Replace('-', '') } finally { $sha.Dispose() }
        if ($actual -ne $Expected) { throw 'Installer checksum changed.' }
        $start = [Diagnostics.ProcessStartInfo]::new($installer, '/S "/D=' + $Root + '" /NoShortcuts')
        $start.UseShellExecute = $false
        $start.WorkingDirectory = $Root
        $setup = [Diagnostics.Process]::Start($start)
        $setup.WaitForExit()
        if ($setup.ExitCode -ne 0) { throw "Installer exited with code $($setup.ExitCode)." }
    } finally { $lock.Dispose() }
    if ([IO.File]::Exists($App)) {
        $start = [Diagnostics.ProcessStartInfo]::new($App)
        $start.WorkingDirectory = [IO.Path]::GetDirectoryName($App)
        $start.UseShellExecute = $false
        [void][Diagnostics.Process]::Start($start)
    }
    Remove-Item -LiteralPath $installer -ErrorAction SilentlyContinue
} catch {
    Add-Type -AssemblyName System.Windows.Forms
    [void][Windows.Forms.MessageBox]::Show("Studio could not update to $Version. " + $_.Exception.Message, 'ALSAMI AI Code Studio')
    exit 1
}
"#;

#[cfg(test)]
mod tests {
    use serde_json::json;

    fn rel(tag: &str, notes: &str) -> serde_json::Value {
        json!({"tag_name": tag, "draft": false, "prerelease": false, "body": notes,
               "assets": [{"name": format!("ALSAMI-AI-Code-Studio-Setup-{}.exe", &tag[1..]), "id": 7, "size": 1000, "state": "uploaded",
                           "url": "https://api.github.com/repos/4ls4mi/code-studio-releases/releases/assets/7"}]})
    }

    #[test]
    fn reads_a_release() {
        let h = "a".repeat(64);
        let r = super::parse(&rel("v99.0.0", &format!("New things\nSHA256: `{h}`\n"))).unwrap().unwrap();
        assert_eq!(r.version, "99.0.0");
        assert_eq!(r.asset_id, 7);
        assert!(super::parse(&rel("v0.0.1", &format!("SHA256: `{h}`"))).unwrap().is_none());
        assert!(super::parse(&rel("v99.0.0", "no checksum")).is_err());
        assert!(super::parse(&rel("99.0.0", &format!("SHA256: `{h}`"))).is_err());
    }
}
