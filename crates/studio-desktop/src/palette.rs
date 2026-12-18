//! Slash commands typed in the message box (`/model sonnet`, `/effort high`, `/side …`) and the
//! command palette (Ctrl+Shift+P) that lists the same commands. A command the app knows runs here;
//! any other `/word` goes to the assistant unchanged (Claude Code's own `/compact`, `/direct`…).
use crate::chat::{Item, NoteKind};
use crate::theme;
use crate::{Action, Page, Studio};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use serde_json::{Map, Value};

/// (command, what to type after it, what it does)
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("/help", "", "List these commands"),
    ("/new", "", "Start a new chat"),
    ("/model", "<name>", "Switch this chat's model (part of its name is enough)"),
    ("/models", "", "List the models you can pick"),
    ("/effort", "<level>", "How hard the model thinks (low, medium, high, max)"),
    ("/side", "<question>", "Ask a side question without interrupting the task"),
    ("/status", "", "Model, effort, folder and what the chat is doing"),
    ("/rename", "<title>", "Rename this chat"),
    ("/continue", "", "Carry this conversation on in a new chat"),
    ("/copy", "", "Copy the whole chat (Ctrl+Shift+C)"),
    ("/open", "", "Open a saved .md chat"),
    ("/save", "", "Save this chat as Markdown (Ctrl+S)"),
    ("/clear", "", "Clear this conversation"),
    ("/stop", "", "Stop this chat's task (Esc)"),
    ("/kill", "", "Stop every running chat"),
    ("/folder", "", "Choose this chat's working folder"),
    ("/attach", "", "Attach files (Ctrl+O)"),
    ("/voice", "", "Dictate with the microphone (Ctrl+M)"),
    ("/theme", "<name>", "Change the look (cream, cream-light, studio…)"),
    ("/history", "", "Open History"),
    ("/settings", "", "Open Settings"),
    ("/dashboard", "", "Open the Dashboard (Ctrl+Shift+D)"),
    ("/media", "", "Open the Media page"),
    ("/providers", "", "Model providers and free models"),
    ("/compact", "", "Compact the conversation (sent to the assistant)"),
    ("/learn", "", "Project learning: saved examples for this local project"),
];

fn open_id() -> egui::Id {
    egui::Id::new("palette-open")
}

/// Show the palette (Ctrl+Shift+P).
pub fn open(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(open_id(), true);
        d.insert_temp(egui::Id::new("palette-filter"), String::new());
        d.insert_temp(egui::Id::new("palette-sel"), 0usize);
    });
}

/// The commands whose name starts with (or contains) what was typed, best first.
pub fn matches(typed: &str) -> Vec<&'static (&'static str, &'static str, &'static str)> {
    let q = typed.trim().to_lowercase();
    let q = q.split_whitespace().next().unwrap_or("");
    let q = if q.starts_with('/') { q.to_string() } else { format!("/{q}") };
    let mut out: Vec<_> = COMMANDS.iter().filter(|c| c.0.starts_with(&q)).collect();
    out.extend(COMMANDS.iter().filter(|c| !c.0.starts_with(&q) && (c.0.contains(&q[1..]) || c.2.to_lowercase().contains(&q[1..]))));
    out
}

/// The model whose id or label best matches `q` ("sonnet", "qwen", "gpt-5"): exact first, then
/// one that starts with it, then one that contains it.
fn find_model(models: &[Value], q: &str) -> Option<(String, String)> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let pair = |m: &Value| (m["id"].as_str().unwrap_or_default().to_string(), m["label"].as_str().unwrap_or_default().to_string());
    let low = |m: &Value| (m["id"].as_str().unwrap_or_default().to_lowercase(), m["label"].as_str().unwrap_or_default().to_lowercase());
    models
        .iter()
        .find(|m| { let (i, l) = low(m); i == q || l == q })
        .or_else(|| models.iter().find(|m| { let (i, l) = low(m); l.starts_with(&q) || i.split(':').nth(1).is_some_and(|x| x.starts_with(&q)) }))
        .or_else(|| models.iter().find(|m| { let (i, l) = low(m); l.contains(&q) || i.contains(&q) }))
        .map(pair)
}

impl Studio {
    fn note_here(&mut self, local: u64, text: String) {
        if let Some(t) = self.tab_mut(local) {
            t.items.push(Item::Note { kind: NoteKind::Info, text });
        }
    }

    /// Run `text` if it is a command the app knows. False: send it as a message.
    pub(crate) fn slash(&mut self, local: u64, text: &str) -> bool {
        let text = text.trim();
        if !text.starts_with('/') || text.starts_with("//") {
            return false;
        }
        let (cmd, rest) = text.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((text, ""));
        let cmd = cmd.to_lowercase();
        let models = self.state["models"].as_array().cloned().unwrap_or_default();
        let field = |k: &str, v: String| {
            let mut f = Map::new();
            f.insert(k.into(), v.into());
            f
        };
        match cmd.as_str() {
            "/help" | "/?" => {
                let list: Vec<String> = COMMANDS.iter().map(|(c, a, h)| format!("{c} {a}  \u{2014} {h}").replace("  \u{2014}", " \u{2014}")).collect();
                self.note_here(local, format!("Commands:\n{}", list.join("\n")));
            }
            "/new" => self.actions.push(Action::NewChat),
            "/model" if rest.is_empty() => {
                self.slash(local, "/models");
            }
            "/model" => match find_model(&models, rest) {
                Some((id, label)) => {
                    self.actions.push(Action::ChangeOpts { tab: local, fields: field("model", id) });
                    self.note_here(local, format!("Model: {label}"));
                }
                None => self.toast(format!("No model matches \u{201C}{rest}\u{201D}. Type /models to see them."), true),
            },
            "/models" => {
                let mut group = String::new();
                let mut lines = Vec::new();
                for m in &models {
                    let g = m["group"].as_str().unwrap_or_default();
                    if g != group {
                        group = g.to_string();
                        lines.push(format!("\n{g}"));
                    }
                    lines.push(format!("  {}", m["label"].as_str().unwrap_or_default()));
                }
                self.note_here(local, format!("Models (type /model and part of a name):{}", lines.join("\n")));
            }
            "/effort" => {
                let level = rest.to_lowercase();
                let ok = ["low", "medium", "high", "xhigh", "max"].contains(&level.as_str());
                if ok {
                    self.actions.push(Action::ChangeOpts { tab: local, fields: field("effort", level.clone()) });
                    self.note_here(local, format!("Effort: {level}"));
                } else {
                    self.toast("Type /effort low, medium, high, xhigh or max.", true);
                }
            }
            "/side" => {
                if let Some(t) = self.tab_mut(local) {
                    t.side.open = true;
                    if !rest.is_empty() {
                        t.side.draft = rest.to_string();
                        self.actions.push(Action::SideAsk(local));
                    }
                }
            }
            "/status" => {
                if let Some(t) = self.tabs.iter().find(|t| t.local == local) {
                    let o = &t.opts;
                    let g = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("default").to_string();
                    let label = models.iter().find(|m| m["id"].as_str() == Some(g("model").as_str())).and_then(|m| m["label"].as_str()).unwrap_or("");
                    let doing = if t.busy { format!("working ({})", if t.phase.is_empty() { "busy" } else { &t.phase }) } else { "idle".into() };
                    let text = format!(
                        "Model: {} {}\nEffort: {}\nFolder: {}\nChat: {doing}, {} messages\nSpeed: {:.0} tok/s, {} tokens out",
                        label,
                        if label.is_empty() { g("model") } else { format!("({})", g("model")) },
                        g("effort"),
                        g("cwd"),
                        t.items.iter().filter(|i| matches!(i, Item::User { .. })).count(),
                        t.live.tps,
                        t.live.output
                    );
                    self.note_here(local, text);
                }
            }
            "/rename" if !rest.is_empty() => self.actions.push(Action::Rename(local, rest.to_string())),
            "/rename" => crate::sidebar::ask_rename(&self.ctx.clone(), local, self.tabs.iter().find(|t| t.local == local).map(|t| t.title.clone()).unwrap_or_default()),
            "/continue" => self.actions.push(Action::Continue(local)),
            "/copy" => self.actions.push(Action::CopyChat(local)),
            "/open" => self.actions.push(Action::OpenMd),
            "/save" | "/export" => self.actions.push(Action::Export(local)),
            "/clear" => self.actions.push(Action::Clear(local)),
            "/stop" => self.actions.push(Action::Stop(local)),
            "/kill" => self.actions.push(Action::KillAll),
            "/folder" | "/cwd" => self.actions.push(Action::PickFolder(local)),
            "/attach" => self.actions.push(Action::Attach(local)),
            "/voice" | "/mic" => self.actions.push(Action::Dictate(local)),
            "/theme" => {
                let id = rest.to_lowercase().replace(' ', "-");
                if let Some((tid, name, _)) = theme::THEMES.iter().find(|t| t.0 == id || t.1.to_lowercase().replace(' ', "-") == id) {
                    theme::apply(&self.ctx.clone(), tid);
                    self.actions.push(Action::SaveSettings(field("theme", tid.to_string())));
                    self.note_here(local, format!("Look: {name}"));
                } else {
                    let names: Vec<&str> = theme::THEMES.iter().map(|t| t.0).collect();
                    self.toast(format!("Type /theme and one of: {}", names.join(", ")), true);
                }
            }
            "/history" => self.page = Page::History,
            "/settings" => self.actions.push(Action::Open(Page::Settings)),
            "/dashboard" => self.page = Page::Dashboard,
            "/media" => self.page = Page::Media,
            "/providers" | "/fcc" => self.page = Page::Providers,
            "/learn" => self.learning_open(local),
            _ => return false,
        }
        true
    }

    /// The palette window, when open: a filter box and the commands; Enter or a click runs one.
    pub(crate) fn palette(&mut self, ctx: &egui::Context) {
        if !ctx.data(|d| d.get_temp::<bool>(open_id()).unwrap_or(false)) {
            return;
        }
        let fid = egui::Id::new("palette-filter");
        let sid = egui::Id::new("palette-sel");
        let mut filter = ctx.data(|d| d.get_temp::<String>(fid).unwrap_or_default());
        let mut sel = ctx.data(|d| d.get_temp::<usize>(sid).unwrap_or(0));
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut run: Option<String> = None;
        let screen = ctx.content_rect();
        let w = 560.0f32.min(screen.width() - 40.0);
        egui::Area::new(egui::Id::new("palette-area"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - w / 2.0, screen.top() + 90.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::float())
                    .stroke(Stroke::new(1.0, theme::hair(40)))
                    .corner_radius(CornerRadius::same(14))
                    .shadow(egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: theme::shade(160) })
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(w);
                        let edit = egui::TextEdit::singleline(&mut filter).hint_text("Type a command\u{2026}  (Enter runs it, Esc closes)").desired_width(w).font(egui::FontId::proportional(15.0));
                        let r = ui.add(edit);
                        r.request_focus();
                        let list = matches(&filter);
                        if r.changed() {
                            sel = 0;
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                            sel = (sel + 1).min(list.len().saturating_sub(1));
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                            sel = sel.saturating_sub(1);
                        }
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            for (k, (c, a, h)) in list.iter().enumerate() {
                                let on = k == sel;
                                let resp = egui::Frame::new()
                                    .fill(if on { theme::hover() } else { Color32::TRANSPARENT })
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 5))
                                    .show(ui, |ui| {
                                        ui.set_width(w - 20.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(*c).size(14.0).color(theme::accent()).strong());
                                            if !a.is_empty() {
                                                ui.label(RichText::new(*a).size(12.5).color(theme::muted()));
                                            }
                                            ui.label(RichText::new(*h).size(12.5).color(theme::muted()));
                                        });
                                    })
                                    .response
                                    .interact(egui::Sense::click());
                                if on {
                                    resp.scroll_to_me(None);
                                }
                                if resp.clicked() {
                                    sel = k;
                                    run = Some(c.to_string());
                                }
                            }
                            if list.is_empty() {
                                ui.label(RichText::new("No command matches.").color(theme::muted()));
                            }
                        });
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            if let Some((c, a, _)) = list.get(sel) {
                                // a command that needs words after it goes into the message box to finish typing
                                let typed_args = filter.trim().split_once(char::is_whitespace).map(|x| x.1.trim().to_string()).unwrap_or_default();
                                run = Some(if typed_args.is_empty() { if a.is_empty() { c.to_string() } else { format!("{c} ") } } else { format!("{c} {typed_args}") });
                            }
                        }
                    });
            });
        if let Some(cmd) = run {
            close = true;
            if let Some(local) = self.tabs.get(self.current).map(|t| t.local) {
                if cmd.ends_with(' ') {
                    // needs more: leave it in the message box
                    if let Some(t) = self.tab_mut(local) {
                        t.draft = cmd;
                    }
                    self.page = Page::Chat;
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new(("composer", local))));
                } else if !self.slash(local, &cmd) {
                    // the assistant's own command
                    if let Some(t) = self.tab_mut(local) {
                        t.draft = cmd;
                    }
                    self.actions.push(Action::Send(local));
                }
            }
        }
        ctx.data_mut(|d| {
            d.insert_temp(fid, filter);
            d.insert_temp(sid, sel);
            if close {
                d.insert_temp(open_id(), false);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn commands_match_by_start_then_by_words() {
        let m = matches("/mo");
        assert_eq!(m[0].0, "/model");
        assert_eq!(m[1].0, "/models");
        assert!(matches("rename").iter().any(|c| c.0 == "/rename"));
        assert_eq!(matches("/").len(), COMMANDS.len());
    }

    #[test]
    fn models_are_found_by_part_of_their_name() {
        let models = vec![
            json!({"id": "claude:sonnet", "label": "Claude Sonnet 5.5"}),
            json!({"id": "local:qwen4-nvfp4", "label": "Qwen4 35B A3B NVFP4"}),
            json!({"id": "chatgpt:gpt-5", "label": "GPT-5"}),
        ];
        assert_eq!(find_model(&models, "sonnet").unwrap().0, "claude:sonnet");
        assert_eq!(find_model(&models, "qwen").unwrap().0, "local:qwen4-nvfp4");
        assert_eq!(find_model(&models, "GPT-5").unwrap().0, "chatgpt:gpt-5");
        assert!(find_model(&models, "llama").is_none());
    }
}
