//! Project learning (WPF MainWindow.Learning.cs): checked examples from this project folder, kept on
//! this PC, that similar prompts in a local chat can use. Opt in or pause (automatic learning for
//! every local chat, matching for this project), save the latest reply as it is or corrected,
//! undo the last save, forget them all, export a JSONL file for separate LoRA training.
//!
//! Everything goes through the engine's `POST /api/session/{id}/learning` with `{"op": …}`, sent
//! with the `X-Studio-Action: project-learning` header the engine asks for. The window belongs to
//! the chat it was opened from; its answers are kept under `learning:<session>` in `Studio::data`.

use crate::Studio;
use crate::chat::{Item, NoteKind};
use crate::net::{Msg, Tag};
use crate::theme;
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value, json};

const STATE: &str = "learning-ui";

fn open_id() -> egui::Id {
    egui::Id::new("learning-open")
}

/// Open Project learning for this chat (the title strip's button, /learn).
pub fn request(ctx: &egui::Context, local: u64) {
    ctx.data_mut(|d| d.insert_temp(open_id(), local));
}

fn reply_key(session: &str) -> String {
    format!("learning:{session}")
}

fn b(v: &Value, k: &str) -> Option<bool> {
    v.get(k).and_then(Value::as_bool)
}

fn st(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

impl Studio {
    /// Ask the engine for this chat's learning status and show the window.
    pub(crate) fn learning_open(&mut self, local: u64) {
        let Some(t) = self.tabs.iter_mut().find(|t| t.local == local) else { return };
        if !t.is_local() || t.id.is_empty() || t.dormant.is_some() {
            t.items.push(Item::Note { kind: NoteKind::Error, text: "Project learning: choose an active local chat (send a message in it first).".into() });
            return;
        }
        let (session, title) = (t.id.clone(), t.title.clone());
        self.data.remove(&reply_key(&session));
        self.data.insert(
            STATE.into(),
            json!({"open": true, "tab": local, "session": session, "title": title, "status": Value::Null, "busy": true,
                   "message": "", "error": false, "editor": false, "question": "", "answer": "", "confirm": ""}),
        );
        self.learn_post(&session, json!({"op": "status"}));
    }

    /// One learning request. The reply comes back as `Tag::Data("learning:<session>")`.
    fn learn_post(&self, session: &str, body: Value) {
        let (http, tx, ctx) = (self.net.http.clone(), self.net.tx.clone(), self.net.ctx.clone());
        let url = format!("{}/api/session/{session}/learning", self.net.base);
        let tag = Tag::Data(reply_key(session));
        self.net.rt.spawn(async move {
            let r = http.post(url).header("X-Studio-Action", "project-learning").json(&body).timeout(std::time::Duration::from_secs(60)).send().await;
            let result = match r {
                Ok(resp) => {
                    let ok = resp.status().is_success();
                    match resp.json::<Value>().await {
                        Ok(v) if ok && v.get("error").is_none() => Ok(v),
                        Ok(v) => Err(v.get("error").and_then(Value::as_str).unwrap_or("Project learning is not available here.").to_string()),
                        Err(e) => Err(if ok { e.to_string() } else { "Project learning is not available in this engine.".into() }),
                    }
                }
                Err(e) => Err(if e.is_connect() { "The engine is not running.".into() } else { e.to_string() }),
            };
            let _ = tx.send(Msg::Reply { tag, result });
            ctx.request_repaint();
        });
    }

    /// The Project learning window, when open (once a frame).
    pub(crate) fn learning(&mut self, ctx: &egui::Context) {
        if let Some(local) = ctx.data_mut(|d| d.remove_temp::<u64>(open_id())) {
            self.learning_open(local);
        }
        let Some(mut ui_state) = self.data.get(STATE).cloned() else { return };
        if b(&ui_state, "open") != Some(true) {
            return;
        }
        let session = st(&ui_state, "session");
        let local = ui_state["tab"].as_u64().unwrap_or(0);
        // the chat it belongs to is gone, or no longer the same session: close
        let alive = self.tabs.iter().find(|t| t.local == local).is_some_and(|t| t.id == session);
        if !alive {
            self.data.remove(STATE);
            return;
        }
        if let Some(v) = self.data.remove(&reply_key(&session)) {
            ui_state["busy"] = false.into();
            match v.get("error").and_then(Value::as_str) {
                Some(e) => {
                    ui_state["message"] = e.into();
                    ui_state["error"] = true.into();
                }
                None => {
                    // the editor starts from the latest finished reply
                    if ui_state["status"].is_null() || st(&ui_state["status"], "id") != st(&v, "id") {
                        ui_state["question"] = st(&v, "question").into();
                        ui_state["answer"] = st(&v, "answer").into();
                    }
                    ui_state["message"] = st(&v, "message").into();
                    ui_state["error"] = false.into();
                    ui_state["status"] = v;
                }
            }
        }
        let busy = b(&ui_state, "busy") == Some(true);
        let tab_busy = self.tabs.iter().find(|t| t.local == local).is_some_and(|t| t.busy);
        let status = ui_state["status"].clone();
        let mut open = true;
        let mut op: Option<Value> = None;
        let mut folder: Option<String> = None;
        let mut guide = false;
        let title = st(&ui_state, "title");
        let area = ctx.content_rect();
        egui::Window::new("Project learning   /   Local Qwen")
            .id(egui::Id::new("learning-window"))
            .collapsible(false)
            .resizable(true)
            .default_width(600.0_f32.min(area.width() - 48.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(RichText::new(format!("Chat: {title}")).size(12.0).color(theme::muted()));
                egui::ScrollArea::vertical().max_height((area.height() - 170.0).clamp(230.0, 635.0)).show(ui, |ui| {
                    if status.is_null() {
                        if busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new("Reading this project's examples\u{2026}").color(theme::muted()));
                            });
                        }
                        message(ui, &ui_state);
                        return;
                    }
                    ui.add_enabled_ui(!busy, |ui| {
                        body(ui, &status, &mut ui_state, tab_busy, &mut op, &mut folder, &mut guide);
                    });
                    if busy {
                        ui.spinner();
                    }
                });
            });
        if let Some(mut body) = op {
            let revision = status["revision"].clone();
            body["revision"] = revision;
            ui_state["busy"] = true.into();
            ui_state["message"] = "".into();
            self.learn_post(&session, body);
        }
        if let Some(f) = folder.filter(|f| !f.is_empty()) {
            if std::path::Path::new(&f).is_dir() {
                let _ = std::process::Command::new("explorer").arg(&f).spawn();
            } else {
                ui_state["message"] = "The folder is created with the first saved example.".into();
                ui_state["error"] = true.into();
            }
        }
        if guide {
            let path = self.root.as_ref().map(|r| r.join("tools").join("bin").join("training-guide.md"));
            match path.filter(|p| p.is_file()) {
                Some(p) => {
                    let _ = std::process::Command::new("notepad.exe").arg(p).spawn();
                }
                None => {
                    ui_state["message"] = "The training guide (tools\\bin\\training-guide.md) was not found.".into();
                    ui_state["error"] = true.into();
                }
            }
        }
        if open {
            self.data.insert(STATE.into(), ui_state);
        } else {
            self.data.remove(STATE);
        }
    }
}

fn message(ui: &mut egui::Ui, state: &Value) {
    let m = st(state, "message");
    if !m.is_empty() {
        let c = if b(state, "error") == Some(true) { theme::DANGER } else { theme::accent2() };
        ui.add(egui::Label::new(RichText::new(m).size(13.0).color(c)).wrap());
    }
}

fn line(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(theme::muted())).wrap());
    ui.add_space(4.0);
}

fn button(ui: &mut egui::Ui, glyph: &str, text: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(enabled, egui::Button::new(RichText::new(format!("{glyph}  {text}")).family(theme::icons()).size(13.0).color(Color32::from_rgb(0x91, 0xC7, 0xFC))))
}

fn body(ui: &mut egui::Ui, status: &Value, state: &mut Value, tab_busy: bool, op: &mut Option<Value>, folder: &mut Option<String>, guide: &mut bool) {
    let n = status["count"].as_u64().unwrap_or(0);
    let learned = status["automatic_count"].as_u64().unwrap_or(0);
    let enabled = b(status, "enabled").unwrap_or(true);
    let auto = b(status, "auto_enabled").unwrap_or(true);
    // every local chat
    ui.label(RichText::new(if auto { "Automatic learning is on for local chats" } else { "Automatic learning is paused for local chats" }).family(theme::bold()).size(17.0).color(if auto { theme::accent() } else { theme::muted() }));
    line(ui, "Studio stores checked fixes on this PC. General tips can help other projects. Fresh chats start without earlier messages or project files. Qwen\u{2019}s weights stay unchanged.");
    if button(ui, if auto { "\u{E769}" } else { "\u{E768}" }, if auto { "Pause automatic learning" } else { "Resume automatic learning" }, true)
        .on_hover_text("Controls automatic saving across all local chats. You can still add examples manually.")
        .clicked()
    {
        *op = Some(json!({"op": if auto { "auto_off" } else { "auto_on" }}));
    }
    ui.separator();
    // this project
    ui.label(RichText::new(if enabled { "This project   \u{b7}   Matching on" } else { "This project   \u{b7}   Matching paused" }).family(theme::bold()).size(15.5).color(theme::accent2()));
    if b(status, "project_paused") == Some(true) {
        line(ui, "Automatic saving is paused for this project, even when it\u{2019}s on for other chats.");
    }
    line(ui, &format!("{n} saved example{}   \u{b7}   {learned} learned automatically   \u{b7}   Revision {}", if n == 1 { "" } else { "s" }, status["revision"].as_i64().unwrap_or(0)));
    let last = st(status, "last");
    if n > 0 && !last.trim().is_empty() {
        line(ui, &format!("Last saved   {last}"));
    }
    let confirm = st(state, "confirm");
    ui.horizontal_wrapped(|ui| {
        if button(ui, if enabled { "\u{E769}" } else { "\u{E768}" }, if enabled { "Pause matching" } else { "Resume matching" }, true)
            .on_hover_text("Pausing matching also stops new automatic saves for this project.")
            .clicked()
        {
            *op = Some(json!({"op": if enabled { "off" } else { "on" }}));
        }
        if button(ui, "\u{E7A7}", "Undo last save", n > 0).clicked() {
            state["confirm"] = "undo".into();
        }
        if button(ui, "\u{E74D}", "Forget all", n > 0).on_hover_text("Remove every saved example of this project").clicked() {
            state["confirm"] = "forget".into();
        }
    });
    if confirm == "undo" || confirm == "forget" {
        let ask = if confirm == "undo" {
            "Remove the last saved example from this project? Exported files stay unchanged."
        } else {
            "Remove every saved example of this project? This cannot be undone. Exported files stay unchanged."
        };
        ui.add(egui::Label::new(RichText::new(ask).size(13.0).color(theme::WARN)).wrap());
        ui.horizontal(|ui| {
            if ui.button(if confirm == "undo" { "Yes, undo" } else { "Yes, forget all" }).clicked() {
                *op = Some(if confirm == "undo" { json!({"op": "undo"}) } else { json!({"op": "forget", "confirm": "forget"}) });
                state["confirm"] = "".into();
            }
            if ui.button("No").clicked() {
                state["confirm"] = "".into();
            }
        });
    }
    message(ui, state);
    ui.add_space(4.0);
    // the latest finished reply of this chat
    let id = st(status, "id");
    let attached = b(status, "attached") == Some(true);
    if id.is_empty() {
        line(ui, "You can also add an example manually after a local reply. Sensitive or unusually long messages are skipped.");
    } else {
        let editor = b(state, "editor") == Some(true);
        ui.horizontal_wrapped(|ui| {
            if button(ui, "\u{E73E}", "Save the latest reply", !attached && !tab_busy)
                .on_hover_text("Keep the latest question and reply of this chat as they are")
                .on_disabled_hover_text(if attached { "Rewrite the question so it makes sense without its attachment (Add an example manually)." } else { "Wait for the chat to finish." })
                .clicked()
            {
                *op = Some(json!({"op": "approve", "id": id}));
            }
            if button(ui, if editor { "\u{E70E}" } else { "\u{E70D}" }, if editor { "Hide editor" } else { "Add an example manually" }, true)
                .on_hover_text("Edit the latest question and reply for this project.")
                .clicked()
            {
                state["editor"] = (!editor).into();
            }
        });
        if editor {
            line(ui, "Review the latest reply and remove private details before saving. Only text is stored.");
            if attached {
                ui.label(RichText::new("Rewrite the question so it makes sense without its attachment.").size(13.0).color(theme::accent()));
            }
            let mut q = st(state, "question");
            let mut a = st(state, "answer");
            ui.label(RichText::new("Question").family(theme::bold()).size(14.0));
            ui.add(egui::TextEdit::multiline(&mut q).char_limit(4800).desired_rows(3).desired_width(f32::INFINITY));
            ui.label(RichText::new("Preferred answer").family(theme::bold()).size(14.0));
            ui.add(egui::TextEdit::multiline(&mut a).char_limit(12000).desired_rows(6).desired_width(f32::INFINITY));
            if ui.add_enabled(!tab_busy && !q.trim().is_empty() && !a.trim().is_empty(), egui::Button::new(RichText::new(format!("{}  Save example", theme::ic::SAVE)).family(theme::icons()).size(13.0)).fill(theme::accent().gamma_multiply(0.35)))
                .on_disabled_hover_text("Write a question and an answer (and wait for the chat to finish).")
                .clicked()
            {
                *op = Some(json!({"op": "correct", "id": id, "question": q, "answer": a}));
            }
            state["question"] = q.into();
            state["answer"] = a.into();
        }
    }
    ui.separator();
    line(ui, "Export saves a local JSONL file for separate LoRA training. Review it for private details before sharing.");
    ui.horizontal_wrapped(|ui| {
        if button(ui, theme::ic::DOWNLOAD, "Export JSONL", n > 0).clicked() {
            *op = Some(json!({"op": "export"}));
        }
        if button(ui, theme::ic::FOLDER, "Open folder", true).clicked() {
            *folder = Some(st(status, "path"));
        }
        if button(ui, "\u{E82D}", "Training guide", true).clicked() {
            *guide = true;
        }
    });
}
