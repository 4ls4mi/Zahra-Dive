//! Voice input choices the WPF app had (`VoiceOptions` in `MainWindow.xaml.cs`): which recogniser
//! dictates (local Whisper, Microsoft speech online, Windows voice typing), which microphone
//! Whisper records, and the live level meter. The mic button and Settings > Voice both use these.

use crate::theme;
use crate::voice;
use crate::{Action, Studio};
use eframe::egui::{self, RichText};
use serde_json::{Map, Value};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The recognisers, by the `voice` setting the WPF app saved ("whisper" there also meant local).
pub const ENGINES: [(&str, &str, &str); 3] = [
    ("live", "Local Whisper (offline)", "Arabic and English on this PC. Nothing leaves it."),
    ("inapp", "Microsoft speech (online)", "Microsoft's speech service, the one behind Windows voice typing. Uses the Windows default microphone."),
    ("windows", "Windows voice typing", "Opens Windows' own voice typing (Win+H); it types into the message box."),
];

/// The chosen recogniser: "live", "inapp" or "windows".
pub fn engine(settings: &Value) -> &'static str {
    match settings["voice"].as_str() {
        Some("inapp") => "inapp",
        Some("windows") => "windows",
        _ => "live",
    }
}

pub fn engine_name(id: &str) -> &'static str {
    ENGINES.iter().find(|e| e.0 == id).map(|e| e.1).unwrap_or(ENGINES[0].1)
}

/// The chosen microphone (a waveIn number), or -1 for the Windows default.
pub fn mic_index(settings: &Value) -> i64 {
    settings["mic"].as_i64().unwrap_or(-1)
}

fn save(actions: &mut Vec<Action>, key: &str, v: Value) {
    let mut f = Map::new();
    f.insert(key.into(), v);
    actions.push(Action::SaveSettings(f));
}

/// The chosen microphone's name ("Windows default" if none is chosen; a note if it is unplugged).
pub fn mic_label(mic: i64, names: &[String]) -> String {
    if mic < 0 {
        "Windows default".into()
    } else {
        names.get(mic as usize).cloned().unwrap_or_else(|| "Windows default (the chosen one is not connected)".into())
    }
}

/// Recogniser and microphone as radio buttons, for the mic's \u{25BE} menu (a combo box inside a
/// menu would close it).
pub(crate) fn menu_choices(ui: &mut egui::Ui, engine: &str, mic: i64, actions: &mut Vec<Action>) {
    ui.label(RichText::new("Speech recognition").size(11.5).color(theme::muted()));
    for (id, name, about) in ENGINES {
        if ui.radio(engine == id, name).on_hover_text(about).clicked() && engine != id {
            save(actions, "voice", id.into());
        }
    }
    ui.separator();
    ui.label(RichText::new("Microphone").size(11.5).color(theme::muted()));
    if engine != "live" {
        ui.label(RichText::new("This mode uses the Windows default microphone.").size(12.0).color(theme::muted()));
        return;
    }
    let names = voice::mic_names_cached();
    if names.is_empty() {
        ui.label(RichText::new("No microphone is connected.").size(12.0).color(theme::WARN));
        return;
    }
    if ui.radio(mic < 0 || mic as usize >= names.len(), "Windows default").clicked() && mic >= 0 {
        save(actions, "mic", (-1).into());
    }
    for (i, n) in names.iter().enumerate() {
        if ui.radio(mic == i as i64, n).clicked() && mic != i as i64 {
            save(actions, "mic", (i as i64).into());
        }
    }
}

/// A level bar under the mic button while it listens: the level when there is one (Whisper,
/// Microsoft speech), else a soft sweep (Windows voice typing shows its own).
pub(crate) fn meter_under(ui: &egui::Ui, button: egui::Rect, level: Option<&Arc<AtomicU32>>) {
    let ctx = ui.ctx();
    let track = egui::Rect::from_min_size(egui::pos2(button.left() + 4.0, button.bottom() + 1.0), egui::vec2((button.width() - 8.0).max(6.0), 3.0));
    let p = ui.painter();
    p.rect_filled(track, 1.5, theme::muted().gamma_multiply(0.25));
    match level {
        Some(l) => {
            let want = voice::level_fraction(l.load(Ordering::Relaxed));
            let f = ctx.animate_value_with_time(ui.scope_id().with("mic-level"), want, 0.08);
            let mut bar = track;
            bar.set_width(track.width() * f);
            p.rect_filled(bar, 1.5, if f > 0.92 { theme::WARN } else { theme::DANGER });
        }
        None => {
            let t = ctx.input(|i| i.time) as f32;
            let w = track.width() * 0.3;
            let x = track.left() + (track.width() - w) * (0.5 + 0.5 * (t * 3.0).sin());
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, track.top()), egui::vec2(w, track.height())), 1.5, theme::DANGER);
        }
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(60));
}

/// A wide level bar (Settings > Voice's microphone test).
fn level_bar(ui: &mut egui::Ui, peak: u32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(220.0, 8.0), egui::Sense::hover());
    let f = ui.ctx().animate_value_with_time(ui.scope_id().with("test-level"), voice::level_fraction(peak), 0.08);
    let p = ui.painter();
    p.rect_filled(rect, 4.0, theme::muted().gamma_multiply(0.25));
    let mut bar = rect;
    bar.set_width(rect.width() * f);
    p.rect_filled(bar, 4.0, if f > 0.92 { theme::WARN } else { theme::accent2() });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
}

impl Studio {
    /// The mic button and Ctrl+M: start or stop dictation into a chat with the chosen recogniser.
    pub(crate) fn dictate(&mut self, tab: u64) {
        // a second click stops whatever listens for this chat
        if voice::win_typing() == Some(tab) {
            let ctx = self.net.ctx.clone();
            self.ctx.memory_mut(|m| m.request_focus(egui::Id::new(("composer", tab))));
            voice::toggle_win_typing(tab, move || ctx.request_repaint());
            return;
        }
        if self.dictation.as_ref().is_some_and(|d| d.0 == tab) {
            self.dictation = None;
            return;
        }
        let ctx = self.net.ctx.clone();
        match engine(self.settings()) {
            "windows" => {
                if voice::win_typing().is_some() {
                    self.toast("Windows voice typing is already listening in another chat. Click its mic to stop it first.", true);
                    return;
                }
                // Windows types into the focused box: the message box gets the focus first
                self.ctx.memory_mut(|m| m.request_focus(egui::Id::new(("composer", tab))));
                voice::toggle_win_typing(tab, move || ctx.request_repaint());
                self.toast("Windows voice typing: speak, then click the microphone again", false);
            }
            "inapp" => {
                let Some(root) = self.root.clone() else { return };
                let base = self.tab_mut(tab).map(|t| t.draft.clone()).unwrap_or_default();
                match voice::Ear::start_microsoft(&root, move || ctx.request_repaint()) {
                    Ok((ear, rx)) => {
                        self.dictation = Some((tab, ear, rx, base));
                        self.toast("Starting Microsoft speech\u{2026} speak, then click the microphone again", false);
                    }
                    Err(e) => self.toast(e.to_string(), true),
                }
            }
            _ => {
                let Some(root) = self.root.clone() else { return };
                let base = self.tab_mut(tab).map(|t| t.draft.clone()).unwrap_or_default();
                // the microphone, speech model and languages chosen in the mic's menu
                voice::MIC_DEVICE.store(mic_index(self.settings()).clamp(-1, i32::MAX as i64) as i32, Ordering::Relaxed);
                let model = self.settings()["dictation_model"].as_str().filter(|m| !m.is_empty()).map(std::path::PathBuf::from);
                let langs = self.settings()["dictation_langs"].as_str().map(str::to_string);
                match voice::Ear::start_opts(&root, false, model.as_deref(), langs.as_deref(), move || ctx.request_repaint()) {
                    Ok((ear, rx)) => {
                        self.dictation = Some((tab, ear, rx, base));
                        self.toast("Listening\u{2026} speak, then click the microphone again", false);
                    }
                    Err(e) => self.toast(e.to_string(), true),
                }
            }
        }
    }

    /// Settings > Voice rows: recogniser, microphone (with a level test) and the Windows pages
    /// Microsoft speech needs. Drawn inside the section's two-column grid.
    pub(crate) fn settings_voice_input(&mut self, ui: &mut egui::Ui) {
        let st = self.settings().clone();
        let now = engine(&st);
        ui.label("Recognition");
        ui.vertical(|ui| {
            for (id, name, about) in ENGINES {
                if ui.radio(now == id, name).clicked() && now != id {
                    save(&mut self.actions, "voice", id.into());
                }
                ui.label(RichText::new(about).size(12.0).color(theme::muted()));
            }
            if now == "inapp" {
                if self.root.as_deref().and_then(voice::speech_helper).is_none() {
                    ui.label(RichText::new("speech-helper.exe is not in app\\speech-bin on this PC: Microsoft speech cannot start.").size(12.0).color(theme::WARN));
                }
                ui.horizontal(|ui| {
                    if ui.button("Online speech privacy\u{2026}").on_hover_text("Windows must allow online speech recognition").clicked() {
                        voice::open_settings_page("ms-settings:privacy-speech");
                    }
                    if ui.button("Speech languages\u{2026}").on_hover_text("Add the English speech pack here").clicked() {
                        voice::open_settings_page("ms-settings:speech");
                    }
                });
            }
        });
        ui.end_row();

        ui.label("Microphone");
        ui.vertical(|ui| {
            let names = voice::mic_names_cached();
            let mic = mic_index(&st);
            if names.is_empty() {
                ui.label(RichText::new("No microphone is connected. Plug one in; it shows here.").color(theme::WARN));
                voice::mic_test(false, || {}).ok();
                return;
            }
            ui.add_enabled_ui(now == "live", |ui| {
                egui::ComboBox::from_id_salt("voice-mic").width(300.0).selected_text(mic_label(mic, &names)).show_ui(ui, |ui| {
                    if ui.selectable_label(mic < 0, "Windows default").clicked() && mic >= 0 {
                        save(&mut self.actions, "mic", (-1).into());
                    }
                    for (i, n) in names.iter().enumerate() {
                        if ui.selectable_label(mic == i as i64, n).clicked() && mic != i as i64 {
                            save(&mut self.actions, "mic", (i as i64).into());
                        }
                    }
                });
            });
            if now != "live" {
                ui.label(RichText::new("This mode uses the Windows default microphone. Choose Local Whisper to pick a device.").size(12.0).color(theme::muted()));
            }
            // a test: the level of the microphone dictation would use
            let testing = voice::mic_test_level();
            ui.horizontal(|ui| {
                let label = if testing.is_some() { "Stop the test" } else { "Test the microphone" };
                if ui.button(label).on_hover_text("Shows how loud the microphone hears you (nothing is recorded)").clicked() {
                    if testing.is_some() {
                        let _ = voice::mic_test(false, || {});
                    } else if self.dictation.is_some() {
                        self.toast("Stop dictation first; the microphone is in use.", true);
                    } else {
                        voice::MIC_DEVICE.store(if now == "live" { mic.clamp(-1, i32::MAX as i64) as i32 } else { -1 }, Ordering::Relaxed);
                        let ctx = self.ctx.clone();
                        if let Err(e) = voice::mic_test(true, move || ctx.request_repaint()) {
                            self.toast(format!("Microphone: {e}"), true);
                        }
                    }
                }
                if let Some(peak) = testing {
                    level_bar(ui, peak);
                }
            });
        });
        ui.end_row();
    }
}
