//! "Create media": one form for new images, music and video, for edits of a chosen picture, and
//! for "Edit & rerun" of a finished job (its saved settings). Ported from `MainWindow.CreateMedia.cs`.
//! Nothing is queued until Generate; a submission is never retried (a lost answer can still mean an
//! accepted job).
use crate::page_media::{Fail, hue, later_toast, pill, refresh_soon};
use crate::theme::{self, ic};
use crate::Studio;
use eframe::egui::{self, Align, Layout, RichText};
use parking_lot::Mutex;
use serde_json::{Value, json};

const AQUA: u32 = 0x73F5D3;
const PINK: u32 = 0xFFADD4;
const LILAC: u32 = 0xC3AEFF;
const BLUE: u32 = 0x83D7FF;
const DEFAULT_NOTE: &str = "Uses this PC\u{2019}s GPU. Qwen may pause during generation. Each run saves a new file.";

struct Form {
    serial: u64,
    /// opened from a job's saved settings
    draft: bool,
    kind: &'static str,
    source: String,
    model: &'static str,
    initial_model: &'static str,
    style: String,
    from_tool: bool,
    prompt: String,
    clip: String,
    song: String,
    change: String,
    lyrics: String,
    /// None: the default note; Some((text, error))
    message: Option<(String, bool)>,
    submitting: bool,
    sid: String,
    chat: String,
    focus: bool,
}

static FORM: Mutex<Option<Form>> = parking_lot::const_mutex(None);
static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// True while the form is open (Esc should close it, not the page).
pub(crate) fn create_open() -> bool {
    FORM.lock().is_some()
}

fn kind_of(s: &str) -> &'static str {
    match s {
        "music" => "music",
        "video" => "video",
        _ => "image",
    }
}

fn model_of(s: &str) -> &'static str {
    match s {
        "flux" => "flux",
        "illustrious" => "illustrious",
        _ => "animagine",
    }
}

fn file_name(p: &str) -> String {
    std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn field(ui: &mut egui::Ui, text: &mut String, limit: usize, height: f32, hint: &str) -> egui::Response {
    let edit = if height > 44.0 {
        egui::TextEdit::multiline(text).desired_rows(((height - 12.0) / 19.0) as usize)
    } else {
        egui::TextEdit::singleline(text)
    };
    ui.add(edit.char_limit(limit).hint_text(hint).desired_width(ui.available_width()).margin(egui::vec2(10.0, 7.0)))
}

fn number(ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).family(theme::bold()));
        ui.add_space(8.0);
        ui.add(egui::TextEdit::singleline(text).char_limit(3).desired_width(65.0).margin(egui::vec2(10.0, 6.0)));
        ui.add_space(6.0);
        ui.label(RichText::new(hint).size(12.5).color(theme::muted()));
    });
}

impl Studio {
    /// Open the form: a new image, video or music job, an edit of `source`, or a job's saved settings.
    pub(crate) fn open_create_media(&mut self, kind: &str, source: Option<String>, draft: Option<&Value>) {
        if !self.media_local() {
            self.toast("Local media: Select a local chat to run an image, music or video model on this PC.", true);
            return;
        }
        let d = |k: &str| draft.and_then(|d| d.get(k)).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).filter(|s| s != "null");
        let kind = kind_of(&d("kind").unwrap_or_else(|| kind.to_string()));
        let model = model_of(&d("model").unwrap_or_default());
        let strength = d("denoise").and_then(|s| s.parse::<f64>().ok()).filter(|x| (0.1..=0.95).contains(x)).map(|x| (x * 100.0).round() as i64).unwrap_or(45);
        let chat = self.tabs.get(self.current).filter(|t| t.model().starts_with("local:")).map(|t| t.title.clone());
        *FORM.lock() = Some(Form {
            serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            draft: draft.is_some(),
            kind,
            source: source.or_else(|| d("image")).unwrap_or_default(),
            model,
            initial_model: model,
            style: if kind == "image" { d("style").unwrap_or_default() } else { String::new() },
            from_tool: d("from_tool").is_some_and(|s| s.eq_ignore_ascii_case("true")),
            prompt: d("prompt").unwrap_or_default(),
            clip: if kind == "video" { d("seconds").unwrap_or_else(|| "3".into()) } else { "3".into() },
            song: if kind == "music" { d("seconds").unwrap_or_else(|| "30".into()) } else { "30".into() },
            change: strength.to_string(),
            lyrics: d("lyrics").unwrap_or_default(),
            message: None,
            submitting: false,
            sid: self.media_sid(),
            chat: chat.unwrap_or_else(|| "Your default local model".into()),
            focus: true,
        });
    }

    pub(crate) fn create_media_dialog(&mut self, ctx: &egui::Context) {
        let mut guard = FORM.lock();
        let Some(f) = guard.as_mut() else { return };
        let mut close = false;
        let mut submit = false;
        let screen = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::unique("create-media")).show(ctx, |ui| {
            ui.set_width((screen.width() - 56.0).clamp(320.0, 586.0) - 24.0);
            ui.label(RichText::new(if f.draft { "Edit and generate a new version" } else { "Create media" }).size(18.0).family(theme::bold()));
            ui.add_space(8.0);
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)) {
                submit = true;
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) && !f.submitting {
                close = true;
            }
            let has_image = !f.source.trim().is_empty();
            if f.kind == "image" && has_image && f.model == "flux" {
                f.model = "animagine";
            }
            ui.add_enabled_ui(!f.submitting, |ui| {
                // ------------------------------------------------- Image / Music / Video
                ui.columns(3, |c| {
                    for (i, (key, glyph, color, text)) in
                        [("image", "\u{E91B}", PINK, "Image"), ("music", "\u{E8D6}", LILAC, "Music"), ("video", "\u{E714}", BLUE, "Video")].into_iter().enumerate()
                    {
                        c[i].vertical_centered_justified(|ui| {
                            if pill(ui, glyph, crate::fx::rgb(color), text, f.kind == key).clicked() {
                                f.kind = key;
                                f.message = None;
                            }
                        });
                    }
                });
                let has_image = !f.source.trim().is_empty();
                let max_h = (screen.height() - 304.0).clamp(150.0, 510.0);
                egui::ScrollArea::vertical().id_salt("create-media-form").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    let title = match f.kind {
                        "video" if has_image => "Animate a still  \u{00B7}  Wan 2.2",
                        "video" => "Text to video  \u{00B7}  Wan 2.2",
                        "music" => "ACE Music Flash",
                        _ if has_image => "Edit a picture",
                        _ => "Choose an image model  \u{00B7}  1024 \u{00D7} 1024",
                    };
                    ui.add_space(8.0);
                    ui.label(RichText::new(title).size(17.0).family(theme::bold()));
                    if f.kind == "image" {
                        ui.horizontal_wrapped(|ui| {
                            for (id, name, color) in [("animagine", "Animagine XL", PINK), ("illustrious", "Illustrious XL", LILAC), ("flux", "Flux Schnell", BLUE)] {
                                if id == "flux" && has_image {
                                    continue;
                                }
                                if pill(ui, "", crate::fx::rgb(color), name, f.model == id).clicked() {
                                    f.model = model_of(id);
                                    f.message = None;
                                }
                            }
                        });
                        if f.model == f.initial_model && !f.style.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("Style   \u{00B7}   {}", f.style.replace('-', " "))).color(crate::fx::rgb(PINK)));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill(ui, ic::CLOSE, hue("#FF9CA9"), "Clear style", false).clicked() {
                                        f.style.clear();
                                        f.message = None;
                                    }
                                });
                            });
                        }
                    }
                    if f.from_tool {
                        ui.add_space(6.0);
                        ui.label(RichText::new("The new version uses a fresh seed and Studio\u{2019}s default output settings. Custom sizes and formats may change.").size(12.5).color(theme::muted()));
                    }
                    let question = match f.kind {
                        "video" => "Describe the scene, movement and camera",
                        "music" => "Describe the genre, mood, tempo and instruments",
                        _ if has_image => "Describe how the new picture should look",
                        _ => "Describe your picture",
                    };
                    ui.add_space(11.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(question).family(theme::bold()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} / 4,000", thousands(f.prompt.chars().count()))).size(12.0).color(theme::muted()));
                        });
                    });
                    let prompt = field(ui, &mut f.prompt, 4000, 96.0, "");
                    if f.focus {
                        prompt.request_focus();
                        f.focus = false;
                    }
                    if f.kind != "music" {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if pill(ui, ic::ATTACH, crate::fx::rgb(BLUE), "Choose image", false).clicked()
                                && let Some(p) = rfd::FileDialog::new().set_title("Choose the starting image").add_filter("Pictures", &["png", "jpg", "jpeg", "webp"]).pick_file()
                            {
                                f.source = p.to_string_lossy().to_string();
                                f.message = None;
                            }
                            let has_image = !f.source.trim().is_empty();
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if has_image && pill(ui, ic::CLOSE, hue("#FF8D9C"), "Remove", false).clicked() {
                                    f.source.clear();
                                    f.message = None;
                                }
                                let (text, tip) = if has_image {
                                    (file_name(&f.source), f.source.clone())
                                } else if f.kind == "video" {
                                    ("Optional first frame".to_string(), "Local PNG, JPG or WebP up to 32 MB".to_string())
                                } else {
                                    ("Optional original to edit".to_string(), "Local PNG, JPG or WebP up to 32 MB".to_string())
                                };
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(theme::muted())).truncate()).on_hover_text(tip);
                                });
                            });
                        });
                    }
                    let has_image = !f.source.trim().is_empty();
                    if f.kind == "image" && has_image {
                        number(ui, "Change", &mut f.change, "10\u{2013}95%   \u{00B7}   Lower values preserve more of the original.");
                    }
                    if f.kind == "video" {
                        number(ui, "Duration", &mut f.clip, "1\u{2013}5 seconds");
                    }
                    if f.kind == "music" {
                        number(ui, "Duration", &mut f.song, "5\u{2013}600 seconds");
                        ui.add_space(11.0);
                        ui.label(RichText::new("Lyrics (optional)").family(theme::bold()));
                        field(ui, &mut f.lyrics, 8000, 96.0, "Leave blank for an instrumental track.");
                    }
                });
            });
            // ------------------------------------------------- message and buttons
            ui.add_space(12.0);
            let (text, color) = match &f.message {
                None => (DEFAULT_NOTE.to_string(), theme::muted()),
                Some((t, true)) => (t.clone(), hue("#FF9CA9")),
                Some((t, false)) => (t.clone(), crate::fx::rgb(AQUA)),
            };
            let shown: String = if text.chars().count() > 320 { text.chars().take(317).collect::<String>() + "\u{2026}" } else { text.clone() };
            egui::ScrollArea::vertical().id_salt("create-media-msg").max_height(84.0).show(ui, |ui| {
                ui.label(RichText::new(shown).size(12.5).color(color)).on_hover_text(text);
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let go = ui.add_enabled_ui(!f.submitting, |ui| pill(ui, ic::PLAY, crate::fx::rgb(AQUA), "Generate", true)).inner;
                    if go.on_hover_text("Queue a new version (Ctrl+Enter)").clicked() {
                        submit = true;
                    }
                    if ui.add_enabled_ui(!f.submitting, |ui| pill(ui, ic::CLOSE, crate::fx::rgb(BLUE), "Cancel", false)).inner.clicked() {
                        close = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&f.chat).size(12.5).color(theme::muted())).truncate());
                    });
                });
            });
        });
        let _ = modal;
        if close {
            *guard = None;
            return;
        }
        if !submit || f.submitting {
            return;
        }
        // ----------------------------------------------------- validate, then queue once
        let err = |f: &mut Form, t: &str| f.message = Some((t.to_string(), true));
        if !self.media_local() {
            return err(f, "Return to the original local chat to generate media.");
        }
        let prompt = f.prompt.trim().to_string();
        if prompt.is_empty() || f.prompt.chars().count() > 4000 {
            return err(f, "Enter a description of 1\u{2013}4,000 characters.");
        }
        if f.kind == "music" && f.lyrics.chars().count() > 8000 {
            return err(f, "Limit the lyrics to 8,000 characters.");
        }
        let image = if f.kind == "music" { String::new() } else { f.source.trim().to_string() };
        if !image.is_empty() {
            let p = std::path::Path::new(&image);
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !p.is_absolute() || image.as_bytes().get(1) != Some(&b':') || !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                return err(f, "Choose a local JPG, PNG or WebP file up to 32 MB.");
            }
        }
        let mut seconds = 0i64;
        if f.kind != "image" {
            let text = if f.kind == "video" { &f.clip } else { &f.song };
            let (low, high) = if f.kind == "video" { (1, 5) } else { (5, 600) };
            match text.trim().parse::<i64>() {
                Ok(s) if (low..=high).contains(&s) => seconds = s,
                _ => return err(f, if f.kind == "video" { "Enter 1\u{2013}5 whole seconds." } else { "Enter 5\u{2013}600 whole seconds." }),
            }
        }
        let mut value = 45i64;
        if f.kind == "image" && !image.is_empty() {
            match f.change.trim().parse::<i64>() {
                Ok(v) if (10..=95).contains(&v) => value = v,
                _ => return err(f, "Enter a whole percentage from 10 to 95."),
            }
        }
        let body = json!({
            "kind": f.kind,
            "prompt": prompt,
            "image": image,
            "sid": f.sid,
            "seconds": seconds,
            "model": if f.kind == "image" { f.model } else { "" },
            "lyrics": if f.kind == "music" { f.lyrics.trim() } else { "" },
            "style": if f.kind == "image" && f.model == f.initial_model { f.style.as_str() } else { "" },
            "denoise": value as f64 / 100.0,
        });
        f.submitting = true;
        f.message = Some(("Adding to the local queue\u{2026}".into(), false));
        let serial = f.serial;
        drop(guard);
        self.media_call("/api/media/create", Some(body), 120, move |r: Result<Value, Fail>| {
            let mut guard = FORM.lock();
            let mine = guard.as_ref().is_some_and(|f| f.serial == serial);
            let id = r.as_ref().ok().and_then(|v| v["id"].as_i64()).unwrap_or(0);
            let failure = match r {
                Ok(_) if id >= 1 => None,
                Ok(_) => Some("Studio did not return a job ID. Check the dashboard before trying again.".to_string()),
                Err(Fail { net: true, .. }) => Some("The queue could not confirm the job. Check the dashboard before trying again.".to_string()),
                Err(Fail { msg, .. }) => Some(msg),
            };
            match failure {
                None => {
                    if mine {
                        *guard = None;
                    }
                    drop(guard);
                    later_toast("Added to the local media queue.", false);
                    refresh_soon();
                }
                Some(text) => {
                    if let Some(f) = guard.as_mut().filter(|_| mine) {
                        f.submitting = false;
                        f.message = Some((text, true));
                    } else {
                        drop(guard);
                        later_toast(text, true);
                    }
                }
            }
        });
    }
}
