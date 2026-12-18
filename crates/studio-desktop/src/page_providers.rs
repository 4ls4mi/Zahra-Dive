//! The Providers page (Free Claude Code): providers, their models, free models, refresh, admin.
//!
//! A port of the old desktop's FCC hub. It reads `/api/fcc/hub` (offline: actions, providers,
//! shortcuts), refreshes the model catalog with `/api/fcc/refresh`, and opens FCC Admin pages with
//! `/api/fcc/launch`. Every POST is an explicit click: no automatic retry after a dropped reply.
use crate::theme::{self, ic};
use crate::ui::{card, sv};
use crate::{Action, Page, Studio};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

/// The FCC ink of the old hub (#BDA9FF).
const FCC_INK: Color32 = Color32::from_rgb(0xBD, 0xA9, 0xFF);
const ERR_INK: Color32 = Color32::from_rgb(0xFF, 0xB3, 0x8F);

fn reply_ink() -> Color32 {
    theme::accent()
}
fn user_ink() -> Color32 {
    theme::PINK
}
fn read_ink() -> Color32 {
    theme::CODE_INK
}

/// What the background requests found; read by the page on its next frame.
struct Shared {
    hub: Option<Value>,
    hub_at: Option<Instant>,
    pending: bool,
    version: String,
    status: Option<(String, bool)>,
    toast: Option<(String, bool, Instant)>,
    /// a fresh /api/state after a refresh: its models go into the app's state
    snapshot: Option<Value>,
}

static SHARED: Mutex<Shared> = parking_lot::const_mutex(Shared {
    hub: None,
    hub_at: None,
    pending: false,
    version: String::new(),
    status: None,
    toast: None,
    snapshot: None,
});

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Commands,
    Models,
    Providers,
    Shortcuts,
    Free,
    DeepSeek,
}

/// What the page looks at: kept while the app runs, like the old hub's fields.
struct Look {
    view: View,
    query: String,
    more: usize,
    sel: usize,
    last_pass: u64,
}

static LOOK: Mutex<Look> = parking_lot::const_mutex(Look { view: View::Commands, query: String::new(), more: 0, sel: 0, last_pass: 0 });

#[derive(Clone)]
enum Do {
    Launch(String, String),
    Browse(View),
    Settings,
    Palette,
    Use(String),
}

#[derive(Clone)]
struct Entry {
    group: &'static str,
    title: String,
    detail: String,
    glyph: &'static str,
    hue: Color32,
    caption: String,
    act: Option<Do>,
    search: String,
    mono: bool,
}

fn group_of(v: View) -> &'static str {
    match v {
        View::Commands => "Commands",
        View::Providers => "Providers",
        View::Shortcuts => "Shortcuts",
        View::Models | View::Free | View::DeepSeek => "Models",
    }
}

/// "fcc", "local", "chatgpt" or "claude", as the old ProviderOf.
fn provider_of(id: &str) -> &'static str {
    if id.starts_with("fcc:") {
        "fcc"
    } else if id.starts_with("local:") {
        "local"
    } else if id.starts_with("chatgpt:") {
        "chatgpt"
    } else {
        "claude"
    }
}

/// In the Free and DeepSeek views only the matching free models show.
fn matches_view(view: View, e: &Entry) -> bool {
    match view {
        View::Free | View::DeepSeek if e.group != "Models" => false,
        View::DeepSeek => matches!(e.search.as_str(), "fcc:orcarouter/deepseek/deepseek-v4.1-flash-free" | "fcc:orcarouter/deepseek/deepseek-v4-flash-free"),
        View::Free => {
            let id = e.search.as_str();
            (id.starts_with("fcc:open_router/") && id.ends_with(":free")) || (id.starts_with("fcc:orcarouter/") && id.ends_with("-free"))
        }
        _ => true,
    }
}

async fn get_json(http: &reqwest::Client, base: &str, path: &str) -> Result<Value, String> {
    let r = http.get(format!("{base}{path}")).timeout(Duration::from_secs(15)).send().await.map_err(|_| String::new())?;
    if !r.status().is_success() {
        return Err(String::new());
    }
    r.json::<Value>().await.map_err(|_| String::new())
}

/// An FCC action: the desktop header, JSON, no Origin. Err carries the engine's own (safe) message.
async fn fcc_post(http: &reqwest::Client, base: &str, route: &str, body: Value) -> Result<Value, String> {
    let r = http
        .post(format!("{base}/api/fcc/{route}"))
        .header("X-Studio-Action", "interactive-fcc")
        .json(&body)
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|_| String::new())?;
    let ok = r.status().is_success();
    let v: Value = r.json().await.map_err(|_| String::new())?;
    if !ok || v.get("error").is_some_and(|e| !e.is_null()) || v.get("ok") == Some(&Value::Bool(false)) {
        return Err(v["error"].as_str().unwrap_or_default().to_string());
    }
    Ok(v)
}

fn say(s: &mut Shared, text: impl Into<String>, error: bool) {
    let text = text.into();
    if error {
        s.toast = Some((text.clone(), true, Instant::now()));
    }
    s.status = Some((text, error));
}

fn open_url(url: &str) {
    let _ = std::process::Command::new("explorer").arg(url).spawn();
}

impl Studio {
    /// Read the hub again; with `update`, first refresh the model catalog (and, with `discover`,
    /// ask the configured providers for their model lists).
    fn fcc_load(&self, update: bool, discover: bool) {
        {
            let mut s = SHARED.lock();
            if s.pending {
                return;
            }
            s.pending = true;
            if update {
                say(&mut s, "Refreshing the model catalog\u{2026}", false);
            }
        }
        let (http, base, ctx) = (self.net.http.clone(), self.net.base.clone(), self.ctx.clone());
        self.net.rt.spawn(async move {
            let mut refresh_err = None;
            if update {
                match fcc_post(&http, &base, "refresh", json!({"discover": discover})).await {
                    Ok(_) => match get_json(&http, &base, "/api/state").await {
                        Ok(snap) => SHARED.lock().snapshot = Some(snap),
                        Err(e) => refresh_err = Some(e),
                    },
                    Err(e) => refresh_err = Some(e),
                }
            }
            let hub = if refresh_err.is_none() { get_json(&http, &base, "/api/fcc/hub").await } else { Err(String::new()) };
            let mut s = SHARED.lock();
            match (refresh_err, hub) {
                (None, Ok(hub)) => {
                    s.version = if hub["installed"].as_bool() == Some(true) {
                        format!("FCC {}    \u{00B7}    Ctrl+Shift+P", sv(&hub, "version"))
                    } else {
                        "FCC unavailable".into()
                    };
                    s.hub = Some(hub);
                    if update {
                        say(&mut s, "Model list refreshed.", false);
                    }
                }
                (e, _) => {
                    s.version = "FCC connection unavailable".into();
                    let generic = "Check that FCC is running. Verify the provider connection and clear fallback models in FCC Admin before refreshing.";
                    let msg = match e.filter(|e| !e.is_empty()) {
                        Some(why) => format!("{why} {generic}"),
                        None => generic.to_string(),
                    };
                    say(&mut s, msg, true);
                }
            }
            s.hub_at = Some(Instant::now());
            s.pending = false;
            ctx.request_repaint();
        });
    }

    /// Open an FCC page or tool on this PC.
    fn fcc_launch(&self, id: String, title: String) {
        {
            let mut s = SHARED.lock();
            if s.pending {
                return;
            }
            s.pending = true;
            say(&mut s, format!("Opening {title} on this PC\u{2026}"), false);
        }
        let (http, base, ctx) = (self.net.http.clone(), self.net.base.clone(), self.ctx.clone());
        self.net.rt.spawn(async move {
            let r = fcc_post(&http, &base, "launch", json!({"action": id})).await;
            let mut s = SHARED.lock();
            match r {
                Ok(_) if id == "desktop" => say(&mut s, "FCC Admin requested. In Providers, sign in or add your key. Then return here and refresh models.", false),
                Ok(_) => say(&mut s, format!("{title} requested on this PC. This Studio chat stays separate."), false),
                Err(_) => say(&mut s, "Could not confirm the launch. Check for an open FCC window before trying again.", true),
            }
            s.pending = false;
            ctx.request_repaint();
        });
    }

    /// The model of the chat in front (or the default for a new chat).
    fn fcc_selected(&self) -> String {
        self.tabs.get(self.current).map(|t| t.model()).filter(|m| !m.is_empty()).unwrap_or_else(|| sv(self.settings(), "model").to_string())
    }

    fn fcc_use(&mut self, id: String, label: String) {
        if self.fcc_selected() == id {
            self.page = Page::Chat;
            return;
        }
        let mut fields = Map::new();
        fields.insert("model".into(), id.into());
        match self.tabs.get(self.current) {
            Some(t) if t.busy => {
                self.toast("Finish or stop this chat's current task before switching models.", true);
                return;
            }
            Some(t) => self.actions.push(Action::ChangeOpts { tab: t.local, fields }),
            None => self.actions.push(Action::SaveSettings(fields)),
        }
        self.toast(format!("Model: {label}"), false);
        self.page = Page::Chat;
    }

    fn fcc_entries(&self, hub: Option<&Value>, view: View) -> Vec<Entry> {
        let mut out = Vec::new();
        let empty = Vec::new();
        let actions = hub.and_then(|h| h["actions"].as_array()).unwrap_or(&empty);
        let admin = actions.iter().any(|a| sv(a, "id") == "desktop" && a["available"].as_bool() == Some(true));
        for a in actions {
            let (id, title) = (sv(a, "id"), sv(a, "title"));
            if id.trim().is_empty() || title.trim().is_empty() {
                continue;
            }
            let group = a["group"].as_str().unwrap_or("FCC");
            if group == "Local terminals" {
                continue;
            }
            let setup = id == "desktop";
            let enabled = a["available"].as_bool() == Some(true);
            out.push(Entry {
                group: "Commands",
                title: title.into(),
                detail: a["detail"].as_str().unwrap_or(group).into(),
                glyph: if setup { "\u{E77B}" } else { "\u{E756}" },
                hue: if setup { user_ink() } else { FCC_INK },
                caption: if enabled { "Open on PC" } else { "Unavailable" }.into(),
                act: enabled.then(|| Do::Launch(id.into(), title.into())),
                search: format!("{group} {id}{}", if setup { " OAuth login API key provider account connect" } else { "" }),
                mono: false,
            });
        }
        let studio = [
            ("Switch model in Studio", "Choose a model for your current chat.", "\u{E8AB}", reply_ink(), "Browse", Do::Browse(View::Models), "/model"),
            ("Studio accounts", "Connect your Claude or ChatGPT account in Studio.", "\u{E77B}", user_ink(), "Open", Do::Settings, "login sign in settings"),
            ("Studio shortcuts", "See the keyboard commands available in this app.", "\u{E765}", read_ink(), "Open", Do::Palette, "palette commands"),
        ];
        for (title, detail, glyph, hue, caption, act, search) in studio {
            out.push(Entry { group: "Commands", title: title.into(), detail: detail.into(), glyph, hue, caption: caption.into(), act: Some(act), search: search.into(), mono: false });
        }
        let selected = self.fcc_selected();
        let mut models: Vec<&Value> = self.state["models"].as_array().map(|m| m.iter().collect()).unwrap_or_default();
        models.sort_by_key(|m| provider_of(sv(m, "id")) != "fcc");
        let free_view = matches!(view, View::Free | View::DeepSeek);
        for m in models {
            let id = sv(m, "id");
            if id.trim().is_empty() || (free_view && id.starts_with("fcc:") && m["listed"].as_bool() != Some(true)) {
                continue;
            }
            let active = id == selected;
            let prov = provider_of(id);
            let label = m["label"].as_str().unwrap_or(id);
            out.push(Entry {
                group: "Models",
                title: label.into(),
                detail: m["group"].as_str().unwrap_or(prov).into(),
                glyph: if active { ic::CHECK } else if prov == "local" { ic::CHIP } else { ic::CLOUD },
                hue: if active { reply_ink() } else if prov == "fcc" { FCC_INK } else { read_ink() },
                caption: if active { "Return to chat" } else { "Use model" }.into(),
                act: Some(Do::Use(id.into())),
                search: id.into(),
                mono: false,
            });
        }
        for p in hub.and_then(|h| h["providers"].as_array()).unwrap_or(&empty) {
            let count = p["modelCount"].as_u64().unwrap_or(0);
            let name = p["name"].as_str().unwrap_or(sv(p, "id"));
            let auth = p["auth"].as_str().unwrap_or("FCC Admin");
            out.push(Entry {
                group: "Providers",
                title: name.into(),
                detail: if count > 0 { format!("{auth}   \u{00B7}   {count} in catalog") } else { auth.into() },
                glyph: "\u{E77B}",
                hue: user_ink(),
                caption: if admin { "FCC Admin" } else { "Unavailable" }.into(),
                act: admin.then(|| Do::Launch("desktop".into(), "FCC Admin".into())),
                search: sv(p, "id").into(),
                mono: false,
            });
        }
        // The hub's list describes the old composer; this app's own commands and keys are shown instead.
        for (cmd, arg, help) in crate::palette::COMMANDS {
            let keys = if arg.is_empty() { cmd.to_string() } else { format!("{cmd} {arg}") };
            out.push(Entry { group: "Shortcuts", title: keys, detail: help.to_string(), glyph: "\u{E765}", hue: read_ink(), caption: "Command".into(), act: None, search: String::new(), mono: true });
        }
        for (keys, help) in crate::settings_more::SHORTCUTS {
            out.push(Entry { group: "Shortcuts", title: keys.to_string(), detail: help.to_string(), glyph: "\u{E765}", hue: read_ink(), caption: "Key".into(), act: None, search: String::new(), mono: true });
        }
        out
    }

    fn fcc_run(&mut self, act: Do, look_view: &mut View) {
        match act {
            Do::Launch(id, title) => self.fcc_launch(id, title),
            Do::Browse(v) => *look_view = v,
            Do::Settings => self.actions.push(Action::Open(Page::Settings)),
            Do::Palette => crate::palette::open(&self.ctx),
            Do::Use(id) => {
                let label = self.state["models"]
                    .as_array()
                    .and_then(|m| m.iter().find(|m| sv(m, "id") == id))
                    .and_then(|m| m["label"].as_str())
                    .unwrap_or(&id)
                    .to_string();
                self.fcc_use(id, label);
            }
        }
    }

    pub(crate) fn providers_page(&mut self, ui: &mut egui::Ui) {
        // ------------------------------------------------ what came back
        let (snapshot, toast) = {
            let mut s = SHARED.lock();
            (s.snapshot.take(), s.toast.take())
        };
        if let Some(snap) = snapshot {
            if !self.state.is_object() {
                self.state = json!({});
            }
            for f in ["models", "efforts_by", "chatgpt_catalog"] {
                if let Some(v) = snap.get(f) {
                    self.state[f] = v.clone();
                }
            }
        }
        if let Some((text, error, at)) = toast
            && at.elapsed().as_secs() < 5
        {
            self.toast(text, error);
        }

        // ------------------------------------------------ opened just now?
        let pass = ui.ctx().cumulative_pass_nr();
        let opened = {
            let mut l = LOOK.lock();
            let o = l.last_pass + 1 < pass;
            l.last_pass = pass;
            if o {
                l.more = 0;
                l.sel = 0;
            }
            o
        };
        let (stale, pending) = {
            let s = SHARED.lock();
            (s.hub_at.is_none_or(|t| opened && t.elapsed().as_secs() > 20), s.pending)
        };
        if stale && !pending && self.engine_ok {
            self.fcc_load(false, false);
        }

        let (hub, version, status, pending) = {
            let s = SHARED.lock();
            let version = if s.version.is_empty() { "Connecting to FCC\u{2026}".to_string() } else { s.version.clone() };
            (s.hub.clone(), version, s.status.clone(), s.pending)
        };
        let (mut view, mut query, mut more, mut sel) = {
            let l = LOOK.lock();
            (l.view, l.query.clone(), l.more, l.sel)
        };
        let before = view;
        let mut run: Option<Do> = None;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            egui::Frame::new().inner_margin(Margin::symmetric(28, 0)).show(ui, |ui| {
                ui.set_max_width(1000.0);
                ui.label(RichText::new("Providers").family(theme::bold()).size(24.0));
                ui.label(
                    RichText::new("Free Claude Code (FCC): connect providers, choose models for your chats and find free ones. Esc goes back.")
                        .size(12.5)
                        .color(theme::muted()),
                );
                ui.add_space(10.0);

                // ---------------------------------------- free / DeepSeek guide
                if matches!(view, View::Free | View::DeepSeek) {
                    let free = view == View::Free;
                    card(theme::raised()).stroke(Stroke::new(1.0, FCC_INK.gamma_multiply(0.35))).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(if free { "Free models \u{00B7} OrcaRouter and OpenRouter" } else { "DeepSeek V4.1 Flash Free \u{00B7} OrcaRouter" })
                                .size(15.0)
                                .family(theme::bold())
                                .color(theme::accent()),
                        );
                        ui.label(RichText::new(if free {
                            "Connect OrcaRouter or OpenRouter in FCC Admin, then refresh models. Only free variants appear here. Check the provider\u{2019}s request limits and data policies before sharing files."
                        } else {
                            "Get a free OrcaRouter API key. Choose Connect a provider, save the key under OrcaRouter in FCC Admin, then refresh models here. Free access may require an established GitHub account. Start with a short prompt. Long requests can exceed the free limit."
                        }).size(12.5).color(theme::muted()));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            let (label, url) = if free {
                                ("OpenRouter limits", "https://openrouter.ai/docs/api_reference/limits")
                            } else {
                                ("Open OrcaRouter console", "https://www.orcarouter.ai/console")
                            };
                            if ui.button(RichText::new(format!("{}  {label}", "\u{E774}")).family(theme::icons()).color(reply_ink())).on_hover_text(url).clicked() {
                                open_url(url);
                            }
                            let url = "https://docs.orcarouter.ai/routing/free-models";
                            if ui.button(RichText::new(format!("{}  OrcaRouter free limits", ic::INFO)).family(theme::icons()).color(FCC_INK)).on_hover_text(url).clicked() {
                                open_url(url);
                            }
                        });
                    });
                    ui.add_space(8.0);
                }

                // ---------------------------------------- connect, version, refresh
                ui.horizontal(|ui| {
                    let connect = ui
                        .add_enabled(!pending, egui::Button::new(RichText::new("\u{E77B}  Connect a provider").family(theme::icons()).color(FCC_INK)))
                        .on_hover_text("Opens FCC Admin in your browser: sign in, add an API key, or set up a local server or a custom provider.");
                    if connect.clicked() {
                        run = Some(Do::Launch("desktop".into(), "FCC Admin".into()));
                    }
                    ui.label(RichText::new(&version).size(12.5).color(theme::muted()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let refresh = ui
                            .add_enabled(!pending, egui::Button::new(RichText::new(format!("{}  Refresh models", "\u{E72C}")).family(theme::icons()).color(read_ink())))
                            .on_hover_text("Ask your configured FCC providers for their model lists.");
                        if refresh.clicked() {
                            self.fcc_load(true, true);
                        }
                        if pending {
                            ui.spinner();
                        }
                    });
                });
                ui.add_space(8.0);

                // ---------------------------------------- search
                let hint = match view {
                    View::Free => "Search free models",
                    View::DeepSeek => "Search free DeepSeek models",
                    _ => "Search commands, models, providers and shortcuts",
                };
                let search_id = egui::Id::unique("fcc-search");
                let mut ran_enter = false;
                let mut moved = false;
                egui::Frame::new()
                    .fill(theme::raised())
                    .stroke(Stroke::new(1.0, if ui.ctx().memory(|m| m.has_focus(search_id)) { read_ink() } else { theme::edge() }))
                    .corner_radius(CornerRadius::same(13))
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(theme::icon(ic::SEARCH, 15.0).color(read_ink()));
                            let had = ui.ctx().memory(|m| m.has_focus(search_id));
                            if had {
                                let (down, up) = ui.input_mut(|i| {
                                    (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp))
                                });
                                if down {
                                    sel += 1;
                                    moved = true;
                                }
                                if up {
                                    sel = sel.saturating_sub(1);
                                    moved = true;
                                }
                            }
                            let old = query.clone();
                            let r = ui.add(egui::TextEdit::singleline(&mut query).id(search_id).hint_text(hint).frame(egui::Frame::NONE).char_limit(180).desired_width(f32::INFINITY));
                            if opened {
                                r.request_focus();
                            }
                            if query != old {
                                more = 0;
                                sel = 0;
                            }
                            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                ran_enter = true;
                                r.request_focus();
                            }
                        });
                    });

                // ---------------------------------------- views
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (v, glyph, label, hue) in [
                        (View::Commands, "\u{E756}", "Commands", FCC_INK),
                        (View::Models, ic::CHIP, "Models", reply_ink()),
                        (View::Providers, "\u{E77B}", "Providers", user_ink()),
                        (View::Shortcuts, "\u{E765}", "Shortcuts", read_ink()),
                        (View::Free, "\u{E734}", "Free models", FCC_INK),
                        (View::DeepSeek, ic::CLOUD, "DeepSeek", FCC_INK),
                    ] {
                        let on = query.trim().is_empty() && view == v;
                        let text = RichText::new(format!("{glyph}  {label}")).family(theme::icons()).color(if on { hue } else { theme::text() });
                        let b = egui::Button::new(if on { text.strong() } else { text })
                            .stroke(if on { Stroke::new(1.0, hue) } else { Stroke::NONE })
                            .corner_radius(CornerRadius::same(10));
                        if ui.add(b).clicked() {
                            view = v;
                            more = 0;
                            sel = 0;
                            query.clear();
                            ui.ctx().memory_mut(|m| m.request_focus(search_id));
                        }
                    }
                });

                // ---------------------------------------- note and feedback
                let q = query.trim().to_string();
                let entries = self.fcc_entries(hub.as_ref(), view);
                let any_fcc = entries.iter().any(|e| e.group == "Models" && e.search.starts_with("fcc:"));
                let note = if matches!(view, View::Free | View::DeepSeek) {
                    "Choose a model below. Open Models for the full catalog.".to_string()
                } else if !q.is_empty() {
                    "Searching all sections. Use \u{2191} and \u{2193} to choose an action, then Enter to run it.".to_string()
                } else {
                    match view {
                        View::Models => format!(
                            "{}Keep FCC fallback models empty so the selected provider handles each request.",
                            if any_fcc {
                                "Choose a model for this chat. For PC tools choose This PC under Cloud workspace in Settings and start a new chat. "
                            } else {
                                "For more models, open Providers, connect an account or API key, then refresh. "
                            }
                        ),
                        View::Providers => "Open FCC Admin to connect an account, a local server or a custom API. For custom providers, add the model IDs. Refresh models here when ready. Keep keys out of chat.".into(),
                        View::Shortcuts => "Type a command in the message box. Press Ctrl+Shift+P for quick actions.".into(),
                        _ => "Choose Models to chat here. Account setup opens FCC Admin in your browser. Type /help in chat for quick actions.".into(),
                    }
                };
                ui.add_space(4.0);
                ui.label(RichText::new(note).size(13.0).color(theme::muted()));
                if let Some((text, error)) = &status {
                    ui.label(RichText::new(text).size(13.0).color(if *error { ERR_INK } else { reply_ink() }));
                }
                ui.add_space(8.0);

                // ---------------------------------------- results
                let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
                let filtered: Vec<&Entry> = entries
                    .iter()
                    .filter(|e| matches_view(view, e))
                    .filter(|e| {
                        if words.is_empty() {
                            e.group == group_of(view)
                        } else {
                            let hay = format!("{} {} {} {} {}", e.group, e.title, e.detail, e.search, e.caption).to_lowercase();
                            words.iter().all(|w| hay.contains(w.as_str()))
                        }
                    })
                    .collect();
                if filtered.is_empty() {
                    let text = if q.is_empty() && matches!(view, View::Free | View::DeepSeek) {
                        "No matching models in the current catalog. Connect a provider, then select Refresh models."
                    } else if !q.is_empty() {
                        "No matches. Try a provider name or a shorter command."
                    } else {
                        "No entries available."
                    };
                    ui.label(RichText::new(text).color(theme::muted()));
                    return;
                }
                let count = filtered.len().min(24 + more);
                let actionable: Vec<usize> = (0..count).filter(|&i| filtered[i].act.is_some()).collect();
                if !actionable.is_empty() {
                    sel = sel.min(actionable.len() - 1);
                }
                let sel_row = actionable.get(sel).copied();
                if ran_enter
                    && !pending
                    && let Some(i) = sel_row
                {
                    run = filtered[i].act.clone();
                }
                card(theme::raised()).stroke(Stroke::new(1.0, theme::edge())).corner_radius(CornerRadius::same(18)).inner_margin(Margin::same(7)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut last: Option<&str> = None;
                    for (i, e) in filtered.iter().take(count).enumerate() {
                        if last != Some(e.group) && !q.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(format!("   {}", e.group)).family(theme::bold()).color(theme::accent()));
                            ui.add_space(2.0);
                        } else if last.is_some() {
                            ui.add(egui::Separator::default().spacing(2.0));
                        }
                        last = Some(e.group);
                        let picked = sel_row == Some(i);
                        let resp = entry_row(ui, i, e, picked, !pending);
                        if picked && moved {
                            resp.scroll_to_me(None);
                        }
                        if resp.clicked()
                            && let Some(a) = &e.act
                        {
                            run = Some(a.clone());
                        }
                    }
                    if filtered.len() > count {
                        ui.add_space(4.0);
                        if ui.button(RichText::new(format!("\u{E70D}  More results   \u{00B7}   {count} of {}", filtered.len())).family(theme::icons()).color(read_ink())).clicked() {
                            more += 48;
                        }
                    }
                });
                ui.add_space(20.0);
            });
        });

        if let Some(act) = run {
            SHARED.lock().status = None;
            self.fcc_run(act, &mut view);
            if view != before {
                more = 0;
                sel = 0;
                query.clear();
            }
        }
        // The free views read the catalog again (no provider discovery), as /free and /deepseek did.
        if view != before && matches!(view, View::Free | View::DeepSeek) && self.engine_ok {
            self.fcc_load(true, false);
        }
        let mut l = LOOK.lock();
        l.view = view;
        l.query = query;
        l.more = more;
        l.sel = sel;
    }
}

/// One line of the results: glyph, title and detail, and a caption at the right. Rows with an
/// action light up under the pointer (and when picked with the arrow keys) and can be clicked.
fn entry_row(ui: &mut egui::Ui, i: usize, e: &Entry, picked: bool, enabled: bool) -> egui::Response {
    let bg = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::icon(e.glyph, 16.0).color(e.hue));
            ui.add_space(6.0);
            let cap = ui.painter().layout_no_wrap(e.caption.clone(), egui::FontId::new(12.0, theme::bold()), e.hue);
            let w = (ui.available_width() - cap.size().x - 16.0).max(120.0);
            ui.vertical(|ui| {
                ui.set_width(w);
                let title = RichText::new(&e.title).size(14.0).color(theme::text());
                let title = if e.mono { title.font(theme::mono(13.5)) } else { title.family(theme::bold()) };
                ui.add(egui::Label::new(title).wrap());
                ui.add(egui::Label::new(RichText::new(&e.detail).size(12.5).color(theme::muted())).wrap());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(&e.caption).size(12.0).family(theme::bold()).color(e.hue));
            });
        });
    });
    let rect = inner.response.rect;
    if e.act.is_none() {
        return inner.response;
    }
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let resp = ui.interact(rect, egui::Id::unique(("fcc-row", i, &e.title, &e.search)), sense);
    let lit = picked || (enabled && resp.hovered());
    if lit {
        ui.painter().set(
            bg,
            egui::Shape::Rect(egui::epaint::RectShape::new(
                rect,
                CornerRadius::same(12),
                theme::hover(),
                Stroke::new(1.0, e.hue.gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            )),
        );
    }
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    resp.on_hover_text(format!("{} \u{00B7} {}", e.title, e.caption))
}
