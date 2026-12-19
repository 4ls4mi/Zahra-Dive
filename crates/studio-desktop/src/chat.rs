//! One chat tab in the window and how engine events become messages, tool cards and notes.

use crate::md;
use serde_json::{Map, Value};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoteKind {
    Info,
    Error,
    Stopped,
    Translation,
}

pub struct Rendered {
    pub len: usize,
    pub blocks: Vec<md::Block>,
}

pub enum Item {
    User { text: String, files: Vec<String> },
    Assistant { text: String, thinking: String, cache: Option<Rendered>, model: Option<String> },
    Tool { id: String, name: String, input: String, result: Option<String>, error: bool, agent: bool },
    Note { kind: NoteKind, text: String },
    Media { path: String },
    Done { secs: f64, tps: Option<f64>, out_tokens: u64, cost: Option<f64>, subtype: String, in_tokens: u64 },
    /// briefing and checklist, task review, mid-task answer (cards.rs)
    Card(Box<crate::cards::Card>),
}

/// A permission prompt, a question form or a plan waiting for the user.
pub struct Ask {
    pub request_id: String,
    pub tool: String,
    pub input: Value,
    pub suggestions: Vec<Value>,
    pub answers: Map<String, Value>,
}

#[derive(Default, Clone)]
pub struct Live {
    pub tps: f64,
    pub output: u64,
    pub max: u64,
    /// tokens of this task's finished model calls: a task of quick steps (each done within a second, before the
    /// engine prints a live line) still counts up instead of freezing on the last long reply
    pub finished: u64,
}

/// A message waiting for the running task to finish.
#[derive(Clone, Debug)]
pub struct Queued {
    pub id: u64,
    pub text: String,
    pub files: Vec<String>,
}

pub struct Tab {
    pub local: u64,
    pub id: String,
    pub title: String,
    pub opts: Map<String, Value>,
    pub items: Vec<Item>,
    pub busy: bool,
    pub paused: bool,
    pub status: String,
    pub phase: String,
    pub asks: Vec<Ask>,
    pub live: Live,
    pub last_stats: Option<Value>,
    pub draft: String,
    pub files: Vec<String>,
    pub suggestion: Option<String>,
    /// suggested next messages, shown under the last reply (the first one is also Tab's)
    pub ideas: Vec<String>,
    /// how many items you have seen; `None` until the chat is first shown
    pub read_upto: Option<usize>,
    /// where the "New" line sits: the first item that arrived while you were away
    pub new_from: Option<usize>,
    pub started: Option<Instant>,
    pub streamed: std::collections::HashSet<String>,
    pub open_text: bool,
    /// A saved chat that has not been started yet: (claude session, history key).
    pub dormant: Option<(String, String)>,
    /// The Claude session this chat runs on (from the CLI's init event or the saved chat).
    pub claude: String,
    /// The provider's usage ran out: the message box offers to switch and continue.
    pub limit: Option<String>,
    /// Sub-agents and background tasks still working (by task id), and the ones that finished.
    pub bg: std::collections::BTreeMap<String, BgTask>,
    pub pending_send: Option<(String, Vec<String>)>,
    /// A message that replaces the running reply (attachments, a cloud chat, or Shift held): sent as soon as the
    /// current reply has ended (`/redirect`), as the old Studio did.
    pub after_turn: Option<(String, Vec<String>)>,
    /// Messages written while a task runs: they wait here until it finishes (then go out together),
    /// unless you send one now, add it to the running task, or remove it.
    pub queued: Vec<Queued>,
    pub next_queued: u64,
    /// after Stop the waiting messages stay until you send them
    pub hold_queue: bool,
    pub unread: bool,
    /// new replies and prompts you have not seen (the taskbar badge adds these up)
    pub notes: u32,
    pub side: Side,
    /// The local model needs more free memory to go on (the engine's `ram_low`).
    pub ram: Option<RamLow>,
}

/// "Your PC is short of memory": the programs using the most, each with an End button.
#[derive(Clone, Debug, Default)]
pub struct RamLow {
    /// MB free now, and MB the model needs free to go on
    pub free: u64,
    pub need: u64,
    pub programs: Vec<(String, u64)>,
    pub status: String,
    /// a program was ended, or you chose to wait: the buttons are done
    pub settled: bool,
}

/// A sub-agent or background task the CLI reported.
#[derive(Clone, Debug)]
pub struct BgTask {
    /// the sub-agent's kind ("Explore", "general-purpose"…), or "task" for a background command
    pub kind: String,
    pub desc: String,
    /// its latest progress line
    pub last: String,
    pub started: Instant,
    pub done: bool,
    pub tools: u64,
    pub tokens: u64,
}

#[derive(Default)]
pub struct Side {
    pub open: bool,
    pub draft: String,
    pub items: Vec<(bool, String)>,
    pub waiting: bool,
    /// the answer as it streams in (local chats)
    pub partial: Option<String>,
    /// the question being answered now, its model, and whether it drafts a request for the main chat
    pub pending: Option<(String, String, bool)>,
    /// earlier questions and answers with the model they were asked of (sent back as history)
    pub log: Vec<(String, String, String)>,
    /// a request for the main chat, ready to review and send
    pub for_main: Option<String>,
}

/// "Tell the main chat…", "/main …" or the Arabic forms: the side answer becomes a request to review
/// and send to the main chat (the WPF Studio's WantsMainDraft).
pub fn wants_main_draft(q: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)^(?:/main\s+|(?:(?:please|now|can you|could you|go ahead and|ok|yes)[, ]+)*(?:tell|send|forward|pass|relay|convey|ask|share|submit)\b[^\n]{0,180}?\b(?:the |my )?main (?:chat|assistant|agent|conversation|thread)\b|(?:(?:ممكن|لو سمحت|طيب|تمام|دلوقتي)\s+)*(?:ابعت|ابعث|أرسل|ارسل|قول|بلغ|بلّغ|انقل).{0,140}?(?:الشات|شات|المحادثة|محادثة|المساعد|مساعد)\s*(?:الرئيسي|الأساسي|الاساسي))").unwrap()
    })
    .is_match(q)
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn short(text: &str, n: usize) -> String {
    let t: String = text.chars().take(n).collect();
    if text.chars().count() > n { format!("{t}\u{2026}") } else { t }
}

/// One-line summary of a tool call's input, as the WPF app shows it.
pub fn tool_summary(name: &str, input: &Value) -> String {
    let pick = ["command", "file_path", "path", "pattern", "url", "query", "description", "prompt", "skill"];
    for k in pick {
        if let Some(v) = input.get(k).and_then(Value::as_str) {
            return short(v.lines().next().unwrap_or_default(), 160);
        }
    }
    if name == "TodoWrite" {
        let n = input.get("todos").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
        return format!("{n} steps");
    }
    let t = input.to_string();
    if t == "{}" { String::new() } else { short(&t, 160) }
}

fn result_text(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|p| match p.get("type").and_then(Value::as_str) {
                Some("text") => p.get("text").and_then(Value::as_str).map(str::to_string),
                Some("image") => Some("[image]".into()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

impl Tab {
    pub fn new(local: u64, title: &str) -> Self {
        Self {
            local,
            id: String::new(),
            title: title.to_string(),
            opts: Map::new(),
            items: Vec::new(),
            busy: false,
            paused: false,
            status: String::new(),
            phase: String::new(),
            asks: Vec::new(),
            live: Live::default(),
            last_stats: None,
            draft: String::new(),
            files: Vec::new(),
            notes: 0,
            suggestion: None,
            ideas: Vec::new(),
            read_upto: None,
            new_from: None,
            started: None,
            streamed: Default::default(),
            open_text: false,
            dormant: None,
            claude: String::new(),
            limit: None,
            bg: Default::default(),
            pending_send: None,
            after_turn: None,
            queued: Vec::new(),
            next_queued: 0,
            hold_queue: false,
            unread: false,
            side: Side::default(),
            ram: None,
        }
    }

    pub fn model(&self) -> String {
        s(&Value::Object(self.opts.clone()), "model")
    }

    pub fn is_local(&self) -> bool {
        self.model().starts_with("local:")
    }

    /// A file card for this file, once per chat (a picture that changed shows again).
    fn show_media(&mut self, path: String) {
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
        if self.streamed.insert(format!("media|{}|{stamp}", path.to_lowercase())) {
            self.items.push(Item::Media { path });
            self.open_text = false;
        }
    }

    fn assistant(&mut self) -> &mut Item {
        if !self.open_text || !matches!(self.items.last(), Some(Item::Assistant { .. })) {
            self.items.push(Item::Assistant { text: String::new(), thinking: String::new(), cache: None, model: None });
            self.open_text = true;
        }
        self.items.last_mut().expect("just pushed")
    }

    fn tool_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.items.iter_mut().rev().find(|i| matches!(i, Item::Tool { id: x, .. } if x == id))
    }

    fn note(&mut self, kind: NoteKind, text: &str) {
        if !text.trim().is_empty() {
            self.items.push(Item::Note { kind, text: text.trim().to_string() });
            self.open_text = false;
        }
    }

    /// Apply one engine event.
    pub fn apply(&mut self, ev: &Value) {
        if crate::cards::observe(self, ev) {
            return;
        }
        let kind = s(ev, "type");
        let top = ev.get("parent_tool_use_id").is_none_or(Value::is_null);
        match kind.as_str() {
            "stream_event" if top => {
                let e = &ev["event"];
                match s(e, "type").as_str() {
                    "message_start" => {
                        if let Some(id) = e.pointer("/message/id").and_then(Value::as_str) {
                            self.streamed.insert(id.to_string());
                        }
                        self.open_text = false;
                        self.phase = "Thinking".into();
                    }
                    "content_block_start" => {
                        let b = &e["content_block"];
                        match s(b, "type").as_str() {
                            "tool_use" => {
                                self.items.push(Item::Tool { id: s(b, "id"), name: s(b, "name"), input: String::new(), result: None, error: false, agent: false });
                                self.open_text = false;
                                self.phase = format!("Using {}", s(b, "name"));
                            }
                            "thinking" => {
                                self.assistant();
                                self.phase = "Thinking".into();
                            }
                            _ => {
                                self.assistant();
                                self.phase = "Writing".into();
                            }
                        }
                    }
                    "content_block_delta" => {
                        let d = &e["delta"];
                        match s(d, "type").as_str() {
                            "text_delta" => {
                                if let Item::Assistant { text, .. } = self.assistant() {
                                    text.push_str(d.get("text").and_then(Value::as_str).unwrap_or_default());
                                }
                            }
                            "thinking_delta" => {
                                if let Item::Assistant { thinking, .. } = self.assistant() {
                                    thinking.push_str(d.get("thinking").and_then(Value::as_str).unwrap_or_default());
                                }
                            }
                            "input_json_delta" => {
                                if let Some(Item::Tool { input, .. }) = self.items.iter_mut().rev().find(|i| matches!(i, Item::Tool { result: None, .. })) {
                                    input.push_str(d.get("partial_json").and_then(Value::as_str).unwrap_or_default());
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            "assistant" => {
                let model = ev.pointer("/message/model").and_then(Value::as_str).map(str::to_string);
                let was_streamed = ev.pointer("/message/id").and_then(Value::as_str).is_some_and(|id| self.streamed.contains(id));
                let parts = ev.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
                for p in parts {
                    match s(&p, "type").as_str() {
                        "text" if top && !was_streamed => {
                            if let Item::Assistant { text, .. } = self.assistant() {
                                text.push_str(&s(&p, "text"));
                            }
                        }
                        "tool_use" => {
                            let id = s(&p, "id");
                            let input = p.get("input").cloned().unwrap_or(Value::Null);
                            let summary = tool_summary(&s(&p, "name"), &input);
                            if let Some(Item::Tool { input: i, .. }) = self.tool_mut(&id) {
                                *i = summary;
                            } else {
                                self.items.push(Item::Tool { id, name: s(&p, "name"), input: summary, result: None, error: false, agent: !top });
                                self.open_text = false;
                            }
                        }
                        _ => {}
                    }
                }
                if top {
                    if let Some(Item::Assistant { model: m, .. }) = self.items.iter_mut().rev().find(|i| matches!(i, Item::Assistant { .. })) {
                        *m = model;
                    }
                }
            }
            "user" => {
                let parts = ev.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
                for p in parts {
                    if s(&p, "type") == "tool_result" {
                        let id = s(&p, "tool_use_id");
                        let text = result_text(&p);
                        let mut err = p.get("is_error").is_some_and(|v| v == true);
                        // the Studio's own step-order checks (read the photo first, ...) are guidance, not failures
                        let text = match studio_check(&text) {
                            Some(t) if err => {
                                err = false;
                                t
                            }
                            _ => text,
                        };
                        if let Some(Item::Tool { result, error, .. }) = self.tool_mut(&id) {
                            *result = Some(short(&text, 4000));
                            *error = err;
                        }
                        // screenshots the tool returned, and pictures it just wrote on this PC
                        let mut shots = p.get("content").map(crate::shots::inline).unwrap_or_default();
                        if self.is_local() && !err {
                            shots.extend(crate::shots::tool_files(&text));
                        }
                        for f in shots {
                            self.show_media(f);
                        }
                    }
                }
                self.phase = "Working".into();
            }
            "result" if top => {
                self.busy = false;
                self.open_text = false;
                self.phase.clear();
                let secs = ev.get("duration_ms").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0;
                let out = ev.pointer("/usage/output_tokens").and_then(Value::as_u64).unwrap_or(0);
                let in_tokens = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]
                    .iter()
                    .filter_map(|k| ev.get("usage").and_then(|u| u.get(*k)).and_then(Value::as_u64))
                    .sum::<u64>();
                let tps = Some(self.live.tps).filter(|t| *t > 0.0).or_else(|| self.last_stats.take().and_then(|v| v.get("tps").and_then(Value::as_f64)));
                let cost = ev.get("total_cost_usd").and_then(Value::as_f64).filter(|_| !self.is_local());
                let subtype = s(ev, "subtype");
                if ev.get("is_error").is_some_and(|v| v == true) {
                    let r = s(ev, "result");
                    self.note(NoteKind::Error, if r.is_empty() { "The reply ended with an error." } else { &r });
                }
                // files the answer shares on this PC get a card each
                if self.is_local()
                    && let Some(Item::Assistant { text, .. }) = self.items.iter().rev().find(|i| matches!(i, Item::Assistant { .. }))
                {
                    for f in crate::shots::shared_files(&text.clone()) {
                        self.show_media(f);
                    }
                }
                self.items.push(Item::Done { secs, tps, out_tokens: out, cost, subtype, in_tokens });
                self.started = None;
                self.live = Live::default();
                self.unread = true;
            }
            "control_request" => {
                let req = &ev["request"];
                if s(req, "subtype") == "can_use_tool" {
                    self.asks.push(Ask {
                        request_id: s(ev, "request_id"),
                        tool: s(req, "tool_name"),
                        input: req.get("input").cloned().unwrap_or(Value::Null),
                        suggestions: req.get("permission_suggestions").and_then(Value::as_array).cloned().unwrap_or_default(),
                        answers: Map::new(),
                    });
                    self.phase = "Waiting for you".into();
                }
            }
            "model_stats" => {
                if ev.get("live").is_some_and(|v| v == true) {
                    let tps = ev.get("tps").and_then(Value::as_f64).unwrap_or(0.0);
                    self.live = Live {
                        // a call's first line reads 0 t/s: keep the last real speed
                        tps: if tps > 0.0 { tps } else { self.live.tps },
                        output: self.live.finished + ev.get("output").and_then(Value::as_u64).unwrap_or(0),
                        max: ev.get("max").and_then(Value::as_u64).unwrap_or(0),
                        finished: self.live.finished,
                    };
                } else {
                    // a finished model call while the task runs: add its tokens and speed to the live line
                    if self.busy
                        && let Some(out) = ev.get("output").and_then(Value::as_u64)
                    {
                        self.live.finished += out;
                        self.live.output = self.live.finished;
                        if let Some(t) = ev.get("tps").and_then(Value::as_f64).filter(|t| *t > 0.0) {
                            self.live.tps = t;
                        }
                    }
                    // Final numbers can arrive after the result line: fill them in.
                    let tps = ev.get("tps").and_then(Value::as_f64);
                    if let Some(Item::Done { tps: slot @ None, .. }) = self.items.last_mut() {
                        *slot = tps;
                    }
                    self.last_stats = Some(ev.clone());
                }
            }
            "app" => self.status = s(ev, "text"),
            "app_note" => self.note(NoteKind::Info, &s(ev, "text")),
            "ram_low" => {
                let programs = ev["programs"].as_array().into_iter().flatten().map(|p| (s(p, "name"), p["mb"].as_u64().unwrap_or(0))).filter(|p| !p.0.is_empty()).collect();
                self.ram = Some(RamLow { free: ev["free"].as_u64().unwrap_or(0), need: ev["need"].as_u64().unwrap_or(0), programs, status: String::new(), settled: false });
            }
            "translation" => self.note(NoteKind::Translation, &s(ev, "text")),
            "app_error" => {
                self.busy = false;
                self.note(NoteKind::Error, &s(ev, "text"));
            }
            "app_stopped" | "app_exit" => {
                self.busy = false;
                self.phase.clear();
                self.asks.clear();
                self.note(NoteKind::Stopped, &s(ev, "text"));
            }
            "limit" => {
                self.limit = Some(s(ev, "text"));
                self.note(NoteKind::Error, &format!("Usage limit reached: {}", s(ev, "text")));
            }
            "stderr" => {
                let t = s(ev, "text");
                if t.to_lowercase().contains("error") && !t.contains("unrecognized_model") {
                    self.note(NoteKind::Error, &t);
                }
            }
            "studio_steer" => self.note(NoteKind::Info, if s(ev, "stage") == "queued" {
                "Added to the plan. Work starts with it."
            } else {
                "Delivered. It is applied at the next step, without stopping."
            }),
            "system" => match s(ev, "subtype").as_str() {
                "compact_boundary" => self.note(NoteKind::Info, "The conversation was compacted to keep going."),
                st @ ("task_started" | "task_progress" | "task_notification") => self.background(st, ev),
                "init" => {
                    self.status = format!("Connected · {}", s(ev, "model"));
                    let sid = s(ev, "session_id");
                    if !sid.is_empty() {
                        self.claude = sid;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// Load a saved conversation (`/api/transcript`).
    pub fn load_transcript(&mut self, messages: &[Value]) {
        self.items.clear();
        for m in messages {
            let text = s(m, "text");
            match s(m, "role").as_str() {
                "user" => self.items.push(Item::User { text, files: Vec::new() }),
                "assistant" => self.items.push(Item::Assistant { text, thinking: String::new(), cache: None, model: m.get("model").and_then(Value::as_str).map(str::to_string) }),
                "tool" => self.items.push(Item::Note { kind: NoteKind::Info, text }),
                "media" => self.items.push(Item::Media { path: s(m, "path") }),
                _ => {}
            }
        }
        self.open_text = false;
    }

    /// A Markdown copy of what is on screen.
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# {}\n\n", self.title);
        for i in &self.items {
            match i {
                Item::User { text, .. } => out.push_str(&format!("## You\n\n{text}\n\n")),
                Item::Assistant { text, .. } if !text.is_empty() => out.push_str(&format!("## Assistant\n\n{text}\n\n")),
                Item::Tool { name, input, .. } => out.push_str(&format!("> tool `{name}`: {input}\n\n")),
                _ => {}
            }
        }
        out
    }
}

impl Tab {
    /// How many sub-agents and background tasks are still working.
    pub fn helpers(&self) -> usize {
        self.bg.values().filter(|b| !b.done).count()
    }

    /// The CLI's `system/task_*` events: a helper started, made progress, or finished.
    fn background(&mut self, st: &str, ev: &Value) {
        let id = s(ev, "task_id");
        if id.is_empty() {
            return;
        }
        let kind = {
            let k = s(ev, "subagent_type");
            if k.is_empty() { self.bg.get(&id).map(|b| b.kind.clone()).unwrap_or_else(|| "task".into()) } else { k }
        };
        let b = self.bg.entry(id.clone()).or_insert_with(|| BgTask { kind: kind.clone(), desc: s(ev, "description"), last: String::new(), started: Instant::now(), done: false, tools: 0, tokens: 0 });
        if let Some(u) = ev.get("usage") {
            b.tools = u["tool_uses"].as_u64().unwrap_or(b.tools);
            b.tokens = u["total_tokens"].as_u64().unwrap_or(b.tokens);
        }
        match st {
            "task_progress" => {
                let d = s(ev, "description");
                if !d.is_empty() {
                    b.last = d;
                }
            }
            "task_notification" => {
                let status = s(ev, "status");
                if status != "running" && status != "pending" && !b.done {
                    b.done = true;
                    let secs = b.started.elapsed().as_secs();
                    let who = if b.kind == "task" { "Background task".to_string() } else { format!("Sub-agent {}", b.kind.rsplit(':').next().unwrap_or(&b.kind)) };
                    let what = if b.desc.is_empty() { String::new() } else { format!(" ({})", short(&b.desc, 60)) };
                    let sum = s(ev, "summary");
                    let tail = if sum.is_empty() { String::new() } else { format!(": {}", short(&sum, 300)) };
                    let kind = if status == "completed" { NoteKind::Info } else { NoteKind::Error };
                    let text = format!("{who}{what} {status} after {}:{:02}{tail}", secs / 60, secs % 60);
                    self.note(kind, &text);
                }
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod bg_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn helpers_are_counted_until_they_finish() {
        let mut t = Tab::new(1, "x");
        t.apply(&json!({"type": "system", "subtype": "task_started", "task_id": "a", "subagent_type": "Explore", "description": "find the parser"}));
        t.apply(&json!({"type": "system", "subtype": "task_started", "task_id": "b", "description": "npm test"}));
        assert_eq!(t.helpers(), 2);
        t.apply(&json!({"type": "system", "subtype": "task_progress", "task_id": "a", "description": "Reading src/parse.rs"}));
        assert_eq!(t.bg["a"].last, "Reading src/parse.rs");
        t.apply(&json!({"type": "system", "subtype": "task_notification", "task_id": "a", "status": "completed", "summary": "parse() is in src/parse.rs"}));
        assert_eq!(t.helpers(), 1);
        let said = t.items.iter().any(|i| matches!(i, Item::Note { text, .. } if text.contains("Sub-agent Explore") && text.contains("parse() is in src/parse.rs")));
        assert!(said);
        t.apply(&json!({"type": "system", "subtype": "task_notification", "task_id": "b", "status": "failed"}));
        assert_eq!(t.helpers(), 0);
    }
}
/// A tool call the Studio held back to keep the task in order (a PreToolUse hook refusal, such as
/// "read the photo close-ups before writing the scene"): shown as a Studio check, not as an error.
pub(crate) const STUDIO_CHECK: &str = "Studio check: ";
pub(crate) fn studio_check(text: &str) -> Option<String> {
    let t = text.trim_start();
    let rest = t.strip_prefix("PreToolUse:")?;
    let at = rest.find("hook error:")?;
    let why = rest[at + "hook error:".len()..].trim();
    // the real-input guard is a refusal the user should see as one
    if why.is_empty() || why.contains("real-input") || why.contains("real mouse") {
        return None;
    }
    Some(format!("{STUDIO_CHECK}{why}"))
}

#[cfg(test)]
mod studio_check_tests {
    use super::studio_check;
    #[test]
    fn study_first_hold_is_a_check_not_an_error() {
        let t = "PreToolUse:Write hook error: Study the photo before building. Still unread (11 of 11): a.png";
        assert_eq!(studio_check(t).as_deref(), Some("Studio check: Study the photo before building. Still unread (11 of 11): a.png"));
        assert!(studio_check("Only the user can turn real mouse/keyboard input on.").is_none());
        assert!(studio_check("PreToolUse:Bash hook error: Only the user can turn real mouse/keyboard input on.").is_none());
        assert!(studio_check("File does not exist.").is_none());
    }
}
