use std::path::{Path, PathBuf};

/// Every folder and file the Studio shares between its engines.
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    pub app: PathBuf,
    pub data: PathBuf,
    pub uploads: PathBuf,
    pub exports: PathBuf,
    pub cloud_chat: PathBuf,
}

impl Paths {
    pub fn new(root: PathBuf) -> Self {
        let app = root.join("app");
        let data = std::env::var_os("CODE_STUDIO_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("app-data"));
        Self {
            uploads: data.join("uploads"),
            exports: data.join("sessions"),
            cloud_chat: data.join("cloud-chat"),
            app,
            data,
            root,
        }
    }

    /// The Studio folder: `CODE_STUDIO_ROOT`, the first parent of the executable or the current
    /// folder that holds `models.json`, else `%LOCALAPPDATA%\CodeStudio\root.txt`.
    pub fn discover() -> Option<Self> {
        if let Some(root) = std::env::var_os("CODE_STUDIO_ROOT") {
            let root = PathBuf::from(root);
            if root.join("models.json").is_file() {
                return Some(Self::new(root));
            }
        }
        let mut starts = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            starts.push(exe);
        }
        if let Ok(cwd) = std::env::current_dir() {
            starts.push(cwd);
        }
        for start in starts {
            for dir in start.ancestors() {
                if dir.join("models.json").is_file() && dir.join("app").is_dir() {
                    return Some(Self::new(dir.to_path_buf()));
                }
            }
        }
        let saved = std::env::var_os("LOCALAPPDATA")
            .map(|d| PathBuf::from(d).join("CodeStudio").join("root.txt"))?;
        let root = PathBuf::from(std::fs::read_to_string(saved).ok()?.trim());
        root.join("models.json").is_file().then(|| Self::new(root))
    }

    /// The ALSAMI AI Code Studio folder saved on this PC (`%LOCALAPPDATA%\CodeStudio\root.txt`),
    /// so a separate Zahra can reuse the Whisper and FCC it already installed.
    pub fn studio_root() -> Option<PathBuf> {
        let saved = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("CodeStudio").join("root.txt"))?;
        let root = PathBuf::from(std::fs::read_to_string(saved).ok()?.trim());
        root.join("models.json").is_file().then_some(root)
    }

    pub fn ensure_dirs(&self) {
        for dir in [&self.uploads, &self.exports] {
            let _ = std::fs::create_dir_all(dir);
        }
    }

    pub fn models_json(&self) -> PathBuf {
        self.root.join("models.json")
    }
    pub fn settings(&self) -> PathBuf {
        self.data.join("settings.json")
    }
    pub fn chats(&self) -> PathBuf {
        self.data.join("chats.json")
    }
    pub fn model_log(&self) -> PathBuf {
        self.root.join("basalt.log")
    }
    pub fn fcc_claude(&self) -> PathBuf {
        self.root.join("free-claude-code").join(".venv").join("Scripts").join("fcc-claude.exe")
    }
    pub fn plugin(&self) -> PathBuf {
        self.root.join("qwen-memory-plugin")
    }
    /// The isolated Python that runs the Studio's helper scripts.
    pub fn python(&self) -> Option<PathBuf> {
        let base = self.root.join("free-claude-code").join("runtime").join("python");
        walkdir::WalkDir::new(base)
            .max_depth(3)
            .into_iter()
            .flatten()
            .find(|e| e.file_name().eq_ignore_ascii_case("python.exe"))
            .map(|e| e.into_path())
    }
    /// Is `path` inside the Studio folder (after resolving `..`)?
    pub fn contains(&self, path: &Path) -> bool {
        match (path.canonicalize(), self.root.canonicalize()) {
            (Ok(p), Ok(r)) => p.starts_with(r),
            _ => false,
        }
    }
}
