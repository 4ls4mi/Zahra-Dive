//! The Media page: image, video and music jobs, the models that make them, and memory.
//! Ported from `MainWindow.Media.cs`. The state comes from the engine's `/api/media/state` (2.5 s
//! while a job runs, 12 s when the queue is idle: that call samples the graphics card). The
//! "Create media" form lives in `media_create.rs`, "Trim a copy" in `media_trim.rs`.
use crate::theme::{self, ic};
use crate::ui::{card, sv};
use crate::{Page, Studio, fx};
use eframe::egui::{self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Stroke};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// A colour from "#RRGGBB" (the engine sends its hues that way).
pub(crate) fn hue(s: &str) -> Color32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).map(fx::rgb).unwrap_or(fx::rgb(0xB5BFFF))
}

/// An icon and a caption on a soft pill in one colour (the WPF PillBtn).
pub(crate) fn pill(ui: &mut egui::Ui, glyph: &str, color: Color32, text: &str, on: bool) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    let fmt = |font: FontId, c: Color32| egui::TextFormat { font_id: font, color: c, valign: Align::Center, ..Default::default() };
    if !glyph.is_empty() {
        job.append(glyph, 0.0, fmt(FontId::new(13.0, theme::icons()), color));
    }
    let family = if on { theme::bold() } else { FontFamily::Proportional };
    job.append(text, if glyph.is_empty() { 0.0 } else { 7.0 }, fmt(FontId::new(13.0, family), if on { color } else { theme::text() }));
    ui.add(
        egui::Button::new(job)
            .fill(color.gamma_multiply(if on { 0.22 } else { 0.08 }))
            .stroke(Stroke::new(1.0, color.gamma_multiply(if on { 0.8 } else { 0.4 }))),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "1.5" / "2" / "0.125": up to `places` decimals, no trailing zeros.
pub(crate) fn trim_num(x: f64, places: usize) -> String {
    let s = format!("{x:.places$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// A failed engine call: what it said, and whether the request itself was lost on the way.
pub(crate) struct Fail {
    pub msg: String,
    pub net: bool,
}

/// What the page keeps between frames (and what the background requests write back).
#[derive(Default)]
struct Shared {
    state: Value,
    loaded: bool,
    error: String,
    reading: bool,
    next: Option<Instant>,
    last_frame: u64,
    /// buttons with a request in flight ("stop:12", "test:Pictures", "rerun:4")
    busy: HashSet<String>,
    /// toasts from background work, shown on the next frame
    toasts: Vec<(String, bool)>,
    /// a job's saved settings, to open in the form ("Edit & rerun")
    draft: Option<Value>,
}

static SHARED: LazyLock<Mutex<Shared>> = LazyLock::new(Default::default);

/// Show a toast from background work (on the next frame of the Media page).
pub(crate) fn later_toast(text: impl Into<String>, error: bool) {
    SHARED.lock().toasts.push((text.into(), error));
}

/// Read the queue again as soon as possible (after a job was added or stopped).
pub(crate) fn refresh_soon() {
    SHARED.lock().next = None;
}

/// True while "Create media" or "Trim a copy" is open. The page bar's Esc (Back to chat) should
/// leave it alone then, so Esc closes the dialog instead: `&& !crate::page_media::dialog_open()`.
#[allow(dead_code)]
pub(crate) fn dialog_open() -> bool {
    crate::media_create::create_open() || crate::media_trim::trim_open()
}

/// A small picture of a finished image, decoded off the UI thread, one at a time.
enum Thumb {
    Loading,
    Decoded(egui::ColorImage),
    Ready(egui::TextureHandle),
    Failed,
}
static THUMBS: LazyLock<Mutex<HashMap<String, Thumb>>> = LazyLock::new(Default::default);

const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

fn ext(path: &str) -> String {
    std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub(crate) fn is_picture(path: &str) -> bool {
    PICTURES.contains(&ext(path).as_str())
}

fn thumb(ctx: &egui::Context, path: &str) -> Option<egui::TextureHandle> {
    let mut all = THUMBS.lock();
    match all.get(path) {
        Some(Thumb::Ready(t)) => return Some(t.clone()),
        Some(Thumb::Decoded(_)) => {
            if let Some(Thumb::Decoded(img)) = all.remove(path) {
                let t = ctx.load_texture(format!("media-thumb-{path}"), img, egui::TextureOptions::LINEAR);
                all.insert(path.to_string(), Thumb::Ready(t.clone()));
                return Some(t);
            }
            return None;
        }
        Some(_) => return None,
        None => {}
    }
    if all.values().any(|t| matches!(t, Thumb::Loading)) {
        return None;
    }
    all.insert(path.to_string(), Thumb::Loading);
    let (p, ctx) = (path.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let img = image::open(&p).ok().map(|im| {
            let im = im.thumbnail(336, 336).to_rgba8();
            egui::ColorImage::from_rgba_unmultiplied([im.width() as usize, im.height() as usize], im.as_raw())
        });
        THUMBS.lock().insert(p, img.map(Thumb::Decoded).unwrap_or(Thumb::Failed));
        ctx.request_repaint();
    });
    None
}

/// What a click on the page asks for, done after drawing.
enum Do {
    Stop(i64),
    Test(String),
    Open(String),
    Create(&'static str, Option<String>),
    Trim(String),
    PickTrim,
    SaveAs(String),
    Attach(String),
    Folder(String),
    Rerun(i64),
    Dashboard,
    CloudSettings,
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(20.0);
    ui.label(RichText::new(title).size(17.0).family(theme::bold()));
    ui.add_space(8.0);
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(13.5).color(theme::muted()));
}

impl Studio {
    /// The chat in front runs on this PC (or, with no chat open, the default model does).
    pub(crate) fn media_local(&self) -> bool {
        let model = self.tabs.get(self.current).map(|t| t.model()).filter(|m| !m.is_empty());
        let model = model.unwrap_or_else(|| self.settings()["model"].as_str().unwrap_or_default().to_string());
        model.starts_with("local:")
    }

    /// The engine id of the chat in front when it is a local chat, else "" (the default model).
    pub(crate) fn media_sid(&self) -> String {
        self.tabs.get(self.current).filter(|t| t.model().starts_with("local:")).map(|t| t.id.clone()).unwrap_or_default()
    }

    /// A GET (no body) or POST to the engine on the background runtime; `done` runs there.
    pub(crate) fn media_call(&self, path: &str, body: Option<Value>, timeout: u64, done: impl FnOnce(Result<Value, Fail>) + Send + 'static) {
        let (http, url, ctx) = (self.net.http.clone(), format!("{}{path}", self.net.base), self.net.ctx.clone());
        self.net.rt.spawn(async move {
            let req = match body {
                Some(b) => http.post(url).json(&b),
                None => http.get(url),
            };
            let result = match req.timeout(Duration::from_secs(timeout)).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    match resp.json::<Value>().await {
                        Ok(v) => match v.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                            Some(e) => Err(Fail { msg: e.to_string(), net: false }),
                            None if status.is_success() => Ok(v),
                            None => Err(Fail { msg: format!("The engine answered {status}."), net: false }),
                        },
                        Err(e) => Err(Fail { msg: e.to_string(), net: true }),
                    }
                }
                Err(e) => Err(Fail { msg: if e.is_connect() { "The engine is not running.".into() } else { e.to_string() }, net: true }),
            };
            done(result);
            ctx.request_repaint();
        });
    }

    fn media_refresh(&self) {
        SHARED.lock().reading = true;
        self.media_call("/api/media/state", None, 30, |r| {
            let mut s = SHARED.lock();
            s.reading = false;
            match r {
                Ok(v) => {
                    let live = v["jobs"].as_array().is_some_and(|j| j.iter().any(|x| matches!(sv(x, "state"), "running" | "queued")));
                    s.state = v;
                    s.loaded = true;
                    s.error.clear();
                    s.next = Some(Instant::now() + Duration::from_millis(if live { 2500 } else { 12000 }));
                }
                Err(f) => {
                    s.error = f.msg;
                    s.next = Some(Instant::now() + Duration::from_secs(12));
                }
            }
        });
    }

    pub(crate) fn media_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let local = self.media_local();
        // ----------------------------------------------------------- polling, toasts from background work
        let (toasts, draft) = {
            let mut s = SHARED.lock();
            let frame = ctx.cumulative_frame_nr();
            if s.last_frame + 1 < frame {
                s.next = None; // the page was just opened: read at once
            }
            s.last_frame = frame;
            (std::mem::take(&mut s.toasts), s.draft.take())
        };
        for (t, e) in toasts {
            self.toast(t, e);
        }
        if let Some(d) = draft {
            self.open_create_media("image", None, Some(&d));
        }
        let minimized = ui.input(|i| i.viewport().minimized.unwrap_or(false));
        if local && self.engine_ok && !minimized {
            let (reading, next) = {
                let s = SHARED.lock();
                (s.reading, s.next)
            };
            match next {
                Some(t) if t > Instant::now() => ctx.request_repaint_after(t - Instant::now()),
                _ if !reading => self.media_refresh(),
                _ => {}
            }
        }

        let mut todo: Vec<Do> = Vec::new();
        egui::ScrollArea::vertical().id_salt("media-page").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            egui::Frame::new().inner_margin(Margin::symmetric(28, 0)).show(ui, |ui| {
                ui.set_max_width(1200.0);
                ui.horizontal(|ui| {
                    ui.label(theme::icon("\u{E8B9}", 22.0).color(theme::accent()));
                    ui.label(RichText::new("Media").family(theme::bold()).size(24.0));
                });
                ui.label(RichText::new("Images, video, audio and 3D assets").size(12.5).color(theme::muted()));
                if !local {
                    cloud_view(ui, &mut todo);
                    return;
                }
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    if pill(ui, "\u{E91B}", hue("#FFA7D0"), "Image", false).clicked() {
                        todo.push(Do::Create("image", None));
                    }
                    if pill(ui, "\u{E714}", hue("#93D6FF"), "Video", false).clicked() {
                        todo.push(Do::Create("video", None));
                    }
                    if pill(ui, "\u{E8D6}", hue("#C3AFFF"), "Music", false).clicked() {
                        todo.push(Do::Create("music", None));
                    }
                    if pill(ui, "\u{E78A}", hue("#78EACC"), "Trim a clip", false).on_hover_text("Cut a part of a video or sound into a new file").clicked() {
                        todo.push(Do::PickTrim);
                    }
                    if pill(ui, ic::DASH, hue("#76EBD3"), "Dashboard", false).clicked() {
                        todo.push(Do::Dashboard);
                    }
                });
                let (st, loaded, error, busy) = {
                    let s = SHARED.lock();
                    (s.state.clone(), s.loaded, s.error.clone(), s.busy.clone())
                };
                self.media_body(ui, &st, loaded, &error, &busy, &mut todo);
                ui.add_space(24.0);
            });
        });
        self.create_media_dialog(&ctx);
        self.trim_dialog(&ctx);
        for d in todo {
            self.media_do(&ctx, d);
        }
    }

    fn media_body(&self, ui: &mut egui::Ui, st: &Value, loaded: bool, error: &str, busy: &HashSet<String>, todo: &mut Vec<Do>) {
        let models = st["models"].as_array().cloned().unwrap_or_default();
        let kinds: HashMap<String, (String, Color32)> =
            models.iter().map(|m| (sv(m, "kind").to_string(), (sv(m, "glyph").to_string(), hue(sv(m, "hue"))))).collect();
        let look = |k: &str| kinds.get(k).cloned().unwrap_or(("\u{E8B9}".into(), hue("#B5BFFF")));

        // ----------------------------------------------------------- memory
        if loaded {
            ui.add_space(10.0);
            let mem = &st["memory"];
            let paused = mem["qwen_paused"].as_bool() == Some(true);
            ui.columns(2, |cols| {
                meter(&mut cols[0], "\u{E950}", hue("#79E6CC"), "Graphics memory", &mem["gpu"],
                    if paused { "Local chat model paused for media generation".into() } else { "Estimated GPU allocation by process".into() });
                let free = mem["ram"]["free"].as_f64();
                meter(&mut cols[1], "\u{E964}", hue("#B5BFFF"), "System memory", &mem["ram"],
                    free.map(|f| format!("{f:.1} GB available")).unwrap_or_else(|| "Memory data unavailable".into()));
            });
        }

        // ----------------------------------------------------------- job queue
        section(ui, "Job queue");
        let jobs = st["jobs"].as_array().cloned().unwrap_or_default();
        if !error.is_empty() {
            ui.label(RichText::new(format!("Could not refresh jobs. {error}")).size(13.5).color(theme::DANGER));
        } else if !loaded {
            note(ui, if self.engine_ok { "Checking local jobs\u{2026}" } else { "The engine is not running." });
        } else {
            let is_live = |x: &Value| matches!(sv(x, "state"), "running" | "queued");
            let live: Vec<&Value> = jobs.iter().filter(|x| is_live(x)).rev().collect();
            let past = jobs.iter().filter(|x| !is_live(x)).take(6usize.saturating_sub(live.len()));
            let visible: Vec<&Value> = live.iter().copied().chain(past).collect();
            if visible.is_empty() {
                note(ui, "The queue is empty. Start a media task in chat or test a model below.");
            }
            for x in visible {
                let (g, h) = look(sv(x, "kind"));
                job_row(ui, x, &g, h, busy, todo);
            }
        }

        // ----------------------------------------------------------- models
        section(ui, "Local models");
        if models.is_empty() {
            note(ui, if loaded { "No media models are known to the engine." } else { "\u{2026}" });
        }
        let cols = ((ui.available_width() / 288.0) as usize).clamp(1, 8);
        for row in models.chunks(cols) {
            ui.columns(cols, |c| {
                for (i, m) in row.iter().enumerate() {
                    model_card(&mut c[i], m, busy, todo);
                }
            });
            ui.add_space(4.0);
        }

        // ----------------------------------------------------------- recent files
        section(ui, "Recent files");
        let results: Vec<(String, String)> = jobs
            .iter()
            .filter(|x| sv(x, "state") == "done")
            .flat_map(|x| {
                let kind = sv(x, "kind").to_string();
                x["files"].as_array().cloned().unwrap_or_default().into_iter().map(move |f| (f.as_str().unwrap_or_default().to_string(), kind.clone()))
            })
            .filter(|(f, _)| !f.trim().is_empty())
            .take(12)
            .collect();
        if results.is_empty() {
            note(ui, "Completed files will appear here.");
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
            for (file, kind) in &results {
                let (g, h) = look(kind);
                result_tile(ui, &g, h, file, !self.tabs.is_empty(), todo);
            }
        });
    }

    fn media_do(&mut self, ctx: &egui::Context, d: Do) {
        match d {
            Do::Open(p) => crate::viewer::open(ctx, &p),
            Do::Create(kind, source) => self.open_create_media(kind, source, None),
            Do::Trim(p) => self.open_trim(&p),
            Do::PickTrim => {
                let exts = ["mp4", "m4v", "mov", "m4a", "mkv", "webm", "avi", "wmv", "wma", "ogg", "opus", "wav", "aac", "flac", "mp3"];
                if let Some(p) = rfd::FileDialog::new().set_title("Choose a clip to trim").add_filter("Video and audio", &exts).pick_file() {
                    self.open_trim(&p.to_string_lossy());
                }
            }
            Do::Dashboard => self.page = Page::Dashboard,
            Do::CloudSettings => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("settings-search"), "cloud".to_string()));
                self.page = Page::Settings;
            }
            Do::Folder(p) => {
                let mut cmd = std::process::Command::new("explorer.exe");
                cmd.arg(format!("/select,{p}"));
                let _ = cmd.spawn();
            }
            Do::SaveAs(p) => {
                let name = std::path::Path::new(&p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if let Some(to) = rfd::FileDialog::new().set_file_name(&name).save_file() {
                    match std::fs::copy(&p, &to) {
                        Ok(_) => self.toast(format!("Saved to {}", to.display()), false),
                        Err(e) => self.toast(format!("Could not save the copy: {e}"), true),
                    }
                }
            }
            Do::Attach(p) => {
                if let Some(t) = self.tabs.get_mut(self.current) {
                    if !t.files.contains(&p) {
                        t.files.push(p);
                    }
                    self.toast("Attached to the chat.", false);
                }
            }
            Do::Stop(id) => {
                let key = format!("stop:{id}");
                SHARED.lock().busy.insert(key.clone());
                self.media_call("/api/media/stop", Some(json!({"id": id})), 30, move |r| {
                    let mut s = SHARED.lock();
                    s.busy.remove(&key);
                    if let Err(f) = r {
                        s.toasts.push((format!("Media job: {}", f.msg), true));
                    }
                    s.next = None;
                });
            }
            Do::Test(kind) => {
                let key = format!("test:{kind}");
                SHARED.lock().busy.insert(key.clone());
                let body = json!({"kind": kind, "sid": self.media_sid()});
                let ctx = ctx.clone();
                self.media_call("/api/media/test", Some(body), 120, move |r| {
                    let mut s = SHARED.lock();
                    s.busy.remove(&key);
                    match r {
                        Ok(v) if v["ok"].as_bool() == Some(true) => {
                            // the worker needs a moment to pick it up
                            s.next = Some(Instant::now() + Duration::from_millis(550));
                            ctx.request_repaint_after(Duration::from_millis(560));
                        }
                        Ok(_) => s.toasts.push(("Model test: Could not start the test.".into(), true)),
                        Err(f) => s.toasts.push((format!("Model test: {}", f.msg), true)),
                    }
                });
            }
            Do::Rerun(id) => {
                let key = format!("rerun:{id}");
                SHARED.lock().busy.insert(key.clone());
                self.media_call(&format!("/api/media/job/{id}"), None, 30, move |r| {
                    let mut s = SHARED.lock();
                    s.busy.remove(&key);
                    match r {
                        Ok(v) if v["draft"].is_object() => s.draft = Some(v["draft"].clone()),
                        Ok(_) => s.toasts.push(("Job settings: These settings are no longer available.".into(), true)),
                        Err(f) => s.toasts.push((format!("Job settings: {}", f.msg), true)),
                    }
                });
            }
        }
    }
}

fn cloud_view(ui: &mut egui::Ui, todo: &mut Vec<Do>) {
    let mint = hue("#79E6CC");
    ui.add_space(32.0);
    ui.horizontal(|ui| {
        ui.label(theme::icon(ic::CLOUD, 14.0).color(mint));
        ui.label(RichText::new("CLOUD WORKSPACE").size(12.5).family(theme::bold()).color(mint));
    });
    ui.add_space(14.0);
    ui.label(RichText::new("Create media in your cloud chat").size(28.0).family(theme::bold()));
    ui.add_space(10.0);
    ui.label(RichText::new("Connect a remote host, then ask for images, audio or video in chat. The host runs the tools installed there.").size(16.0));
    ui.add_space(24.0);
    let r = egui::Frame::new().inner_margin(Margin { left: 14, right: 0, top: 1, bottom: 1 }).show(ui, |ui| {
        ui.label(RichText::new("Cloud chats cannot start local media jobs. Select a local model to view the queue on this PC.").size(13.5).color(theme::muted()));
    });
    let rect = r.response.rect;
    ui.painter().line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(2.0, hue("#B5BFFF")));
    ui.add_space(24.0);
    if pill(ui, ic::SETTINGS, hue("#B5BFFF"), "Cloud settings", false).clicked() {
        todo.push(Do::CloudSettings);
    }
}

/// A memory card: a split bar, a legend and a note.
fn meter(ui: &mut egui::Ui, glyph: &str, color: Color32, title: &str, node: &Value, note: String) {
    let total = node["total"].as_f64().unwrap_or(0.0);
    let parts: Vec<(String, f64, Color32)> = node["parts"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    let h = sv(x, "hue");
                    (sv(x, "name").to_string(), x["gb"].as_f64().unwrap_or(0.0), hue(if h == "#5B6478" { "#99A5BD" } else { h }))
                })
                .collect()
        })
        .unwrap_or_default();
    card(theme::raised()).stroke(Stroke::new(1.0, theme::hair(22))).corner_radius(CornerRadius::same(15)).inner_margin(Margin::symmetric(18, 16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::icon(glyph, 16.0).color(color));
            let head = if total > 0.0 && !parts.is_empty() { format!("{title}  \u{00B7}  {} GB", trim_num(total, 1)) } else { title.to_string() };
            ui.label(RichText::new(head).size(15.0).family(theme::bold()));
        });
        ui.add_space(10.0);
        let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(bar, CornerRadius::same(4), theme::hair(30));
        let used: f64 = parts.iter().filter(|x| x.1 > 0.0).map(|x| x.1).sum();
        let scale = total.max(used).max(0.0001);
        let mut x = bar.left();
        for (i, (name, gb, c)) in parts.iter().filter(|x| x.1 > 0.0).enumerate() {
            let w = (*gb / scale) as f32 * bar.width();
            let seg = egui::Rect::from_min_size(egui::pos2(x, bar.top()), egui::vec2(w, bar.height()));
            p.rect_filled(seg, CornerRadius::ZERO, *c);
            ui.interact(seg, ui.scope_id().with(("meter", title, i)), egui::Sense::hover()).on_hover_text(format!("{name}  \u{00B7}  {gb:.1} GB"));
            x += w;
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for (name, gb, c) in parts.iter().filter(|x| x.1 > 0.0) {
                theme::dot(ui, *c);
                ui.label(RichText::new(format!("{name}  {gb:.1} GB")).size(13.0));
                ui.add_space(8.0);
            }
        });
        ui.add_space(4.0);
        ui.label(RichText::new(if parts.is_empty() { "Memory data unavailable".to_string() } else { note }).size(13.0).color(theme::muted()));
    });
}

fn job_row(ui: &mut egui::Ui, x: &Value, glyph: &str, color: Color32, busy: &HashSet<String>, todo: &mut Vec<Do>) {
    let n = |k: &str, d: i64| x[k].as_i64().unwrap_or(d);
    let (mx, v, steps, step, id) = (n("max", 0), n("value", 0), n("steps", 1), n("step", 0), n("id", 0));
    let progress = if mx > 0 { (((step - 1).max(0) as f64 + v as f64 / mx as f64) / steps.max(1) as f64).clamp(0.0, 1.0) } else { 0.0 };
    let state = sv(x, "state");
    let error = x["error"].as_str().filter(|e| !e.is_empty());
    let stage = error.unwrap_or(sv(x, "stage"));
    let file = x["files"].as_array().and_then(|f| f.first()).and_then(Value::as_str).filter(|f| !f.is_empty());
    let pct = if state == "running" && progress > 0.0 { format!("{:.0}%", progress * 100.0) } else { String::new() };
    let detail = [sv(x, "model"), stage, &pct].iter().filter(|s| !s.trim().is_empty()).copied().collect::<Vec<_>>().join("  \u{00B7}  ");
    let live = matches!(state, "running" | "queued");
    egui::Frame::new().inner_margin(Margin::symmetric(4, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::icon(glyph, 19.0).color(color));
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let stopping = busy.contains(&format!("stop:{id}"));
                match state {
                    "running" | "queued" => {
                        let (g, c, t) = if state == "running" { (ic::STOP, hue("#FF8E9F"), "Stop") } else { (ic::CLOSE, hue("#CDD4F1"), "Remove") };
                        if ui.add_enabled_ui(id > 0 && !stopping, |ui| pill(ui, g, c, t, false)).inner.clicked() {
                            todo.push(Do::Stop(id));
                        }
                    }
                    _ => {
                        if let Some(f) = file
                            && state == "done"
                            && pill(ui, ic::PLAY, color, "Open", false).clicked()
                        {
                            todo.push(Do::Open(f.to_string()));
                        }
                        if x["has_draft"].as_bool() == Some(true) && id > 0 {
                            let wait = busy.contains(&format!("rerun:{id}"));
                            if ui.add_enabled_ui(!wait, |ui| pill(ui, "\u{E70F}", hue("#FFD18F"), "Edit & rerun", false)).inner.clicked() {
                                todo.push(Do::Rerun(id));
                            }
                        }
                    }
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add(egui::Label::new(RichText::new(sv(x, "title")).size(14.5).family(theme::bold())).truncate());
                    let c = if state == "error" { theme::DANGER } else { theme::muted() };
                    ui.add(egui::Label::new(RichText::new(&detail).size(13.0).color(c)).truncate()).on_hover_text(&detail);
                    if live {
                        let (track, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), egui::Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(track, CornerRadius::same(3), theme::hair(30));
                        if progress > 0.0 {
                            let done = egui::Rect::from_min_size(track.min, egui::vec2(track.width() * progress as f32, track.height()));
                            p.add(fx::gradient_rect(ui.ctx(), done, 3.0, egui::vec2(1.0, 0.0), hue("#AFAFFF"), hue("#79E6CC")));
                        }
                    }
                });
            });
        });
    });
    let r = ui.min_rect();
    ui.painter().line_segment([egui::pos2(r.left(), ui.cursor().top()), egui::pos2(r.right(), ui.cursor().top())], Stroke::new(1.0, theme::hair(22)));
}

fn model_card(ui: &mut egui::Ui, m: &Value, busy: &HashSet<String>, todo: &mut Vec<Do>) {
    let state = sv(m, "state");
    let color = hue(sv(m, "hue"));
    let (chip, chip_hue) = match state {
        "loaded" => ("Loaded", hue("#79E6CC")),
        "missing" => ("Missing", hue("#FFD091")),
        _ => ("Ready", hue("#C7CDFE")),
    };
    let edge = if state == "loaded" { hue("#79E6CC").gamma_multiply(0.7) } else { theme::hair(22) };
    card(theme::raised()).stroke(Stroke::new(1.0, edge)).corner_radius(CornerRadius::same(15)).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::icon(sv(m, "glyph"), 16.0).color(color));
            ui.label(RichText::new(sv(m, "kind")).size(15.0).family(theme::bold()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(chip).size(12.5).family(theme::bold()).color(chip_hue));
            });
        });
        ui.add_space(6.0);
        ui.label(RichText::new(sv(m, "name")).size(13.5));
        ui.label(RichText::new(sv(m, "use")).size(13.0).color(theme::muted()));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{:.1} GB on disk", m["gb"].as_f64().unwrap_or(0.0))).size(13.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if state == "missing" {
                    let missing = m["missing"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                    let tip = if missing.is_empty() { "Install this model through the layers setup.".to_string() } else { format!("Install this model through the layers setup.\nMissing: {missing}") };
                    ui.add_enabled_ui(false, |ui| pill(ui, ic::DOWNLOAD, hue("#FFD091"), "Install", false)).response.on_disabled_hover_text(tip);
                } else {
                    let kind = sv(m, "kind").to_string();
                    let wait = busy.contains(&format!("test:{kind}"));
                    if ui.add_enabled_ui(!wait, |ui| pill(ui, ic::PLAY, color, "Test", false)).inner.on_hover_text("Make a short sample with this model").clicked() {
                        todo.push(Do::Test(kind));
                    }
                }
            });
        });
    });
}

fn result_tile(ui: &mut egui::Ui, glyph: &str, color: Color32, path: &str, chat_open: bool, todo: &mut Vec<Do>) {
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
    let picture = is_picture(path);
    let trimmable = crate::media_trim::can_trim(path);
    ui.allocate_ui_with_layout(egui::vec2(168.0, 124.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(168.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(168.0, 96.0), egui::Sense::click());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(10), theme::float());
        match picture.then(|| thumb(ui.ctx(), path)).flatten() {
            Some(tex) => {
                // fill the tile, cropping the longer side (UniformToFill)
                let [w, h] = tex.resolution();
                let (img, tile) = (w as f32 / h.max(1) as f32, rect.width() / rect.height());
                let uv = if img > tile {
                    let k = tile / img;
                    egui::Rect::from_min_max(egui::pos2((1.0 - k) / 2.0, 0.0), egui::pos2((1.0 + k) / 2.0, 1.0))
                } else {
                    let k = img / tile;
                    egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - k) / 2.0), egui::pos2(1.0, (1.0 + k) / 2.0))
                };
                egui::Image::new(&tex).uv(uv).corner_radius(10).paint_at(ui, rect);
            }
            None => {
                p.text(rect.center(), egui::Align2::CENTER_CENTER, glyph, FontId::new(26.0, theme::icons()), color);
            }
        }
        if resp.hovered() {
            ui.painter().rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, color.gamma_multiply(0.8)), egui::StrokeKind::Inside);
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Open (right-click for more)");
        if resp.clicked() {
            todo.push(Do::Open(path.to_string()));
        }
        resp.context_menu(|ui| {
            let mut item = |ui: &mut egui::Ui, text: &str, d: Do| {
                if ui.button(text).clicked() {
                    todo.push(d);
                    ui.close();
                }
            };
            item(ui, "Open", Do::Open(path.to_string()));
            if picture {
                item(ui, "Edit image", Do::Create("image", Some(path.to_string())));
                item(ui, "Animate", Do::Create("video", Some(path.to_string())));
            }
            if trimmable {
                item(ui, "Trim", Do::Trim(path.to_string()));
            }
            item(ui, "Save as\u{2026}", Do::SaveAs(path.to_string()));
            if ui.button("Copy path").clicked() {
                ui.ctx().copy_text(path.to_string());
                ui.close();
            }
            item(ui, "Show in folder", Do::Folder(path.to_string()));
            if chat_open {
                item(ui, "Attach to the chat", Do::Attach(path.to_string()));
            }
        });
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(&name).size(13.0)).truncate()).on_hover_text(path);
    });
}
