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
    Done { secs: f64, tps: Option<f64>, out_tokens: u64, cost: Option<f64>, subtype: String },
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
    pub started: Option<Instant>,
    pub streamed: std::collections::HashSet<String>,
    pub open_text: bool,
    /// A saved chat that has not been started yet: (claude session, history key).
    pub dormant: Option<(String, String)>,
    pub pending_send: Option<(String, Vec<String>)>,
    pub unread: bool,
    pub side: Side,
}

#[derive(Default)]
pub struct Side {
    pub open: bool,
    pub draft: String,
    pub items: Vec<(bool, String)>,
    pub waiting: bool,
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
            suggestion: None,
            started: None,
            streamed: Default::default(),
            open_text: false,
            dormant: None,
            pending_send: None,
            unread: false,
            side: Side::default(),
        }
    }

    pub fn model(&self) -> String {
        s(&Value::Object(self.opts.clone()), "model")
    }

    pub fn is_local(&self) -> bool {
        self.model().starts_with("local:")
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
                        let err = p.get("is_error").is_some_and(|v| v == true);
                        if let Some(Item::Tool { result, error, .. }) = self.tool_mut(&id) {
                            *result = Some(short(&text, 4000));
                            *error = err;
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
                let tps = Some(self.live.tps).filter(|t| *t > 0.0).or_else(|| self.last_stats.take().and_then(|v| v.get("tps").and_then(Value::as_f64)));
                let cost = ev.get("total_cost_usd").and_then(Value::as_f64).filter(|_| !self.is_local());
                let subtype = s(ev, "subtype");
                if ev.get("is_error").is_some_and(|v| v == true) {
                    let r = s(ev, "result");
                    self.note(NoteKind::Error, if r.is_empty() { "The reply ended with an error." } else { &r });
                }
                self.items.push(Item::Done { secs, tps, out_tokens: out, cost, subtype });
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
                    self.live = Live {
                        tps: ev.get("tps").and_then(Value::as_f64).unwrap_or(0.0),
                        output: ev.get("output").and_then(Value::as_u64).unwrap_or(0),
                        max: ev.get("max").and_then(Value::as_u64).unwrap_or(0),
                    };
                } else {
                    // Final numbers can arrive after the result line: fill them in.
                    let tps = ev.get("tps").and_then(Value::as_f64);
                    if let Some(Item::Done { tps: slot @ None, .. }) = self.items.last_mut() {
                        *slot = tps;
                    }
                    self.last_stats = Some(ev.clone());
                }
            }
            "prompt_suggestion" => {
                let t = s(ev, "suggestion");
                if !t.is_empty() {
                    self.suggestion = Some(t);
                }
            }
            "app" => self.status = s(ev, "text"),
            "app_note" => self.note(NoteKind::Info, &s(ev, "text")),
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
            "limit" => self.note(NoteKind::Error, &format!("Usage limit reached: {}", s(ev, "text"))),
            "stderr" => {
                let t = s(ev, "text");
                if t.to_lowercase().contains("error") && !t.contains("unrecognized_model") {
                    self.note(NoteKind::Error, &t);
                }
            }
            "studio_steer" => self.note(NoteKind::Info, &format!("Sent into the running task: {}", s(ev, "text"))),
            "system" => match s(ev, "subtype").as_str() {
                "compact_boundary" => self.note(NoteKind::Info, "The conversation was compacted to keep going."),
                "init" => self.status = format!("Connected · {}", s(ev, "model")),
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
