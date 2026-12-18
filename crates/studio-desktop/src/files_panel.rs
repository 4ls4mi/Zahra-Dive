//! The Files panel beside a chat, as the WPF Studio's FilesPanel (LoadTree / Children / Preview):
//! the chat's working folder as a tree that loads each folder when it is opened, heavy folders
//! (.git, node_modules, target, bin, obj…) left out, folders first, and a preview of the picked
//! file (text and code in a monospace box, Markdown rendered, pictures, clips) with Open,
//! Show in folder, Copy path and Attach to chat. Files the AI wrote or edited in this chat are
//! marked. Folders and files are read on worker threads, so a slow or huge folder never stalls
//! the window.
//!
//! Keys (with a row focused): Up / Down move, Right opens a folder (or goes into it), Left closes
//! it (or goes to its parent), Enter opens the file or toggles the folder, Ctrl+C copies the path.
//! Ctrl+Shift+E shows or hides the panel.

use crate::chat::{Item, Tab};
use crate::theme::{self, ic};
use crate::{Action, md};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// At most this many folders and files are shown in one folder (as the WPF tree: 400 / 1500).
const MAX_DIRS: usize = 400;
const MAX_FILES: usize = 1500;
/// A folder with more entries than this is not read further (the rest is counted as "more").
const MAX_SCAN: usize = 50_000;
/// Text previews read at most this much of a file, and show at most this many lines.
const TEXT_BYTES: usize = 256 * 1024;
const TEXT_LINES: usize = 3000;
/// Pictures larger than this are not decoded for the preview.
const IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Folders left out of the tree unless "Show hidden" is on.
const HEAVY: &[&str] = &[
    ".git", ".svn", ".hg", "node_modules", "target", "bin", "obj", ".vs", ".vscode-test", ".idea", "__pycache__", ".venv", "venv",
    ".mypy_cache", ".pytest_cache", ".ruff_cache", ".gradle", ".next", ".nuxt", ".godot", ".cache", ".tox", ".terraform",
];
/// Dot folders that are still worth showing.
const DOT_KEEP: &[&str] = &[".claude", ".github"];
/// Files that are never worth sniffing as text.
const BINARY_EXT: &[&str] = &[
    "exe", "dll", "pdb", "lib", "so", "dylib", "bin", "obj", "o", "a", "zip", "7z", "rar", "gz", "tar", "xz", "zst", "pdf", "doc",
    "docx", "xls", "xlsx", "ppt", "pptx", "iso", "msi", "class", "jar", "pyc", "gguf", "safetensors", "onnx", "pt", "pth", "ckpt",
    "ttf", "otf", "woff", "woff2", "ico", "psd", "blend", "fbx", "glb", "pck", "db", "sqlite",
];

struct Entry {
    name: String,
    path: PathBuf,
    dir: bool,
    size: u64,
    hidden: bool,
}

struct Listing {
    entries: Arc<Vec<Entry>>,
    /// folders and files beyond the caps
    more: usize,
}

enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

enum Body {
    Text { text: Arc<String>, cut: bool },
    Markdown { blocks: Arc<Vec<md::Block>>, cut: bool },
    Image { pending: Option<egui::ColorImage>, size: [usize; 2] },
    Media,
    Binary,
    Folder { dirs: usize, files: usize },
}

struct Preview {
    size: u64,
    modified: Option<std::time::SystemTime>,
    body: Body,
}

#[derive(Default)]
struct Panel {
    /// the folder the tree was loaded for
    root: String,
    /// bumped by Refresh: answers from older reads are dropped
    generation: u64,
    lists: HashMap<PathBuf, Load<Listing>>,
    open: HashSet<PathBuf>,
    selected: Option<PathBuf>,
    preview: Option<(PathBuf, Load<Preview>)>,
    texture: Option<(PathBuf, egui::TextureHandle)>,
    show_hidden: bool,
    /// files the AI wrote or edited in this chat, and the folders holding them (normalised keys)
    changed: HashSet<String>,
    changed_dirs: HashSet<String>,
    /// (items, finished tools) when `changed` was last worked out
    changed_sig: (usize, usize),
    /// the rows drawn last frame, in order, with their depth (for the arrow keys)
    rows: Vec<(PathBuf, bool, usize)>,
    scroll_to_selected: bool,
}

type Shared = Arc<Mutex<Panel>>;

fn shared(ctx: &egui::Context, local: u64) -> Shared {
    ctx.data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::new(("files-panel", local)), || Arc::new(Mutex::new(Panel::default()))).clone())
}

fn open_id() -> egui::Id {
    egui::Id::new("files-panel-open")
}

/// Is the Files panel showing (one switch for every chat, as the WPF window had)?
pub(crate) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_id())).unwrap_or(false)
}

fn set_open(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(open_id(), on));
}

/// The title-strip button that shows or hides the panel.
pub(crate) fn button(ui: &mut egui::Ui) {
    let on = is_open(ui.ctx());
    let tip = if on { "Hide files (Ctrl+Shift+E)" } else { "Show the chat's files (Ctrl+Shift+E)" };
    if theme::icon_button(ui, ic::FILE, tip).clicked() {
        set_open(ui.ctx(), !on);
    }
}

/// Draw the panel on the right of the chat page when it is open (and handle Ctrl+Shift+E).
pub(crate) fn panel(ui: &mut egui::Ui, tab: &mut Tab, actions: &mut Vec<Action>) {
    let toggle = egui::KeyboardShortcut::new(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::E);
    if ui.input_mut(|i| i.consume_shortcut(&toggle)) {
        let on = !is_open(ui.ctx());
        set_open(ui.ctx(), on);
    }
    if !is_open(ui.ctx()) {
        return;
    }
    egui::Panel::right("files-panel")
        .default_size(320.0)
        .min_size(220.0)
        .max_size(720.0)
        .frame(egui::Frame::new().fill(theme::panel()).inner_margin(Margin::same(12)))
        .show(ui, |ui| show(ui, tab, actions));
}

fn show(ui: &mut egui::Ui, tab: &mut Tab, actions: &mut Vec<Action>) {
    let ctx = ui.ctx().clone();
    let cell = shared(&ctx, tab.local);
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    let p = &mut *guard;
    let cwd = tab.opts.get("cwd").and_then(Value::as_str).unwrap_or_default().trim().to_string();

    // a new folder (the chat moved, or first look): start over
    if p.root != cwd {
        let keep_hidden = p.show_hidden;
        *p = Panel { root: cwd.clone(), generation: p.generation + 1, show_hidden: keep_hidden, ..Default::default() };
    }
    track_changes(p, tab, &cwd);

    let root = PathBuf::from(&cwd);
    let exists = !cwd.is_empty() && root.is_dir();

    // Header
    let mut refresh = false;
    ui.horizontal(|ui| {
        ui.label(theme::icon(ic::FOLDER, 15.0).color(theme::WARN));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(ui, ic::CLOSE, "Hide files (Ctrl+Shift+E)").clicked() {
                set_open(&ctx, false);
            }
            if ui.add_enabled(exists, egui::Button::new(theme::icon("\u{E72C}", 15.0)).min_size(egui::vec2(32.0, 30.0))).on_hover_text("Refresh (F5)").clicked() {
                refresh = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let title = root.file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| if cwd.is_empty() { "Files".into() } else { cwd.clone() });
                let font = egui::FontId::new(15.0, theme::bold());
                let fitted = crate::rtl::fit(ui, &title, &font, ui.available_width());
                let r = ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(fitted).family(theme::bold()).size(15.0))).truncate());
                if !cwd.is_empty() {
                    r.on_hover_text(&cwd);
                }
            });
        });
    });

    if cwd.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("This chat has no working folder yet. Pick one in the message box, then the files show here.").size(12.5).color(theme::muted()));
        return;
    }
    if !exists {
        ui.add_space(8.0);
        ui.label(RichText::new("This folder is not on this PC (moved, renamed or on a drive that is not connected):").size(12.5).color(theme::muted()));
        ui.add(egui::Label::new(RichText::new(&cwd).size(12.0).color(theme::DANGER)).wrap());
        if ui.button("Look again").clicked() {
            p.generation += 1;
            p.lists.clear();
        }
        return;
    }

    ui.horizontal(|ui| {
        ui.checkbox(&mut p.show_hidden, RichText::new("Show hidden").size(12.0))
            .on_hover_text("Also show .git, node_modules, target, bin, obj and other heavy or hidden folders");
        if !p.changed.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{} changed by the AI", p.changed.len())).size(11.5).color(theme::accent2()))
                    .on_hover_text("Files this chat wrote or edited are marked with a dot");
            });
        }
    });
    ui.add_space(4.0);

    // keyboard: only while one of the rows has focus
    let sel_id = p.selected.as_ref().map(|s| row_id(tab.local, s));
    let tree_focus = sel_id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
    if ui.input(|i| i.key_pressed(egui::Key::F5)) && (tree_focus || ui.rect_contains_pointer(ui.max_rect())) {
        refresh = true;
    }
    if refresh {
        p.generation += 1;
        p.lists.clear();
        p.texture = None;
        if let Some((path, _)) = p.preview.take() {
            p.selected = Some(path);
        }
    }
    if tree_focus {
        keys(ui, p, tab, actions);
    }

    // make sure the open folders (and the root) are read
    let mut want: Vec<PathBuf> = vec![root.clone()];
    want.extend(p.open.iter().cloned());
    for dir in want {
        if !p.lists.contains_key(&dir) {
            p.lists.insert(dir.clone(), Load::Loading);
            spawn_list(&ctx, &cell, p.generation, dir);
        }
    }
    // and the picked file's preview
    if let Some(sel) = p.selected.clone()
        && p.preview.as_ref().is_none_or(|(path, _)| *path != sel)
    {
        p.preview = Some((sel.clone(), Load::Loading));
        spawn_preview(&ctx, &cell, p.generation, sel);
    }

    // Tree, then the preview under it
    let has_preview = p.preview.is_some();
    let tree_h = if has_preview { (ui.available_height() * 0.5).max(120.0) } else { ui.available_height() };
    let mut rows = Vec::new();
    egui::ScrollArea::both()
        .id_salt(("files-tree", tab.local))
        .max_height(tree_h)
        .auto_shrink([false, !has_preview])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            tree(ui, p, tab, actions, &root, 0, &mut rows);
        });
    p.rows = rows;
    p.scroll_to_selected = false;

    if has_preview {
        ui.add_space(6.0);
        ui.separator();
        preview(ui, p, tab, actions);
    }
}

fn row_id(local: u64, path: &Path) -> egui::Id {
    egui::Id::new(("files-row", local, path))
}

/// Folder and file keys for the comparisons with the AI's tool calls.
fn norm(p: &str) -> String {
    p.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn key_of(p: &Path) -> String {
    norm(&p.to_string_lossy())
}

/// Work out which files the AI wrote or edited in this chat (Edit, Write, MultiEdit, NotebookEdit,
/// and local tools named like them) from its tool cards. A changed file also clears the cached
/// listing of its folder so new files appear without a manual refresh.
fn track_changes(p: &mut Panel, tab: &Tab, cwd: &str) {
    let finished = match tab.items.last() {
        Some(Item::Tool { result: Some(_), .. }) => 1,
        _ => 0,
    };
    let sig = (tab.items.len(), finished);
    if sig == p.changed_sig {
        return;
    }
    p.changed_sig = sig;
    let mut now = HashSet::new();
    for it in &tab.items {
        let Item::Tool { name, input, error: false, .. } = it else { continue };
        let n = name.to_lowercase();
        let writes = matches!(n.as_str(), "edit" | "write" | "multiedit" | "notebookedit" | "create_file" | "apply_patch")
            || ((n.contains("write") || n.contains("edit")) && !n.contains("todo"));
        if !writes {
            continue;
        }
        let raw = input.trim();
        let path = if raw.starts_with('{') {
            serde_json::from_str::<Value>(raw).ok().and_then(|v| ["file_path", "notebook_path", "path"].iter().find_map(|k| v.get(*k).and_then(Value::as_str).map(str::to_string)))
        } else {
            Some(raw.lines().next().unwrap_or_default().to_string())
        };
        let Some(path) = path.filter(|s| !s.is_empty() && !s.ends_with('\u{2026}')) else { continue };
        let full = if Path::new(&path).is_absolute() || cwd.is_empty() { PathBuf::from(&path) } else { Path::new(cwd).join(&path) };
        now.insert(key_of(&full));
    }
    let root_key = norm(cwd);
    let fresh: Vec<String> = now.difference(&p.changed).cloned().collect();
    if !fresh.is_empty() {
        // drop the listings of the folders that gained or changed files, and a stale preview
        p.lists.retain(|dir, _| {
            let k = key_of(dir);
            !fresh.iter().any(|f| Path::new(f).parent().is_some_and(|par| norm(&par.to_string_lossy()) == k))
        });
        if p.preview.as_ref().is_some_and(|(path, _)| fresh.contains(&key_of(path))) {
            let (path, _) = p.preview.take().unwrap();
            p.selected = Some(path);
            p.texture = None;
        }
    }
    let mut dirs = HashSet::new();
    for f in &now {
        let mut cur = Path::new(f).parent();
        while let Some(d) = cur {
            let k = norm(&d.to_string_lossy());
            if k.len() < root_key.len() || !dirs.insert(k.clone()) {
                break;
            }
            cur = d.parent();
        }
    }
    p.changed = now;
    p.changed_dirs = dirs;
}

fn spawn_list(ctx: &egui::Context, cell: &Shared, generation: u64, dir: PathBuf) {
    let (ctx, cell) = (ctx.clone(), cell.clone());
    std::thread::spawn(move || {
        let result = list(&dir);
        let mut p = cell.lock().unwrap_or_else(|e| e.into_inner());
        if p.generation == generation {
            p.lists.insert(dir, result);
        }
        drop(p);
        ctx.request_repaint();
    });
}

fn hidden_name(name: &str) -> bool {
    let l = name.to_lowercase();
    HEAVY.contains(&l.as_str()) || (l.starts_with('.') && !DOT_KEEP.contains(&l.as_str()))
}

fn list(dir: &Path) -> Load<Listing> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => return Load::Failed(read_error(&e)),
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let mut more = 0;
    for (n, e) in rd.enumerate() {
        if n >= MAX_SCAN {
            more += 1;
            continue;
        }
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        let ft = e.file_type().ok();
        // a link to a folder is listed as a folder; a broken link as a file
        let is_dir = ft.is_some_and(|t| t.is_dir()) || (ft.is_some_and(|t| t.is_symlink()) && e.path().is_dir());
        let size = if is_dir { 0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
        // only folders are left out (files are cheap and a .env or .gitignore is worth seeing)
        let hidden = is_dir && hidden_name(&name);
        let entry = Entry { path: e.path(), name, dir: is_dir, size, hidden };
        if is_dir { dirs.push(entry) } else { files.push(entry) }
    }
    let by_name = |a: &Entry, b: &Entry| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name));
    dirs.sort_by(by_name);
    files.sort_by(by_name);
    if dirs.len() > MAX_DIRS {
        more += dirs.len() - MAX_DIRS;
        dirs.truncate(MAX_DIRS);
    }
    if files.len() > MAX_FILES {
        more += files.len() - MAX_FILES;
        files.truncate(MAX_FILES);
    }
    dirs.extend(files);
    Load::Ready(Listing { entries: Arc::new(dirs), more })
}

fn read_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "No longer there".into(),
        std::io::ErrorKind::PermissionDenied => "Windows does not allow reading this".into(),
        _ => e.to_string(),
    }
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn spawn_preview(ctx: &egui::Context, cell: &Shared, generation: u64, path: PathBuf) {
    let (ctx, cell) = (ctx.clone(), cell.clone());
    std::thread::spawn(move || {
        let result = read_preview(&path);
        let mut p = cell.lock().unwrap_or_else(|e| e.into_inner());
        if p.generation == generation
            && let Some((at, slot)) = p.preview.as_mut()
            && *at == path
        {
            *slot = result;
        }
        drop(p);
        ctx.request_repaint();
    });
}

fn read_preview(path: &Path) -> Load<Preview> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return Load::Failed(read_error(&e)),
    };
    let modified = meta.modified().ok();
    if meta.is_dir() {
        let (mut dirs, mut files) = (0, 0);
        match std::fs::read_dir(path) {
            Ok(rd) => {
                for e in rd.take(MAX_SCAN).flatten() {
                    if e.file_type().is_ok_and(|t| t.is_dir()) { dirs += 1 } else { files += 1 }
                }
            }
            Err(e) => return Load::Failed(read_error(&e)),
        }
        return Load::Ready(Preview { size: 0, modified, body: Body::Folder { dirs, files } });
    }
    let size = meta.len();
    let s = path.to_string_lossy();
    let body = if crate::filecard::is_image(&s) {
        if size > IMAGE_BYTES {
            Body::Binary
        } else {
            match std::fs::read(path).map_err(|e| read_error(&e)).and_then(|b| image::load_from_memory(&b).map_err(|e| format!("Not a picture this can show ({e})"))) {
                Ok(im) => {
                    let size = [im.width() as usize, im.height() as usize];
                    let im = if im.width().max(im.height()) > 900 { im.thumbnail(900, 900) } else { im }.to_rgba8();
                    let ci = egui::ColorImage::from_rgba_unmultiplied([im.width() as usize, im.height() as usize], im.as_raw());
                    Body::Image { pending: Some(ci), size }
                }
                Err(e) => return Load::Failed(e),
            }
        }
    } else if crate::filecard::is_video(&s) || crate::filecard::is_audio(&s) {
        Body::Media
    } else if BINARY_EXT.contains(&ext_of(path).as_str()) {
        Body::Binary
    } else {
        use std::io::Read;
        let mut buf = Vec::with_capacity(TEXT_BYTES.min(size as usize));
        match std::fs::File::open(path).and_then(|f| f.take(TEXT_BYTES as u64).read_to_end(&mut buf)) {
            Ok(_) => {}
            Err(e) => return Load::Failed(read_error(&e)),
        }
        let head = &buf[..buf.len().min(8192)];
        let utf16 = head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]);
        if !utf16 && head.contains(&0) {
            Body::Binary
        } else {
            let mut cut = (size as usize) > buf.len();
            let mut text = if utf16 {
                let le = head.starts_with(&[0xFF, 0xFE]);
                let units: Vec<u16> = buf[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
                String::from_utf16_lossy(&units)
            } else {
                let b = buf.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&buf);
                String::from_utf8_lossy(b).into_owned()
            };
            if let Some((i, _)) = text.match_indices('\n').nth(TEXT_LINES) {
                text.truncate(i);
                cut = true;
            }
            let text = text.replace("\r\n", "\n").replace('\t', "    ");
            if matches!(ext_of(path).as_str(), "md" | "markdown" | "mdx") {
                Body::Markdown { blocks: Arc::new(md::parse(&text)), cut }
            } else {
                Body::Text { text: Arc::new(crate::rtl::code(&text)), cut }
            }
        }
    };
    Load::Ready(Preview { size, modified, body })
}

/// Draw one folder's entries (and the open folders inside it).
fn tree(ui: &mut egui::Ui, p: &mut Panel, tab: &mut Tab, actions: &mut Vec<Action>, dir: &Path, depth: usize, rows: &mut Vec<(PathBuf, bool, usize)>) {
    let indent = 8.0 + depth as f32 * 14.0;
    let (entries, more, skipped) = match p.lists.get(dir) {
        None | Some(Load::Loading) => {
            note_row(ui, indent + 18.0, "Reading\u{2026}", theme::muted());
            return;
        }
        Some(Load::Failed(e)) => {
            let e = e.clone();
            note_row(ui, indent + 18.0, &e, theme::DANGER);
            return;
        }
        Some(Load::Ready(l)) => {
            let skipped = if p.show_hidden { 0 } else { l.entries.iter().filter(|e| e.hidden).count() };
            if l.entries.is_empty() && l.more == 0 {
                note_row(ui, indent + 18.0, "Empty folder", theme::muted());
            }
            (l.entries.clone(), l.more, skipped)
        }
    };
    let show_hidden = p.show_hidden;
    for e in entries.iter().filter(|e| show_hidden || !e.hidden) {
        let open = e.dir && p.open.contains(&e.path);
        rows.push((e.path.clone(), e.dir, depth));
        row(ui, p, tab, actions, e, depth, indent, open);
        if e.dir && p.open.contains(&e.path) {
            tree(ui, p, tab, actions, &e.path, depth + 1, rows);
        }
    }
    // the counts go last, after the entries
    if more > 0 {
        note_row(ui, indent + 18.0, &format!("\u{2026} {more} more not shown (open the folder in Explorer)"), theme::muted());
    }
    if skipped > 0 && depth == 0 {
        let s = if skipped == 1 { "" } else { "s" };
        note_row(ui, indent + 18.0, &format!("{skipped} hidden or heavy folder{s} left out"), theme::muted());
    }
}

fn note_row(ui: &mut egui::Ui, indent: f32, text: &str, color: Color32) {
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.add(egui::Label::new(RichText::new(text).size(11.5).italics().color(color)).truncate());
    });
}

#[allow(clippy::too_many_arguments)]
fn row(ui: &mut egui::Ui, p: &mut Panel, tab: &mut Tab, actions: &mut Vec<Action>, e: &Entry, depth: usize, indent: f32, open: bool) {
    let id = row_id(tab.local, &e.path);
    let w = ui.available_width().max(160.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::hover());
    let resp = ui.interact(rect, id, egui::Sense::click());
    let selected = p.selected.as_ref() == Some(&e.path);
    if selected && p.scroll_to_selected {
        resp.scroll_to_me(None);
    }
    let key = key_of(&e.path);
    let changed = if e.dir { p.changed_dirs.contains(&key) } else { p.changed.contains(&key) };

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cr = CornerRadius::same(6);
        if selected {
            painter.rect_filled(rect, cr, theme::accent().gamma_multiply(0.22));
        } else if resp.hovered() {
            painter.rect_filled(rect, cr, theme::hover());
        }
        if resp.has_focus() {
            painter.rect_stroke(rect, cr, Stroke::new(1.0, theme::accent2()), egui::StrokeKind::Inside);
        }
        let mut x = rect.left() + indent;
        let cy = rect.center().y;
        if e.dir {
            let chevron = if open { "\u{E70D}" } else { "\u{E76C}" };
            painter.text(egui::pos2(x + 5.0, cy), egui::Align2::CENTER_CENTER, chevron, egui::FontId::new(9.0, theme::icons()), theme::muted());
        }
        x += 14.0;
        let (glyph, color) = glyph_for(e);
        painter.text(egui::pos2(x + 7.0, cy), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(13.0, theme::icons()), color);
        x += 20.0;
        let font = egui::FontId::proportional(13.0);
        let right_pad = if changed { 18.0 } else { 6.0 };
        let max_w = (rect.right() - x - right_pad).max(10.0);
        let shown = crate::rtl::fit(ui, &e.name, &font, max_w);
        let ink = if changed && !e.dir { theme::accent2() } else if e.hidden { theme::muted() } else { theme::text() };
        let mut job = egui::text::LayoutJob::simple_singleline(shown, font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(x, cy - galley.size().y / 2.0), galley, ink);
        if changed {
            ui.painter().circle_filled(egui::pos2(rect.right() - 9.0, cy), 3.5, theme::accent2());
        }
    }

    let mut tip = e.path.display().to_string();
    if !e.dir {
        tip.push_str(&format!("\n{}", size_text(e.size)));
    }
    if changed {
        tip.push_str(if e.dir { "\nHolds files the AI changed in this chat" } else { "\nChanged by the AI in this chat" });
    }
    let resp = resp.on_hover_text(tip);
    if resp.clicked() {
        p.selected = Some(e.path.clone());
        resp.request_focus();
        if e.dir && !resp.double_clicked() {
            toggle(p, &e.path);
        }
    }
    if resp.double_clicked() && !e.dir {
        open_outside(&e.path);
    }
    resp.context_menu(|ui| {
        actions_menu(ui, tab, actions, &e.path, e.dir);
    });
    let _ = depth;
}

fn glyph_for(e: &Entry) -> (&'static str, Color32) {
    if e.dir {
        return (ic::FOLDER, Color32::from_rgb(0xFF, 0xD5, 0x8A));
    }
    let s = e.name.as_str();
    if crate::filecard::is_image(s) {
        return ("\u{EB9F}", Color32::from_rgb(0x93, 0xC5, 0xFD));
    }
    if crate::filecard::is_video(s) || crate::filecard::is_audio(s) {
        return ("\u{E8B2}", Color32::from_rgb(0xFF, 0xB8, 0x6B));
    }
    let code = matches!(
        ext_of(Path::new(s)).as_str(),
        "cs" | "py" | "js" | "ts" | "tsx" | "jsx" | "gd" | "json" | "ps1" | "cmd" | "bat" | "md" | "txt" | "xaml" | "html" | "css" | "rs" | "toml" | "yml" | "yaml" | "c" | "cpp" | "h" | "hpp" | "java" | "kt" | "go" | "lua" | "sh" | "ini" | "cfg" | "xml" | "tscn" | "godot" | "sql" | "csproj" | "sln"
    );
    if code { (ic::FILE, Color32::from_rgb(0x8F, 0xD3, 0xFF)) } else { (ic::FILE, Color32::from_rgb(0xA3, 0xAA, 0xC6)) }
}

fn toggle(p: &mut Panel, dir: &Path) {
    if !p.open.remove(dir) {
        p.open.insert(dir.to_path_buf());
    }
}

fn open_outside(path: &Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

fn show_in_folder(path: &Path) {
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
}

fn attach(tab: &mut Tab, actions: &mut Vec<Action>, path: &Path) {
    let s = path.to_string_lossy().to_string();
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| s.clone());
    if tab.files.iter().any(|f| norm(f) == norm(&s)) {
        actions.push(Action::Toast(format!("{name} is already attached")));
    } else {
        tab.files.push(s);
        actions.push(Action::Toast(format!("Attached {name} to the message")));
    }
}

fn actions_menu(ui: &mut egui::Ui, tab: &mut Tab, actions: &mut Vec<Action>, path: &Path, dir: bool) {
    if ui.button(if dir { "Open in Explorer" } else { "Open" }).clicked() {
        open_outside(path);
        ui.close();
    }
    if ui.button("Show in folder").clicked() {
        show_in_folder(path);
        ui.close();
    }
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(path.display().to_string());
        actions.push(Action::Toast("Copied the path".into()));
        ui.close();
    }
    if !dir && ui.button("Attach to chat").clicked() {
        attach(tab, actions, path);
        ui.close();
    }
}

/// Arrow keys, Enter and Ctrl+C on the focused row.
fn keys(ui: &mut egui::Ui, p: &mut Panel, tab: &mut Tab, actions: &mut Vec<Action>) {
    let Some(sel) = p.selected.clone() else { return };
    let id = row_id(tab.local, &sel);
    // the arrows move within the tree instead of jumping to other widgets
    ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, horizontal_arrows: true, ..Default::default() }));
    let pressed = |ui: &mut egui::Ui, k: egui::Key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    let at = p.rows.iter().position(|(path, ..)| *path == sel);
    let is_dir = at.map(|i| p.rows[i].1).unwrap_or(false);
    let mut go: Option<PathBuf> = None;
    if pressed(ui, egui::Key::ArrowDown) {
        go = at.and_then(|i| p.rows.get(i + 1)).map(|r| r.0.clone());
    } else if pressed(ui, egui::Key::ArrowUp) {
        go = at.and_then(|i| i.checked_sub(1)).and_then(|i| p.rows.get(i)).map(|r| r.0.clone());
    } else if pressed(ui, egui::Key::Home) {
        go = p.rows.first().map(|r| r.0.clone());
    } else if pressed(ui, egui::Key::End) {
        go = p.rows.last().map(|r| r.0.clone());
    } else if pressed(ui, egui::Key::ArrowRight) {
        if is_dir {
            if p.open.contains(&sel) {
                // into the folder: its first entry, when it has been read
                go = at.and_then(|i| p.rows.get(i + 1)).filter(|r| r.0.parent() == Some(sel.as_path())).map(|r| r.0.clone());
            } else {
                p.open.insert(sel.clone());
            }
        }
    } else if pressed(ui, egui::Key::ArrowLeft) {
        if is_dir && p.open.contains(&sel) {
            p.open.remove(&sel);
        } else if let Some(parent) = sel.parent()
            && p.rows.iter().any(|(path, ..)| path.as_path() == parent)
        {
            go = Some(parent.to_path_buf());
        }
    } else if pressed(ui, egui::Key::Enter) {
        if is_dir { toggle(p, &sel) } else { open_outside(&sel) }
    } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::C)) {
        ui.ctx().copy_text(sel.display().to_string());
        actions.push(Action::Toast("Copied the path".into()));
    }
    if let Some(to) = go {
        ui.memory_mut(|m| m.request_focus(row_id(tab.local, &to)));
        p.selected = Some(to);
        p.scroll_to_selected = true;
    }
}

fn size_text(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{:.0} KB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

fn when_text(t: Option<std::time::SystemTime>) -> String {
    let Some(secs) = t.and_then(|t| t.elapsed().ok()).map(|d| d.as_secs()) else { return String::new() };
    match secs {
        0..=59 => "changed just now".into(),
        60..=3599 => format!("changed {} min ago", secs / 60),
        3600..=86_399 => format!("changed {} h ago", secs / 3600),
        _ => format!("changed {} days ago", secs / 86_400),
    }
}

fn preview(ui: &mut egui::Ui, p: &mut Panel, tab: &mut Tab, actions: &mut Vec<Action>) {
    let Some((path, _)) = p.preview.as_ref() else { return };
    let path = path.clone();
    let is_dir = matches!(p.preview.as_ref().map(|x| &x.1), Some(Load::Ready(Preview { body: Body::Folder { .. }, .. })));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
    let mut close = false;

    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(egui::Button::new(theme::icon(ic::CLOSE, 11.0)).frame(false)).on_hover_text("Close the preview").clicked() {
                close = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let font = egui::FontId::new(14.0, theme::bold());
                let fitted = crate::rtl::fit(ui, &name, &font, ui.available_width());
                ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(fitted).family(theme::bold()).size(14.0))).truncate()).on_hover_text(path.display().to_string());
            });
        });
    });
    if close {
        p.preview = None;
        p.selected = None;
        p.texture = None;
        return;
    }

    // facts line
    let mut facts = Vec::new();
    match p.preview.as_ref().map(|x| &x.1) {
        Some(Load::Ready(pv)) => {
            match &pv.body {
                Body::Folder { dirs, files } => facts.push(format!("Folder \u{b7} {dirs} folders, {files} files")),
                Body::Image { size, .. } => facts.push(format!("{} \u{b7} {}\u{d7}{}", size_text(pv.size), size[0], size[1])),
                _ => facts.push(size_text(pv.size)),
            }
            let w = when_text(pv.modified);
            if !w.is_empty() {
                facts.push(w);
            }
        }
        Some(Load::Loading) => facts.push("Reading\u{2026}".into()),
        _ => {}
    }
    if p.changed.contains(&key_of(&path)) {
        facts.push("changed by the AI".into());
    }
    if !facts.is_empty() {
        ui.label(RichText::new(facts.join(" \u{b7} ")).size(11.5).color(theme::muted()));
    }

    // actions
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let small = |t: &str| egui::Button::new(RichText::new(t).size(12.0));
        if ui.add(small(if is_dir { "Open in Explorer" } else { "Open" })).clicked() {
            open_outside(&path);
        }
        if ui.add(small("Show in folder")).clicked() {
            show_in_folder(&path);
        }
        if ui.add(small("Copy path")).clicked() {
            ui.ctx().copy_text(path.display().to_string());
            actions.push(Action::Toast("Copied the path".into()));
        }
        if !is_dir && ui.add(small("Attach to chat")).on_hover_text("Add this file to your next message").clicked() {
            attach(tab, actions, &path);
        }
    });
    ui.add_space(4.0);

    // body
    let ctx = ui.ctx().clone();
    let Some((_, load)) = p.preview.as_mut() else { return };
    match load {
        Load::Loading => {
            ui.label(RichText::new("Reading\u{2026}").color(theme::accent2()));
        }
        Load::Failed(e) => {
            ui.label(RichText::new(format!("Cannot preview: {e}")).size(12.5).color(theme::DANGER));
        }
        Load::Ready(pv) => match &mut pv.body {
            Body::Folder { .. } => {}
            Body::Binary => {
                ui.label(RichText::new("No preview for this kind of file. Open it with its program.").size(12.5).color(theme::muted()));
            }
            Body::Media => {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(420.0), 120.0), egui::Sense::click());
                let painter = ui.painter();
                painter.rect_filled(r, 12.0, Color32::from_rgb(0x0B, 0x0D, 0x11));
                let c = r.center();
                painter.circle_filled(c, 22.0, if resp.hovered() { theme::accent() } else { Color32::from_white_alpha(40) });
                painter.add(egui::Shape::convex_polygon(vec![c + egui::vec2(-7.0, -10.0), c + egui::vec2(11.0, 0.0), c + egui::vec2(-7.0, 10.0)], Color32::WHITE, Stroke::NONE));
                if resp.on_hover_text("Play").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    crate::viewer::open(&ctx, &path.to_string_lossy());
                }
            }
            Body::Image { pending, .. } => {
                if let Some(ci) = pending.take() {
                    p.texture = Some((path.clone(), ctx.load_texture(format!("files-preview-{}", path.display()), ci, egui::TextureOptions::LINEAR)));
                }
                if let Some((at, tex)) = p.texture.as_ref()
                    && *at == path
                {
                    let s = tex.resolution_vec2();
                    let k = (ui.available_width() / s.x.max(1.0)).min((ui.available_height() - 8.0).max(80.0) / s.y.max(1.0)).min(1.0);
                    let r = ui.add(egui::Image::new(tex).fit_to_exact_size(s * k).corner_radius(CornerRadius::same(10)).sense(egui::Sense::click()));
                    if r.on_hover_text("Open large").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        crate::viewer::open(&ctx, &path.to_string_lossy());
                    }
                }
            }
            Body::Markdown { blocks, cut } => {
                let (blocks, cut) = (blocks.clone(), *cut);
                egui::ScrollArea::vertical().id_salt(("files-md", tab.local)).auto_shrink([false, false]).show(ui, |ui| {
                    md::render(ui, &blocks);
                    if cut {
                        ui.label(RichText::new(format!("Showing the start of the file only ({}).", size_text(pv.size))).size(11.5).color(theme::muted()));
                    }
                });
            }
            Body::Text { text, cut } => {
                let (text, cut) = (text.clone(), *cut);
                if cut {
                    ui.label(RichText::new(format!("Showing the start of the file only ({}). Open it to see the rest.", size_text(pv.size))).size(11.5).color(theme::WARN));
                }
                egui::Frame::new().fill(theme::code_bg()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                    egui::ScrollArea::both().id_salt(("files-text", tab.local)).auto_shrink([false, false]).show(ui, |ui| {
                        let mut s: &str = text.as_str();
                        ui.add(egui::TextEdit::multiline(&mut s).font(theme::mono(12.0)).text_color(theme::code_ink()).frame(egui::Frame::NONE).desired_width(f32::INFINITY));
                    });
                });
            }
        },
    }
}
