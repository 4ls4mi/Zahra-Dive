//! The WPF Studio's task cards, from the engine's own events: the briefing (a few lines of what the
//! local model worked out, does now and does next) with its checklist, the independent review of a
//! task (master plan, worker, review, repair), the answer to a message sent mid-task, the
//! "Understood as" reading of a local request, and the prompt suggestion beside the message box.
//!
//! Events (server.py, briefing.py, task_review.py):
//!   studio_brief      {"lines": [...]}
//!   studio_checklist  {"items": [{"text", "done", "active"}]}
//!   studio_review     {"task", "stage", "title", "text", "model", "notes", "skills", "folder", "files", "activity"}
//!   studio_ack        {"text", "stage", "final"}
//!   prompt_suggestion {"suggestion" | "prompt" | "text" | "content"}
//! Everything here belongs to the one chat whose events it came from.

use crate::Action;
use crate::chat::{Item, Tab};
use crate::theme::{self, ic};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use serde_json::Value;

/// The briefing's ink (WPF BriefInk).
const BRIEF: Color32 = Color32::from_rgb(0xB3, 0xCA, 0xFF);
const MINT: Color32 = Color32::from_rgb(0x76, 0xEB, 0xD3);
const ICE: Color32 = Color32::from_rgb(0x93, 0xD6, 0xFF);
const PURPLE: Color32 = Color32::from_rgb(0xC3, 0xAF, 0xFF);
const AMBER: Color32 = Color32::from_rgb(0xFF, 0xD1, 0x8F);
const ROSE: Color32 = Color32::from_rgb(0xFF, 0x9D, 0xA6);
const DONE: Color32 = Color32::from_rgb(0x67, 0xF0, 0xDA);
const SOFT: Color32 = Color32::from_rgb(0xCB, 0xD4, 0xE6);

pub enum Card {
    Brief(Brief),
    Review(Review),
    /// the answer to a message sent while the task runs
    Ack(String),
}

#[derive(Default)]
pub struct Brief {
    pub lines: Vec<String>,
    pub items: Vec<Check>,
    pub finished: bool,
}

#[derive(Clone)]
pub struct Check {
    pub text: String,
    pub done: bool,
    pub active: bool,
}

pub struct Step {
    pub stage: String,
    pub label: String,
    pub state: String,
    pub info: String,
    pub details: String,
}

#[derive(Default)]
pub struct Review {
    pub task: String,
    pub stage: String,
    pub notes: String,
    /// the engine's own review folder for this task, once checked
    pub folder: Option<String>,
    pub skills: String,
    pub history: Vec<Step>,
    pub images: Vec<String>,
    pub docs: Vec<String>,
    pub activity: Value,
    pub model: String,
}

impl Review {
    pub fn closed(&self) -> bool {
        matches!(self.stage.as_str(), "approved" | "unverified" | "stopped")
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string()
}

/// One line, at most `n` characters (WPF OneLine).
fn one_line(text: &str, n: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > n { format!("{}\u{2026}", line.chars().take(n).collect::<String>()) } else { line }
}

/// (label, icon, colour) of a review stage.
fn mark(stage: &str) -> (&'static str, &'static str, Color32) {
    match stage {
        "planning" => ("Master plan", "\u{E8A1}", ICE),
        "building" => ("Worker", "\u{E70F}", PURPLE),
        "verifying" => ("Independent review", "\u{E9D5}", ICE),
        "repairing" => ("Repair", "\u{E90F}", AMBER),
        "approved" => ("Review passed", "\u{E73E}", MINT),
        "stopped" => ("Review stopped", "\u{E71A}", AMBER),
        _ => ("Unverified", "\u{E7BA}", ROSE),
    }
}

/// The model's name as the WPF work log shows it.
fn caption(id: &str) -> String {
    if id.trim().is_empty() {
        return "Studio".into();
    }
    if let Some(m) = id.strip_prefix("local:") {
        return format!("Local   /   {}", m.replace("mxfp8", "MXFP8").replace("qwen4", "Qwen4").replace('-', " "));
    }
    let who = match id.split(':').next().unwrap_or_default() {
        "chatgpt" => "ChatGPT",
        "fcc" | "cloud" => "Cloud",
        _ => "Claude",
    };
    format!("{who}   /   {}", id.rsplit(':').next().unwrap_or(id))
}

// ------------------------------------------------------------------ events

/// Apply one of the events the cards own. True: fully handled here (the chat ignores it).
/// Ends of a turn (`result`, `app_*`) close what is still open and then go on to the chat.
pub fn observe(tab: &mut Tab, ev: &Value) -> bool {
    let kind = s(ev, "type");
    let top = ev.get("parent_tool_use_id").is_none_or(Value::is_null);
    match kind.as_str() {
        "studio_review" => {
            review(tab, ev);
            if s(ev, "stage") == "approved" {
                tick(tab);
            }
            true
        }
        "studio_brief" => {
            brief_lines(tab, ev);
            true
        }
        "studio_checklist" => {
            if let Some(items) = ev.get("items").and_then(Value::as_array) {
                let list = items
                    .iter()
                    .filter(|i| i.is_object())
                    .map(|i| Check { text: s(i, "text"), done: i["done"] == true, active: i["active"] == true })
                    .collect();
                checklist(tab, list);
            }
            true
        }
        "studio_ack" => {
            let text = s(ev, "text");
            if !text.is_empty() {
                tab.items.push(Item::Card(Box::new(Card::Ack(text))));
                tab.open_text = false;
            }
            true
        }
        "prompt_suggestion" => {
            let idea = ["suggestion", "prompt", "text", "content"].iter().map(|k| s(ev, k)).find(|x| !x.is_empty()).unwrap_or_default();
            offer(tab, &idea);
            true
        }
        "control_request" => {
            // the planner may send its questions again: one card per request
            let id = s(ev, "request_id");
            !id.is_empty() && tab.asks.iter().any(|a| a.request_id == id)
        }
        "app_stopped" => {
            close_pending(tab, "stopped");
            dismiss_planner(tab);
            false
        }
        "app_error" | "app_exit" => {
            close_pending(tab, "unverified");
            dismiss_planner(tab);
            false
        }
        "result" if top => {
            dismiss_planner(tab);
            close_pending(tab, "unverified");
            finish_brief(tab);
            if ev["is_error"] != true {
                let result = s(ev, "result");
                for idea in follow_ups(tab, &result) {
                    offer(tab, &idea);
                }
            }
            false
        }
        _ => false,
    }
}

/// The planner's questions ("studio-clarify-…") belong to one turn.
fn dismiss_planner(tab: &mut Tab) {
    tab.asks.retain(|a| !a.request_id.starts_with("studio-clarify-"));
}

// ------------------------------------------------------------------ briefing

/// The open briefing of this turn, or a new one at the end of the chat.
fn open_brief(tab: &mut Tab) -> usize {
    if let Some(i) = tab.items.iter().rposition(|it| matches!(it, Item::Card(c) if matches!(**c, Card::Brief(Brief { finished: false, .. })))) {
        return i;
    }
    // a reply still being written keeps streaming into its own item: the card goes above it
    if tab.open_text && matches!(tab.items.last(), Some(Item::Assistant { .. })) {
        let at = tab.items.len() - 1;
        tab.items.insert(at, Item::Card(Box::new(Card::Brief(Brief::default()))));
        return at;
    }
    tab.items.push(Item::Card(Box::new(Card::Brief(Brief::default()))));
    tab.open_text = false;
    tab.items.len() - 1
}

/// Keep the briefing next to the newest output. A reply still being written stays where it is
/// (its text keeps streaming into it), so the card goes just above it.
fn raise(tab: &mut Tab, at: usize) -> usize {
    let streaming = tab.open_text && matches!(tab.items.last(), Some(Item::Assistant { .. }));
    let end = if streaming { tab.items.len() - 1 } else { tab.items.len() };
    if at + 1 == end || at == end {
        return at;
    }
    let card = tab.items.remove(at);
    let end = if streaming { tab.items.len() - 1 } else { tab.items.len() };
    tab.items.insert(end, card);
    end
}

fn brief_mut(tab: &mut Tab, at: usize) -> Option<&mut Brief> {
    match tab.items.get_mut(at) {
        Some(Item::Card(c)) => match &mut **c {
            Card::Brief(b) => Some(b),
            _ => None,
        },
        _ => None,
    }
}

fn brief_lines(tab: &mut Tab, ev: &Value) {
    let lines: Vec<String> = ev.get("lines").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    if lines.is_empty() {
        return;
    }
    let at = open_brief(tab);
    let at = raise(tab, at);
    if let Some(b) = brief_mut(tab, at) {
        b.lines = lines;
    }
}

fn checklist(tab: &mut Tab, items: Vec<Check>) {
    let at = open_brief(tab);
    let at = raise(tab, at);
    if let Some(b) = brief_mut(tab, at) {
        b.items = items;
    }
}

/// The independent review passed every check of the plan.
fn tick(tab: &mut Tab) {
    let Some(at) = tab.items.iter().rposition(|it| matches!(it, Item::Card(c) if matches!(**c, Card::Brief(_)))) else { return };
    if let Some(b) = brief_mut(tab, at)
        && !b.items.is_empty()
    {
        for i in &mut b.items {
            i.done = true;
            i.active = false;
        }
    }
}

fn finish_brief(tab: &mut Tab) {
    let Some(at) = tab.items.iter().rposition(|it| matches!(it, Item::Card(c) if matches!(**c, Card::Brief(Brief { finished: false, .. })))) else { return };
    let empty = brief_mut(tab, at).map(|b| {
        b.finished = true;
        b.lines.is_empty() && b.items.is_empty()
    });
    if empty == Some(true) {
        tab.items.remove(at);
    }
}

// ------------------------------------------------------------------ review

fn review_at(tab: &Tab, task: Option<&str>) -> Option<usize> {
    tab.items.iter().rposition(|it| match it {
        Item::Card(c) => matches!(&**c, Card::Review(r) if task.is_none_or(|t| r.task == t)),
        _ => false,
    })
}

fn review_mut(tab: &mut Tab, at: usize) -> Option<&mut Review> {
    match tab.items.get_mut(at) {
        Some(Item::Card(c)) => match &mut **c {
            Card::Review(r) => Some(r),
            _ => None,
        },
        _ => None,
    }
}

/// The last review of this chat stopped or ended without a verdict.
fn close_pending(tab: &mut Tab, stage: &str) {
    let Some(at) = review_at(tab, None) else { return };
    let Some(r) = review_mut(tab, at) else { return };
    if r.closed() {
        return;
    }
    let task = r.task.clone();
    let text = if stage == "stopped" { "Stopped before approval." } else { "No final review was received." };
    review(tab, &serde_json::json!({"task": task, "stage": stage, "text": text}));
}

fn review(tab: &mut Tab, ev: &Value) {
    let id = s(ev, "task");
    let stage = s(ev, "stage");
    if id.is_empty() || id.chars().count() > 96 || !matches!(stage.as_str(), "planning" | "building" | "verifying" | "repairing" | "approved" | "unverified" | "stopped") {
        return;
    }
    let at = match review_at(tab, Some(&id)) {
        Some(at) => at,
        None => {
            close_pending(tab, "stopped");
            tab.items.push(Item::Card(Box::new(Card::Review(Review { task: id.clone(), ..Default::default() }))));
            tab.open_text = false;
            tab.items.len() - 1
        }
    };
    let local = tab.is_local();
    let chat_model = tab.model();
    let Some(card) = review_mut(tab, at) else { return };
    // late progress after a stop is ignored
    if card.closed() && card.stage != stage {
        return;
    }
    // some providers send the route only once: it belongs to this task
    if let Some(skills) = ev.get("skills").and_then(Value::as_array) {
        let mut names: Vec<String> = Vec::new();
        for n in skills.iter().filter_map(Value::as_str).map(|n| one_line(n, 64)).filter(|n| !n.is_empty()) {
            if !names.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                names.push(n);
            }
        }
        names.truncate(24);
        card.skills = names.join("   \u{b7}   ");
    }
    let (label, _, _) = mark(&stage);
    let mut model = one_line(&s(ev, "model"), 96);
    if model.is_empty() {
        model = one_line(&chat_model, 96);
    }
    if model.contains(':') {
        model = caption(&model);
    }
    card.model = model.clone();
    let title = one_line(&s(ev, "title"), 110);
    let mut detail = s(ev, "text");
    if !title.is_empty() && !title.eq_ignore_ascii_case(label) && !detail.to_lowercase().starts_with(&title.to_lowercase()) {
        detail = if detail.is_empty() { title } else { format!("{title}   \u{b7}   {detail}") };
    }
    if detail.chars().count() > 4000 {
        detail = format!("{}\u{2026}", detail.chars().take(4000).collect::<String>());
    }
    if card.stage != stage {
        if let Some(prev) = card.history.last_mut() {
            prev.state = match stage.as_str() {
                "repairing" => "Fix needed",
                "unverified" => "Unchecked",
                "stopped" => "Stopped",
                _ => "Done",
            }
            .into();
        }
        card.history.push(Step { stage: stage.clone(), label: String::new(), state: String::new(), info: String::new(), details: String::new() });
        card.stage = stage.clone();
    }
    let step = card.history.last_mut().expect("a step for this stage");
    step.details = detail.clone();
    step.label = if model.is_empty() { label.to_string() } else { format!("{label}   \u{b7}   {model}") };
    step.info = one_line(&detail, 180);
    step.state = match stage.as_str() {
        "approved" => "Done",
        "unverified" => "Unverified",
        "stopped" => "Stopped",
        _ => "Running",
    }
    .into();
    let phase = step.label.clone();
    // a recheck may resend just the plan while the new report is pending: keep the earlier findings
    let notes = s(ev, "notes");
    if !notes.is_empty() && !(stage == "verifying" && card.notes.starts_with(&notes)) {
        card.notes = notes;
    }
    if local {
        collect_files(card, &s(ev, "folder"), ev.get("files").and_then(Value::as_array));
        if ev.get("activity").and_then(Value::as_object).is_some_and(|a| !a.is_empty()) {
            card.activity = ev["activity"].clone();
        }
    }
    let closed = card.closed();
    if !closed && tab.busy {
        tab.phase = phase;
    }
}

fn studio_root() -> Option<std::path::PathBuf> {
    static ROOT: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| studio_core::Paths::discover().map(|p| p.root)).clone()
}

fn norm(p: &str) -> String {
    p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Neither model text nor a cloud event may steer a local file action: only the engine's own
/// folder for this task (app-data\reviews\<task>), checked again on every click.
fn review_folder(task: &str, supplied: &str) -> Option<String> {
    if task.len() != 32 || !task.chars().all(|c| c.is_ascii_hexdigit()) || supplied.trim().is_empty() {
        return None;
    }
    let expected = studio_root()?.join("app-data").join("reviews").join(task);
    let expected_s = expected.to_string_lossy().to_string();
    if norm(supplied) != norm(&expected_s) {
        return None;
    }
    let meta = std::fs::symlink_metadata(&expected).ok()?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return None;
    }
    Some(expected_s)
}

fn is_image(p: &str) -> bool {
    let l = p.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| l.ends_with(e))
}

fn collect_files(card: &mut Review, folder: &str, files: Option<&Vec<Value>>) {
    let supplied = if folder.is_empty() { card.folder.clone().unwrap_or_default() } else { folder.to_string() };
    let Some(folder) = review_folder(&card.task, &supplied) else { return };
    card.folder = Some(folder.clone());
    for doc in ["BLUEPRINT.md", "TEST_REPORT.md", "ANSWER.md", "REVIEW.md"] {
        let p = format!("{folder}\\{doc}");
        if std::path::Path::new(&p).is_file() && !card.docs.contains(&p) {
            card.docs.push(p);
        }
    }
    let inside = format!("{}\\", norm(&folder));
    for p in files.into_iter().flatten().take(64).filter_map(Value::as_str) {
        let n = norm(p);
        if !n.starts_with(&inside) || n.contains("\\..\\") || !is_image(p) || card.images.iter().any(|x| norm(x) == n) {
            continue;
        }
        if std::path::Path::new(p).is_file() {
            card.images.push(p.replace('/', "\\"));
        }
    }
}

// ------------------------------------------------------------------ suggestions

/// One editable suggestion per chat, beside the message box. A draft is never replaced.
pub fn offer(tab: &mut Tab, idea: &str) {
    let idea = idea.split_whitespace().collect::<Vec<_>>().join(" ");
    if idea.is_empty() || idea.chars().count() > 240 || idea.starts_with('/') {
        return;
    }
    if !tab.ideas.iter().any(|x| x.eq_ignore_ascii_case(&idea)) && tab.ideas.len() < 4 {
        tab.ideas.push(idea.clone());
    }
    if tab.draft.trim().is_empty() && tab.suggestion.is_none() {
        tab.suggestion = Some(idea);
    }
}

/// The suggestion still fits what is typed (it continues it) and nothing is attached.
pub fn suggestion_fits(tab: &Tab) -> bool {
    let Some(idea) = tab.suggestion.as_deref() else { return false };
    let typed = tab.draft.as_str();
    tab.files.is_empty() && idea.chars().count() > typed.chars().count() && idea.to_lowercase().starts_with(&typed.to_lowercase())
}

/// Up to three next messages that fit the last reply (in its language). No model request: the
/// provider's own suggestion, when it sends one, comes first.
pub fn follow_ups(tab: &Tab, result: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(first) = follow_up(tab, result) else { return out };
    let ar = first.chars().any(|c| ('\u{0621}'..='\u{064A}').contains(&c));
    out.push(first.clone());
    let text: String = tab.items.iter().rev().find_map(|i| match i {
        Item::Assistant { text, .. } if !text.trim().is_empty() => Some(text.clone()),
        _ => None,
    }).unwrap_or_else(|| result.to_string());
    let low = text.to_lowercase();
    let mut more: Vec<(&str, &str)> = Vec::new();
    if text.contains("```") || low.contains(".rs") || low.contains(".py") || low.contains(".cs") {
        more.push(("شغّل الاختبارات وقولّي النتيجة.", "Run the tests and tell me the result."));
        more.push(("اشرح لي التغيير ده خطوة بخطوة.", "Walk me through this change step by step."));
    }
    if low.contains("error") || low.contains("failed") || text.contains("خطأ") {
        more.push(("صلّح المشكلة دي.", "Go ahead and fix it."));
    }
    if text.trim_end().ends_with('?') || text.trim_end().ends_with('؟') {
        more.push(("أيوه، كمّل.", "Yes, go ahead."));
    }
    more.push(("إيه الخطوة الجاية؟", "What should we do next?"));
    more.push(("لخّص لي أهم الخطوات.", "Summarize the key steps for me."));
    more.push(("ممكن توضح بمثال عملي؟", "Can you give me a practical example?"));
    for (a, e) in more {
        let s = if ar { a } else { e }.to_string();
        if out.len() >= 3 {
            break;
        }
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// A follow-up for providers with no suggestion of their own. No model request, file or network.
pub fn follow_up(tab: &Tab, result: &str) -> Option<String> {
    let start = tab.items.iter().rposition(|i| matches!(i, Item::User { .. })).map(|i| i + 1).unwrap_or(0);
    let mut text: String = tab.items[start..]
        .iter()
        .filter_map(|i| match i {
            Item::Assistant { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.trim().is_empty() {
        text = result.to_string();
    }
    let text: String = text.chars().take(2048).collect();
    if text.trim().chars().count() < 35 {
        return None;
    }
    static RE: std::sync::OnceLock<[regex::Regex; 3]> = std::sync::OnceLock::new();
    let [ar_re, err_re, opt_re] = RE.get_or_init(|| {
        [
            regex::Regex::new(r"[\x{0621}-\x{064A}]{3}").unwrap(),
            regex::Regex::new(r"(?i)\b(error|failed|exception|traceback)\b|خطأ|فشل").unwrap(),
            regex::Regex::new(r"(?i)\b(options?|alternatives?|compare)\b|اختيارات|بدائل|مقارنة").unwrap(),
        ]
    });
    let ar = ar_re.is_match(&text);
    let pick = |a: &str, e: &str| Some(if ar { a } else { e }.to_string());
    if err_re.is_match(&text) {
        return pick("إزاي أتأكد إن المشكلة اتحلت؟", "How can I verify the fix?");
    }
    if text.contains("```") {
        return pick("ورّيني مثال صغير لاختبار الكود ده.", "Show me a small test case for this code.");
    }
    if opt_re.is_match(&text) {
        return pick("ترشّح لي إيه وليه؟", "Which option would you recommend and why?");
    }
    if text.chars().count() > 600 {
        return pick("لخّص لي أهم الخطوات.", "Summarize the key steps for me.");
    }
    pick("ممكن توضح بمثال عملي؟", "Can you give me a practical example?")
}

// ------------------------------------------------------------------ drawing

pub fn show(ui: &mut egui::Ui, card: &mut Card, local: u64, i: usize, actions: &mut Vec<Action>) {
    match card {
        Card::Brief(b) => show_brief(ui, b),
        Card::Review(r) => show_review(ui, r, local, i, actions),
        Card::Ack(text) => {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(18.0);
                ui.label(theme::icon("\u{E8BD}", 13.0).color(BRIEF));
                crate::rtl::label(ui, text, egui::FontId::proportional(14.5), theme::text());
            });
            ui.add_space(6.0);
        }
    }
}

fn show_brief(ui: &mut egui::Ui, b: &Brief) {
    if b.lines.is_empty() && b.items.is_empty() {
        return;
    }
    let done = b.items.iter().filter(|i| i.done).count();
    let title = if b.items.is_empty() { "Briefing".to_string() } else { format!("Briefing \u{b7} {done} of {} checked", b.items.len()) };
    egui::Frame::new()
        .fill(BRIEF.gamma_multiply(0.11))
        .stroke(Stroke::new(1.0, BRIEF.gamma_multiply(0.33)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin { left: 14, right: 14, top: 9, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::icon("\u{E8BD}", 13.0).color(BRIEF));
                ui.label(RichText::new(title).family(theme::bold()).size(13.0).color(BRIEF));
            });
            for line in &b.lines {
                // "Found:", "Now:", "Next:" in the briefing's ink
                let colon = line.find(':').filter(|c| *c > 0 && line[..*c].chars().count() < 12);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    match colon {
                        Some(c) => {
                            ui.label(RichText::new(&line[..=c]).family(theme::bold()).size(14.0).color(BRIEF));
                            crate::rtl::label(ui, &line[c + 1..], egui::FontId::proportional(14.0), theme::text());
                        }
                        None => {
                            crate::rtl::label(ui, line, egui::FontId::proportional(14.0), theme::text());
                        }
                    }
                });
            }
            if !b.items.is_empty() {
                ui.add_space(4.0);
                for it in &b.items {
                    ui.horizontal_wrapped(|ui| {
                        let (glyph, color) = if it.done { ("\u{E73E}", DONE) } else if it.active { ("\u{E768}", BRIEF) } else { ("\u{E739}", theme::muted()) };
                        ui.label(theme::icon(glyph, 12.0).color(color));
                        let mut t = RichText::new(&it.text).size(13.5).color(if it.done { theme::muted() } else { theme::text() });
                        if it.active {
                            t = t.family(theme::bold());
                        }
                        ui.label(t);
                    });
                }
            }
        });
    ui.add_space(6.0);
}

fn labels(v: &Value, n: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let l = one_line(x, 180);
        if !l.is_empty() && !out.contains(&l) {
            out.push(l);
        }
        if out.len() >= n {
            break;
        }
    }
    out
}

fn wrapped(ui: &mut egui::Ui, text: &str, color: Color32, strong: bool) {
    let size = if strong { 14.0 } else { 13.5 };
    let mut t = RichText::new(text).size(size).color(color);
    if strong {
        t = t.family(theme::bold());
    }
    ui.add(egui::Label::new(t).wrap());
}

/// Guidance, references, worker results and specialists the host recorded. Visible with the plan folded.
fn show_activity(ui: &mut egui::Ui, r: &Review) {
    let a = &r.activity;
    if !a.is_object() {
        return;
    }
    let guides = labels(&a["guides"], 32);
    let excerpts = labels(&a["excerpts"], 32);
    let results = labels(&a["worker_results"], 32);
    let refs: Vec<&Value> = a["references"].as_array().into_iter().flatten().filter(|v| v.is_object()).take(16).collect();
    let roles: Vec<(String, String)> = a["specialists"].as_object().into_iter().flatten().take(12).filter_map(|(k, v)| v.as_str().map(|x| (k.clone(), x.to_string()))).collect();
    if guides.is_empty() && excerpts.is_empty() && results.is_empty() && refs.is_empty() && roles.is_empty() {
        return;
    }
    let start = ui.cursor().min;
    let inner = egui::Frame::new().fill(ICE.gamma_multiply(0.035)).inner_margin(Margin { left: 13, right: 8, top: 6, bottom: 6 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !guides.is_empty() {
            wrapped(ui, &format!("Guidance sent to worker   \u{b7}   {}", guides.len()), MINT, true);
            ui.horizontal_wrapped(|ui| {
                for g in &guides {
                    ui.label(RichText::new(g).size(13.0).color(SOFT));
                    ui.add_space(10.0);
                }
            });
        }
        if !excerpts.is_empty() {
            wrapped(ui, &format!("Reference excerpts   \u{b7}   {}", excerpts.join("  \u{b7}  ")), MINT, true);
        }
        for w in &results {
            wrapped(ui, w, PURPLE, false);
        }
        let folder = r.folder.clone().unwrap_or_default();
        for (k, rf) in refs.iter().enumerate() {
            let n = k + 1;
            let count = |key: &str| rf[key].as_u64().unwrap_or(0).min(10000);
            wrapped(ui, &format!("Reference {n}   \u{b7}   {} marks   \u{b7}   {} close-ups", count("marks"), count("zones")), ICE, true);
            let sheets = labels(&rf["sheets"], 32);
            if !sheets.is_empty() {
                wrapped(ui, &format!("Filters   \u{b7}   Even lighting, sharpening and local threshold   \u{b7}   {}", sheets.join(", ")), SOFT, false);
            }
            for f in labels(&rf["failures"], 32) {
                wrapped(ui, &f, AMBER, false);
            }
            if folder.is_empty() {
                continue;
            }
            let base = format!("{}\\image-{n}\\", norm(&folder));
            ui.horizontal_wrapped(|ui| {
                for p in r.images.iter().filter(|p| norm(p).starts_with(&base)) {
                    let path = std::path::Path::new(p);
                    let name = path.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                    let tag = if name == "sheet" { path.parent().and_then(|d| d.file_name()).map(|x| x.to_string_lossy().to_string()).unwrap_or_default() } else { String::new() };
                    if name != "blueprint-ref" && !tag.starts_with("lens-M") {
                        continue;
                    }
                    let label = if tag.is_empty() { "Blueprint".to_string() } else { format!("Filters {}", &tag[5..]) };
                    if ui.button(RichText::new(format!("\u{E91B}  {label}")).family(theme::icons()).size(12.5).color(ICE)).clicked() && review_folder(&r.task, &folder).is_some() {
                        crate::viewer::open(ui.ctx(), p);
                    }
                }
            });
        }
        for (role, summary) in &roles {
            wrapped(ui, &format!("{role}   \u{b7}   {}", one_line(summary, 240)), if summary.starts_with("No usable") { AMBER } else { PURPLE }, false);
        }
    });
    let rect = inner.response.rect;
    ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(start.x, rect.top()), egui::pos2(start.x + 2.0, rect.bottom())), 0.0, ICE.gamma_multiply(0.56));
}

fn show_review(ui: &mut egui::Ui, r: &mut Review, local: u64, i: usize, actions: &mut Vec<Action>) {
    let (label, glyph, color) = mark(&r.stage);
    let hint = r.history.last().map(|s| s.info.clone()).filter(|x| !x.is_empty()).unwrap_or_else(|| r.model.clone());
    let head = format!("{glyph}  {label}");
    egui::Frame::new()
        .fill(theme::bg2())
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.3)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::CollapsingHeader::new(RichText::new(head).family(theme::icons()).size(12.5).color(color))
                .id_salt(("review", local, i, r.task.as_str()))
                .default_open(false)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt(("review-body", local, i)).max_height(385.0).show(ui, |ui| review_details(ui, r, actions));
                });
            if !hint.is_empty() {
                ui.add(egui::Label::new(RichText::new(hint).size(11.5).color(theme::muted())).truncate());
            }
        });
    show_activity(ui, r);
    ui.add_space(4.0);
}

fn review_details(ui: &mut egui::Ui, r: &Review, actions: &mut Vec<Action>) {
    if !r.skills.is_empty() {
        wrapped(ui, &format!("Planned checks   {}", r.skills), MINT, false);
        ui.add_space(3.0);
    }
    for step in &r.history {
        let (label, _, color) = mark(&step.stage);
        let mut heading = step.label.clone();
        if step.state != "Done" && !label.eq_ignore_ascii_case(&step.state) {
            heading = format!("{heading}    \u{b7}    {}", step.state);
        }
        wrapped(ui, &heading, color, true);
        if !step.details.trim().is_empty() {
            crate::rtl::label(ui, &step.details, egui::FontId::proportional(13.5), theme::text());
        }
    }
    ui.horizontal_wrapped(|ui| {
        if !r.notes.is_empty() && ui.button(RichText::new(format!("{}  Copy review", ic::COPY)).family(theme::icons()).size(12.5).color(ICE)).clicked() {
            ui.ctx().copy_text(r.notes.clone());
            actions.push(Action::Toast("Review copied".into()));
        }
        // the review's own folder and pictures (local chats only; checked again on click)
        if let Some(folder) = r.folder.clone() {
            if ui.button(RichText::new(format!("{}  Review folder", ic::FOLDER)).family(theme::icons()).size(12.5).color(AMBER)).clicked() && review_folder(&r.task, &folder).is_some() {
                let _ = std::process::Command::new("explorer").arg(&folder).spawn();
            }
            for d in &r.docs {
                let name = std::path::Path::new(d).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                if ui.button(RichText::new(format!("{}  {name}", ic::FILE)).family(theme::icons()).size(12.5).color(ICE)).clicked() && review_folder(&r.task, &folder).is_some() && std::path::Path::new(d).is_file() {
                    crate::viewer::open(ui.ctx(), d);
                }
            }
            // one group per picture folder (a lens sheet counts with its picture)
            let group_of = |p: &str| {
                let path = std::path::Path::new(p);
                let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                let lens = path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("sheet.png")) && dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with("lens-M"));
                norm(&if lens { dir.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default() } else { dir.to_string_lossy().to_string() })
            };
            let mut groups: Vec<String> = Vec::new();
            for p in &r.images {
                let g = group_of(p);
                if !groups.contains(&g) {
                    groups.push(g.clone());
                }
                let n = groups.iter().position(|x| *x == g).unwrap_or(0) + 1;
                let path = std::path::Path::new(p);
                let name = path.file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                let mut label = match name.as_str() {
                    "clean" => "Original".to_string(),
                    "blueprint-ref" => "Blueprint".to_string(),
                    "sheet" => {
                        let dir = path.parent().and_then(|d| d.file_name()).map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                        if !dir.starts_with("lens-M") {
                            continue;
                        }
                        format!("Lettering {}", &dir[5..])
                    }
                    _ => continue,
                };
                if n > 1 {
                    label = format!("{label} {n}");
                }
                let c = if name == "clean" { MINT } else { ICE };
                if ui.button(RichText::new(format!("\u{E91B}  {label}")).family(theme::icons()).size(12.5).color(c)).clicked() && review_folder(&r.task, &folder).is_some() {
                    crate::viewer::open(ui.ctx(), p);
                }
            }
        }
    });
    if !r.notes.is_empty() {
        ui.add_space(4.0);
        crate::md::render(ui, &crate::md::parse(&r.notes));
    }
}

/// "Understood as": the translation layer's reading of your message, folded like a tool step.
pub fn translation(ui: &mut egui::Ui, text: &str, local: u64, i: usize) {
    let head = format!("{}  Understood as", "\u{E8C1}");
    egui::CollapsingHeader::new(RichText::new(head).family(theme::icons()).size(12.5).color(BRIEF))
        .id_salt(("understood", local, i))
        .default_open(false)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("understood-body", local, i)).max_height(260.0).show(ui, |ui| {
                crate::md::render(ui, &crate::md::parse(text));
            });
        });
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(one_line(text, 140)).size(12.0).color(theme::muted()))).truncate());
    });
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tab() -> Tab {
        let mut t = Tab::new(1, "x");
        t.opts.insert("model".into(), "local:qwen".into());
        t.busy = true;
        t
    }

    fn briefs(t: &Tab) -> Vec<&Brief> {
        t.items.iter().filter_map(|i| match i {
            Item::Card(c) => match &**c {
                Card::Brief(b) => Some(b),
                _ => None,
            },
            _ => None,
        }).collect()
    }

    #[test]
    fn brief_and_checklist_share_one_card_and_tick_on_approval() {
        let mut t = tab();
        assert!(observe(&mut t, &json!({"type": "studio_brief", "lines": ["Found: the parser", "Now: fixing it"]})));
        assert!(observe(&mut t, &json!({"type": "studio_checklist", "items": [{"text": "a", "done": true}, {"text": "b", "active": true}]})));
        assert_eq!(briefs(&t).len(), 1);
        assert!(observe(&mut t, &json!({"type": "studio_review", "task": "t1", "stage": "approved"})));
        assert!(briefs(&t)[0].items.iter().all(|i| i.done));
        assert!(!observe(&mut t, &json!({"type": "result", "subtype": "success"})));
        assert!(briefs(&t)[0].finished);
    }

    #[test]
    fn empty_brief_is_dropped_and_streaming_reply_stays_last() {
        let mut t = tab();
        t.items.push(Item::Assistant { text: "hello".into(), thinking: String::new(), cache: None, model: None });
        t.open_text = true;
        observe(&mut t, &json!({"type": "studio_brief", "lines": ["Now: x"]}));
        assert!(matches!(t.items.last(), Some(Item::Assistant { .. })));
        let mut u = tab();
        observe(&mut u, &json!({"type": "studio_checklist", "items": []}));
        observe(&mut u, &json!({"type": "result"}));
        assert!(briefs(&u).is_empty());
    }

    #[test]
    fn review_stages_and_pending_close() {
        let mut t = tab();
        observe(&mut t, &json!({"type": "studio_review", "task": "t1", "stage": "planning", "title": "Plan", "text": "steps"}));
        observe(&mut t, &json!({"type": "studio_review", "task": "t1", "stage": "building"}));
        observe(&mut t, &json!({"type": "app_stopped", "text": "stopped"}));
        let r = t.items.iter().find_map(|i| match i {
            Item::Card(c) => match &**c {
                Card::Review(r) => Some(r),
                _ => None,
            },
            _ => None,
        }).unwrap();
        assert_eq!(r.stage, "stopped");
        assert_eq!(r.history.len(), 3);
        assert_eq!(r.history[0].state, "Done");
        assert_eq!(r.history[1].state, "Stopped");
        // late progress after a stop is ignored
        observe(&mut t, &json!({"type": "studio_review", "task": "t1", "stage": "verifying"}));
        assert_eq!(t.items.iter().filter(|i| matches!(i, Item::Card(_))).count(), 1);
    }

    #[test]
    fn review_folder_only_the_engines_own() {
        assert!(review_folder("not-a-guid", "C:\\x").is_none());
        assert!(review_folder("0123456789abcdef0123456789abcdef", "C:\\Windows").is_none());
    }

    #[test]
    fn suggestions_keep_drafts_and_fit_what_is_typed() {
        let mut t = tab();
        t.draft = "I am typing".into();
        offer(&mut t, "Something else");
        assert!(t.suggestion.is_none());
        t.draft.clear();
        offer(&mut t, "  How   can I verify the fix? ");
        assert_eq!(t.suggestion.as_deref(), Some("How can I verify the fix?"));
        t.draft = "how can".into();
        assert!(suggestion_fits(&t));
        t.draft = "why".into();
        assert!(!suggestion_fits(&t));
        offer(&mut tab(), "/compact");
    }

    #[test]
    fn follow_up_reads_the_reply() {
        let mut t = tab();
        t.items.push(Item::User { text: "q".into(), files: Vec::new() });
        t.items.push(Item::Assistant { text: "Here is the code:\n```rust\nfn main() {}\n```\nDone.".into(), thinking: String::new(), cache: None, model: None });
        assert_eq!(follow_up(&t, "").as_deref(), Some("Show me a small test case for this code."));
        assert!(follow_up(&tab(), "short").is_none());
    }
}
