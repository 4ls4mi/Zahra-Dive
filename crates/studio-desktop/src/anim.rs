//! Activity animations: one small, looping picture for each thing the assistant can be doing
//! (writing a file, reading, editing, deleting, uploading, downloading, waiting…), shown next to
//! the tool row, in the status line and in the floating status when you scroll up. Each one is
//! drawn in the same dark disc as the three-dot mark, which stays the picture for thinking.
use crate::chat::{Item, Tab};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use serde_json::Value;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Activity {
    Thinking,
    Writing,
    Reading,
    Editing,
    Deleting,
    Uploading,
    Downloading,
    Searching,
    Looking,
    Running,
    Browsing,
    Waiting,
    Asking,
    Planning,
    Delegating,
    Done,
    Failed,
}

impl Activity {
    pub const ALL: [Activity; 17] = [
        Activity::Thinking, Activity::Writing, Activity::Reading, Activity::Editing, Activity::Deleting, Activity::Uploading,
        Activity::Downloading, Activity::Searching, Activity::Looking, Activity::Running, Activity::Browsing, Activity::Waiting,
        Activity::Asking, Activity::Planning, Activity::Delegating, Activity::Done, Activity::Failed,
    ];

    /// A short present-tense label ("Writing", "Reading"…).
    pub fn label(self) -> &'static str {
        match self {
            Activity::Thinking => "Thinking",
            Activity::Writing => "Writing",
            Activity::Reading => "Reading",
            Activity::Editing => "Editing",
            Activity::Deleting => "Deleting",
            Activity::Uploading => "Uploading",
            Activity::Downloading => "Downloading",
            Activity::Searching => "Searching",
            Activity::Looking => "Looking",
            Activity::Running => "Running",
            Activity::Browsing => "Browsing",
            Activity::Waiting => "Waiting",
            Activity::Asking => "Asking you",
            Activity::Planning => "Planning",
            Activity::Delegating => "Delegating",
            Activity::Done => "Done",
            Activity::Failed => "Failed",
        }
    }
}

fn has(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

/// What a shell command does, by its words.
fn of_command(cmd: &str) -> Activity {
    let c = cmd.to_ascii_lowercase();
    // the first word of each command in a chain
    let heads: Vec<&str> = c.split(['|', ';', '&', '\n']).filter_map(|s| s.split_whitespace().next()).collect();
    let starts = |ws: &[&str]| heads.iter().any(|h| ws.contains(h));
    if starts(&["rm", "rmdir", "del", "erase", "remove-item", "ri", "rd", "unlink"]) || has(&c, &["git rm ", "shutil.rmtree", "os.remove("]) {
        Activity::Deleting
    } else if has(&c, &["git push", "upload", "scp ", "rsync", "gh release create", "publish", "twine", "cargo publish", "npm publish", "invoke-restmethod -method post", "curl -t", "--upload-file"]) {
        Activity::Uploading
    } else if has(&c, &["curl", "wget", "invoke-webrequest", "download", "git clone", "git pull", "git fetch", "pip install", "npm install", "npm i ", "cargo add", "winget install", "huggingface-cli", "hf download", "ollama pull"]) {
        Activity::Downloading
    } else if has(&c, &["start-sleep", "sleep ", "timeout /t", "wait-process", "waitforexit"]) {
        Activity::Waiting
    } else if starts(&["select-string", "grep", "rg", "findstr", "find", "sls"]) || has(&c, &["get-childitem -recurse", "where-object"]) {
        Activity::Searching
    } else if starts(&["get-content", "gc", "cat", "type", "head", "tail", "less", "more"]) {
        Activity::Reading
    } else if starts(&["set-content", "out-file", "add-content", "new-item", "tee", "echo"]) || has(&c, &["| out-file", " > ", " >> "]) {
        Activity::Writing
    } else if has(&c, &["screenshot", "vinput look", "capture"]) {
        Activity::Looking
    } else {
        Activity::Running
    }
}

/// What a tool call is doing, from its name and input.
pub fn of_tool(name: &str, input: &Value) -> Activity {
    let n = name.to_ascii_lowercase();
    let cmd = input.get("command").and_then(Value::as_str).unwrap_or_default();
    let path = input.get("file_path").or_else(|| input.get("path")).and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
    let image = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| path.ends_with(e));
    if n == "bash" || n == "powershell" || n.ends_with("run_in_terminal") || n.contains("shell") {
        of_command(cmd)
    } else if has(&n, &["askuserquestion", "ask_user", "request_access", "permission"]) {
        Activity::Asking
    } else if has(&n, &["todowrite", "exitplanmode", "enterplanmode", "plan", "update_plan"]) {
        Activity::Planning
    } else if n == "task" || n == "agent" || has(&n, &["start_session", "sendmessage", "delegate", "subagent"]) {
        Activity::Delegating
    } else if has(&n, &["screenshot", "zoom", "computer", "look", "read_widget"]) || (n == "read" && image) {
        Activity::Looking
    } else if has(&n, &["delete", "remove", "trash"]) {
        Activity::Deleting
    } else if has(&n, &["upload", "publish", "push", "send_message", "create_draft"]) {
        Activity::Uploading
    } else if has(&n, &["download", "pull", "fetch_file", "export"]) {
        Activity::Downloading
    } else if has(&n, &["edit", "replace", "update"]) {
        Activity::Editing
    } else if has(&n, &["write", "create", "notebook"]) {
        Activity::Writing
    } else if has(&n, &["grep", "glob", "search", "find", "toolsearch", "query", "list"]) {
        Activity::Searching
    } else if has(&n, &["webfetch", "browser", "navigate", "chrome", "web", "page"]) {
        Activity::Browsing
    } else if has(&n, &["read", "get_", "cat"]) {
        Activity::Reading
    } else if has(&n, &["wait", "sleep", "monitor"]) {
        Activity::Waiting
    } else {
        Activity::Running
    }
}

/// What a free-text status line ("Reading main.rs…", "Loading the model…") describes, if anything.
pub fn of_status(status: &str) -> Option<Activity> {
    let s = status.to_lowercase();
    // longer words first: "downloading" must not be read as "load"
    let pick = [
        (&["upload", "push", "publish", "sending", "رفع", "إرسال"][..], Activity::Uploading),
        (&["download", "fetch", "pull", "install", "تنزيل", "تحميل"], Activity::Downloading),
        (&["think", "reason", "يفكر", "تفكير"], Activity::Thinking),
        (&["writ", "creat", "يكتب", "كتابة"], Activity::Writing),
        (&["read", "load", "open", "يقرأ", "قراءة"], Activity::Reading),
        (&["edit", "chang", "fix", "patch", "تعديل", "يعدل"], Activity::Editing),
        (&["delet", "remov", "clean", "حذف", "يحذف"], Activity::Deleting),
        (&["search", "find", "look for", "بحث", "يبحث"], Activity::Searching),
        (&["look", "screen", "see", "watch", "view", "ينظر"], Activity::Looking),
        (&["brows", "web", "page", "تصفح"], Activity::Browsing),
        (&["wait", "queue", "pause", "انتظار", "ينتظر"], Activity::Waiting),
        (&["ask", "question", "approv", "سؤال"], Activity::Asking),
        (&["plan", "خطة", "يخطط"], Activity::Planning),
        (&["agent", "delegat", "worker", "swarm"], Activity::Delegating),
        (&["run", "build", "test", "compil", "تشغيل", "بناء"], Activity::Running),
    ];
    pick.iter().find(|(w, _)| has(&s, w)).map(|(_, a)| *a)
}

/// What the chat in `tab` is doing right now: a question waiting for you, the newest unfinished
/// tool, the reply being written, or thinking.
pub fn of_tab(tab: &Tab) -> Activity {
    if !tab.asks.is_empty() {
        return Activity::Asking;
    }
    if tab.paused {
        return Activity::Waiting;
    }
    if !tab.busy && tab.helpers() > 0 {
        return Activity::Delegating;
    }
    for it in tab.items.iter().rev().take(6) {
        match it {
            Item::Tool { name, input, result: None, .. } => {
                let v: Value = serde_json::from_str(input).unwrap_or_else(|_| serde_json::json!({ "command": input }));
                return of_tool(name, &v);
            }
            Item::Tool { .. } | Item::User { .. } | Item::Done { .. } => break,
            Item::Assistant { text, .. } if !text.trim().is_empty() => return Activity::Writing,
            _ => {}
        }
    }
    of_status(&tab.phase).unwrap_or(Activity::Thinking)
}

const CORAL: Color32 = Color32::from_rgb(245, 128, 104);

fn ease(f: f32) -> f32 {
    let f = f.clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

fn disc(p: &Painter, c: Pos2, r: f32, rim: Color32) {
    p.circle_filled(c, r, Color32::from_rgba_unmultiplied(22, 20, 24, 215));
    p.circle_stroke(c, r - 0.5, Stroke::new(1.0, rim.gamma_multiply(0.38)));
}

/// Paint the looping animation for `a` inside `rect` (about 16–40 px square), at time `t` seconds.
/// `color` tints the picture (the coral of the three-dot mark looks right on dark).
pub fn paint(p: &Painter, rect: Rect, a: Activity, t: f32, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0;
    if a == Activity::Thinking {
        crate::fx::paint_morph_dots(p, c, r, t);
        return;
    }
    let ink = if color == Color32::TRANSPARENT { CORAL } else { color };
    let rim = match a {
        Activity::Done => Color32::from_rgb(110, 210, 150),
        Activity::Failed => Color32::from_rgb(240, 90, 90),
        _ => ink,
    };
    disc(p, c, r, rim);
    let u = r * 0.52; // the picture's half-size inside the disc
    let w = (r * 0.11).max(1.2);
    let s = Stroke::new(w, ink);
    let faint = Stroke::new(w, ink.gamma_multiply(0.35));
    let at = |x: f32, y: f32| c + vec2(x * u, y * u);
    match a {
        Activity::Thinking => {}
        Activity::Writing => {
            // a pen drawing a wavy line that grows, then starts again
            let f = (t * 0.7).fract();
            let n = 18;
            let shown = (f * 1.25).min(1.0);
            let mut pts = Vec::new();
            for k in 0..=n {
                let x = -1.0 + 2.0 * k as f32 / n as f32 * shown;
                pts.push(at(x, 0.45 + 0.18 * (x * 7.0).sin()));
            }
            p.add(egui::Shape::line(pts.clone(), s));
            let tip = *pts.last().unwrap_or(&c);
            // the pen: a slanted body ending at the tip
            let back = tip + vec2(0.55 * u, -0.95 * u);
            p.line_segment([tip, back], Stroke::new(w * 2.2, ink));
            p.circle_filled(tip, w * 0.8, Color32::WHITE.gamma_multiply(0.85));
        }
        Activity::Reading => {
            // a page with lines and a bright bar reading down it
            let page = Rect::from_center_size(c, vec2(1.5 * u, 1.9 * u));
            p.rect_stroke(page, 2.0, s, egui::StrokeKind::Middle);
            let f = (t * 0.8).fract();
            for k in 0..4 {
                let y = -0.55 + 0.37 * k as f32;
                let lit = ((f * 4.0).floor() as i32) == k;
                p.line_segment([at(-0.5, y), at(if k == 3 { 0.15 } else { 0.5 }, y)], if lit { Stroke::new(w * 1.3, Color32::WHITE.gamma_multiply(0.9)) } else { faint });
            }
        }
        Activity::Editing => {
            // lines, one of them rewritten: it shrinks back and grows again, with a caret
            let page = Rect::from_center_size(c, vec2(1.5 * u, 1.9 * u));
            p.rect_stroke(page, 2.0, faint, egui::StrokeKind::Middle);
            p.line_segment([at(-0.5, -0.5), at(0.5, -0.5)], faint);
            p.line_segment([at(-0.5, 0.45), at(0.3, 0.45)], faint);
            let f = (t * 0.6).fract();
            let len = if f < 0.5 { 1.0 - ease(f * 2.0) } else { ease((f - 0.5) * 2.0) };
            let x1 = -0.5 + len.max(0.05);
            p.line_segment([at(-0.5, 0.0), at(x1, 0.0)], s);
            if (t * 3.0).fract() < 0.6 {
                p.line_segment([at(x1 + 0.08, -0.22), at(x1 + 0.08, 0.22)], Stroke::new(w, Color32::WHITE));
            }
        }
        Activity::Deleting => {
            // a bin whose lid lifts while a scrap drops in
            let f = (t * 0.8).fract();
            let lift = (f * TAU).sin().max(0.0) * 0.35;
            let body = [at(-0.6, -0.25), at(0.6, -0.25), at(0.45, 0.95), at(-0.45, 0.95)];
            p.add(egui::Shape::closed_line(body.to_vec(), s));
            for x in [-0.2, 0.2] {
                p.line_segment([at(x, 0.05), at(x * 0.85, 0.75)], faint);
            }
            let lid_y = -0.45 - lift;
            p.line_segment([at(-0.75, lid_y), at(0.75, lid_y - lift * 0.3)], Stroke::new(w * 1.3, ink));
            p.line_segment([at(-0.18, lid_y - 0.15), at(0.18, lid_y - 0.17)], s);
            if f < 0.55 {
                let y = -1.2 + ease(f / 0.55) * 1.3;
                p.rect_filled(Rect::from_center_size(at(0.0, y), vec2(0.35 * u, 0.3 * u)), 1.0, Color32::WHITE.gamma_multiply(0.8 * (1.0 - f)));
            }
        }
        Activity::Uploading | Activity::Downloading => {
            // an arrow passing through a tray, up or down, again and again
            let up = a == Activity::Uploading;
            let f = (t * 0.9).fract();
            p.add(egui::Shape::line(vec![at(-0.8, 0.45), at(-0.8, 0.9), at(0.8, 0.9), at(0.8, 0.45)], s));
            let y0 = if up { 0.6 } else { -1.3 };
            let y1 = if up { -1.3 } else { 0.6 };
            let y = y0 + (y1 - y0) * ease(f);
            let alpha = (1.0 - (2.0 * f - 1.0).abs() * 0.7).clamp(0.2, 1.0);
            let st = Stroke::new(w * 1.3, ink.gamma_multiply(alpha));
            let (tail, head) = if up { (y + 0.7, y) } else { (y - 0.7, y) };
            let dir = if up { 1.0 } else { -1.0 };
            p.line_segment([at(0.0, tail), at(0.0, head)], st);
            p.line_segment([at(-0.35, head + 0.35 * dir), at(0.0, head)], st);
            p.line_segment([at(0.35, head + 0.35 * dir), at(0.0, head)], st);
        }
        Activity::Searching => {
            // a magnifier moving in a small circle
            let o = vec2((t * 2.4).cos(), (t * 2.4).sin()) * 0.22 * u;
            let lens = c + o + vec2(-0.15 * u, -0.15 * u);
            p.circle_stroke(lens, 0.5 * u, s);
            let d = vec2(0.7071, 0.7071);
            p.line_segment([lens + d * 0.5 * u, lens + d * 1.05 * u], Stroke::new(w * 1.8, ink));
            p.circle_filled(lens + vec2(-0.18 * u, -0.18 * u), w * 0.7, Color32::WHITE.gamma_multiply(0.7));
        }
        Activity::Looking => {
            // an eye: the pupil looks around, now and then it blinks
            let blink = { let f = (t * 0.35).fract(); if f > 0.93 { ((f - 0.93) / 0.07 * TAU / 2.0).sin() } else { 0.0 } };
            let open = 0.62 * (1.0 - blink);
            let n = 16;
            let mut top = Vec::new();
            let mut bot = Vec::new();
            for k in 0..=n {
                let x = -1.0 + 2.0 * k as f32 / n as f32;
                let h = open * (1.0 - x * x);
                top.push(at(x, -h));
                bot.push(at(x, h));
            }
            p.add(egui::Shape::line(top, s));
            p.add(egui::Shape::line(bot, s));
            if open > 0.15 {
                let look = vec2((t * 1.3).sin() * 0.35, (t * 0.9).cos() * 0.1);
                p.circle_filled(at(look.x, look.y), 0.3 * u * (open / 0.62), ink);
                p.circle_filled(at(look.x + 0.1, look.y - 0.1), w * 0.6, Color32::WHITE);
            }
        }
        Activity::Running => {
            // a prompt with a blinking block, and a ring turning round it
            p.line_segment([at(-0.6, -0.35), at(-0.2, 0.0)], s);
            p.line_segment([at(-0.2, 0.0), at(-0.6, 0.35)], s);
            if (t * 2.2).fract() < 0.55 {
                p.rect_filled(Rect::from_min_max(at(0.05, 0.15), at(0.6, 0.4)), 1.0, Color32::WHITE.gamma_multiply(0.85));
            }
            let a0 = t * 4.0;
            let pts: Vec<Pos2> = (0..=14).map(|k| c + Vec2::angled(a0 + k as f32 * 0.12) * (r - 2.5 * w)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(w, ink.gamma_multiply(0.8))));
        }
        Activity::Browsing => {
            // a globe turning: the meridians slide round
            p.circle_stroke(c, u, s);
            p.line_segment([at(-1.0, 0.0), at(1.0, 0.0)], faint);
            p.line_segment([at(-0.85, -0.5), at(0.85, -0.5)], faint);
            p.line_segment([at(-0.85, 0.5), at(0.85, 0.5)], faint);
            for k in 0..3 {
                let ph = (t * 0.8 + k as f32 / 3.0).fract();
                let x = (ph * TAU / 2.0).cos(); // -1..1 across the face
                let n = 12;
                let pts: Vec<Pos2> = (0..=n)
                    .map(|j| {
                        let th = -TAU / 4.0 + TAU / 2.0 * j as f32 / n as f32;
                        at(x * th.cos(), th.sin())
                    })
                    .collect();
                let front = (ph * TAU / 2.0).sin();
                p.add(egui::Shape::line(pts, Stroke::new(w, ink.gamma_multiply(0.3 + 0.7 * front))));
            }
        }
        Activity::Waiting => {
            // an hourglass: sand runs down, then it turns over
            let f = (t * 0.45).fract();
            let turn = if f > 0.85 { ease((f - 0.85) / 0.15) } else { 0.0 };
            let ang = turn * TAU / 2.0;
            let rot = |x: f32, y: f32| -> Pos2 { let v = Vec2::new(x, y); c + Vec2::new(v.x * ang.cos() - v.y * ang.sin(), v.x * ang.sin() + v.y * ang.cos()) * u };
            let glass = vec![rot(-0.6, -0.9), rot(0.6, -0.9), rot(0.08, 0.0), rot(0.6, 0.9), rot(-0.6, 0.9), rot(-0.08, 0.0)];
            p.add(egui::Shape::closed_line(glass, s));
            if turn == 0.0 {
                let left = 1.0 - f / 0.85;
                // the top heap shrinks, the bottom one grows, a thin stream between
                let ht = 0.75 * left;
                p.add(egui::Shape::convex_polygon(vec![rot(-0.5 * left.sqrt(), -ht), rot(0.5 * left.sqrt(), -ht), rot(0.0, -0.02)], ink.gamma_multiply(0.85), Stroke::NONE));
                let hb = 0.75 * (1.0 - left);
                p.add(egui::Shape::convex_polygon(vec![rot(-0.52, 0.85), rot(0.52, 0.85), rot(0.0, 0.85 - hb)], ink.gamma_multiply(0.85), Stroke::NONE));
                p.line_segment([rot(0.0, 0.0), rot(0.0, 0.8)], Stroke::new(w * 0.6, ink.gamma_multiply(0.7)));
            }
        }
        Activity::Asking => {
            // a question mark bobbing, with a ring of notice round it
            let bob = (t * 3.0).sin() * 0.12;
            let galley = p.layout_no_wrap("?".into(), egui::FontId::proportional(r * 1.25), ink);
            let pos = c + vec2(-galley.size().x / 2.0, -galley.size().y / 2.0 + bob * u);
            p.galley(pos, galley, ink);
            let f = (t * 0.9).fract();
            p.circle_stroke(c, r * (0.55 + 0.4 * f), Stroke::new(w * 0.8, ink.gamma_multiply(0.5 * (1.0 - f))));
        }
        Activity::Planning => {
            // a checklist: the boxes are ticked one by one
            let f = (t * 0.5).fract();
            let done = (f * 4.0).floor() as i32;
            for k in 0..3 {
                let y = -0.6 + 0.6 * k as f32;
                let b = Rect::from_center_size(at(-0.55, y), vec2(0.36 * u, 0.36 * u));
                p.rect_stroke(b, 1.0, Stroke::new(w * 0.8, ink), egui::StrokeKind::Middle);
                if k < done {
                    p.line_segment([at(-0.68, y), at(-0.56, y + 0.12)], Stroke::new(w, Color32::WHITE));
                    p.line_segment([at(-0.56, y + 0.12), at(-0.38, y - 0.16)], Stroke::new(w, Color32::WHITE));
                }
                p.line_segment([at(-0.2, y), at(0.75, y)], if k < done { faint } else { s });
            }
        }
        Activity::Delegating => {
            // one node sends sparks to two others
            let a0 = at(-0.6, 0.0);
            let b0 = at(0.6, -0.6);
            let b1 = at(0.6, 0.6);
            for b in [b0, b1] {
                p.line_segment([a0, b], faint);
            }
            p.circle_filled(a0, 0.28 * u, ink);
            for (k, b) in [b0, b1].into_iter().enumerate() {
                let f = (t * 1.1 + k as f32 * 0.5).fract();
                p.circle_stroke(b, 0.22 * u, s);
                let q = a0 + (b - a0) * ease(f);
                p.circle_filled(q, w * 1.1, Color32::WHITE.gamma_multiply(1.0 - f * 0.5));
                if f > 0.9 {
                    p.circle_filled(b, 0.22 * u, ink.gamma_multiply(0.6));
                }
            }
        }
        Activity::Done => {
            let f = ease((t * 0.6).fract() * 2.0);
            let green = Color32::from_rgb(110, 210, 150);
            let pts = [at(-0.6, 0.0), at(-0.15, 0.45), at(0.65, -0.45)];
            let st = Stroke::new(w * 1.4, green);
            let first = (f * 2.0).min(1.0);
            p.line_segment([pts[0], pts[0] + (pts[1] - pts[0]) * first], st);
            if f > 0.5 {
                let g = (f - 0.5) * 2.0;
                p.line_segment([pts[1], pts[1] + (pts[2] - pts[1]) * g], st);
            }
        }
        Activity::Failed => {
            let red = Color32::from_rgb(240, 90, 90);
            let shake = ((t * 18.0).sin() * 0.06) * if (t * 0.5).fract() < 0.2 { 1.0 } else { 0.0 };
            let st = Stroke::new(w * 1.4, red);
            p.line_segment([at(-0.5 + shake, -0.5), at(0.5 + shake, 0.5)], st);
            p.line_segment([at(0.5 + shake, -0.5), at(-0.5 + shake, 0.5)], st);
        }
    }
    let _ = pos2;
}

/// A widget: allocates `size` and paints `a`, repainting while visible.
pub fn show(ui: &mut egui::Ui, a: Activity, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    paint(ui.painter(), rect, a, t, color);
    ui.ctx().request_repaint();
    resp.on_hover_text(a.label())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tools_map_to_what_they_do() {
        assert_eq!(of_tool("Write", &json!({"file_path": "a.rs"})), Activity::Writing);
        assert_eq!(of_tool("Edit", &json!({"file_path": "a.rs"})), Activity::Editing);
        assert_eq!(of_tool("Read", &json!({"file_path": "a.rs"})), Activity::Reading);
        assert_eq!(of_tool("Read", &json!({"file_path": "shot.PNG"})), Activity::Looking);
        assert_eq!(of_tool("Grep", &json!({})), Activity::Searching);
        assert_eq!(of_tool("WebFetch", &json!({})), Activity::Browsing);
        assert_eq!(of_tool("Task", &json!({})), Activity::Delegating);
        assert_eq!(of_tool("TodoWrite", &json!({})), Activity::Planning);
        assert_eq!(of_tool("AskUserQuestion", &json!({})), Activity::Asking);
        assert_eq!(of_tool("Bash", &json!({"command": "rm -rf build"})), Activity::Deleting);
        assert_eq!(of_tool("PowerShell", &json!({"command": "Invoke-WebRequest https://x -OutFile y"})), Activity::Downloading);
        assert_eq!(of_tool("Bash", &json!({"command": "git push origin main"})), Activity::Uploading);
        assert_eq!(of_tool("PowerShell", &json!({"command": "Start-Sleep 5"})), Activity::Waiting);
        assert_eq!(of_tool("Bash", &json!({"command": "cargo build"})), Activity::Running);
    }

    #[test]
    fn status_words_in_both_languages() {
        assert_eq!(of_status("Reading main.rs"), Some(Activity::Reading));
        assert_eq!(of_status("يكتب الملف"), Some(Activity::Writing));
        assert_eq!(of_status("Downloading the model"), Some(Activity::Downloading));
        assert_eq!(of_status(""), None);
    }
}
