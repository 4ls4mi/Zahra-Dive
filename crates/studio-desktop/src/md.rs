//! Markdown for replies: headings, lists, task lists, tables, quotes and callouts, code blocks
//! with copy, links, and ```chart blocks drawn as bar, line, pie or donut charts.

use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, FontId, RichText, Stroke};
use pulldown_cmark::{BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    Code { lang: String, text: String },
    Chart(Value),
    List { start: Option<u64>, items: Vec<Vec<Block>> },
    Quote { kind: Option<BlockQuoteKind>, blocks: Vec<Block> },
    Rule,
    Table { head: Vec<Vec<Span>>, rows: Vec<Vec<Vec<Span>>> },
}

enum Container {
    Root(Vec<Block>),
    Quote(Option<BlockQuoteKind>, Vec<Block>),
    List(Option<u64>, Vec<Vec<Block>>),
    Item(Vec<Block>),
}

impl Container {
    fn blocks(&mut self) -> Option<&mut Vec<Block>> {
        match self {
            Container::Root(b) | Container::Quote(_, b) | Container::Item(b) => Some(b),
            Container::List(..) => None,
        }
    }
}

#[derive(Default)]
struct Style {
    bold: u32,
    italic: u32,
    strike: u32,
    link: Option<String>,
}

pub fn parse(text: &str) -> Vec<Block> {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_GFM;
    let mut stack = vec![Container::Root(Vec::new())];
    let mut spans: Vec<Span> = Vec::new();
    let mut style = Style::default();
    let mut code: Option<(String, String)> = None;
    let mut heading: Option<u8> = None;
    let mut table: Option<(Vec<Vec<Span>>, Vec<Vec<Vec<Span>>>, bool)> = None;
    let mut row: Vec<Vec<Span>> = Vec::new();

    fn push(stack: &mut [Container], b: Block) {
        for c in stack.iter_mut().rev() {
            if let Some(v) = c.blocks() {
                v.push(b);
                return;
            }
        }
    }
    fn flush(stack: &mut [Container], spans: &mut Vec<Span>) {
        if spans.iter().any(|s| !s.text.trim().is_empty()) {
            push(stack, Block::Para(std::mem::take(spans)));
        }
        spans.clear();
    }

    for ev in Parser::new_ext(text, opts) {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {}
                Tag::Heading { level, .. } => {
                    heading = Some(match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        _ => 4,
                    })
                }
                Tag::BlockQuote(kind) => {
                    flush(&mut stack, &mut spans);
                    stack.push(Container::Quote(kind, Vec::new()));
                }
                Tag::CodeBlock(kind) => {
                    flush(&mut stack, &mut spans);
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or_default().to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    flush(&mut stack, &mut spans);
                    stack.push(Container::List(start, Vec::new()));
                }
                Tag::Item => stack.push(Container::Item(Vec::new())),
                Tag::Table(_) => table = Some((Vec::new(), Vec::new(), true)),
                Tag::TableHead => row.clear(),
                Tag::TableRow => row.clear(),
                Tag::TableCell => spans.clear(),
                Tag::Emphasis => style.italic += 1,
                Tag::Strong => style.bold += 1,
                Tag::Strikethrough => style.strike += 1,
                Tag::Link { dest_url, .. } => style.link = Some(dest_url.to_string()),
                Tag::Image { dest_url, .. } => spans.push(Span { text: format!("[image: {dest_url}]"), italic: true, ..Default::default() }),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => flush(&mut stack, &mut spans),
                TagEnd::Heading(_) => {
                    let lvl = heading.take().unwrap_or(3);
                    push(&mut stack, Block::Heading(lvl, std::mem::take(&mut spans)));
                }
                TagEnd::BlockQuote(_) => {
                    flush(&mut stack, &mut spans);
                    if let Some(Container::Quote(kind, blocks)) = stack.pop() {
                        push(&mut stack, Block::Quote { kind, blocks });
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some((lang, text)) = code.take() {
                        let b = if lang.eq_ignore_ascii_case("chart") {
                            serde_json::from_str::<Value>(&text).map(Block::Chart).unwrap_or(Block::Code { lang, text })
                        } else {
                            Block::Code { lang, text }
                        };
                        push(&mut stack, b);
                    }
                }
                TagEnd::Item => {
                    flush(&mut stack, &mut spans);
                    if let Some(Container::Item(blocks)) = stack.pop()
                        && let Some(Container::List(_, items)) = stack.last_mut()
                    {
                        items.push(blocks);
                    }
                }
                TagEnd::List(_) => {
                    if let Some(Container::List(start, items)) = stack.pop() {
                        push(&mut stack, Block::List { start, items });
                    }
                }
                TagEnd::TableCell => row.push(std::mem::take(&mut spans)),
                TagEnd::TableHead => {
                    if let Some(t) = table.as_mut() {
                        t.0 = std::mem::take(&mut row);
                        t.2 = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = table.as_mut() {
                        t.1.push(std::mem::take(&mut row));
                    }
                }
                TagEnd::Table => {
                    if let Some((head, rows, _)) = table.take() {
                        push(&mut stack, Block::Table { head, rows });
                    }
                }
                TagEnd::Emphasis => style.italic = style.italic.saturating_sub(1),
                TagEnd::Strong => style.bold = style.bold.saturating_sub(1),
                TagEnd::Strikethrough => style.strike = style.strike.saturating_sub(1),
                TagEnd::Link => style.link = None,
                _ => {}
            },
            Event::Text(t) => {
                if let Some((_, c)) = code.as_mut() {
                    c.push_str(&t);
                } else {
                    spans.push(Span {
                        text: t.to_string(),
                        bold: style.bold > 0 || heading.is_some(),
                        italic: style.italic > 0,
                        strike: style.strike > 0,
                        link: style.link.clone(),
                        code: false,
                    });
                }
            }
            Event::Code(t) => spans.push(Span { text: t.to_string(), code: true, link: style.link.clone(), ..Default::default() }),
            Event::InlineMath(t) | Event::DisplayMath(t) => spans.push(Span { text: t.to_string(), code: true, ..Default::default() }),
            Event::Html(t) | Event::InlineHtml(t) => {
                if code.is_none() {
                    spans.push(Span { text: t.to_string(), ..Default::default() })
                }
            }
            Event::SoftBreak => spans.push(Span { text: " ".into(), ..Default::default() }),
            Event::HardBreak => spans.push(Span { text: "\n".into(), ..Default::default() }),
            Event::Rule => {
                flush(&mut stack, &mut spans);
                push(&mut stack, Block::Rule);
            }
            Event::TaskListMarker(done) => {
                spans.push(Span { text: if done { "\u{2611} ".into() } else { "\u{2610} ".into() }, bold: done, ..Default::default() })
            }
            _ => {}
        }
    }
    // An unfinished stream: show the open code block and pending text too.
    if let Some((lang, text)) = code.take() {
        push(&mut stack, Block::Code { lang, text });
    }
    flush(&mut stack, &mut spans);
    while stack.len() > 1 {
        match stack.pop() {
            Some(Container::Item(blocks)) => {
                if let Some(Container::List(_, items)) = stack.last_mut() {
                    items.push(blocks);
                }
            }
            Some(Container::List(start, items)) => push(&mut stack, Block::List { start, items }),
            Some(Container::Quote(kind, blocks)) => push(&mut stack, Block::Quote { kind, blocks }),
            _ => {}
        }
    }
    match stack.pop() {
        Some(Container::Root(b)) => b,
        _ => Vec::new(),
    }
}

fn spans_ui(ui: &mut egui::Ui, spans: &[Span], size: f32, color: Color32) {
    if crate::rtl::has_rtl(&plain(spans)) {
        // Arabic: wrapped in reading order, each line shown right to left, pieces keep their look
        let pieces: Vec<(&str, FontId)> = spans.iter().map(|s| (s.text.as_str(), span_font(s, size))).collect();
        let laid = crate::rtl::lay_spans(ui, &pieces, ui.available_width());
        let fonts: Vec<FontId> = pieces.iter().map(|p| p.1.clone()).collect();
        crate::rtl::show_rows(ui, &laid, &fonts, |ui, n, text| span_ui(ui, &spans[n], text, size, color, false));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for s in spans {
            span_ui(ui, s, &s.text, size, color, true);
        }
    });
}

/// The font a piece of text is drawn in.
fn span_font(s: &Span, size: f32) -> FontId {
    if s.code {
        theme::mono(size - 1.0)
    } else if s.bold {
        FontId::new(size, theme::bold())
    } else {
        FontId::proportional(size)
    }
}

/// One piece of a paragraph, showing `text` (all of the span, or the part of it on one line).
/// `wrap`: let egui wrap it; otherwise it is already laid out and shown as it is.
fn span_ui(ui: &mut egui::Ui, s: &Span, text: &str, size: f32, color: Color32, wrap: bool) {
    let mut t = RichText::new(text).size(size).color(color);
    if s.bold {
        t = t.family(theme::bold());
    }
    if s.italic {
        t = t.italics();
    }
    if s.strike {
        t = t.strikethrough();
    }
    if s.code {
        t = RichText::new(text).font(theme::mono(size - 1.0)).color(theme::code_ink()).background_color(theme::code_bg());
    }
    let fresh = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("guide-fresh"))).unwrap_or(false);
    if let Some(url) = &s.link {
        let t = crate::rtl::rich(ui, t.color(ui.visuals().hyperlink_color));
        let web = is_web(url);
        let found = if web { None } else { resolve_path(ui.ctx(), url) };
        let tip = match (&found, web) {
            (_, true) => url.clone(),
            (Some(p), _) => format!("Open {}", p.display()),
            (None, _) => format!("Not found on this PC: {url}"),
        };
        let r = ui.add(egui::Label::new(t.underline()).sense(egui::Sense::click())).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() {
            if web {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            } else if let Some(p) = &found {
                open_local(p);
            }
        }
        crate::guide::note(ui, egui::Id::new(("link", url)), crate::guide::Spot::Link, r.rect, fresh);
    } else if s.code && looks_like_path(&s.text) {
        // a file path: click to show it in its folder
        let r = ui.add(egui::Label::new(crate::rtl::rich(ui, t.underline())).sense(egui::Sense::click()));
        let path = s.text.trim().trim_matches(['"', '\'']).to_string();
        crate::guide::note(ui, egui::Id::new(("path", &path)), crate::guide::Spot::Path, r.rect, fresh);
        let found = resolve_path(ui.ctx(), &path);
        let r = r.on_hover_text(if found.is_some() { "Click to open \u{00B7} right-click to show it in its folder" } else { "Not found on this PC" }).on_hover_cursor(egui::CursorIcon::PointingHand);
        if let Some(p) = found.clone() {
            if r.clicked() {
                open_local(&p);
            }
            r.context_menu(|ui| {
                if ui.button("Open").clicked() {
                    open_local(&p);
                    ui.close();
                }
                if ui.button("Show in folder").clicked() {
                    let arg = if p.is_dir() { p.display().to_string() } else { format!("/select,{}", p.display()) };
                    let _ = std::process::Command::new("explorer").arg(arg).spawn();
                    ui.close();
                }
                if ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(p.display().to_string());
                    ui.close();
                }
            });
        }
    } else if wrap {
        ui.label(t);
    } else {
        ui.add(egui::Label::new(crate::rtl::rich(ui, t)).extend());
    }
}

fn is_web(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("mailto:")
}

/// The chat's working folder, for links relative to it (set by the conversation view each frame).
pub fn set_base(ctx: &egui::Context, folder: Option<&str>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("md-base"), folder.unwrap_or_default().to_string()));
}

/// A link or code path as written by a model: `file:///D:/a%20b/x.html`, `app/server.py:120`,
/// `src/main.rs#L12`, `D:\x\y`. Strips the line suffix, decodes it, and finds the real file:
/// as given, then under the chat's folder, then under the Studio folder.
pub fn resolve_path(ctx: &egui::Context, raw: &str) -> Option<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let mut s = raw.trim().trim_matches(['"', '\'', '<', '>']).to_string();
    for pre in ["file:///", "file://", "file:"] {
        if s.len() >= pre.len() && s[..pre.len()].eq_ignore_ascii_case(pre) {
            s = s[pre.len()..].to_string();
            break;
        }
    }
    // percent-decoding (spaces and non-ASCII names)
    if s.contains('%') {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
            out.push(b[i]);
            i += 1;
        }
        s = String::from_utf8_lossy(&out).into_owned();
    }
    if let Some(k) = s.find("#L") {
        s.truncate(k);
    }
    // "path:120" or "path:12:5" (but keep the drive colon in "D:\...")
    loop {
        match s.rfind(':') {
            Some(k) if k > 1 && s[k + 1..].chars().all(|c| c.is_ascii_digit()) && !s[k + 1..].is_empty() => s.truncate(k),
            _ => break,
        }
    }
    if s.starts_with('/') && s.as_bytes().get(2) == Some(&b':') {
        s.remove(0); // "/D:/x" from a file URL
    }
    let p = PathBuf::from(&s);
    if p.is_absolute() {
        return p.exists().then_some(p);
    }
    let base: String = ctx.data(|d| d.get_temp(egui::Id::new("md-base"))).unwrap_or_default();
    let mut roots: Vec<PathBuf> = Vec::new();
    if !base.is_empty() {
        roots.push(PathBuf::from(&base));
    }
    if let Ok(exe) = std::env::current_exe() {
        // the Studio folder: dist\AlsamiStudio.exe sits in app\rust\dist
        for up in exe.ancestors().skip(1).take(5) {
            roots.push(up.to_path_buf());
        }
    }
    roots.into_iter().map(|r| r.join(Path::new(&s))).find(|c| c.exists())
}

/// Open a file with its program, or a folder in Explorer.
pub fn open_local(p: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(p).spawn();
}

/// A Windows or Unix file path with a folder and a name (`C:\\src\\main.rs`, `/home/a/b.txt`).
pub fn looks_like_path(s: &str) -> bool {
    let s = s.trim().trim_matches(['"', '\'']);
    if s.len() < 4 || s.contains('\n') || s.contains("://") {
        return false;
    }
    let b = s.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    let unc = s.starts_with("\\\\");
    let unix = s.starts_with('/') && s[1..].contains('/') && !s.contains(' ');
    drive || unc || unix
}

pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// The first words in a list item, to tell which way it reads.
fn first_text(blocks: &[Block]) -> Option<String> {
    blocks.iter().find_map(|b| match b {
        Block::Para(s) | Block::Heading(_, s) => Some(plain(s)),
        Block::List { items, .. } => items.first().and_then(|i| first_text(i)),
        Block::Quote { blocks, .. } => first_text(blocks),
        _ => None,
    })
}

pub fn render(ui: &mut egui::Ui, blocks: &[Block]) {
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            ui.add_space(4.0);
        }
        block(ui, b, i);
    }
}

fn block(ui: &mut egui::Ui, b: &Block, idx: usize) {
    match b {
        Block::Heading(lvl, spans) => {
            let size = match lvl {
                1 => 22.0,
                2 => 18.5,
                3 => 16.0,
                _ => 15.0,
            };
            ui.add_space(if *lvl <= 2 { 6.0 } else { 2.0 });
            spans_ui(ui, spans, size, if *lvl <= 2 { theme::text() } else { theme::accent() });
        }
        Block::Para(spans) => spans_ui(ui, spans, 14.5, theme::text()),
        Block::Code { lang, text } => code_block(ui, lang, text, idx),
        Block::Chart(v) => chart(ui, v),
        Block::List { start, items } => {
            for (n, item) in items.iter().enumerate() {
                // an Arabic item has its bullet or number on the right
                let rtl = first_text(item).is_some_and(|t| crate::rtl::has_rtl(&t));
                let layout = if rtl { egui::Layout::right_to_left(egui::Align::Min) } else { egui::Layout::left_to_right(egui::Align::Min) };
                ui.with_layout(layout, |ui| {
                    let marker = match start {
                        Some(s) if rtl => format!(".{}", s + n as u64),
                        Some(s) => format!("{}.", s + n as u64),
                        None => "\u{2022}".into(),
                    };
                    ui.add_sized([20.0, 20.0], egui::Label::new(RichText::new(marker).color(theme::accent()).size(14.5)));
                    ui.vertical(|ui| render(ui, item));
                });
            }
        }
        Block::Quote { kind, blocks } => {
            let (color, label) = match kind {
                Some(BlockQuoteKind::Tip) => (theme::accent2(), Some("Tip")),
                Some(BlockQuoteKind::Note) => (theme::accent(), Some("Note")),
                Some(BlockQuoteKind::Important) => (theme::VIOLET, Some("Important")),
                Some(BlockQuoteKind::Warning) => (theme::WARN, Some("Warning")),
                Some(BlockQuoteKind::Caution) => (theme::DANGER, Some("Caution")),
                None => (theme::muted(), None),
            };
            egui::Frame::new()
                .fill(color.gamma_multiply(0.08))
                .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(l) = label {
                        ui.label(RichText::new(l).color(color).family(theme::bold()).size(13.5));
                    }
                    render(ui, blocks);
                });
        }
        Block::Rule => {
            ui.add_space(4.0);
            ui.separator();
        }
        Block::Table { head, rows } => {
            egui::Frame::new()
                .stroke(Stroke::new(1.0, theme::hair(24)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    // Column widths follow the longest text in each column, so short columns stay
                    // narrow and long ones wrap at a readable width.
                    let cols = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
                    let gap = 18.0;
                    let avail = (ui.available_width() - gap * (cols as f32 - 1.0)).max(120.0);
                    let mut weight = vec![4.0f32; cols];
                    for r in std::iter::once(head).chain(rows.iter()) {
                        for (i, c) in r.iter().enumerate().take(cols) {
                            weight[i] = weight[i].max((plain(c).chars().count() as f32).min(70.0));
                        }
                    }
                    let sum: f32 = weight.iter().sum();
                    let widths: Vec<f32> = weight.iter().map(|w| (avail * w / sum).max(48.0)).collect();
                    // Rows are laid out directly (not with Grid), so each row gets its real height
                    // on the first frame, which matters while a reply streams in.
                    let _ = idx;
                    for (n, r) in std::iter::once(head).chain(rows.iter()).enumerate() {
                        let stripe = ui.painter().add(egui::Shape::Noop);
                        let row = ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (i, cell) in r.iter().enumerate().take(cols) {
                                let w = widths[i];
                                ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.set_width(w);
                                    if n == 0 {
                                        crate::rtl::label(ui, &plain(cell), FontId::new(14.5, theme::bold()), theme::accent());
                                    } else {
                                        spans_ui(ui, cell, 14.0, theme::text());
                                    }
                                });
                            }
                        });
                        if n % 2 == 1 {
                            let rect = row.response.rect.expand2(egui::vec2(6.0, 3.0));
                            ui.painter().set(stripe, egui::Shape::rect_filled(rect, 4.0, theme::hair(6)));
                        }
                        if n == 0 {
                            ui.add_space(2.0);
                            let y = ui.cursor().top();
                            let x = ui.max_rect().x_range();
                            ui.painter().hline(x, y, Stroke::new(1.0, theme::hair(28)));
                            ui.add_space(4.0);
                        } else {
                            ui.add_space(5.0);
                        }
                    }
                });
        }
    }
}

fn code_block(ui: &mut egui::Ui, lang: &str, text: &str, idx: usize) {
    let mut copied = false;
    let copy_key = egui::Id::new(("code-copy-hot", idx, ui.id()));
    let glow_slot = ui.painter().add(egui::Shape::Noop);
    let block = egui::Frame::new()
        .fill(theme::code_bg())
        .stroke(Stroke::new(1.0, theme::hair(20)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(if lang.is_empty() { "code" } else { lang }).size(11.5).color(theme::muted()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = theme::mini_button(ui, theme::ic::COPY, "Copy");
                    theme::act_hover(ui, copy_key, b.hovered());
                    if b.clicked() {
                        ui.ctx().copy_text(text.to_string());
                        copied = true;
                    }
                });
            });
            egui::ScrollArea::horizontal().id_salt(("code", idx, ui.scope_id())).show(ui, |ui| {
                // code reads left to right; Arabic in it (comments, strings) is joined and kept in order
                let shown = if crate::rtl::has_rtl(text) { crate::rtl::code(text.trim_end()) } else { text.trim_end().to_string() };
                ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(shown).font(theme::mono(13.0)).color(theme::code_ink()))).extend());
            });
        });
    theme::act_glow(ui, glow_slot, block.response.rect, copy_key, theme::ic::COPY);
    if copied {
        crate::guide::flash(ui, block.response.rect);
    }
}

const PALETTE: [Color32; 6] = [
    Color32::from_rgb(0x7D, 0xD3, 0xFC),
    Color32::from_rgb(0x67, 0xF0, 0xDA),
    Color32::from_rgb(0xFB, 0xB6, 0xDC),
    Color32::from_rgb(0xA7, 0x8B, 0xFA),
    Color32::from_rgb(0xFB, 0xD3, 0x6B),
    Color32::from_rgb(0xFB, 0x71, 0x85),
];

fn chart(ui: &mut egui::Ui, v: &Value) {
    let kind = v.get("type").and_then(Value::as_str).unwrap_or("bar");
    let labels: Vec<String> = v.get("labels").and_then(Value::as_array).into_iter().flatten().map(|l| l.as_str().map(str::to_string).unwrap_or_else(|| l.to_string())).collect();
    let mut series: Vec<(String, Vec<f64>)> = Vec::new();
    if let Some(vals) = v.get("values").and_then(Value::as_array) {
        series.push((String::new(), vals.iter().filter_map(Value::as_f64).collect()));
    }
    for s in v.get("series").and_then(Value::as_array).into_iter().flatten() {
        let name = s.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
        series.push((name, s.get("values").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64).collect()));
    }
    egui::Frame::new()
        .fill(theme::panel())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(720.0));
            if let Some(t) = v.get("title").and_then(Value::as_str) {
                ui.label(RichText::new(t).family(theme::bold()).size(15.0));
            }
            let h = if kind == "hbar" { (labels.len() as f32 * 26.0).max(60.0) } else { 200.0 };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
            let p = ui.painter_at(rect);
            let max = series.iter().flat_map(|s| s.1.iter()).fold(0.0f64, |a, b| a.max(*b)).max(1e-9);
            let n = labels.len().max(series.first().map(|s| s.1.len()).unwrap_or(0)).max(1);
            let font = FontId::proportional(11.0);
            match kind {
                "pie" | "donut" => {
                    let vals = series.first().map(|s| s.1.clone()).unwrap_or_default();
                    let total: f64 = vals.iter().sum::<f64>().max(1e-9);
                    let c = rect.left_center() + egui::vec2(rect.height() / 2.0, 0.0);
                    let r = rect.height() / 2.0 - 6.0;
                    let mut a0 = -std::f64::consts::FRAC_PI_2;
                    for (i, val) in vals.iter().enumerate() {
                        let a1 = a0 + val / total * std::f64::consts::TAU;
                        let steps = (((a1 - a0) * 30.0) as usize).max(2);
                        let mut pts = vec![c];
                        for k in 0..=steps {
                            let a = a0 + (a1 - a0) * k as f64 / steps as f64;
                            pts.push(c + egui::vec2(a.cos() as f32 * r, a.sin() as f32 * r));
                        }
                        p.add(egui::Shape::convex_polygon(pts, PALETTE[i % PALETTE.len()], Stroke::new(1.0, theme::panel())));
                        let ly = rect.top() + 8.0 + i as f32 * 18.0;
                        let lx = c.x + r + 24.0;
                        p.circle_filled(egui::pos2(lx, ly + 6.0), 5.0, PALETTE[i % PALETTE.len()]);
                        let label = labels.get(i).cloned().unwrap_or_default();
                        p.text(egui::pos2(lx + 10.0, ly), egui::Align2::LEFT_TOP, format!("{label}  {val}"), font.clone(), theme::text());
                        a0 = a1;
                    }
                    if kind == "donut" {
                        p.circle_filled(c, r * 0.55, theme::panel());
                    }
                }
                "hbar" => {
                    let vals = series.first().map(|s| s.1.clone()).unwrap_or_default();
                    for (i, val) in vals.iter().enumerate() {
                        let y = rect.top() + i as f32 * 26.0;
                        let label = labels.get(i).cloned().unwrap_or_default();
                        p.text(egui::pos2(rect.left(), y + 4.0), egui::Align2::LEFT_TOP, &label, font.clone(), theme::muted());
                        let x0 = rect.left() + 120.0;
                        let w = ((rect.width() - 180.0) * (*val / max) as f32).max(1.0);
                        p.rect_filled(egui::Rect::from_min_size(egui::pos2(x0, y + 3.0), egui::vec2(w, 18.0)), CornerRadius::same(5), PALETTE[0]);
                        p.text(egui::pos2(x0 + w + 6.0, y + 4.0), egui::Align2::LEFT_TOP, format!("{val}"), font.clone(), theme::text());
                    }
                }
                _ => {
                    let plot = egui::Rect::from_min_max(rect.left_top() + egui::vec2(8.0, 6.0), rect.right_bottom() - egui::vec2(8.0, 20.0));
                    p.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, theme::hair(40)));
                    let slot = plot.width() / n as f32;
                    for (si, (_, vals)) in series.iter().enumerate() {
                        let color = PALETTE[si % PALETTE.len()];
                        if kind == "line" || kind == "area" {
                            let pts: Vec<egui::Pos2> = vals
                                .iter()
                                .enumerate()
                                .map(|(i, val)| egui::pos2(plot.left() + slot * (i as f32 + 0.5), plot.bottom() - plot.height() * (*val / max) as f32))
                                .collect();
                            if kind == "area" && pts.len() > 1 {
                                for w in pts.windows(2) {
                                    let quad = vec![w[0], w[1], egui::pos2(w[1].x, plot.bottom()), egui::pos2(w[0].x, plot.bottom())];
                                    p.add(egui::Shape::convex_polygon(quad, color.gamma_multiply(0.25), Stroke::NONE));
                                }
                            }
                            p.add(egui::Shape::line(pts.clone(), Stroke::new(2.0, color)));
                            for pt in pts {
                                p.circle_filled(pt, 3.0, color);
                            }
                        } else {
                            let k = series.len() as f32;
                            let bw = (slot * 0.7 / k).max(2.0);
                            for (i, val) in vals.iter().enumerate() {
                                let x = plot.left() + slot * i as f32 + slot * 0.15 + bw * si as f32;
                                let hgt = plot.height() * (*val / max) as f32;
                                p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, plot.bottom() - hgt), egui::vec2(bw, hgt)), CornerRadius::same(4), color);
                            }
                        }
                    }
                    for (i, l) in labels.iter().enumerate() {
                        let x = plot.left() + slot * (i as f32 + 0.5);
                        p.text(egui::pos2(x, plot.bottom() + 3.0), egui::Align2::CENTER_TOP, l, font.clone(), theme::muted());
                    }
                }
            }
            if series.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    for (i, (name, _)) in series.iter().enumerate() {
                        theme::dot(ui, PALETTE[i % PALETTE.len()]);
                        ui.label(RichText::new(name).size(12.0).color(theme::muted()));
                    }
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_blocks() {
        let b = parse("# Title\n\nSome **bold** and `code`.\n\n- a\n- b\n\n```rust\nfn x() {}\n```\n\n> [!TIP]\n> hi\n\n|a|b|\n|-|-|\n|1|2|\n");
        assert!(matches!(b[0], Block::Heading(1, _)));
        assert!(matches!(b[1], Block::Para(_)));
        assert!(matches!(&b[2], Block::List { items, .. } if items.len() == 2));
        assert!(matches!(&b[3], Block::Code { lang, .. } if lang == "rust"));
        assert!(matches!(&b[4], Block::Quote { kind: Some(BlockQuoteKind::Tip), .. }));
        assert!(matches!(&b[5], Block::Table { rows, .. } if rows.len() == 1));
    }

    #[test]
    fn parses_chart_and_open_stream() {
        let b = parse("```chart\n{\"type\":\"bar\",\"labels\":[\"a\"],\"values\":[1]}\n```\n\n```py\nprint(1)");
        assert!(matches!(b[0], Block::Chart(_)));
        assert!(matches!(&b[1], Block::Code { text, .. } if text.contains("print")));
    }
}

#[cfg(test)]
mod link_tests {
    #[test]
    fn links_to_files_resolve() {
        let dir = std::env::temp_dir().join("studio link test é");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let f = dir.join("sub").join("scene.html");
        std::fs::write(&f, "x").unwrap();
        let ctx = eframe::egui::Context::default();
        super::set_base(&ctx, Some(dir.to_str().unwrap()));
        for raw in ["sub/scene.html", "sub/scene.html:120", "sub/scene.html:12:5", "sub/scene.html#L4", "sub\\scene.html"] {
            assert_eq!(super::resolve_path(&ctx, raw).as_deref(), Some(f.as_path()), "{raw}");
        }
        let url = format!("file:///{}", f.display().to_string().replace('\\', "/").replace(' ', "%20").replace('é', "%C3%A9"));
        assert_eq!(super::resolve_path(&ctx, &url).as_deref(), Some(f.as_path()), "{url}");
        assert!(super::resolve_path(&ctx, "nope/missing.txt").is_none());
        assert!(super::resolve_path(&ctx, "%E").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

