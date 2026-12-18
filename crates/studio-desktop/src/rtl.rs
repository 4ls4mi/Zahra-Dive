//! Arabic in the Studio window: letters joined, words in right-to-left order, paragraphs wrapped
//! in reading order and aligned to the right. egui lays text out left to right without shaping,
//! so text that may hold Arabic goes through here before egui sees it.
//!
//! How: each paragraph is shaped (Arabic letters turned into their joined forms, one character
//! for one character, so positions still match what was typed), wrapped at spaces in reading
//! order, and then each line is put in display order with the Unicode bidi rules (Arabic right to
//! left, English and numbers left to right inside it; brackets mirrored in Arabic runs).
//!
//! - `line` / `fit`: one line of UI text (a title, a chip).
//! - `label`: a wrapped label.
//! - `lay_spans` + `show_rows`: rich paragraphs (the chat's markdown), piece by piece, so links
//!   and code keep their own look and stay clickable.
//! - `layouter` + `show_edit`: a text box you can type Arabic in, with the caret, clicks, arrow
//!   keys and selection following the letters you see.
use eframe::egui::{self, Color32, FontId};
use std::sync::{Arc, OnceLock};
use unicode_bidi::{Level, ParagraphBidiInfo};

/// True when the text has Arabic (or Hebrew) letters.
pub fn has_rtl(s: &str) -> bool {
    s.chars().any(is_rtl_char)
}

/// A vowel or other mark that sits on the letter before it.
pub(crate) fn is_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{06D6}'..='\u{06DC}' | '\u{06DF}'..='\u{06E4}' | '\u{06E7}' | '\u{06E8}' | '\u{06EA}'..='\u{06ED}' | '\u{FE20}'..='\u{FE2F}')
}

pub(crate) fn is_rtl_char(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

fn reshaper() -> &'static ar_reshaper::ArabicReshaper {
    static R: OnceLock<ar_reshaper::ArabicReshaper> = OnceLock::new();
    R.get_or_init(|| {
        // one character in, one character out: no merged lam-alef, vowel marks kept in place
        let mut c = ar_reshaper::ReshaperConfig::default();
        c.delete_harakat = false;
        c.shift_harakat_position = false;
        c.delete_tatweel = false;
        c.support_ligatures = false;
        ar_reshaper::ArabicReshaper::new(c)
    })
}

/// Joined Arabic letter forms for one paragraph, the same number of characters as given.
pub(crate) fn shape(chars: &[char]) -> Vec<char> {
    if !chars.iter().any(|&c| ('\u{0600}'..='\u{06FF}').contains(&c)) {
        return chars.to_vec();
    }
    let s: String = chars.iter().collect();
    let out: Vec<char> = reshaper().reshape(&s).chars().collect();
    if out.len() == chars.len() { out } else { chars.to_vec() }
}

/// Brackets and quotes face the other way inside right-to-left runs.
pub(crate) fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        _ => c,
    }
}

/// Does the paragraph read right to left (its first strong letter is Arabic)?
fn para_rtl(chars: &[char]) -> bool {
    let s: String = chars.iter().collect();
    ParagraphBidiInfo::new(&s, None).paragraph_level.is_rtl()
}

/// Display order of one line: (position in `line`, sits in a right-to-left run), left to right.
pub(crate) fn order(line: &[char], rtl_base: bool) -> Vec<(usize, bool)> {
    if line.is_empty() {
        return Vec::new();
    }
    let s: String = line.iter().collect();
    let info = ParagraphBidiInfo::new(&s, Some(if rtl_base { Level::rtl() } else { Level::ltr() }));
    let (levels, runs) = info.visual_runs(0..s.len());
    let mut char_at = vec![0usize; s.len() + 1];
    for (ci, (b, _)) in s.char_indices().enumerate() {
        char_at[b] = ci;
    }
    let mut out = Vec::with_capacity(line.len());
    for r in runs {
        let rtl = levels[r.start].is_rtl();
        let idx: Vec<usize> = s[r.clone()].char_indices().map(|(b, _)| char_at[r.start + b]).collect();
        if rtl {
            // turn the run around letter by letter, each letter keeping its marks after it
            let mut clusters: Vec<Vec<usize>> = Vec::new();
            for i in idx {
                match clusters.last_mut() {
                    Some(c) if is_mark(line[i]) => c.push(i),
                    _ => clusters.push(vec![i]),
                }
            }
            out.extend(clusters.into_iter().rev().flatten().map(|i| (i, true)));
        } else {
            out.extend(idx.into_iter().map(|i| (i, false)));
        }
    }
    out
}

/// One shown line.
#[derive(Clone, Debug, Default)]
pub struct Row {
    /// The paragraph reads right to left: align the line to the right.
    pub rtl: bool,
    /// Width of the line in points.
    pub width: f32,
    /// What is shown, left to right: (index in the original text, shown character, piece).
    pub cells: Vec<(usize, char, usize)>,
}

/// Text laid out for display.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub rows: Vec<Row>,
    /// For each character of the original text: where it is in the shown text (rows joined
    /// with "\n"). A space a line was broken at, or a paragraph's "\n", is that "\n".
    pub vis: Vec<usize>,
    /// For each character of the original text: it is a line break in the shown text.
    pub sep: Vec<bool>,
    /// For each character of the original text: it sits in a right-to-left run.
    pub rtl: Vec<bool>,
    /// For each character of the original text: its paragraph reads right to left.
    pub para_rtl: Vec<bool>,
    /// For each position in the shown text: the original character's index.
    pub log: Vec<usize>,
}

impl Laid {
    /// The shown text: rows in display order, joined with "\n".
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (i, r) in self.rows.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.extend(r.cells.iter().map(|c| c.1));
        }
        s
    }
}

/// Lay out `text` (each character with its piece number) for display, wrapping at `wrap` points.
/// `width_of(piece, char)` measures one shown character. With `split_words`, a word wider than a
/// line is cut; without it every line break falls on a space, so the shown text has exactly as
/// many characters as the original (what a text box needs).
pub fn lay(text: &[(char, usize)], width_of: &mut dyn FnMut(usize, char) -> f32, wrap: f32, split_words: bool) -> Laid {
    let n = text.len();
    let mut out = Laid { vis: vec![0; n], sep: vec![false; n], rtl: vec![false; n], para_rtl: vec![false; n], ..Default::default() };
    let mut g = 0usize; // position in the shown text
    let mut start = 0usize;
    loop {
        let end = (start..n).find(|&i| text[i].0 == '\n').unwrap_or(n);
        let para = &text[start..end];
        let plain: Vec<char> = para.iter().map(|c| c.0).collect();
        let shaped = shape(&plain);
        let rtl = para_rtl(&plain);
        let cw: Vec<f32> = (0..para.len()).map(|i| width_of(para[i].1, shaped[i])).collect();
        // wrap in reading order: (from, to, a space was used up at `to`)
        let mut lines: Vec<(usize, usize, bool)> = Vec::new();
        let (mut a, mut x, mut i) = (0usize, 0.0f32, 0usize);
        while i < para.len() {
            if plain[i] == ' ' {
                x += cw[i];
                i += 1;
                continue;
            }
            let j = (i..para.len()).find(|&k| plain[k] == ' ').unwrap_or(para.len());
            let ww: f32 = cw[i..j].iter().sum();
            if x + ww > wrap && i > a && plain[i - 1] == ' ' {
                lines.push((a, i - 1, true));
                a = i;
                x = 0.0;
            }
            if split_words && ww > wrap {
                for k in i..j {
                    if x + cw[k] > wrap && k > a {
                        lines.push((a, k, false));
                        a = k;
                        x = 0.0;
                    }
                    x += cw[k];
                }
            } else {
                x += ww;
            }
            i = j;
        }
        lines.push((a, para.len(), false));
        for (a, b, used_space) in lines {
            let ord = order(&shaped[a..b], rtl);
            let mut row = Row { rtl, width: cw[a..b].iter().sum(), cells: Vec::with_capacity(b - a) };
            for (pos, (k, in_rtl)) in ord.into_iter().enumerate() {
                let li = start + a + k;
                let shown = if in_rtl { mirror(shaped[a + k]) } else { shaped[a + k] };
                row.cells.push((li, shown, text[li].1));
                out.vis[li] = g + pos;
                out.rtl[li] = in_rtl;
                out.log.push(li);
            }
            for li in start + a..start + b {
                out.para_rtl[li] = rtl;
            }
            g += row.cells.len();
            out.rows.push(row);
            if used_space {
                let li = start + b;
                out.vis[li] = g;
                out.sep[li] = true;
                out.para_rtl[li] = rtl;
                out.log.push(li);
                g += 1;
            }
        }
        if end >= n {
            break;
        }
        out.vis[end] = g;
        out.sep[end] = true;
        out.para_rtl[end] = rtl;
        out.log.push(end);
        g += 1;
        start = end + 1;
    }
    out
}

/// Text that egui must draw exactly as given. egui shapes each section with harfrust, which
/// turns an Arabic run around and then pads the row with one empty glyph per letter (its caret
/// and selection code needs one glyph per letter). Text from here is already joined and in
/// display order, so every character gets its own section: nothing is turned around twice, and
/// one character stays one glyph.
pub fn as_is(job: egui::text::LayoutJob) -> egui::text::LayoutJob {
    if !has_rtl(&job.text) {
        return job;
    }
    let mut out = job.clone();
    out.sections.clear();
    for s in &job.sections {
        let (a, b) = (s.byte_range.start.0, s.byte_range.end.0);
        let mut first = true;
        for (i, c) in job.text[a..b].char_indices() {
            let end = egui::text::ByteIndex(a + i + c.len_utf8());
            // a mark stays in its letter's section, so it is drawn on the letter
            if is_mark(c)
                && let Some(last) = out.sections.last_mut()
                && !first
            {
                last.byte_range.end = end;
                continue;
            }
            out.sections.push(egui::text::LayoutSection {
                leading_space: if first { s.leading_space } else { 0.0 },
                wrap_indent: s.wrap_indent,
                byte_range: egui::text::ByteIndex(a + i)..end,
                format: s.format.clone(),
            });
            first = false;
        }
    }
    out
}

/// Rich text already joined and in display order (from `line`, `fit`, `code` or `show_rows`),
/// ready for a label or a link.
pub fn rich(ui: &egui::Ui, t: egui::RichText) -> egui::WidgetText {
    if !has_rtl(t.text()) {
        return t.into();
    }
    let mut job = egui::text::LayoutJob::default();
    t.append_to(&mut job, ui.style(), egui::FontSelection::Default, egui::Align::Center);
    as_is(job).into()
}

/// One line of UI text (a title, a chip), shaped and in display order. No wrapping.
pub fn line(s: &str) -> String {
    if !has_rtl(s) {
        return s.to_string();
    }
    let chars: Vec<(char, usize)> = s.chars().map(|c| (c, 0)).collect();
    lay(&chars, &mut |_, _| 0.0, f32::INFINITY, false).text()
}

/// Code or a log: every line reads left to right, Arabic inside it is joined and turned around.
pub fn code(s: &str) -> String {
    s.split('\n')
        .map(|l| {
            if !has_rtl(l) {
                return l.to_string();
            }
            let shaped = shape(&l.chars().collect::<Vec<_>>());
            order(&shaped, false).into_iter().map(|(k, r)| if r { mirror(shaped[k]) } else { shaped[k] }).collect()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One line of UI text cut to fit `max_w` points: Arabic loses its end (on the left), with "…".
pub fn fit(ui: &egui::Ui, s: &str, font: &FontId, max_w: f32) -> String {
    if !has_rtl(s) {
        return s.to_string();
    }
    let one: String = s.split('\n').next().unwrap_or_default().to_string();
    let chars: Vec<char> = one.chars().collect();
    let shaped = shape(&chars);
    let w: Vec<f32> = ui.fonts_mut(|f| shaped.iter().map(|&c| f.glyph_width(font, c)).collect());
    if w.iter().sum::<f32>() <= max_w {
        return line(&one);
    }
    let ell = ui.fonts_mut(|f| f.glyph_width(font, '…'));
    let mut keep = 0;
    let mut x = ell;
    while keep < w.len() && x + w[keep] <= max_w {
        x += w[keep];
        keep += 1;
    }
    let cut: String = chars[..keep].iter().collect::<String>().trim_end().to_string();
    line(&format!("{cut}…"))
}

fn font_key(f: &FontId) -> (u32, String) {
    (f.size.to_bits(), format!("{:?}", f.family))
}

/// Rich text laid out for display, cached per text, fonts and width.
/// `pieces`: the text of each piece and its font, in reading order.
pub fn lay_spans(ui: &egui::Ui, pieces: &[(&str, FontId)], wrap: f32) -> Arc<Laid> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (t, f) in pieces {
        t.hash(&mut h);
        font_key(f).hash(&mut h);
    }
    (wrap.round() as i32).hash(&mut h);
    let id = egui::Id::new(("rtl-lay", h.finish()));
    if let Some(l) = ui.ctx().data(|d| d.get_temp::<Arc<Laid>>(id)) {
        return l;
    }
    let chars: Vec<(char, usize)> = pieces.iter().enumerate().flat_map(|(i, (t, _))| t.chars().map(move |c| (c, i))).collect();
    let laid = ui.fonts_mut(|f| lay(&chars, &mut |p, c| f.glyph_width(&pieces[p].1, c), wrap, true));
    let laid = Arc::new(laid);
    ui.ctx().data_mut(|d| d.insert_temp(id, laid.clone()));
    laid
}

/// Show laid-out rows, one after another: right-to-left rows hug the right edge. `fonts[n]` is
/// piece `n`'s font; `piece(ui, n, text)` adds the part of piece `n` that sits together on a row
/// (a label, a link…). Spaces at a part's edges become gaps (egui drops them from a label's size).
pub fn show_rows(ui: &mut egui::Ui, laid: &Laid, fonts: &[FontId], mut piece: impl FnMut(&mut egui::Ui, usize, &str)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for row in &laid.rows {
            // runs of one piece, left to right
            let mut runs: Vec<(usize, String)> = Vec::new();
            for &(_, c, p) in &row.cells {
                match runs.last_mut() {
                    Some((q, s)) if *q == p => s.push(c),
                    _ => runs.push((p, c.to_string())),
                }
            }
            let layout = if row.rtl { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
            // one row high, like `ui.horizontal` (centring in all the room left would push it down)
            let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(size, layout, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if runs.is_empty() {
                    ui.label(" ");
                }
                // (gap on the left, text, gap on the right), in the order they are placed
                let mut add = |ui: &mut egui::Ui, p: usize, s: &str| {
                    let space = fonts.get(p).map(|f| ui.fonts_mut(|x| x.glyph_width(f, ' '))).unwrap_or(4.0);
                    let core = s.trim_matches(' ');
                    let left = (s.len() - s.trim_start_matches(' ').len()) as f32 * space;
                    let right = (s.len() - s.trim_end_matches(' ').len()) as f32 * space;
                    let (first, last) = if row.rtl { (right, left) } else { (left, right) };
                    if core.is_empty() {
                        ui.add_space(s.len() as f32 * space);
                        return;
                    }
                    ui.add_space(first);
                    piece(ui, p, core);
                    ui.add_space(last);
                };
                // right to left places the first one at the right edge
                if row.rtl {
                    for (p, s) in runs.iter().rev() {
                        add(ui, *p, s);
                    }
                } else {
                    for (p, s) in &runs {
                        add(ui, *p, s);
                    }
                }
            });
        }
    });
}

/// Byte length of a list marker at the start of `line` (indent, then "- ", "* ", "• " or "12. "/"3) ").
pub fn list_prefix(line: &str) -> Option<usize> {
    let body = line.trim_start();
    let indent = line.len() - body.len();
    for m in ["- ", "* ", "\u{2022} "] {
        if body.starts_with(m) {
            return Some(indent + m.len());
        }
    }
    let digits = body.chars().take_while(char::is_ascii_digit).count();
    if (1..=3).contains(&digits) && (body[digits..].starts_with(". ") || body[digits..].starts_with(") ")) {
        return Some(indent + digits + 2);
    }
    None
}

/// A wrapped label that shows Arabic correctly (other text as a normal wrapped label).
pub fn label(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32) -> egui::Response {
    if !has_rtl(text) {
        // list lines ("- ", "* ", "1. ", indented or not) wrap under their own text, not under the dash
        if !text.lines().any(|l| list_prefix(l).is_some()) {
            return ui.add(egui::Label::new(egui::RichText::new(text).font(font).color(color)).wrap());
        }
        return ui
            .scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for line in text.lines() {
                    let Some(n) = list_prefix(line) else {
                        ui.add(egui::Label::new(egui::RichText::new(if line.is_empty() { " " } else { line }).font(font.clone()).color(color)).wrap());
                        continue;
                    };
                    let (head, rest) = line.split_at(n);
                    let w = ui.fonts_mut(|f| f.layout_no_wrap(head.to_string(), font.clone(), color).size().x);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_sized([w, 0.0], egui::Label::new(egui::RichText::new(head).font(font.clone()).color(color)).extend());
                        ui.add(egui::Label::new(egui::RichText::new(rest).font(font.clone()).color(color)).wrap());
                    });
                }
            })
            .response;
    }
    let laid = lay_spans(ui, &[(text, font.clone())], ui.available_width());
    // only as wide as the longest line, so a short message keeps a small bubble
    let w = (laid.rows.iter().map(|r| r.width).fold(0.0f32, f32::max) + 2.0).min(ui.available_width());
    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Max), |ui| {
        ui.set_width(w);
        show_rows(ui, &laid, std::slice::from_ref(&font), |ui, _, s| {
            let t = rich(ui, egui::RichText::new(s).font(font.clone()).color(color));
            ui.add(egui::Label::new(t).extend());
        })
    })
    .response
}

// ---- text boxes -------------------------------------------------------------------------------

fn map_id(id: egui::Id) -> egui::Id {
    id.with("rtl-map")
}

/// A layouter for a `TextEdit` with id `id`: Arabic is shown joined and right to left, each line
/// aligned to the right. Other text is laid out as usual.
pub fn layouter(id: egui::Id, font: FontId) -> impl FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> Arc<egui::Galley> {
    move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let text = buf.as_str();
        let color = ui.visuals().widgets.inactive.text_color();
        if !has_rtl(text) {
            ui.ctx().data_mut(|d| d.remove::<Arc<Laid>>(map_id(id)));
            let job = egui::text::LayoutJob::simple(text.to_string(), font.clone(), color, wrap);
            return ui.fonts_mut(|f| f.layout_job(job));
        }
        let chars: Vec<(char, usize)> = text.chars().map(|c| (c, 0)).collect();
        let (laid, galley) = ui.fonts_mut(|f| {
            let laid = lay(&chars, &mut |_, c| f.glyph_width(&font, c), wrap, false);
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = f32::INFINITY;
            for (i, row) in laid.rows.iter().enumerate() {
                let mut s: String = row.cells.iter().map(|c| c.1).collect();
                if i + 1 < laid.rows.len() {
                    s.push('\n');
                }
                let lead = if row.rtl && wrap.is_finite() { (wrap - row.width).max(0.0) } else { 0.0 };
                let start = job.text.len();
                job.text.push_str(&s);
                job.sections.push(egui::text::LayoutSection {
                    leading_space: lead,
                    wrap_indent: 0.0,
                    byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(job.text.len()),
                    format: egui::TextFormat::simple(font.clone(), color),
                });
            }
            let g = f.layout_job(as_is(job));
            (laid, g)
        });
        ui.ctx().data_mut(|d| d.insert_temp(map_id(id), Arc::new(laid)));
        galley
    }
}

/// Show a `TextEdit` (built with `.id(id)` and `.layouter(&mut layouter(id, …))`) so that, when it
/// holds Arabic, the caret, clicks, arrow keys and the selection follow the shown letters.
pub fn show_edit(ui: &mut egui::Ui, edit: egui::TextEdit<'_>, id: egui::Id) -> egui::text_edit::TextEditOutput {
    let laid = ui.ctx().data(|d| d.get_temp::<Arc<Laid>>(map_id(id)));
    let Some(laid) = laid else {
        return edit.show(ui);
    };
    // arrow keys move the way they point: in a right-to-left paragraph left goes forward
    let focused = ui.ctx().memory(|m| m.has_focus(id));
    if focused {
        let at = egui::text_edit::TextEditState::load(ui.ctx(), id)
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.primary.index.0)
            .unwrap_or(0);
        let k = at.min(laid.para_rtl.len().saturating_sub(1));
        if laid.para_rtl.get(k).copied().unwrap_or(false) {
            ui.input_mut(|i| {
                for e in i.events.iter_mut() {
                    if let egui::Event::Key { key, .. } = e {
                        *key = match *key {
                            egui::Key::ArrowLeft => egui::Key::ArrowRight,
                            egui::Key::ArrowRight => egui::Key::ArrowLeft,
                            other => other,
                        };
                    }
                }
            });
        }
    }
    // egui would draw its caret and selection by position in the shown text: hide them, draw ours
    let mut out = ui
        .scope(|ui| {
            let v = ui.visuals_mut();
            v.text_cursor.stroke.color = Color32::TRANSPARENT;
            v.selection.bg_fill = Color32::TRANSPARENT;
            // egui also recolours selected letters by position in the shown text: keep them as is
            v.selection.stroke.color = v.widgets.inactive.text_color();
            edit.show(ui)
        })
        .inner;
    let laid = ui.ctx().data(|d| d.get_temp::<Arc<Laid>>(map_id(id))).unwrap_or(laid);
    let n = laid.vis.len();
    let galley = out.galley.clone();
    let origin = out.galley_pos.to_vec2();
    let glen = galley.text().chars().count();
    let is_glyph = |gi: usize| gi < glen && laid.log.get(gi).is_some_and(|&li| !laid.sep[li]);
    // a click puts the caret by the letter you clicked
    if (out.response.clicked() || out.response.drag_started()) && !out.response.double_clicked()
        && let Some(p) = out.response.interact_pointer_pos()
    {
        let k = galley.cursor_from_pos(p - out.galley_pos).index.0;
        let right = is_glyph(k).then(|| laid.log[k]);
        let left = (k > 0 && is_glyph(k - 1)).then(|| laid.log[k - 1]);
        let at = match (right, left) {
            (Some(r), _) if laid.rtl[r] => r + 1,
            (_, Some(l)) if laid.rtl[l] => l,
            (Some(r), _) => r,
            (_, Some(l)) => l + 1,
            _ => n,
        }
        .min(n);
        let c = egui::text::CCursor::new(at);
        out.state.cursor.set_char_range(Some(egui::text_selection::CCursorRange::one(c)));
        out.state.clone().store(ui.ctx(), id);
        out.cursor_range = Some(egui::text_selection::CCursorRange::one(c));
    }
    let x_at = |gi: usize| galley.pos_from_cursor(egui::text::CCursor::new(gi));
    // the selection, letter by letter
    if let Some(r) = out.state.cursor.char_range() {
        let range = r.as_sorted_char_range();
        let fill = ui.visuals().selection.bg_fill;
        for li in range.start.0..range.end.0.min(n) {
            if laid.sep[li] {
                continue;
            }
            let gi = laid.vis[li];
            let a = x_at(gi);
            let b = x_at(gi + 1);
            let rect = egui::Rect::from_x_y_ranges(a.left().min(b.left())..=a.left().max(b.left()), a.y_range()).translate(origin);
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        // the caret (the Arabic demo shows it even when its test window is in the background)
        if out.response.has_focus() || std::env::var_os("STUDIO_RTL_DEMO").is_some() {
            let c = r.primary.index.0.min(n);
            let rect = if c > 0 && !laid.sep[c - 1] {
                let gi = laid.vis[c - 1];
                if laid.rtl[c - 1] { x_at(gi) } else { x_at(gi + 1) }
            } else if c < n && !laid.sep[c] {
                let gi = laid.vis[c];
                if laid.rtl[c] { x_at(gi + 1) } else { x_at(gi) }
            } else if c < n {
                // at a line break: the start of the next line
                x_at(laid.vis[c] + 1)
            } else {
                x_at(glen)
            };
            let x = rect.left();
            let stroke = ui.style().visuals.text_cursor.stroke;
            ui.painter().line_segment([egui::pos2(x, rect.top()) + origin, egui::pos2(x, rect.bottom()) + origin], stroke);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: &str) -> Vec<(char, usize)> {
        s.chars().map(|c| (c, 0)).collect()
    }

    #[test]
    fn english_is_left_alone() {
        assert_eq!(line("hello (world)"), "hello (world)");
        assert!(!has_rtl("hello"));
    }

    #[test]
    fn arabic_is_joined_and_reversed() {
        let s = line("مرحبا");
        assert_eq!(s.chars().count(), 5);
        // shown left to right: the last letter first, in joined forms
        assert!(s.chars().all(|c| ('\u{FE70}'..='\u{FEFF}').contains(&c)), "{s:?}");
        assert_eq!(shape(&"مرحبا".chars().collect::<Vec<_>>()).into_iter().rev().collect::<String>(), s);
    }

    #[test]
    fn one_char_per_letter_even_with_lam_alef_and_marks() {
        for t in ["لا إله إلا الله", "مُحَمَّد", "سلام عليكم", "ـــ"] {
            let c: Vec<char> = t.chars().collect();
            assert_eq!(shape(&c).len(), c.len(), "{t}");
        }
    }

    #[test]
    fn english_inside_arabic_keeps_its_order_and_brackets_turn() {
        let s = line("افتح Code Studio (الآن)");
        assert!(s.contains("Code Studio"), "{s:?}");
        // the Arabic paragraph's start sits on the right
        let first: Vec<char> = shape(&"افتح".chars().collect::<Vec<_>>());
        assert!(s.ends_with(&first.iter().rev().collect::<String>()), "{s:?}");
        // "(الآن)" comes first on the left, its brackets mirrored so they still enclose it
        assert!(s.starts_with('('), "{s:?}");
    }

    #[test]
    fn wraps_in_reading_order() {
        // every letter 1 point wide, 9 points a line: "واحد اثنان ثلاثة" breaks after each word
        let l = lay(&plain("واحد اثنان ثلاثة"), &mut |_, _| 1.0, 9.0, false);
        assert_eq!(l.rows.len(), 3);
        assert!(l.rows.iter().all(|r| r.rtl));
        let first: String = l.rows[0].cells.iter().map(|c| c.1).collect();
        assert_eq!(first, shape(&"واحد".chars().collect::<Vec<_>>()).into_iter().rev().collect::<String>());
        // the shown text has exactly as many characters as the original
        assert_eq!(l.text().chars().count(), "واحد اثنان ثلاثة".chars().count());
        assert!(l.sep[4] && l.sep[10]);
    }

    #[test]
    fn positions_map_both_ways() {
        let t = "سلام hi\nكيف";
        let l = lay(&plain(t), &mut |_, _| 1.0, f32::INFINITY, false);
        let n = t.chars().count();
        assert_eq!(l.log.len(), n);
        for li in 0..n {
            assert_eq!(l.log[l.vis[li]], li);
        }
        assert!(l.sep[7]);
        assert!(l.para_rtl[0] && l.para_rtl[8]);
        assert!(l.rtl[0] && !l.rtl[5]);
    }

    #[test]
    fn python_stays_forward_inside_arabic() {
        let s = line("اكتب لي سكريبت (Python) يقيس السرعة");
        assert!(s.contains("(Python)"), "{s:?}");
    }

    #[test]
    fn marks_stay_after_their_letter() {
        // «تغيّر»: the shadda follows its yeh in the shown text too
        let s: Vec<char> = line("تغيّر").chars().collect();
        let at = s.iter().position(|&c| c == '\u{0651}').unwrap();
        assert!(at > 0 && ('\u{FE70}'..='\u{FEFF}').contains(&s[at - 1]), "{s:?}");
    }

    #[test]
    fn code_lines_read_left_to_right() {
        let s = code("model = 1  # أسرع");
        assert!(s.starts_with("model = 1  # "), "{s:?}");
    }

    #[test]
    fn long_words_are_cut_only_when_asked() {
        let t = "abcdefghij";
        assert_eq!(lay(&plain(t), &mut |_, _| 1.0, 4.0, false).rows.len(), 1);
        assert_eq!(lay(&plain(t), &mut |_, _| 1.0, 4.0, true).rows.len(), 3);
    }

    #[test]
    fn pieces_keep_their_number() {
        let mut chars = plain("اقرأ ");
        chars.extend("README".chars().map(|c| (c, 1)));
        let l = lay(&chars, &mut |_, _| 1.0, f32::INFINITY, true);
        let row = &l.rows[0];
        // README sits on the left (it ends the Arabic sentence), still in one piece
        let readme: String = row.cells.iter().filter(|c| c.2 == 1).map(|c| c.1).collect();
        assert_eq!(readme, "README");
        assert_eq!(row.cells[0].2, 1);
    }
}
