//! The Settings sections the WPF app had that the first Rust pages lacked (`MainWindow.Studio.cs`
//! sections, `MainWindow.Cloud.cs`): where cloud chats run, browser and web, AI behaviour,
//! voice, folders and the full list of shortcuts. Plus the search box that filters the sections.

use crate::theme;
use crate::ui::card;
use crate::{Action, Studio};
use eframe::egui::{self, RichText};
use serde_json::{Map, Value, json};

fn save(actions: &mut Vec<Action>, key: &str, v: Value) {
    let mut f = Map::new();
    f.insert(key.into(), v);
    actions.push(Action::SaveSettings(f));
}

fn title(ui: &mut egui::Ui, t: &str, about: &str) {
    ui.set_width(ui.available_width());
    ui.label(RichText::new(t).family(theme::bold()).size(16.0));
    ui.label(RichText::new(about).color(theme::muted()).size(12.5));
    ui.add_space(6.0);
}

/// Whether a section matches the settings search (every word must appear in its words).
pub fn matches(query: &str, words: &str) -> bool {
    let w = words.to_lowercase();
    query.split_whitespace().all(|q| w.contains(&q.to_lowercase()))
}

pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Enter", "Send (while a local task runs: it joins the task without stopping it)"),
    ("Ctrl+Enter", "Send now: while a task runs, end the current reply and start with this message (also the Send now button)"),
    ("Shift+Enter", "New line"),
    ("Esc", "Stop the task, or leave a page"),
    ("Ctrl+N", "New chat"),
    ("Ctrl+W", "Close the chat"),
    ("Ctrl+S", "Save the chat as .md"),
    ("Ctrl+Shift+C", "Copy the whole chat"),
    ("Ctrl+O", "Attach files"),
    ("Ctrl+V", "Paste files or a picture"),
    ("Ctrl+L", "Go to the message box"),
    ("Ctrl+M", "Dictate"),
    ("Ctrl+B", "Narrow sidebar"),
    ("Ctrl+Shift+P", "Command palette"),
    ("Ctrl+Shift+D", "Dashboard"),
    ("Ctrl+Shift+K", "Unload the local model"),
    ("Tab", "Accept the suggestion, or finish a / command"),
    ("/", "Commands: /model, /effort, /side, /status, /theme…"),
];

impl Studio {
    /// Where cloud chats run: chat only, this PC (tools here), or a remote workspace over SSH.
    pub(crate) fn settings_workspace(&mut self, ui: &mut egui::Ui) {
        let st = self.settings().clone();
        let id = egui::Id::new("ws-draft");
        let mut d: Value = ui.ctx().data(|m| m.get_temp::<Value>(id)).unwrap_or_else(|| {
            json!({
                "cloud_target": st["cloud_target"].as_str().unwrap_or("chat"),
                "remote_host": st["remote_host"].as_str().unwrap_or_default(),
                "remote_port": st["remote_port"].as_i64().unwrap_or(22),
                "remote_workspace": st["remote_workspace"].as_str().unwrap_or_default(),
            })
        });
        card(theme::panel()).show(ui, |ui| {
            title(ui, "Cloud workspace", "Where Claude and ChatGPT chats run their tools. Local models always work on this PC.");
            let mut target = d["cloud_target"].as_str().unwrap_or("chat").to_string();
            for (v, name, about) in [
                ("chat", "Chat only", "Talk, read attachments and answer. No commands or files on this PC."),
                ("pc", "This PC", "The AI can read and change files and run commands here, as local chats do."),
                ("ssh", "Remote workspace (SSH)", "Tools run on another computer you reach over SSH."),
            ] {
                ui.radio_value(&mut target, v.to_string(), RichText::new(name).strong());
                ui.label(RichText::new(about).size(12.0).color(theme::muted()));
            }
            d["cloud_target"] = target.clone().into();
            if target == "ssh" {
                egui::Grid::new("ssh").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    for (k, label, hint) in [("remote_host", "Host", "user@server"), ("remote_workspace", "Folder", "/home/me/project")] {
                        ui.label(label);
                        let mut s = d[k].as_str().unwrap_or_default().to_string();
                        if ui.add(egui::TextEdit::singleline(&mut s).hint_text(hint).desired_width(280.0)).changed() {
                            d[k] = s.into();
                        }
                        ui.end_row();
                    }
                    ui.label("Port");
                    let mut port = d["remote_port"].as_i64().unwrap_or(22) as i32;
                    if ui.add(egui::DragValue::new(&mut port).range(1..=65535)).changed() {
                        d["remote_port"] = port.into();
                    }
                    ui.end_row();
                });
            }
            ui.add_space(6.0);
            let saved = |k: &str, def: &str| st[k].as_str().unwrap_or(def).to_string();
            let now = |k: &str| d[k].as_str().unwrap_or_default().to_string();
            let changed = now("cloud_target") != saved("cloud_target", "chat")
                || (target == "ssh" && (now("remote_host") != saved("remote_host", "") || now("remote_workspace") != saved("remote_workspace", "") || d["remote_port"].as_i64().unwrap_or(22) != st["remote_port"].as_i64().unwrap_or(22)));
            ui.horizontal(|ui| {
                if ui.add_enabled(changed, egui::Button::new("Save workspace")).on_hover_text("Chats that used This PC restart when it is turned off").clicked() {
                    if let Some(m) = d.as_object() {
                        self.actions.push(Action::CloudConfigure(m.clone()));
                    }
                }
                if changed {
                    ui.label(RichText::new("not saved yet").size(12.0).color(theme::WARN));
                }
            });
        });
        ui.ctx().data_mut(|m| m.insert_temp(id, d));
    }

    /// Browser and web, AI behaviour, folders.
    pub(crate) fn settings_behaviour(&mut self, ui: &mut egui::Ui) {
        let st = self.settings().clone();
        let modes = self.state["modes"].as_array().cloned().unwrap_or_default();
        card(theme::panel()).show(ui, |ui| {
            title(ui, "AI behaviour, browser and folders", "How new chats work by default.");
            egui::Grid::new("behaviour").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                if !modes.is_empty() {
                    ui.label("Permissions");
                    let now = st["mode"].as_str().unwrap_or_default().to_string();
                    let shown = modes.iter().find(|m| m["id"].as_str() == Some(now.as_str())).and_then(|m| m["label"].as_str()).unwrap_or(now.as_str()).to_string();
                    egui::ComboBox::from_id_salt("def-mode").selected_text(shown).show_ui(ui, |ui| {
                        for m in &modes {
                            let (mid, label) = (m["id"].as_str().unwrap_or_default(), m["label"].as_str().unwrap_or_default());
                            if ui.selectable_label(mid == now, label).clicked() && mid != now {
                                save(&mut self.actions, "mode", mid.into());
                            }
                        }
                    });
                    ui.end_row();
                }
                ui.label("Claude in Chrome");
                let mut chrome = st["chrome"].as_bool().unwrap_or(false);
                if ui.checkbox(&mut chrome, "Let Claude chats use your Chrome through its extension").changed() {
                    save(&mut self.actions, "chrome", chrome.into());
                }
                ui.end_row();
                ui.label("Side questions");
                let mut side = st["parallel_side_questions"].as_bool().unwrap_or(true);
                if ui.checkbox(&mut side, "Answer side questions while the main task keeps running").changed() {
                    save(&mut self.actions, "parallel_side_questions", side.into());
                }
                ui.end_row();
                ui.label("Test browser");
                let mut hidden = st["ai_browser_headless"].as_bool().unwrap_or(true);
                if ui.checkbox(&mut hidden, "Screenshots, clips and tests run hidden (headless, no window)")
                    .on_hover_text("The AI's own checks never open a browser on your screen. Asking it to show you a page still opens one, centred. Applies to chats started or resumed after the change.")
                    .changed()
                {
                    save(&mut self.actions, "ai_browser_headless", hidden.into());
                }
                ui.end_row();
                ui.label("Concise replies");
                let mut brief = st["concise_replies"].as_bool().unwrap_or(true);
                if ui.checkbox(&mut brief, "Local models think in short notes and answer briefly (faster replies)")
                    .on_hover_text("Fewer words means a shorter wait. Work, tests and checks are never skipped, and the model still writes in full when you ask for detail or the task needs full code. Applies to chats started or resumed after the change.")
                    .changed()
                {
                    save(&mut self.actions, "concise_replies", brief.into());
                }
                ui.end_row();
                ui.label("Working folder");
                let cwd = st["cwd"].as_str().unwrap_or_default().to_string();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if cwd.is_empty() { "(your home folder)" } else { cwd.as_str() }).color(theme::muted()));
                    if ui.button("Choose\u{2026}").clicked()
                        && let Some(dir) = rfd::FileDialog::new().set_title("Folder new chats start in").pick_folder()
                    {
                        save(&mut self.actions, "cwd", dir.display().to_string().into());
                    }
                });
                ui.end_row();
            });
        });
    }

    /// Voice: the recogniser and microphone, the dictation languages and model, and the Whisper
    /// Python the old engine used.
    pub(crate) fn settings_voice(&mut self, ui: &mut egui::Ui) {
        let st = self.settings().clone();
        card(theme::panel()).show(ui, |ui| {
            title(ui, "Voice", "Dictation in the message box (Ctrl+M or the mic). The mic's \u{25BE} menu changes the same things.");
            egui::Grid::new("voice").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                self.settings_voice_input(ui);
                ui.label("Languages");
                let langs = st["dictation_langs"].as_str().unwrap_or("ar,en").to_string();
                ui.horizontal(|ui| {
                    for (v, name) in [("ar,en", "Arabic and English"), ("ar", "Arabic"), ("en", "English"), ("auto", "Any")] {
                        if ui.selectable_label(langs == v, name).clicked() && langs != v {
                            save(&mut self.actions, "dictation_langs", v.into());
                        }
                    }
                });
                ui.end_row();
                ui.label("Speech model");
                let model = st["dictation_model"].as_str().unwrap_or_default().to_string();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if model.is_empty() { "large-v3-turbo (the usual)" } else { model.as_str() }).color(theme::muted()));
                    if ui.button("Choose a model folder\u{2026}").clicked() {
                        self.actions.push(Action::PickSpeechModel);
                    }
                    if !model.is_empty() && ui.button("Use the usual").clicked() {
                        save(&mut self.actions, "dictation_model", "".into());
                    }
                });
                ui.end_row();
                ui.label("Whisper Python");
                let mut py = st["whisper_python"].as_str().unwrap_or_default().to_string();
                let r = ui.add(egui::TextEdit::singleline(&mut py).hint_text("found automatically").desired_width(320.0));
                if r.lost_focus() && py != st["whisper_python"].as_str().unwrap_or_default() {
                    save(&mut self.actions, "whisper_python", py.into());
                }
                ui.end_row();
            });
        });
    }

    pub(crate) fn settings_shortcuts(&mut self, ui: &mut egui::Ui) {
        card(theme::panel()).show(ui, |ui| {
            title(ui, "Keyboard shortcuts", "");
            egui::Grid::new("keys").num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
                for (k, what) in SHORTCUTS {
                    ui.label(RichText::new(*k).font(theme::mono(12.5)).color(theme::accent()));
                    ui.label(*what);
                    ui.end_row();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn search_needs_every_word() {
        assert!(super::matches("voice arabic", "Voice dictation languages arabic english mic"));
        assert!(!super::matches("voice chrome", "Voice dictation languages"));
        assert!(super::matches("", "anything"));
    }
}
