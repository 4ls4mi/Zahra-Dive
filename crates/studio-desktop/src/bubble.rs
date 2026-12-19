//! The DeskDive bubble: a glass orb on the desktop (`AlsamiStudio --deskdive`), ported from
//! DeskDiveBubble.cs. Four brains: local Qwen, ChatGPT and cloud models run `deskdive run` thinking
//! through FCC on 8082; Claude runs Claude Code on the user's own sign-in, acting through DeskDive's
//! MCP tools. Speech in: Studio's live Whisper. Speech out: Windows speech, with barge-in ("stop").

use crate::theme::{self, ic};
use crate::voice::{self, Ear, Heard, Voice};
use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, RichText, Stroke, Vec2};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Idle,
    Starting,
    Listening,
    Working,
    Review,
    Paused,
    Done,
    Problem,
}

impl State {
    fn color(self) -> Color32 {
        match self {
            State::Idle => theme::accent(),
            State::Starting | State::Review => theme::WARN,
            State::Listening => theme::accent2(),
            State::Working => theme::VIOLET,
            State::Paused => theme::muted(),
            State::Done => Color32::from_rgb(0x86, 0xEF, 0xAC),
            State::Problem => theme::DANGER,
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            State::Listening => ic::MIC,
            State::Working => ic::SPARK,
            State::Review => ic::WARN,
            State::Paused => ic::PAUSE,
            State::Done => ic::CHECK,
            State::Problem => ic::WARN,
            _ => ic::MIC,
        }
    }
}

const BRAINS: [&str; 4] = ["local", "claude", "chatgpt", "cloud"];
const DESKDIVE_TOOLS: [&str; 9] = ["desktop_observe", "desktop_act", "desktop_draw", "desktop_clear_drawings", "window_arrange", "window_list", "session_status", "session_resume", "session_stop"];
const CLAUDE_BRIEF: &str = "You are the DeskDive desktop assistant in ALSAMI AI Code Studio, working on the user's Windows PC through the deskdive \
tools: desktop_observe shows the screen, desktop_act clicks, types, scrolls and presses keys, desktop_draw paints \
artwork on the desktop (desktop_clear_drawings removes it), window_arrange moves, resizes (from any corner), snaps, maximizes, minimizes, restores or raises a window without the user's mouse (use it for any window size or position request, never drag window edges), window_list shows the open windows, session_status/session_resume/session_stop manage the session. \
When asked to draw, draw like a skilled illustrator, never with a few plain circles and boxes: one detailed SVG with many \
hand-drawn-looking path strokes of varied width, soft gradients, shading and highlights, fine detail, built up in drawing \
order. Point things out with desktop_draw too (an arrow or circle path). \
The words come from an always-on microphone: if they are clearly not meant for you (the user talking with \
someone else, a call, TV, singing), reply with just \"\u{2026}\" and do nothing. Your name is Zahra. \
Spoken requests arrive while the user is still talking: a message starting [still talking] is the start of a \
sentence, more follows as [still talking] \u{2026}words and ends with [done talking]. Start the first clear action \
of the words you have at once (\"open notepad\" → open it now) and fold in each new piece as it comes; never \
wait for the end, never redo what is done. While a [still talking] sentence is not yet an action, reply with just \"\u{2026}\" \
and wait. After [done talking], always answer in words: if the request is vague (\"can you fix something for me?\"), \
ask briefly what they mean (\"Sure, what should I fix?\"). \
Act at once: do the first step right away and go step by step; never plan the whole task before acting, keep thinking \
short. The user may talk while you work; their newest words always win (\"don't go left, go up\"). \
To animate a drawing, give each moving part an id and pass desktop_draw animations (or frames for a flipbook). Look before you act and check the result \
after. Do only what the user asked. DeskDive pauses when the user moves the mouse or types, and risky steps wait for \
the user's Confirm on DeskDive's overlay: tell them when that is needed. Answer in one to three short sentences that \
read well aloud, in the user's language. Always answer in the language the user speaks to you: Egyptian Arabic when they speak Arabic, English when they speak English. Do not switch languages unless they do.";

/// Reverse search, for Zahra on Claude: what she runs and how she answers.
const REVSEARCH_BRIEF: &str = " Reverse search: when the user asks what or who something on their screen is, where a picture or \
video comes from, or to look it up (\"what is this?\", \"search this picture\", \"find out about this video\"), run the \
revsearch command with Bash: `revsearch` (the window they are looking at), `revsearch --clip 6` (a playing video, frames \
over 6 seconds), `revsearch -w \"<window>\"`, or `revsearch <file or link>`. It searches Yandex in the background and \
prints what the picture shows, the pages it is on and links to open Google Lens and Bing. Answer from those results \
in a few spoken sentences: what it is, the event, place, product or public person it shows, and the main source. \
Never name a private person from a face match, and say when the results are unsure. Run no other commands.";

/// The Studio's tools folder with revsearch, if this PC has it.
fn revsearch_dir() -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Some(r) = studio_core::Paths::studio_root() {
        roots.push(r);
    }
    if let Some(p) = studio_core::Paths::discover() {
        roots.push(p.root);
    }
    roots.into_iter().map(|r| r.join("tools").join("bin")).find(|d| d.join("revsearch.py").is_file() && d.join("revsearch").is_file())
}

/// What background work tells the window.
enum Msg {
    Route { peek: bool, prompt: Option<String>, result: Option<Value> },
    Paint(State, String, bool),
    Status(u64, String),
    Reply(u64, String),
    AgentExit { wgen: u64, code: i32, last_err: String },
    ClaudeTool(u64, String),
    ClaudeSession(String),
    /// a few words for the step Claude is taking, for the little label under the orb
    ClaudeAction(u64, String),
    /// Claude finished answering one message (it may have more to read)
    ClaudeIdle(u64),
    ClaudeEnd { wgen: u64, failure: Option<String>, said: bool, code: i32, last_err: String },
}

#[derive(Default)]
struct Procs {
    agent: Option<Child>,
    agent_in: Option<ChildStdin>,
    claude: Option<Child>,
    /// Claude's input while a turn runs: more of what you say goes in as you say it
    claude_in: Option<ChildStdin>,
    whisper: Option<Child>,
}

pub struct Bubble {
    /// Starts the engine, or joins the running one, so the orb works without the main window.
    _net: crate::net::Net,
    root: PathBuf,
    data: PathBuf,
    base: String,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    ctx: egui::Context,
    state: State,
    caption: String,
    keep_panel: bool,
    command: String,
    answer: String,
    show_answer: bool,
    menu: bool,
    on: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
    wgen: Arc<AtomicU64>,
    procs: Arc<Mutex<Procs>>,
    brain: String,
    picks: serde_json::Map<String, Value>,
    route: Value,
    brain_label: String,
    voice_input: bool,
    speak: bool,
    claude_session: Option<String>,
    claude_running: bool,
    listen_now: bool,
    ear: Option<(Ear, mpsc::Receiver<Heard>)>,
    barge: Option<(Ear, mpsc::Receiver<Heard>)>,
    spoken_now: String,
    listen_after_voice: bool,
    voice: Voice,
    hovered_at: Instant,
    t0: Instant,
    /// The soft glass orb: smoothed voice level, slosh angle and speed, click squish, liquid colours.
    glass: Glass,
    orb_hover: bool,
    interrupted: Option<Instant>,
    /// Careful: Claude thinks more before each step (slower). Off = fast, low effort.
    careful: bool,
    /// How much she thinks before each step: 0 off, 1 low, 2 medium, 3 high (every brain)
    think: u8,
    /// Saying "Zahra" starts the orb hands-free (the microphone stays on, words stay on this PC)
    wake: bool,
    /// Only act on words that call Zahra by name (or follow up within a few seconds)
    named_only: bool,
    /// how permission is asked: "screen" (a card), "voice" (say yes or no) or "both"
    ask_by: String,
    /// when you last talked with Zahra: follow-ups without her name count for a little while
    last_talk: Instant,
    last_quick: Option<crate::quick::Quick>,
    wake_tried: bool,
    /// paused by you (the label's pause button): it waits for resume
    paused: bool,
    /// told to stop listening: the microphone stays closed until you click the orb
    asleep: bool,
    demo_answered: bool,
    pointer_tex: Option<egui::TextureHandle>,
    /// permission questions from the desktop actions, and the one on screen
    ask_rx: Option<std::sync::mpsc::Receiver<crate::bginput::Ask>>,
    ask: Option<(String, String, std::sync::mpsc::Sender<bool>, Instant)>,
    ask_ptr: Option<Pos2>,
    ask_trail: std::collections::VecDeque<(Pos2, Instant)>,
    read_trail: std::collections::VecDeque<(Pos2, Instant)>,
    /// the themed menu opened from the tray icon: anchor (points), size, and whether it had focus
    tray_menu: Option<(Pos2, Vec2, bool)>,
    tray_menu_done: bool,
    /// the tray menu has been measured and is on screen; its last size, for the next opening
    tray_shown: bool,
    /// you last spoke or typed in Arabic: the pill's words follow
    arabic: bool,
    /// when you last said something in Arabic
    arabic_at: Option<Instant>,
    /// updates from GitHub: results come in here (None = checked by hand, nothing newer)
    upd_tx: std::sync::mpsc::Sender<Option<crate::update::Release>>,
    upd_rx: std::sync::mpsc::Receiver<Option<crate::update::Release>>,
    /// a newer release, and whether its card is showing
    update: Option<crate::update::Release>,
    update_card: bool,
    /// when a permission card was last answered, and when the update card first showed
    answered_at: Option<Instant>,
    /// a card answered by voice: shown a moment longer while her pointer presses the chosen button
    ask_closing: Option<(String, String, bool, Instant)>,
    update_since: Option<Instant>,
    /// the two buttons of the card beside the bubble (no, yes)
    card_labels: (String, String),
    update_fail: Option<Arc<Mutex<Option<String>>>>,
    /// menu_ui is drawing the tray's compact menu
    menu_tray: bool,
    tray_size: Vec2,
    /// the label's text and when it appeared: the pointer reads along it
    read: (String, Instant),
    /// the step being taken now, shown in the label under the orb
    action: String,
    /// the start of what you are saying that was already acted on ("open notepad" of "open notepad and …")
    step_done: String,
    /// when words were last passed to Claude, and how many messages it has taken / finished
    last_push: Instant,
    claude_sent: usize,
    claude_done: usize,
    /// steps for Claude to do once its current step ends
    then_do: Vec<String>,
    mcp_host: Option<crate::mcphost::McpHost>,
    queued: Vec<String>,
    placed: bool,
    menu_max: f32,
    pending: Option<(Pos2, Instant)>,
    sized: bool,
    /// The window's real size (points).
    win: Vec2,
    dragging: bool,
    /// Where the orb sits in the window: on the right side, at the bottom.
    corner: (bool, bool),
    menu_size: Vec2,
    pill_size: Vec2,
    card_size: Vec2,
    /// "studio", "own" or "ask" (the choice card is up)
    link: String,
    link_size: Vec2,
    link_remember: bool,
    tray: Option<crate::orbtray::OrbTray>,
    see_through: bool,
    /// Auto: the brain follows the app in front (Claude, ChatGPT, or Studio's open chat).
    auto: bool,
    following: String,
    looked: Instant,
    /// Answers are written on the desktop itself.
    overlay: crate::overlay::Overlay,
    /// The orb's current outline in window points; the window region follows it.
    outline: Vec<egui::Pos2>,
    /// When the current answer arrived: it types out from here and hides itself after a while.
    answer_at: Instant,
    /// Loudness only (no audio kept) while DeskDive itself listens, so the orb can show it hears you.
    meter: Option<crate::voice::Mic>,
    last_size: Vec2,
    pos: Option<Pos2>,
    shape_key: Vec<i32>,
}

fn short(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n { format!("{}\u{2026}", s.chars().take(n).collect::<String>()) } else { s }
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().expect("http client")
}

/// Runs one async job on a small runtime in its own thread.
fn background<F: std::future::Future<Output = ()> + Send + 'static>(f: F) {
    std::thread::spawn(move || {
        if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
            rt.block_on(f);
        }
    });
}

async fn answers(url: &str) -> bool {
    http().get(url).send().await.is_ok_and(|r| r.status().is_success())
}

async fn qwen_loaded(port: u64) -> bool {
    if let Ok(r) = http().get(format!("http://127.0.0.1:{port}/v1/status")).send().await
        && r.status().is_success()
        && let Ok(v) = r.json::<Value>().await
        && let Some(n) = v.pointer("/concurrency/serving").and_then(Value::as_i64)
    {
        return n > 0;
    }
    answers(&format!("http://127.0.0.1:{port}/v1/models")).await
}

pub fn deskdive_exe() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("DESKDIVE_EXE")
        && Path::new(&p).is_file()
    {
        return Some(p.into());
    }
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        let p = Path::new(&l).join("DeskDive").join("bin").join("deskdive.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    std::env::var("PATH").ok()?.split(';').map(|d| Path::new(d.trim()).join("deskdive.exe")).find(|p| p.is_file())
}

fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The TOML `deskdive run` uses: the model through FCC's Claude-style endpoint, and local Whisper.
fn config(model: &str, endpoint: &str, whisper: bool, think: u8) -> String {
    let mut s = String::from("# Written by Code Studio for the DeskDive bubble. Regenerated on every start.\n[routing]\n");
    s += &format!("speech = \"{}\"\n", if whisper { "whisper" } else { "disabled" });
    s += "brain = \"qwen\"\nmotor = \"direct\"\nverify = \"os\"\n\n[profiles.qwen]\nadapter = \"anthropic\"\n";
    s += &format!("model = {}\nendpoint = {}\napi_key_env = \"STUDIO_FCC_KEY\"\n", toml_str(model), toml_str(endpoint));
    // thinking before each step (Zahra's Thinking choice)
    s += &format!("thinking = {}\n", think > 0);
    if think > 0 {
        s += &format!("reasoning_effort = \"{}\"\n", ["low", "low", "medium", "high"][think.min(3) as usize]);
    }
    if whisper {
        s += "\n[profiles.whisper]\nadapter = \"openai-transcribe\"\nmodel = \"large-v3-turbo\"\nendpoint = \"http://127.0.0.1:8178/v1\"\n";
    }
    s
}

/// A few words for what Claude is doing on the desktop right now ("Clicking Save", "Typing hello").
fn action_words(tool: &str, input: &Value) -> String {
    let what = |t: &Value| t["query"].as_str().map(|q| format!(" {}", short(q, 28))).unwrap_or_default();
    match tool.trim_start_matches("mcp__deskdive__") {
        "desktop_observe" => "Looking at the screen".into(),
        "desktop_draw" => "Drawing".into(),
        "desktop_clear_drawings" => "Clearing drawings".into(),
        "window_list" => "Looking at the open windows".into(),
        "window_arrange" => {
            let w = input["window"].as_str().filter(|w| !w.is_empty() && *w != "active").map(|w| format!(" {}", short(w, 24))).unwrap_or_default();
            match input["action"].as_str().unwrap_or("") {
                "resize" | "scale" | "bounds" => format!("Resizing{w}"),
                "move" | "center" => format!("Moving{w}"),
                "snap_left" | "snap_right" | "snap_top" | "snap_bottom" => format!("Snapping{w}"),
                "maximize" => format!("Maximizing{w}"),
                "minimize" => format!("Minimizing{w}"),
                "restore" => format!("Restoring{w}"),
                _ => format!("Bringing up{w}"),
            }
        }
        "session_stop" => "Stopping".into(),
        "desktop_act" => {
            let a = input.get("action").or_else(|| input.pointer("/update/ready"));
            if let Some(sem) = input.pointer("/update/semantic_action") {
                let intent = sem["intent"].as_str().unwrap_or("").replace('_', " ");
                return short(&format!("{} {}", cap(&intent), sem["target"].as_str().unwrap_or("")).trim().to_string(), 34);
            }
            let Some((k, v)) = a.and_then(Value::as_object).and_then(|o| o.iter().next()) else { return "Working".into() };
            match k.as_str() {
                "click" => format!("{}{}", if v["count"].as_u64() == Some(2) { "Double-clicking" } else if v["button"].as_str() == Some("right") { "Right-clicking" } else { "Clicking" }, what(&v["target"])),
                "text" => format!("Typing \u{201C}{}\u{201D}", short(v.as_str().unwrap_or(""), 22)),
                "key" => format!("Pressing {}", v["chord"].as_array().map(|c| c.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("+")).unwrap_or_default()),
                "drag" => "Selecting".into(),
                "scroll" => format!("Scrolling {}", if v["delta"].as_i64().unwrap_or(-1) < 0 { "down" } else { "up" }),
                "move" => format!("Moving{}", what(&v["target"])),
                "inspect" => format!("Checking{}", what(&v["target"])),
                "wait" => "Waiting".into(),
                _ => "Working".into(),
            }
        }
        t => doing(t).trim_end_matches('\u{2026}').to_string(),
    }
}

/// Her fixed lines (captions) in Egyptian Arabic. Anything not listed goes through the pill's words.
fn line_arabic(en: &str) -> String {
    if crate::overlay::has_arabic(en) {
        return en.to_string();
    }
    let t = en.trim();
    let whole: &[(&str, &str)] = &[
        ("Still working on the last request. Esc stops it.", "لسه بشتغل على الطلب اللي فات. Esc بيوقفه."),
        ("Got it. Starting\u{2026}", "تمام. ببدأ\u{2026}"),
        ("Opening the model providers page\u{2026}", "بفتح صفحة مزودين الموديلات\u{2026}"),
        ("Add a provider on that page, then pick its model under Brain.", "ضيف مزود من الصفحة دي، وبعدين اختار الموديل بتاعه من Brain."),
        ("The model providers page did not open.", "صفحة مزودين الموديلات مفتحتش."),
        ("Type what Claude should do below.", "اكتب تحت عايزني أعمل إيه."),
        ("Finished. The reply is on her panel.", "خلصت. الرد ظاهر في اللوحة."),
        ("Listening\u{2026} say what to do.", "بسمعك\u{2026} قول عايزني أعمل إيه."),
        ("Ready. Type a command below.", "جاهزة. اكتب طلبك تحت."),
        ("Heard you, working\u{2026} move the mouse to take over.", "سمعتك وبشتغل\u{2026} حرك الماوس عشان تمسك انت."),
        ("Paused \u{2014} you have control. Type /resume or a new command.", "وقفت مؤقتًا، التحكم معاك. اكتب /resume أو طلب جديد."),
        ("Check the overlay and click Confirm to allow this step.", "بص على الشاشة ودوس Confirm عشان توافق على الخطوة دي."),
        ("Claude Code or DeskDive is missing on this PC.", "Claude Code أو DeskDive مش متسطبين على الجهاز."),
        ("Sleeping. Say \u{201C}Zahra, come to me\u{201D} to wake me.", "نايمة. قول «زهرة تعالي» عشان أصحى."),
        ("Yes? I\u{2019}m listening.", "أيوه؟ بسمعك."),
        ("Stopped listening.", "بطلت أسمع."),
        ("Paused for you \u{2026} listening.", "وقفت عشانك\u{2026} بسمعك."),
        ("Starting fresh: she forgets the earlier requests.", "بدأنا من جديد: نسيت الطلبات اللي فاتت."),
        ("Zahra stopped. Click the orb to start again.", "زهرة وقفت. دوس على الفقاعة عشان نبدأ تاني."),
        ("Claude answered.", "رديت عليك."),
        ("Done.", "خلصت."),
        ("Paused. Press play or say what to do.", "واقفة مؤقتًا. دوس تشغيل أو قول أعمل إيه."),
        ("Stopped.", "وقفت."),
        ("Allowed.", "تمام، مسموح."),
        ("Not allowed: she will ask you what to do.", "مش مسموح: هسألك أعمل إيه."),
        ("Connecting to Claude\u{2026}", "بتوصل بـ Claude\u{2026}"),
        ("Connecting to ChatGPT\u{2026}", "بتوصل بـ ChatGPT\u{2026}"),
        ("Connecting to the cloud model\u{2026}", "بتوصل بالموديل اللي على السحابة\u{2026}"),
        ("Getting local Qwen ready\u{2026}", "بجهز Qwen على الجهاز\u{2026}"),
        ("Checking for updates\u{2026}", "بشوف في تحديث\u{2026}"),
    ];
    if let Some((_, a)) = whole.iter().find(|(e, _)| *e == t) {
        return a.to_string();
    }
    for (e, a) in [("Heard: ", "سمعت: "), ("Doing: ", "بعمل: "), ("Changing course: ", "بغير الخطة: "), ("On it: ", "حاضر: "), ("Downloading Zahra ", "بنزل زهرة ")] {
        if let Some(rest) = t.strip_prefix(e) {
            return format!("{a}{rest}");
        }
    }
    if let Some(rest) = t.strip_prefix("Stopped (heard ") {
        return format!("وقفت (سمعت {}", rest);
    }
    pill_arabic(en)
}

/// The pill's words in Arabic (Egyptian, as she speaks), keeping names and typed text as they are.
fn pill_arabic(en: &str) -> String {
    if crate::overlay::has_arabic(en) {
        return en.to_string();
    }
    let t = en.trim().trim_end_matches('\u{2026}').trim_end_matches('.');
    let whole = [
        ("Working", "بشتغل\u{2026}"),
        ("Paused", "واقفة مؤقتًا"),
        ("Problem", "في مشكلة"),
        ("Done", "خلصت"),
        ("Listening", "بسمعك\u{2026}"),
        ("Looking at the screen", "ببص على الشاشة"),
        ("Looking at the open windows", "ببص على الشبابيك المفتوحة"),
        ("Looking at your screen", "ببص على الشاشة"),
        ("Drawing", "برسم"),
        ("Clearing drawings", "بمسح الرسومات"),
        ("Stopping", "بوقف"),
        ("Stopping", "بوقف"),
        ("Selecting", "بحدد"),
        ("Waiting", "مستنية"),
        ("Scrolling down", "بنزل لتحت"),
        ("Scrolling up", "بطلع لفوق"),
        ("Pointing it out on screen", "بوريك على الشاشة"),
        ("Checking her session", "بتأكد"),
        ("Resuming", "بكمل"),
        ("Again", "تاني"),
        ("A bit more", "كمان شوية"),
        ("Working on the desktop\u{2026} move the mouse to take over", "بشتغل على الشاشة\u{2026} حرك الماوس عشان تمسك انت"),
    ];
    if let Some((_, a)) = whole.iter().find(|(e, _)| e.eq_ignore_ascii_case(t)) {
        return a.to_string();
    }
    let prefix = [
        ("Double-clicking", "بدوس مرتين على"),
        ("Right-clicking", "كليك يمين على"),
        ("Clicking", "بدوس على"),
        ("Typing", "بكتب"),
        ("Pressing", "بضغط"),
        ("Resizing", "بغير حجم"),
        ("Moving", "بحرك"),
        ("Snapping", "بثبت على جنب"),
        ("Maximizing", "بكبر"),
        ("Minimizing", "بصغر"),
        ("Restoring", "برجع حجم"),
        ("Bringing up", "بجيب قدام"),
        ("Moving", "بحرك الماوس لـ"),
        ("Checking", "بتأكد من"),
        ("Opening", "بفتح"),
        ("Open", "بفتح"),
        ("Click", "بدوس على"),
        ("Type", "بكتب"),
        ("Select", "بحدد"),
        ("Scroll", "بعمل سكرول"),
        ("Close", "بقفل"),
        ("Search", "بدور على"),
        ("Using", "بستخدم"),
        ("On it:", "حاضر:"),
    ];
    for (e, a) in prefix {
        if let Some(rest) = t.strip_prefix(e)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            // quotes around English flip in right-to-left text: a colon reads cleaner
            let quoted = rest.trim().starts_with('\u{201C}');
            let rest = rest.trim().trim_matches(|c| c == '\u{201C}' || c == '\u{201D}');
            if quoted {
                return format!("{a}: {rest}");
            }
            return if rest.is_empty() { a.trim_end_matches(" على").trim_end_matches(" من").trim_end_matches(" لـ").to_string() } else { format!("{a} {rest}") };
        }
    }
    if let Some(title) = t.strip_suffix(" Say yes or no") {
        return format!("{title} قول آه أو لأ.");
    }
    en.to_string()
}

/// Languages the speech engine can be limited to (Whisper codes).
const LANGUAGES: &[(&str, &str)] = &[
    ("ar", "Arabic"), ("en", "English"), ("fr", "French"), ("es", "Spanish"), ("de", "German"), ("it", "Italian"),
    ("pt", "Portuguese"), ("tr", "Turkish"), ("fa", "Persian"), ("ur", "Urdu"), ("hi", "Hindi"), ("bn", "Bengali"),
    ("id", "Indonesian"), ("ms", "Malay"), ("ru", "Russian"), ("uk", "Ukrainian"), ("pl", "Polish"), ("nl", "Dutch"),
    ("sv", "Swedish"), ("el", "Greek"), ("he", "Hebrew"), ("zh", "Chinese"), ("ja", "Japanese"), ("ko", "Korean"),
    ("vi", "Vietnamese"), ("th", "Thai"), ("sw", "Swahili"),
];

/// Text with Arabic in it, shaped properly (joined letters, right to left), as a texture.
/// Returns the texture and its size in points. Cached per text, size, colour and width.
fn shaped(ctx: &egui::Context, text: &str, size: f32, color: Color32, max_w: f32) -> Option<(egui::TextureHandle, Vec2)> {
    shaped_b(ctx, text, size, color, max_w, false)
}

fn shaped_b(ctx: &egui::Context, text: &str, size: f32, color: Color32, max_w: f32, bold: bool) -> Option<(egui::TextureHandle, Vec2)> {
    let ppp = ctx.pixels_per_point();
    let id = egui::Id::new(("shaped", text, (size * 10.0) as i32, color.to_array(), (max_w as i32) / 8, bold));
    if let Some(t) = ctx.data(|d| d.get_temp::<(egui::TextureHandle, Vec2)>(id)) {
        return Some(t);
    }
    let (rgba, w, h) = crate::overlay::text_image(text, size * ppp * 1.05, [color.r(), color.g(), color.b()], max_w * ppp, bold)?;
    // the rows that have ink, as fractions of the height (for centring by the letters)
    let row_ink = |y: usize| (0..w).any(|x| rgba[(y * w + x) * 4 + 3] > 60);
    let top = (0..h).find(|&y| row_ink(y)).unwrap_or(0);
    let bottom = (0..h).rev().find(|&y| row_ink(y)).unwrap_or(h.saturating_sub(1));
    ctx.data_mut(|d| d.insert_temp(id.with("ink"), (top as f32 / h.max(1) as f32, (bottom + 1) as f32 / h.max(1) as f32)));
    let tex = ctx.load_texture(format!("shaped-{}", id.value()), egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba), egui::TextureOptions::LINEAR);
    let out = (tex, Vec2::new(w as f32 / ppp, h as f32 / ppp));
    ctx.data_mut(|d| d.insert_temp(id, out.clone()));
    Some(out)
}

/// Where the letters of a shaped text start and end, top to bottom, as fractions of its image.
fn ink_rows(ctx: &egui::Context, text: &str, size: f32, color: Color32, bold: bool) -> (f32, f32) {
    let id = egui::Id::new(("shaped", text, (size * 10.0) as i32, color.to_array(), (f32::MAX as i32) / 8, bold));
    ctx.data(|d| d.get_temp::<(f32, f32)>(id.with("ink"))).unwrap_or((0.0, 1.0))
}

/// A label that shows Arabic correctly (right-aligned in the space it gets); other text as usual.
fn label_any(ui: &mut egui::Ui, text: &str, size: f32, color: Color32) {
    if crate::overlay::has_arabic(text)
        && let Some((tex, sz)) = shaped(ui.ctx(), text, size, color, ui.available_width().max(60.0))
    {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            ui.add(egui::Image::new((tex.id(), sz)));
        });
        return;
    }
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).wrap());
}

/// The menu's look, from the app's theme: rounded rows, accent-filled choices, soft hovers.
fn menu_style(ui: &mut egui::Ui, pal: &theme::Palette) {
    let st = ui.style_mut();
    st.spacing.item_spacing = Vec2::new(6.0, 6.0);
    st.spacing.button_padding = Vec2::new(12.0, 6.0);
    st.spacing.interact_size.y = 30.0;
    let v = &mut st.visuals;
    let r = CornerRadius::same(11);
    v.selection.bg_fill = pal.accent.gamma_multiply(0.32);
    v.selection.stroke = Stroke::new(1.0, pal.accent);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(14));
    v.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(9);
    v.widgets.inactive.bg_fill = Color32::from_white_alpha(12);
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.weak_bg_fill = pal.accent.gamma_multiply(0.16);
    v.widgets.hovered.bg_fill = pal.accent.gamma_multiply(0.18);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent.gamma_multiply(0.5));
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.weak_bg_fill = pal.accent.gamma_multiply(0.28);
    v.widgets.active.bg_fill = pal.accent.gamma_multiply(0.3);
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
}

/// A small section title with an accent tick.
fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(3.0, 12.0), egui::Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(2), theme::accent());
        ui.label(RichText::new(text).size(11.5).color(theme::muted()).strong());
    });
}

/// Only one dropdown row is open at a time.
fn open_drop(ui: &egui::Ui) -> Option<String> {
    ui.ctx().data(|d| d.get_temp::<String>(egui::Id::new("orb-open-drop")))
}

fn close_drops(ui: &egui::Ui) {
    ui.ctx().data_mut(|d| d.remove::<String>(egui::Id::new("orb-open-drop")));
}

/// A one-line row: name on the left, the current choice and a ▾ on the right. Click opens it;
/// returns true while open, so the caller draws the options just below.
fn drop_row(ui: &mut egui::Ui, key: &str, label: &str, value: &str) -> bool {
    if let Ok(k) = std::env::var("STUDIO_ORB_DEMO_DROP") && open_drop(ui).is_none() && !ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("demo-drop")).unwrap_or(false)) {
        ui.ctx().data_mut(|d| { d.insert_temp(egui::Id::new("orb-open-drop"), k); d.insert_temp(egui::Id::new("demo-drop"), true) });
    }
    let open = open_drop(ui).as_deref() == Some(key);
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), egui::Sense::click());
    let p = ui.painter();
    if open || resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha(if open { 14 } else { 8 }));
    }
    let lab = p.layout_no_wrap(label.to_string(), egui::FontId::proportional(13.5), theme::text());
    p.galley(Pos2::new(rect.left() + 8.0, rect.center().y - lab.size().y / 2.0), lab.clone(), theme::text());
    let arrow = if open { "\u{25B4}" } else { "\u{25BE}" };
    let room = w - lab.size().x - 30.0;
    let val = p.layout(format!("{value}  {arrow}"), egui::FontId::proportional(12.5), theme::accent(), room.max(40.0));
    let val = if val.rows.len() > 1 { p.layout_no_wrap(format!("{}\u{2026}  {arrow}", short(value, 18)), egui::FontId::proportional(12.5), theme::accent()) } else { val };
    p.galley(Pos2::new(rect.right() - 8.0 - val.size().x, rect.center().y - val.size().y / 2.0), val, theme::accent());
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        if open {
            close_drops(ui);
        } else {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("orb-open-drop"), key.to_string()));
        }
        return !open;
    }
    open
}

/// A dropdown row with a few fixed options. Returns the new choice when one is picked.
fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, key: &str, label: &str, now: T, opts: &[(T, &str, &str)]) -> Option<T> {
    let cur = opts.iter().find(|o| o.0 == now).map(|o| o.1).unwrap_or("");
    let mut out = None;
    if drop_row(ui, key, label, cur) {
        ui.indent(key, |ui| ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
            for (v, name, tip) in opts {
                // the details sit under each option (a hover tip would be cut off by the menu's edge)
                let r = if tip.is_empty() {
                    ui.add(egui::Button::selectable(*v == now, *name).min_size(Vec2::new(0.0, 26.0)))
                } else {
                    let mut job = egui::text::LayoutJob::default();
                    job.wrap.max_width = ui.available_width() - 24.0;
                    job.append(name, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(13.5), color: theme::text(), ..Default::default() });
                    job.append(&format!("\n{tip}"), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(11.0), color: theme::muted(), ..Default::default() });
                    ui.add(egui::Button::selectable(*v == now, job))
                };
                if r.clicked() {
                    out = Some(*v);
                    close_drops(ui);
                }
            }
        }));
    }
    out
}

/// A faint divider with room around it.
fn soft_line(ui: &mut egui::Ui) {
    ui.add_space(2.0);
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), egui::Sense::hover());
    ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, Color32::from_white_alpha(16)));
    ui.add_space(2.0);
}

/// A row with a label and an on/off switch on the right. `.changed()` when flipped.
fn switch(ui: &mut egui::Ui, on: &mut bool, text: &str) -> egui::Response {
    let w = ui.available_width();
    let tw = 34.0;
    let galley = ui.painter().layout(text.to_string(), egui::FontId::proportional(13.5), theme::text(), w - tw - 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, (galley.size().y + 12.0).max(30.0)), egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha(8));
    }
    let track = egui::Rect::from_center_size(Pos2::new(rect.right() - 6.0 - tw / 2.0, rect.center().y), Vec2::new(tw, 18.0));
    let off = Color32::from_white_alpha(40);
    let col = Color32::from_rgba_unmultiplied(
        (off.r() as f32 + (theme::accent().r() as f32 - off.r() as f32) * t) as u8,
        (off.g() as f32 + (theme::accent().g() as f32 - off.g() as f32) * t) as u8,
        (off.b() as f32 + (theme::accent().b() as f32 - off.b() as f32) * t) as u8,
        (60.0 + 195.0 * t) as u8,
    );
    p.rect_filled(track, CornerRadius::same(9), col);
    let kx = track.left() + 9.0 + (tw - 18.0) * t;
    p.circle_filled(Pos2::new(kx, track.center().y + 1.0), 7.0, Color32::from_black_alpha(60));
    p.circle_filled(Pos2::new(kx, track.center().y), 7.0, Color32::WHITE);
    p.galley(Pos2::new(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0), galley, theme::text());
    resp
}

/// Offsets for a 1-point dark outline around text.
const OUTLINE: [Vec2; 8] = [
    Vec2::new(-1.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, -1.0), Vec2::new(0.0, 1.0),
    Vec2::new(-0.7, -0.7), Vec2::new(0.7, -0.7), Vec2::new(-0.7, 0.7), Vec2::new(0.7, 0.7),
];

/// The fine glowing line that follows Zahra's cursor (same look as her desktop cursor):
/// recent positions, newest last; older parts thin out and fade within `life` seconds.
fn glow_trail(p: &egui::Painter, pts: &mut std::collections::VecDeque<(Pos2, Instant)>, at: Pos2, life: f32, scale: f32) {
    let now = Instant::now();
    if pts.back().is_none_or(|(q, _)| (*q - at).length() > 0.3) {
        pts.push_back((at, now));
    }
    while pts.front().is_some_and(|(_, t)| (now - *t).as_secs_f32() > life) {
        pts.pop_front();
    }
    let n = pts.len();
    for (i, (a, b)) in pts.iter().zip(pts.iter().skip(1)).enumerate() {
        let age = ((now - a.1).as_secs_f32() / life).clamp(0.0, 1.0);
        let f = (1.0 - age) * (0.35 + 0.65 * i as f32 / n as f32);
        let c = Color32::from_rgba_unmultiplied(130 + (110.0 * f) as u8, 200, 255, (255.0 * 0.6 * f) as u8);
        p.line_segment([a.0, b.0], Stroke::new(1.6 * scale * (0.4 + 0.6 * f), c));
    }
}

/// A capsule filled with a left-to-right colour ramp (for the Aurora rim).
fn capsule_h(p: &egui::Painter, r: egui::Rect, color: &dyn Fn(f32) -> Color32) {
    let pts = capsule_points(r, 18);
    let mut m = egui::Mesh::default();
    let at = |q: Pos2| color((q.x - r.left()) / r.width().max(1.0));
    m.colored_vertex(r.center(), at(r.center()));
    for q in &pts {
        m.colored_vertex(*q, at(*q));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(egui::Shape::mesh(m));
}

/// The outline of a capsule, clockwise from the top of the right end.
fn capsule_points(r: egui::Rect, steps: usize) -> Vec<Pos2> {
    let rad = (r.height() / 2.0).min(r.width() / 2.0);
    let mut pts = Vec::new();
    for i in 0..=steps {
        let a = std::f32::consts::FRAC_PI_2 * 3.0 + std::f32::consts::PI * i as f32 / steps as f32;
        pts.push(Pos2::new(r.right() - rad + rad * a.cos(), r.center().y + rad * a.sin()));
    }
    for i in 0..=steps {
        let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / steps as f32;
        pts.push(Pos2::new(r.left() + rad + rad * a.cos(), r.center().y + rad * a.sin()));
    }
    pts
}

/// A dashed line around a capsule, like the sealed seam of an air pillow.
fn seam(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let pts = capsule_points(r, 24);
    let mut path: Vec<Pos2> = pts.clone();
    path.push(pts[0]);
    let (dash, gap) = (4.0f32, 3.0f32);
    let mut on = true;
    let mut left = dash;
    for w in path.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        let mut seg = (b - a).length();
        while seg > 0.0 {
            let step = seg.min(left);
            let q = a + (b - a).normalized() * step;
            if on {
                p.line_segment([a, q], Stroke::new(1.0, c));
            }
            a = q;
            seg -= step;
            left -= step;
            if left <= 0.0 {
                on = !on;
                left = if on { dash } else { gap };
            }
        }
    }
}

/// A capsule (fully rounded ends) filled with a top-to-bottom gradient.
fn capsule(p: &egui::Painter, r: egui::Rect, top: Color32, bottom: Color32) {
    let rad = (r.height() / 2.0).min(r.width() / 2.0);
    let mut pts = Vec::new();
    let steps = 14;
    for i in 0..=steps {
        let a = std::f32::consts::FRAC_PI_2 * 3.0 + std::f32::consts::PI * i as f32 / steps as f32;
        pts.push(Pos2::new(r.right() - rad + rad * a.cos(), r.center().y + rad * a.sin()));
    }
    for i in 0..=steps {
        let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / steps as f32;
        pts.push(Pos2::new(r.left() + rad + rad * a.cos(), r.center().y + rad * a.sin()));
    }
    let col = |y: f32| {
        let t = ((y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0);
        let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
        Color32::from_rgba_premultiplied(l(top.r(), bottom.r()), l(top.g(), bottom.g()), l(top.b(), bottom.b()), l(top.a(), bottom.a()))
    };
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.center(), col(r.center().y));
    for q in &pts {
        m.colored_vertex(*q, col(q.y));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(egui::Shape::mesh(m));
}

/// A short reply at once, before any thinking: picked from what you just said.
fn ack(said: &str) -> &'static str {
    let t = said.to_lowercase();
    let arabic = said.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
    let has = |w: &[&str]| w.iter().any(|x| t.contains(x));
    if arabic {
        return if has(&["صلح", "اصلح", "ظبط"]) {
            "حاضر، هصلحها."
        } else if has(&["افتح", "شغل"]) {
            "حاضر، بفتحها."
        } else if has(&["ارسم", "رسم"]) {
            "حاضر، برسم دلوقتي."
        } else if has(&["ايه", "إيه", "ازاي", "إزاي", "ليه", "فين", "؟"]) {
            "ثانية، أشوف."
        } else if has(&["اكتب"]) {
            "حاضر، بكتب."
        } else {
            "حاضر."
        };
    }
    if has(&["fix", "repair", "solve"]) {
        "I'll fix that."
    } else if has(&["open", "launch", "start"]) {
        "Opening it."
    } else if has(&["draw", "sketch", "paint", "animate"]) {
        "Drawing it now."
    } else if has(&["write", "type", "reply"]) {
        "Writing it."
    } else if has(&["find", "search", "look for", "look up"]) {
        "Looking for it."
    } else if has(&["close", "delete", "remove"]) {
        "Okay, on it."
    } else if t.trim_end().ends_with('?') || has(&["what", "how", "why", "where", "when", "which", "who", "can you tell"]) {
        "Let me check."
    } else if has(&["sorry", "thank"]) {
        "No problem."
    } else {
        "On it."
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn doing(tool: &str) -> String {
    match tool.trim_start_matches("mcp__deskdive__") {
        "desktop_observe" => "Looking at your screen\u{2026}".into(),
        "desktop_act" => "Working on the desktop\u{2026} move the mouse to take over.".into(),
        "overlay_annotate" => "Pointing it out on screen\u{2026}".into(),
        "session_status" => "Checking her session\u{2026}".into(),
        "session_resume" => "Resuming\u{2026}".into(),
        "session_stop" => "Stopping\u{2026}".into(),
        t => format!("Using {t}\u{2026}"),
    }
}

impl Bubble {
    pub fn new(cc: &eframe::CreationContext<'_>, root: PathBuf, port: u16) -> Self {
        theme::fonts(&cc.egui_ctx);
        theme::style(&cc.egui_ctx);
        cc.egui_ctx.all_styles_mut(|s| s.visuals.panel_fill = Color32::TRANSPARENT);
        let data = root.join("app-data").join("deskdive");
        let _ = std::fs::create_dir_all(&data);
        let net = crate::net::Net::new(cc.egui_ctx.clone());
        let link = std::env::var("ZAHRA_LINK_MODE").unwrap_or_else(|_| "studio".into());
        // opened on her own with no choice saved: ask first, start nothing until then
        if link != "ask" {
            net.start_engine(Some(root.clone()));
        }
        // opened by the Studio's Zahra button: close when that Studio closes
        if let Some(pid) = std::env::var("ZAHRA_STUDIO_PID").ok().and_then(|p| p.parse::<u32>().ok()) {
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                use windows::Win32::System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
                // SAFETY: a handle we own, waited on and then dropped with the process.
                unsafe {
                    if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                        WaitForSingleObject(h, INFINITE);
                        let _ = windows::Win32::Foundation::CloseHandle(h);
                    }
                }
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                ctx.request_repaint();
            });
        }
        let (tx, rx) = mpsc::channel();
        let upd = mpsc::channel();
        // on her own (installed without Code Studio) she starts with Claude
        let first_brain = if root.join("free-claude-code").is_dir() { "local" } else { "claude" };
        // a source checkout (Code Studio's own folder) is updated with git, not by the installer
        if !root.join(".git").exists() {
            crate::update::watch(upd.0.clone(), cc.egui_ctx.clone());
        }
        if std::env::var("STUDIO_ORB_DEMO").as_deref() == Ok("update") {
            let _ = upd.0.send(Some(crate::update::Release { version: "0.2.0".into(), url: String::new(), page: String::new() }));
        }
        let mut b = Self {
            _net: net,
            root,
            data,
            base: format!("http://127.0.0.1:{port}"),
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
            state: State::Idle,
            caption: if link == "ask" { "Choose how Zahra runs: with Code Studio or on her own.".into() } else { "Click the orb to start Zahra, or type a command below.".into() },
            keep_panel: true,
            command: String::new(),
            answer: String::new(),
            show_answer: false,
            menu: false,
            on: Default::default(),
            stopping: Default::default(),
            wgen: Default::default(),
            procs: Default::default(),
            brain: first_brain.into(),
            picks: Default::default(),
            route: Value::Null,
            brain_label: String::new(),
            voice_input: true,
            speak: false,
            claude_session: None,
            claude_running: false,
            listen_now: false,
            ear: None,
            barge: None,
            spoken_now: String::new(),
            listen_after_voice: false,
            voice: Voice::new(),
            hovered_at: Instant::now(),
            t0: Instant::now(),
            glass: Glass::default(),
            orb_hover: false,
            interrupted: None,
            careful: false,
            think: 1,
            wake: true,
            named_only: false,
            ask_by: "screen".into(),
            last_talk: Instant::now() - Duration::from_secs(600),
            last_quick: None,
            wake_tried: false,
            paused: false,
            asleep: false,
            demo_answered: false,
            pointer_tex: None,
            ask_rx: None,
            ask: None,
            ask_ptr: None,
            ask_trail: Default::default(),
            read_trail: Default::default(),
            tray_menu: None,
            tray_menu_done: false,
            tray_shown: false,
            arabic: false,
            arabic_at: None,
            upd_tx: upd.0.clone(),
            upd_rx: upd.1,
            update: None,
            update_card: false,
            answered_at: None,
            ask_closing: None,
            update_since: None,
            card_labels: ("Don\u{2019}t allow".into(), "Allow".into()),
            update_fail: None,
            menu_tray: false,
            tray_size: Vec2::new(344.0, 620.0),
            read: (String::new(), Instant::now()),
            action: String::new(),
            step_done: String::new(),
            last_push: Instant::now(),
            claude_sent: 0,
            claude_done: 0,
            then_do: Vec::new(),
            mcp_host: None,
            queued: Vec::new(),
            placed: false,
            menu_max: 520.0,
            pending: None,
            sized: false,
            win: WIN,
            dragging: false,
            corner: (false, false),
            menu_size: Vec2::new(312.0, 560.0),
            pill_size: Vec2::new(200.0, 70.0),
            card_size: Vec2::new(452.0, 200.0),
            link_size: Vec2::new(380.0, 230.0),
            link_remember: true,
            link: link.clone(),
            tray: None,
            see_through: false,
            auto: true,
            following: String::new(),
            looked: Instant::now(),
            overlay: crate::overlay::Overlay::new(),
            outline: Vec::new(),
            answer_at: Instant::now(),
            meter: None,
            last_size: Vec2::ZERO,
            pos: None,
            shape_key: Vec::new(),
        };
        b.load_place();
        b.refresh();
        b.tray = crate::orbtray::OrbTray::start(cc.egui_ctx.clone(), b.speak, LANGUAGES);
        {
            let (tx, rx) = std::sync::mpsc::channel();
            *crate::bginput::ASK.lock().unwrap() = Some((tx, cc.egui_ctx.clone()));
            b.ask_rx = Some(rx);
        }
        if std::env::var("STUDIO_ORB_DEMO").as_deref() == Ok("ask") {
            let (tx, _rx) = std::sync::mpsc::channel();
            std::mem::forget(_rx);
            b.ask = Some(("Allow \u{201C}Send\u{201D}?".into(), "Zahra wants to click \u{201C}Send\u{201D} in \u{201C}Inbox - Mail\u{201D}.\nThis may not be undoable.".into(), tx, Instant::now()));
        }
        if std::env::var("STUDIO_ORB_DEMO").as_deref() == Ok("menu") {
            b.menu = true;
        }
        b
    }

    pub fn saved_position(root: &Path) -> Option<[f32; 2]> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(root.join("app-data").join("deskdive").join("bubble.json")).ok()?).ok()?;
        Some([v["left"].as_f64()? as f32, v["top"].as_f64()? as f32])
    }

    fn load_place(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.data.join("bubble.json")) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
        if let Some(b) = v["brain"].as_str().filter(|b| BRAINS.contains(b)) {
            self.brain = b.into();
        }
        if let Some(p) = v["picks"].as_object() {
            self.picks = p.clone();
        }
        self.voice_input = v["voice"].as_bool() != Some(false);
        self.speak = v["speak_aloud"].as_bool() == Some(true);
        // which Windows voice reads her answers: the modern Microsoft voices unless "basic" was picked
        crate::voice::MODERN.store(v["talk_voice"].as_str() != Some("basic"), Ordering::SeqCst);
        self.careful = v["careful"].as_bool() == Some(true);
        self.think = v["thinking"].as_u64().map(|n| n.min(3) as u8).unwrap_or(if self.careful { 3 } else { 1 });
        self.careful = self.think >= 2;
        self.wake = v["wake"].as_bool() != Some(false);
        self.named_only = v["named_only"].as_bool() == Some(true);
        self.ask_by = match v["ask_by"].as_str() { Some(x @ ("voice" | "both")) => x.to_string(), _ => "screen".into() };
        *crate::voice::LANGS.lock().unwrap() = v["languages"].as_str().unwrap_or("ar,en").to_string();
        self.auto = v["auto"].as_bool() != Some(false);
    }

    fn save_place(&self) {
        let o = self.orb_offset();
        let (left, top) = self.pos.map(|p| ((p.x + o.x) as f64, (p.y + o.y) as f64)).unwrap_or((-1.0, -1.0));
        let mut v = json!({"brain": self.brain, "picks": self.picks, "voice": self.voice_input, "speak_aloud": self.speak, "auto": self.auto, "careful": self.careful, "thinking": self.think, "wake": self.wake, "named_only": self.named_only, "ask_by": self.ask_by, "languages": crate::voice::languages(), "talk_voice": if crate::voice::MODERN.load(Ordering::SeqCst) { "microsoft" } else { "basic" }});
        if left >= -10000.0 && top >= -10000.0 && self.pos.is_some() {
            v["left"] = left.into();
            v["top"] = top.into();
        }
        let _ = std::fs::write(self.data.join("bubble.json"), v.to_string());
    }

    fn pick(&self) -> String {
        self.picks.get(&self.brain).and_then(Value::as_str).unwrap_or_default().to_string()
    }

    fn paint(&mut self, s: State, text: &str, keep: bool) {
        self.state = s;
        self.caption = if self.arabic { line_arabic(text) } else { text.to_string() };
        self.keep_panel = keep || !matches!(s, State::Idle | State::Done);
        self.hovered_at = Instant::now();
    }

    fn route_request(&self, peek: bool, prompt: Option<String>) {
        let (tx, ctx, url) = (self.tx.clone(), self.ctx.clone(), format!("{}/api/deskdive/route", self.base));
        let body = json!({"brain": self.brain, "model": self.pick(), "peek": peek, "preset": self.picks.get("local_preset").and_then(Value::as_str).unwrap_or_default()});
        background(async move {
            let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(if peek { 15 } else { 600 })).build().expect("client");
            let result = match client.post(url).json(&body).send().await {
                Ok(r) => r.json::<Value>().await.ok(),
                Err(_) => None,
            };
            let _ = tx.send(Msg::Route { peek, prompt, result });
            ctx.request_repaint();
        });
    }

    fn refresh(&self) {
        self.route_request(true, None);
    }

    /// Her own FCC's page for adding providers, API keys and subscriptions (started first if needed).
    fn open_providers(&mut self) {
        self.paint(State::Starting, "Opening the model providers page\u{2026}", false);
        let (tx, ctx, url) = (self.tx.clone(), self.ctx.clone(), format!("{}/api/zahra/providers", self.base));
        background(async move {
            let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(60)).build().expect("client");
            let r = match client.post(url).json(&json!({})).send().await {
                Ok(r) => r.json::<Value>().await.ok(),
                Err(_) => None,
            };
            match r {
                // only a page that answers is opened (never a dead address in your browser)
                Some(v) if v["ok"].as_bool() == Some(true) && v["url"].as_str().is_some() && client.get(v["url"].as_str().unwrap_or_default()).send().await.is_ok() => {
                    let _ = Command::new("explorer").arg(v["url"].as_str().unwrap_or_default()).spawn();
                    let _ = tx.send(Msg::Paint(State::Idle, "Add a provider on that page, then pick its model under Brain.".into(), false));
                }
                Some(v) => {
                    let _ = tx.send(Msg::Paint(State::Problem, v["error"].as_str().unwrap_or("The model providers page is not answering yet. Try again in a moment.").into(), true));
                }
                None => {
                    let _ = tx.send(Msg::Paint(State::Problem, "The engine did not answer, so the model providers page could not open. Is Code Studio (or her own engine) running?".into(), true));
                }
            }
            ctx.request_repaint();
        });
    }

    fn usable(&self) -> Vec<&'static str> {
        let alone = self.route["standalone"].as_bool() == Some(true);
        let mut l = if !alone || self.route["local_models"].as_array().is_some_and(|a| !a.is_empty()) { vec!["local", "claude"] } else { vec!["claude"] };
        if self.route["chatgpt_models"].as_array().is_some_and(|a| !a.is_empty()) {
            l.push("chatgpt");
        }
        if self.route["cloud_models"].as_array().is_some_and(|a| !a.is_empty()) {
            l.push("cloud");
        }
        l
    }

    fn set_brain(&mut self, b: &str, model: Option<String>) {
        self.brain = if BRAINS.contains(&b) { b.into() } else { "local".into() };
        if let Some(m) = model {
            self.picks.insert(self.brain.clone(), m.into());
        }
        self.brain_label.clear();
        self.save_place();
        let running = self.agent_running() || self.claude_running || self.ear.is_some();
        self.refresh();
        if running {
            self.stop_agent(None);
            self.on.store(true, Ordering::SeqCst);
            self.start(None);
        }
    }

    /// Auto: once a second, see which app is in front and think with the matching brain.
    fn follow_app(&mut self) {
        if !self.auto || self.looked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.looked = Instant::now();
        let Some(exe) = foreground_exe() else { return };
        let (brain, from) = match exe.as_str() {
            "claude.exe" => ("claude".to_string(), "Claude app".to_string()),
            e if e.contains("chatgpt") || e.contains("codex") => ("chatgpt".to_string(), "ChatGPT app".to_string()),
            "alsamistudio.exe" => {
                let v: Value = std::fs::read_to_string(self.data.join("studio-active.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
                let b = v["brain"].as_str().filter(|b| BRAINS.contains(b)).unwrap_or("local").to_string();
                let name = match b.as_str() {
                    "claude" => "Studio, Claude",
                    "chatgpt" => "Studio, ChatGPT",
                    "cloud" => "Studio, cloud model",
                    _ => "Studio, local Qwen",
                };
                (b, name.to_string())
            }
            _ => return, // other apps: keep the last choice
        };
        self.following = from;
        // Never switch in the middle of a task.
        let busy = self.claude_running || matches!(self.state, State::Working | State::Starting | State::Review);
        if brain != self.brain && !busy && self.usable().contains(&brain.as_str()) {
            self.set_brain(&brain, None);
        }
    }

    fn agent_running(&self) -> bool {
        self.procs.lock().ok().and_then(|mut p| p.agent.as_mut().map(|c| c.try_wait().ok().flatten().is_none())).unwrap_or(false)
    }

    fn toggle(&mut self) {
        if self.on.load(Ordering::SeqCst) {
            self.on.store(false, Ordering::SeqCst);
            self.stop_agent(Some("Stopped."));
            // off by a click: "Zahra, come to me" still wakes her
            self.wake_tried = false;
        } else {
            self.asleep = false;
            self.wake_tried = false;
            self.on.store(true, Ordering::SeqCst);
            self.start(None);
        }
    }

    /// A typed command: into the running session, or a new session that starts with it.
    fn give(&mut self, text: String) {
        if text.chars().any(|c| c.is_alphabetic()) && !text.starts_with('/') {
            self.note_language(&text);
        }
        self.show_answer = false;
        self.overlay.hide();
        self.voice.quiet();
        if self.brain == "claude" {
            if self.claude_running {
                self.paint(State::Working, "Still working on the last request. Esc stops it.", true);
                return;
            }
            self.on.store(true, Ordering::SeqCst);
            self.claude_turn(text);
            return;
        }
        if !self.agent_running() && self.state == State::Starting && self.on.load(Ordering::SeqCst) {
            // DeskDive is still starting: keep the words and hand them over once it is ready.
            self.queued.push(text);
            self.paint(State::Starting, "Got it. Starting\u{2026}", false);
            return;
        }
        if self.agent_running() {
            let ok = self.procs.lock().ok().and_then(|mut p| p.agent_in.as_mut().map(|i| writeln!(i, "{text}").and_then(|_| i.flush()).is_ok())).unwrap_or(false);
            if ok {
                self.paint(State::Working, &format!("On it: {}", short(&text, 120)), false);
                return;
            }
        }
        self.on.store(true, Ordering::SeqCst);
        self.start(Some(text));
    }

    fn start(&mut self, prompt: Option<String>) {
        self.stopping.store(false, Ordering::SeqCst);
        if self.link == "ask" {
            self.on.store(false, Ordering::SeqCst);
            self.paint(State::Idle, "First choose how Zahra runs: with Code Studio or on her own.", true);
            return;
        }
        if deskdive_exe().is_none() {
            self.on.store(false, Ordering::SeqCst);
            self.paint(State::Problem, "DeskDive is not installed. Install it (irm \u{2026}/DeskDive/main/scripts/install.ps1) or set DESKDIVE_EXE.", true);
            return;
        }
        let what = match self.brain.as_str() {
            "claude" => "Connecting to Claude\u{2026}",
            "chatgpt" => "Connecting to ChatGPT\u{2026}",
            "cloud" => "Connecting to the cloud model\u{2026}",
            _ => "Getting local Qwen ready\u{2026}",
        };
        self.paint(State::Starting, what, false);
        self.route_request(false, prompt);
    }

    fn on_route(&mut self, prompt: Option<String>, r: Option<Value>) {
        let Some(r) = r.filter(|r| r["ok"].as_bool() == Some(true)) else {
            self.on.store(false, Ordering::SeqCst);
            let why = "Code Studio's engine did not answer. Is Code Studio running?".to_string();
            self.paint(State::Problem, &why, true);
            return;
        };
        self.route = r.clone();
        self.brain_label = r["label"].as_str().unwrap_or_default().into();
        if !self.on.load(Ordering::SeqCst) {
            return;
        }
        if r["runner"].as_str() == Some("claude") {
            if let Some(p) = prompt {
                self.claude_turn(p);
            } else if self.voice_input {
                self.hear();
            } else {
                self.on.store(false, Ordering::SeqCst);
                self.paint(State::Idle, "Type what Claude should do below.", true);
            }
            return;
        }
        self.run_deskdive(r, prompt);
        if self.voice_input {
            self.hear();
        }
    }

    // -------------------------------------------------------------- deskdive run
    fn run_deskdive(&mut self, r: Value, prompt: Option<String>) {
        let Some(exe) = deskdive_exe() else { return };
        let wgen = self.wgen.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, ctx, on, procs, data, root) = (self.tx.clone(), self.ctx.clone(), self.on.clone(), self.procs.clone(), self.data.clone(), self.root.clone());
        // The orb's own listener hears you and types each phrase into DeskDive: faster, and it keeps
        // listening while DeskDive works.
        let want_voice = false;
        let voiced = self.voice_input;
        let think = self.think;
        background(async move {
            let paint = |s: State, t: &str, keep: bool| {
                let _ = tx.send(Msg::Paint(s, t.to_string(), keep));
                ctx.request_repaint();
            };
            if r["own_model"].as_bool() == Some(true) {
                // On her own: her engine starts this PC's local model (no Studio app needed) and answers when it is ready
                paint(State::Starting, "Starting your local model\u{2026} (first load can take a minute)", false);
                let id = r["id"].as_str().unwrap_or_default();
                let body = json!({"model": if id.starts_with("local:") { id } else { "" }, "any_local": !id.starts_with("local:"), "preset": r["preset"], "wait": true});
                let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(960)).build().expect("client");
                let res = client.post(format!("{}/api/model/load", std::env::var("STUDIO_BASE").unwrap_or_default())).json(&body).send().await;
                let v = match res {
                    Ok(r) => r.json::<Value>().await.unwrap_or_default(),
                    Err(e) => json!({"ok": false, "error": e.to_string()}),
                };
                if !on.load(Ordering::SeqCst) {
                    paint(State::Idle, "Stopped.", false);
                    return;
                }
                if v["ok"].as_bool() != Some(true) {
                    on.store(false, Ordering::SeqCst);
                    paint(State::Problem, &format!("Your local model did not start: {}", short(v["error"].as_str().unwrap_or("no answer from her engine"), 160)), true);
                    return;
                }
            } else if r["local"].as_bool() == Some(true) {
                let port = r["port"].as_u64().unwrap_or(8080);
                if !qwen_loaded(port).await {
                    // On her own she has no local models: the Studio owns them, so a running Studio loads it.
                    let mut base = std::env::var("STUDIO_BASE").unwrap_or_default();
                    if r["studio_model"].as_bool() == Some(true) && std::env::var_os("ZAHRA_OWN").is_some() {
                        if http().get("http://127.0.0.1:8765/").send().await.is_ok() {
                            base = "http://127.0.0.1:8765".into();
                        } else {
                            on.store(false, Ordering::SeqCst);
                            paint(State::Problem, "Your local model runs from Code Studio. Open the Studio, or pick \u{201C}Connect to Code Studio instead\u{201D} in my menu, and I\u{2019}ll load it.", true);
                            return;
                        }
                    }
                    paint(State::Starting, "Starting your local Qwen\u{2026} (first load can take a minute)", false);
                    let _ = http().post(format!("{base}/api/model/load")).json(&json!({"any_local": true})).send().await;
                    for _ in 0..240 {
                        if qwen_loaded(port).await || !on.load(Ordering::SeqCst) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    if !on.load(Ordering::SeqCst) {
                        paint(State::Idle, "Stopped.", false);
                        return;
                    }
                    if !qwen_loaded(port).await {
                        on.store(false, Ordering::SeqCst);
                        paint(State::Problem, "Local Qwen did not start. Open Code Studio and load the local model.", true);
                        return;
                    }
                }
            }
            if !on.load(Ordering::SeqCst) {
                return;
            }
            let mut listen = false;
            if want_voice {
                listen = answers("http://127.0.0.1:8178/v1/models").await;
                if !listen && let Some((py, model, _)) = voice::whisper_paths(&root) {
                    paint(State::Starting, "Starting the speech model (Whisper)\u{2026}", false);
                    let mut c = Command::new(py);
                    c.arg("-I").arg(root.join("app").join("whisper_server.py")).arg(model).stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null());
                    voice::no_window(&mut c);
                    if let Ok(child) = c.spawn()
                        && let Ok(mut p) = procs.lock()
                    {
                        p.whisper = Some(child);
                    }
                    for _ in 0..120 {
                        if !on.load(Ordering::SeqCst) || answers("http://127.0.0.1:8178/v1/models").await {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                    listen = answers("http://127.0.0.1:8178/v1/models").await;
                }
            }
            let toml = data.join("deskdive.toml");
            let _ = std::fs::write(&toml, config(r["model"].as_str().unwrap_or_default(), r["endpoint"].as_str().unwrap_or_default(), listen, think));
            let mut cmd = Command::new(&exe);
            // --headless: no DeskDive control bar on the desktop; the orb is the only control.
            cmd.current_dir(&data).arg("run").arg("--config").arg(&toml).arg("--headless");
            if !listen {
                cmd.arg("--text-only");
            }
            if let Some(p) = &prompt {
                cmd.arg("--prompt").arg(p);
            }
            cmd.env("STUDIO_FCC_KEY", r["key"].as_str().unwrap_or("studio-fcc"));
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            voice::no_window(&mut cmd);
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    on.store(false, Ordering::SeqCst);
                    paint(State::Problem, &format!("DeskDive did not start: {}", short(&e.to_string(), 120)), true);
                    return;
                }
            };
            let (out, err) = (child.stdout.take(), child.stderr.take());
            if let Ok(mut p) = procs.lock() {
                p.agent_in = child.stdin.take();
                p.agent = Some(child);
            }
            let first = match &prompt {
                Some(p) => format!("On it: {}", short(p, 120)),
                None if listen || voiced => "Listening\u{2026} say what to do.".into(),
                None => "Ready. Type a command below.".into(),
            };
            let _ = tx.send(Msg::Paint(if prompt.is_none() && voiced { State::Listening } else { State::Starting }, first, false));
            let _ = tx.send(Msg::Status(wgen, if listen { "@listen".into() } else { "@text".into() }));
            ctx.request_repaint();
            let last_err = Arc::new(Mutex::new(String::new()));
            let t_err = err.map(|e| {
                let (tx, ctx, last) = (tx.clone(), ctx.clone(), last_err.clone());
                std::thread::spawn(move || {
                    for l in BufReader::new(e).lines().map_while(Result::ok) {
                        let l = l.trim().to_string();
                        if l.is_empty() {
                            continue;
                        }
                        *last.lock().expect("lock") = l.clone();
                        let _ = tx.send(Msg::Status(wgen, l));
                        ctx.request_repaint();
                    }
                })
            });
            let t_out = out.map(|o| {
                let (tx, ctx) = (tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    for l in BufReader::new(o).lines().map_while(Result::ok) {
                        let l = l.trim().to_string();
                        if !l.is_empty() {
                            let _ = tx.send(Msg::Reply(wgen, l));
                            ctx.request_repaint();
                        }
                    }
                })
            });
            for t in [t_err, t_out].into_iter().flatten() {
                let _ = t.join();
            }
            let code = loop {
                let done = procs.lock().ok().and_then(|mut p| p.agent.as_mut().map(|c| c.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1))));
                match done {
                    Some(Some(c)) => break c,
                    Some(None) => tokio::time::sleep(Duration::from_millis(100)).await,
                    None => break 0,
                }
            };
            let last_err = last_err.lock().expect("lock").clone();
            let _ = tx.send(Msg::AgentExit { wgen, code, last_err });
            ctx.request_repaint();
        });
    }

    /// `deskdive run` status lines (stderr). It shows its replies on its own HUD.
    fn status(&mut self, line: &str) {
        if line == "@listen" {
            self.listen_now = true;
            return;
        }
        if line == "@text" {
            self.listen_now = false;
            return;
        }
        if line.starts_with("Type a command") {
            return;
        }
        let err = regex::Regex::new(r"(?i)fail|error|missing|unreachable|denied").expect("regex");
        if (line == "Ready" || line == "Listening") && !self.queued.is_empty() {
            let q = std::mem::take(&mut self.queued);
            for t in q {
                self.give(t);
            }
            return;
        }
        if line == "Ready" || line == "Listening" {
            if self.state == State::Working {
                self.paint(State::Done, "Finished. The reply is on her panel.", false);
            }
            if self.listen_now || self.ear.is_some() {
                self.paint(State::Listening, "Listening\u{2026} say what to do.", true);
            } else if self.state != State::Done {
                self.paint(State::Idle, "Ready. Type a command below.", true);
            }
        } else if line == "Running" {
            self.paint(State::Working, "Heard you, working\u{2026} move the mouse to take over.", false);
        } else if line.starts_with("Paused") {
            self.paint(State::Paused, "Paused \u{2014} you have control. Type /resume or a new command.", true);
        } else if line.contains("Confirm") || line.starts_with("Reviewing") {
            self.paint(State::Review, "Check the overlay and click Confirm to allow this step.", true);
        } else if err.is_match(line) {
            let why = if line.contains("HTTP 4") {
                let base = if self.brain == "local" { "FCC could not reach local Qwen. Load it in Code Studio." } else { "The model refused the request. Check it in FCC Admin or Accounts." };
                format!("{base} ({})", short(line, 60))
            } else {
                short(line, 120)
            };
            self.paint(State::Problem, &why, true);
        } else if matches!(self.state, State::Working | State::Starting | State::Listening) {
            self.caption = short(line, 120);
        }
    }

    // -------------------------------------------------------------- Claude
    fn claude_turn(&mut self, text: String) {
        let dd = deskdive_exe();
        let exe = self.route["exe"].as_str().map(PathBuf::from).filter(|p| p.is_file());
        let (Some(dd), Some(exe)) = (dd, exe) else {
            self.on.store(false, Ordering::SeqCst);
            self.paint(State::Problem, "Claude Code or DeskDive is missing on this PC.", true);
            return;
        };
        self.interrupted = None;
        self.paused = false;
        // a new request: whatever was stopped before no longer holds her back
        self.stopping.store(false, Ordering::SeqCst);
        if let Some(h) = &self.mcp_host {
            h.resume_actions();
        }
        let mcp = self.data.join("claude-mcp.json");
        // One DeskDive helper for the whole session, so drawings outlive each answer.
        if !self.mcp_host.as_ref().is_some_and(|h| h.alive()) {
            self.mcp_host = crate::mcphost::McpHost::start(&dd);
        }
        let server = match (&self.mcp_host, std::env::current_exe()) {
            (Some(h), Ok(me)) => json!({"type": "stdio", "command": me, "args": ["--mcp-relay", h.port.to_string(), h.token]}),
            _ => json!({"type": "stdio", "command": dd, "args": ["mcp"]}),
        };
        let _ = std::fs::write(&mcp, json!({"mcpServers": {"deskdive": server}}).to_string());
        let mut allowed = DESKDIVE_TOOLS.iter().map(|t| format!("mcp__deskdive__{t}")).collect::<Vec<_>>().join(",");
        // reverse search ("what is this?", "who/what/where is on my screen?"): one command and nothing else
        let rev = revsearch_dir();
        let mut brief = CLAUDE_BRIEF.to_string();
        if rev.is_some() {
            allowed.push_str(",Bash(revsearch:*),Bash(revsearch *)");
            brief.push_str(REVSEARCH_BRIEF);
        }
        let mut cmd = Command::new(exe);
        cmd.current_dir(&self.data)
            .arg("-p")
            .args(["--input-format", "stream-json"])
            // Fast (default): little thinking before each step. Careful: more.
            .args(["--effort", match self.think { 0 | 1 => "low", 2 => "medium", _ => "high" }])
            .arg("--model")
            .arg(self.route["model"].as_str().unwrap_or("claude-sonnet-5-5"))
            .args(["--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--mcp-config"])
            .arg(&mcp)
            .args(["--tools", if rev.is_some() { "Bash" } else { "" }, "--allowedTools"])
            .arg(allowed)
            .arg("--append-system-prompt")
            .arg(&brief);
        if let Some(dir) = &rev {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut parts = vec![dir.clone()];
            parts.extend(std::env::split_paths(&path));
            if let Ok(p) = std::env::join_paths(parts) {
                cmd.env("PATH", p);
            }
        }
        if let Some(s) = &self.claude_session {
            cmd.arg("--resume").arg(s);
        }
        // Claude Code uses the user's sign-in only when no API settings point it elsewhere.
        for (k, _) in std::env::vars() {
            let u = k.to_uppercase();
            if u.starts_with("ANTHROPIC_") || u.starts_with("CLAUDE_CODE_USE_") {
                cmd.env_remove(k);
            }
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        voice::no_window(&mut cmd);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.on.store(false, Ordering::SeqCst);
                self.paint(State::Problem, &format!("Claude Code did not start: {}", short(&e.to_string(), 120)), true);
                return;
            }
        };
        let wgen = self.wgen.fetch_add(1, Ordering::SeqCst) + 1;
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let input = child.stdin.take();
        let my_pid = child.id();
        if let Ok(mut p) = self.procs.lock() {
            p.claude = Some(child);
            p.claude_in = input;
        }
        self.claude_running = true;
        self.claude_sent = 0;
        self.claude_done = 0;
        self.claude_say(&text);
        // Keep listening while it works: "stop" ends the task, anything else changes course.
        self.start_barge();
        self.show_answer = false;
        self.answer.clear();
        self.paint(State::Working, &format!("On it: {}", short(&text, 120)), false);
        let (tx, ctx, procs) = (self.tx.clone(), self.ctx.clone(), self.procs.clone());
        std::thread::spawn(move || {
            let last_err = Arc::new(Mutex::new(String::new()));
            let t_err = err.map(|e| {
                let last = last_err.clone();
                std::thread::spawn(move || {
                    for l in BufReader::new(e).lines().map_while(Result::ok) {
                        if !l.trim().is_empty() {
                            *last.lock().expect("lock") = l.trim().to_string();
                        }
                    }
                })
            });
            let (mut said, mut failure) = (false, None);
            if let Some(o) = out {
                for line in BufReader::new(o).lines().map_while(Result::ok) {
                    let Ok(j) = serde_json::from_str::<Value>(&line) else { continue };
                    if let Some(sid) = j["session_id"].as_str().filter(|s| !s.is_empty()) {
                        let _ = tx.send(Msg::ClaudeSession(sid.into()));
                    }
                    match j["type"].as_str() {
                        Some("assistant") => {
                            for part in j.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                                match part["type"].as_str() {
                                    Some("text") => {
                                        if let Some(t) = part["text"].as_str().filter(|t| !t.is_empty()) {
                                            said = true;
                                            let _ = tx.send(Msg::Reply(wgen, t.into()));
                                        }
                                    }
                                    Some("tool_use") => {
                                        let name = part["name"].as_str().unwrap_or_default();
                                        let _ = tx.send(Msg::ClaudeAction(wgen, action_words(name, &part["input"])));
                                        let _ = tx.send(Msg::ClaudeTool(wgen, name.into()));
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Some("result") => {
                            let _ = tx.send(Msg::ClaudeIdle(wgen));
                            let bad = j["is_error"].as_bool() == Some(true) || j["subtype"].as_str().is_some_and(|s| s != "success");
                            if bad {
                                failure = Some(j["result"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| format!("Claude stopped ({}).", j["subtype"])));
                            }
                        }
                        _ => {}
                    }
                    ctx.request_repaint();
                }
            }
            if let Some(t) = t_err {
                let _ = t.join();
            }
            // Its own process only, and never wait while holding the lock: a newer turn may already be in the
            // slot, and the window needs that lock to start, pause or stop turns (holding it froze the window).
            let mut code = -1;
            for _ in 0..200 {
                let Ok(mut p) = procs.lock() else { break };
                match p.claude.as_mut() {
                    Some(c) if c.id() == my_pid => match c.try_wait() {
                        Ok(Some(st)) => {
                            code = st.code().unwrap_or(-1);
                            p.claude = None;
                            break;
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    },
                    _ => break, // replaced or stopped by the window
                }
                drop(p);
                std::thread::sleep(Duration::from_millis(50));
            }
            let last_err = last_err.lock().expect("lock").clone();
            let _ = tx.send(Msg::ClaudeEnd { wgen, failure, said, code, last_err });
            ctx.request_repaint();
        });
    }

    // -------------------------------------------------------------- hearing
    /// One listener for the whole session: it keeps hearing you while a task runs, so you can add
    /// to it, change it or say "stop" at any time. Every brain gets its commands from it.
    fn hear(&mut self) {
        self.barge = None;
        self.stopping.store(false, Ordering::SeqCst);
        if self.ear.is_some() {
            if !self.claude_running && self.state != State::Working {
                self.paint(State::Listening, "Listening\u{2026} say what to do.", true);
            }
            return;
        }
        self.speech_server();
        let ctx = self.ctx.clone();
        match Ear::start_with(&self.root, true, move || ctx.request_repaint()) {
            Ok(e) => {
                self.ear = Some(e);
                self.paint(State::Listening, "Listening\u{2026} say what to do.", true);
            }
            Err(e) => {
                self.on.store(false, Ordering::SeqCst);
                self.paint(State::Problem, &e.to_string(), true);
            }
        }
    }

    /// Start the local speech server (Whisper) if it is not running: the listener sends each phrase
    /// to it and gets the words back in well under a second.
    fn speech_server(&mut self) {
        let up = std::net::TcpStream::connect_timeout(&"127.0.0.1:8178".parse().expect("addr"), Duration::from_millis(250)).is_ok();
        if up {
            return;
        }
        let Some((py, model, _)) = voice::whisper_paths(&self.root) else { return };
        let mut c = Command::new(py);
        c.arg("-I").arg(self.root.join("app").join("whisper_server.py")).arg(model).stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null());
        voice::no_window(&mut c);
        if let Ok(child) = c.spawn()
            && let Ok(mut p) = self.procs.lock()
        {
            p.whisper = Some(child);
        }
    }

    /// Does the phrase call Zahra? Returns the words without her name.
    fn called(t: &str) -> Option<String> {
        let re = regex::Regex::new(r"(?i)\b(?:hey\s+|hi\s+|ok\s+|okay\s+)?(?:zahra+|zahara|zahraa|zehra|zara|sahra)\b[,.!]?|(?:يا\s*)?زهر(?:ة|ه|اء)[،,.!]?").expect("regex");
        if !re.is_match(t) {
            return None;
        }
        let rest = re.replace_all(t, " ").to_string();
        // "come", "come here", "تعالي": only the call itself
        let call = regex::Regex::new(r"(?i)^\s*(?:come(?:\s+(?:here|to\s+me|on))?|wake\s+up|are\s+you\s+there|تعالي|تعالى|تعالي\s+هنا|اصحي|انتي\s+فين)\s*[.!?؟]*\s*").expect("regex");
        let rest = call.replace(rest.trim(), "").trim().trim_matches(|c: char| c == ',' || c == '،' || c == '.').trim().to_string();
        Some(rest)
    }

    /// "Stop listening", "ما عدتش تسمعيني", "اقفلي نفسك", "بطلي تشتغلي": everything stops; she only
    /// listens for "Zahra, come to me" (or a click) to wake up again.
    fn sleep_phrase(t: &str) -> bool {
        let t = crate::voice::fold_ar(&t.to_lowercase());
        regex::Regex::new(
            r"stop\s+listening|don'?t\s+listen\s+to\s+me|ما?\s*عدتش\s+تسمعين[يى]|معدتش\s+تسمعين[يى]|اقفل[يى]\s+نفسك|بطل[يى]\s+تشتغل[يى]",
        )
        .expect("regex")
        .is_match(&t)
    }

    /// Keep to the language you are speaking. Arabic switches her to Arabic at once; English only
    /// after a clear English sentence (three words or more) that is not right after Arabic, so a short
    /// or misheard phrase does not flip her mid-conversation.
    fn note_language(&mut self, t: &str) {
        let before = self.arabic;
        if crate::overlay::has_arabic(t) {
            self.arabic = true;
            self.arabic_at = Some(Instant::now());
        } else {
            let words = t.split_whitespace().filter(|w| w.chars().any(|c| c.is_ascii_alphabetic())).count();
            let recent = self.arabic_at.is_some_and(|a| a.elapsed() < Duration::from_secs(20));
            if words >= 3 && !recent {
                self.arabic = false;
            }
        }
        if before != self.arabic || self.arabic_at.is_some_and(|a| a.elapsed() < Duration::from_millis(50)) {
            crate::voice::prefer_language(&self.root, self.arabic);
        }
    }

    /// Forget the earlier requests, whatever the brain: Claude starts a new chat; DeskDive (local,
    /// ChatGPT, cloud) closes its session, so the next request opens a fresh one.
    fn new_conversation(&mut self) {
        self.claude_session = None;
        if self.brain != "claude" && (self.agent_running() || self.on.load(Ordering::SeqCst)) {
            self.on.store(false, Ordering::SeqCst);
            self.stop_agent(None);
        }
        self.paint(State::Idle, "Starting fresh: she forgets the earlier requests.", false);
    }

    /// Download and run the new installer; Zahra closes so it can replace her files.
    fn start_update(&mut self, r: crate::update::Release) {
        self.caption = format!("Downloading Zahra {}\u{2026}", r.version);
        self.action = self.caption.clone();
        let (ctx, tx) = (self.ctx.clone(), self.tx.clone());
        let _ = tx;
        let fail = Arc::new(Mutex::new(None::<String>));
        let f2 = fail.clone();
        std::thread::spawn(move || match crate::update::install(&r) {
            Ok(()) => {
                std::thread::sleep(Duration::from_millis(800));
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                ctx.request_repaint();
            }
            Err(e) => {
                *f2.lock().unwrap() = Some(e);
                ctx.request_repaint();
            }
        });
        self.update_fail = Some(fail);
    }

    /// Check GitHub now (from the menu).
    fn check_update(&mut self) {
        self.caption = "Checking for updates\u{2026}".into();
        let (tx, ctx) = (self.upd_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(crate::update::check());
            ctx.request_repaint();
        });
    }

    /// The tray icon's menu: the same themed menu, in a small window of its own just above the
    /// icon. It closes when you click elsewhere or press Esc.
    fn tray_popup(&mut self, ctx: &egui::Context) {
        let Some((at, size, had_focus)) = self.tray_menu else { return };
        let id = egui::ViewportId::from_hash_of("zahra-tray-menu");
        // above and to the left of the pointer, inside the screen
        let pos = Pos2::new((at.x - size.x).max(0.0), (at.y - size.y).max(0.0));
        let builder = egui::ViewportBuilder::default()
            .with_title("Zahra menu")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_visible(self.tray_shown)
            .with_position(pos)
            .with_inner_size(size);
        let mut close = false;
        let mut new_size = size;
        let mut focused_now = had_focus;
        self.menu_max = 720.0;
        let shown = self.tray_shown;
        let mut show_now = false;
        ctx.show_viewport_immediate(id, builder, |ctx, _| {
            if shown && !had_focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            let focused = ctx.input(|i| i.viewport().focused).unwrap_or(false);
            if focused {
                focused_now = true;
            } else if had_focus {
                close = true;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                close = true;
            }
            // a click anywhere outside the menu closes it, even if it never got the focus
            if shown && let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
                let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 };
                if down {
                    let mut c = windows::Win32::Foundation::POINT::default();
                    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut c) };
                    let ppp = ctx.pixels_per_point();
                    if !r.contains(Pos2::new(c.x as f32 / ppp, c.y as f32 / ppp)) {
                        close = true;
                    }
                }
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::same(6))).show(ctx, |ui| {
                self.menu_tray = true;
                let r = self.menu_ui(ui);
                self.menu_tray = false;
                new_size = Vec2::new(r.width() + 12.0, r.height() + 12.0);
            });
            if !shown {
                // measured while hidden: now place it once and show it
                let p = Pos2::new((at.x - new_size.x).max(0.0), (at.y - new_size.y).max(0.0));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(new_size));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(p));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                show_now = true;
            } else if (new_size - size).length() > 1.0 {
                let p = Pos2::new((at.x - new_size.x).max(0.0), (at.y - new_size.y).max(0.0));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(new_size));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(p));
            }
        });
        // the menu asked to close (a command was given), or you clicked away
        if close || !self.menu_from_tray_ok() {
            self.tray_menu = None;
        } else {
            self.tray_menu = Some((at, new_size, focused_now));
            self.tray_size = new_size;
            if show_now {
                self.tray_shown = true;
            }
        }
    }

    /// The menu sets `menu = false` when it acts on something; the tray menu closes then too.
    fn menu_from_tray_ok(&mut self) -> bool {
        let keep = !self.tray_menu_done;
        self.tray_menu_done = false;
        keep
    }

    /// Use the theme picked in Code Studio (checked every few seconds).
    fn follow_theme(&mut self) {
        let id = egui::Id::new("theme-checked");
        let ctx = self.ctx.clone();
        let now = ctx.input(|i| i.time);
        let last = ctx.data(|d| d.get_temp::<f64>(id));
        if last.is_some_and(|t| now - t < 3.0) {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(id, now));
        let theme = self.data.parent().map(|p| p.join("settings.json")).and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok()).and_then(|v| v["theme"].as_str().map(str::to_string)).unwrap_or_else(|| "studio".into());
        if theme::pal() != theme::palette_for(&theme) {
            theme::apply(&ctx, &theme);
            // the bubble's window stays see-through
            ctx.all_styles_mut(|s| s.visuals.panel_fill = Color32::TRANSPARENT);
        }
    }

    /// A spoken answer to a permission question: Some(true) for yes, Some(false) for no.
    /// "No" wins when both appear ("no, don't allow it").
    fn yes_no(t: &str) -> Option<bool> {
        let t = crate::voice::fold_ar(&t.to_lowercase());
        let no = regex::Regex::new(r"\b(?:no|nope|don'?t|do\s+not|cancel|deny|refuse|stop|never)\b|(?:^|\s)(?:مش|مو|ما)\s*(?:موافق[ةه]?|عايز|عاوز|عايزه|عاوزه|تعمل[يى]?ها|تعمل[يى]?|اسمح)|(?:^|\s)(?:لا|لأ|لاء|لاا|متعمليش|ما\s*تعمليش|متعمليهاش|الغ[يى]|ارفض|مرفوض|ممنوع|بلاش|لا\s*لا)(?:\s|$|[.,،!])").expect("regex");
        if no.is_match(&t) {
            return Some(false);
        }
        let yes = regex::Regex::new(r"\b(?:yes|yeah|yep|yup|sure|ok(?:ay)?|allow(?:ed)?|go\s+ahead|do\s+it|confirm(?:ed)?|approved?|alright|fine)\b|(?:^|\s)(?:نعم|اي[وه]+[ها]?|ايو[اه]|اه|ايه|موافق[ةه]?|اسمح[يى]?|مسموح|تمام|اكيد|اعمل[يى]ها|اعمل[يى]|ماش[يى]|يلا|اوك[يى]?)(?:\s|$|[.,،!])").expect("regex");
        if yes.is_match(&t) {
            return Some(true);
        }
        None
    }

    /// A permission card is up and `t` says yes or no: answer it. True if it did.
    fn answer_by_voice(&mut self, t: &str) -> bool {
        let Some((title, body, reply, _)) = self.ask.clone() else { return false };
        let Some(yes) = Self::yes_no(t) else { return false };
        let _ = reply.send(yes);
        self.ask_closing = Some((title, body, yes, Instant::now()));
        self.ask = None;
        self.answered_at = Some(Instant::now());
        self.last_talk = Instant::now();
        self.step_done.clear();
        self.action = match (yes, self.arabic) {
            (true, false) => "Allowed. Doing it now.".into(),
            (false, false) => "Not allowed. I won\u{2019}t do it.".into(),
            (true, true) => "تمام، بعملها دلوقتي.".into(),
            (false, true) => "تمام، مش هعملها.".into(),
        };
        self.caption = self.action.clone();
        if self.speak || self.ask_by == "voice" {
            self.voice.say(match (yes, self.arabic) {
                (true, false) => "Okay, doing it.",
                (false, false) => "Okay, I won't.",
                (true, true) => "تمام، بعملها.",
                (false, true) => "تمام، مش هعملها.",
            });
        }
        true
    }

    fn go_to_sleep(&mut self) {
        self.stop_heard("stop".into());
        self.paused = false;
        self.on.store(false, Ordering::SeqCst);
        self.stop_agent(None);
        self.ear = None;
        self.barge = None;
        // asleep: only "Zahra, come to me" (or a click) brings her back
        self.asleep = false;
        self.wake_tried = false;
        self.paint(State::Paused, "Sleeping. Say \u{201C}Zahra, come to me\u{201D} to wake me.", true);
    }

    /// While she is off, only "Zahra, come to me" / "Zahra, come here" / "زهرة تعالي" wake her
    /// (her name alone does not). Returns what was said after the call.
    fn woken(t: &str) -> Option<String> {
        let re = regex::Regex::new(
            r"(?i)(?:zahra+|zahara|zahraa|zehra|zara|sahra|zehra|(?:يا\s*)?(?:زهر(?:ه|ا|اء|ي|ت)?|ظهر(?:ه|ا)|زاهر(?:ه|ا)))[\s,،.!]*(?:come(?:\s+(?:to\s+me|here|over|on))?|ta'?a?a?l[iy]|ta3al[iy]|t\s*'?\s*a+l[iy]|ta\s+a+l[iy]|a+l[iy]|تال[يى]|عال[يى]|عل[يى]|تعال[يى]?(?:\s+(?:هنا|لي|ليا))?|تعالو)\b[\s,،.!]*",
        )
        .expect("regex");
        let folded = crate::voice::fold_ar(t);
        let t = folded.as_str();
        let m = re.find(t)?;
        Some(t[m.end()..].trim().trim_matches(|c: char| c == ',' || c == '،' || c == '.').trim().to_string())
    }

    /// An instant command, done without any model. True if it was one.
    fn try_quick(&mut self, text: &str) -> bool {
        use crate::quick::{Quick, parse, run};
        let Some(mut q) = parse(text) else { return false };
        match (&q, &self.last_quick) {
            (Quick::Again, Some(l)) => q = l.clone(),
            (Quick::More, Some(Quick::Scroll { down, notches })) => q = Quick::Scroll { down: *down, notches: (*notches / 2).max(2) },
            (Quick::More, Some(l)) => q = l.clone(),
            (Quick::Again | Quick::More, None) => return false,
            _ => {}
        }
        self.action = q.label();
        self.last_talk = Instant::now();
        match run(&q) {
            Ok(()) => {
                self.paint(State::Done, &q.label(), false);
                self.last_quick = Some(q);
            }
            Err(e) => self.paint(State::Problem, &format!("{}: {e}", q.label()), true),
        }
        true
    }

    /// While the orb is off: listen quietly, only for its name.
    fn wake_ear(&mut self) {
        if self.ear.is_some() || !self.wake {
            return;
        }
        self.speech_server();
        let ctx = self.ctx.clone();
        if let Ok(e) = Ear::start_with(&self.root, true, move || ctx.request_repaint()) {
            self.ear = Some(e);
        }
    }

    /// Pass words to the running Claude turn. Returns false when it has no open input.
    fn claude_say(&mut self, text: &str) -> bool {
        let text = if self.arabic && !crate::overlay::has_arabic(text) {
            format!("{text}\n\n(I am speaking Arabic: answer me in Egyptian Arabic.)")
        } else {
            text.to_string()
        };
        let line = json!({"type": "user", "message": {"role": "user", "content": text}}).to_string();
        let ok = self
            .procs
            .lock()
            .ok()
            .and_then(|mut p| p.claude_in.as_mut().map(|i| writeln!(i, "{line}").and_then(|_| i.flush()).is_ok()))
            .unwrap_or(false);
        if ok {
            self.claude_sent += 1;
            self.last_push = Instant::now();
        }
        ok
    }

    /// Claude has answered everything and you are not mid-sentence: let the turn end.
    fn maybe_close_claude(&mut self) {
        if self.claude_done >= self.claude_sent && self.step_done.is_empty() && self.then_do.is_empty()
            && let Ok(mut p) = self.procs.lock()
        {
            p.claude_in = None;
        }
    }

    /// Where the not-yet-acted-on part of `t` begins.
    fn step_offset(&self, t: &str) -> usize {
        if self.step_done.is_empty() {
            0
        } else if t.starts_with(&self.step_done) {
            self.step_done.len()
        } else {
            // the transcript was revised: skip the same number of words
            let n = self.step_done.split_whitespace().count();
            t.split_whitespace().take(n).last().map_or(0, |w| w.as_ptr() as usize - t.as_ptr() as usize + w.len()).min(t.len())
        }
    }

    /// Act on one step of what you are saying, right away.
    fn do_step(&mut self, step: String) {
        if step.trim().is_empty() {
            return;
        }
        if self.try_quick(&step) {
            return;
        }
        if self.brain == "claude" && self.claude_running {
            if !self.claude_say(&step) {
                self.caption = format!("Next: {}", short(&step, 100));
                self.then_do.push(step);
            }
            return;
        }
        self.paint(State::Working, &format!("Doing: {}", short(&step, 120)), false);
        self.give(step);
    }

    fn poll_ear(&mut self) {
        let mut interrupt = false;
        let mut steps: Vec<String> = Vec::new();
        let mut live: Option<String> = None;
        let mut heard = None;
        let mut ended = false;
        if let Some((_, rx)) = &self.ear {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Heard::Ready => {
                        if self.state == State::Listening {
                            self.caption = "Listening\u{2026} say what to do.".into();
                        }
                    }
                    Heard::Speech => {
                        // at once, before the words are read: she shows she hears you
                        if !self.caption.starts_with("Heard:") && self.ask.is_none() {
                            self.caption = "Heard: \u{2026}".into();
                        }
                    }
                    Heard::Partial(t) if !t.is_empty() => {
                        // "Stop" works mid-sentence, without waiting for the pause.
                        if (self.claude_running || self.state == State::Working || self.voice.speaking())
                            && let Some(s) = voice::heard_stop(&t, &self.spoken_now)
                        {
                            heard = Some(format!("\u{0}stop:{s}"));
                            break;
                        }
                        // a permission card is up: what you say is its answer, not a new instruction
                        if self.ask.is_some() {
                            self.caption = format!("Heard: {}", short(&t, 120));
                            continue;
                        }
                        // You started talking while Claude works: stop right away and listen.
                        if self.claude_running && !self.voice.speaking() && self.interrupted.is_none() && self.step_done.is_empty() && steps.is_empty() && t.split_whitespace().count() >= 2 {
                            interrupt = true;
                        }
                        let words = Self::called(&t).unwrap_or_else(|| t.clone());
                        if self.brain == "claude" && !crate::quick::may_be(&words) && (!self.named_only || Self::called(&t).is_some() || self.last_talk.elapsed() < Duration::from_secs(15)) {
                            live = Some(t.clone());
                        } else if self.on.load(Ordering::SeqCst) && !self.voice.speaking() && !self.stopping.load(Ordering::SeqCst) {
                            // Each finished step starts while you are still talking.
                            let mut from = self.step_offset(&t);
                            while let Some((step, end)) = voice::next_step(&t, from) {
                                steps.push(step);
                                self.step_done = t[..end].to_string();
                                from = end;
                            }
                        }
                        self.caption = format!("Heard: {}", short(&t, 120));
                    }
                    Heard::Final(t) if t.chars().count() > 1 => {
                        if t.chars().any(|c| c.is_alphabetic()) {
                            self.note_language(&t);
                        }
                        heard = Some(t);
                        break;
                    }
                    Heard::Error(t) => {
                        self.paint(State::Problem, &format!("Speech: {}", short(&t, 120)), true);
                        ended = true;
                        break;
                    }
                    Heard::Closed => {
                        ended = true;
                        break;
                    }
                    _ => {}
                }
            }
        }
        let latest = heard.clone().or_else(|| live.clone());
        if let Some(t) = &latest
            && Self::sleep_phrase(t.trim_start_matches('\u{0}'))
        {
            self.go_to_sleep();
            return;
        }
        if interrupt && steps.is_empty() {
            self.interrupt_claude();
        }
        // Claude starts on your first words and takes the rest as you say them.
        if let Some(t) = live
            && heard.is_none()
            && self.on.load(Ordering::SeqCst)
            && !self.voice.speaking()
            && !self.stopping.load(Ordering::SeqCst)
        {
            let off = self.step_offset(&t);
            let new = t[off..].trim();
            let n = new.split_whitespace().count();
            if !self.claude_running && self.step_done.is_empty() && n >= 2 {
                self.step_done = t.clone();
                self.on.store(true, Ordering::SeqCst);
                self.show_answer = false;
                self.overlay.hide();
                self.claude_turn(format!("[still talking] {new}"));
                self.action = ack(new).into();
            } else if self.claude_running && !self.step_done.is_empty() && n >= 2 && self.last_push.elapsed() > Duration::from_millis(900) {
                if self.claude_say(&format!("[still talking] \u{2026}{new}")) {
                    self.step_done = t.clone();
                }
            }
        }
        for st in steps {
            self.do_step(st);
        }
        if !self.on.load(Ordering::SeqCst) && self.ear.is_some() && !self.claude_running {
            if !self.wake {
                self.ear = None;
                return;
            }
            // off, listening only for "Zahra"
            if let Some(t) = heard.filter(|t| !t.starts_with('\u{0}'))
                && let Some(rest) = Self::woken(&t)
            {
                self.last_talk = Instant::now();
                self.stopping.store(false, Ordering::SeqCst);
                self.on.store(true, Ordering::SeqCst);
                self.paint(State::Listening, "Yes? I\u{2019}m listening.", true);
                if rest.split_whitespace().count() >= 1 && !self.try_quick(&rest) {
                    if self.brain == "claude" {
                        self.give(rest);
                    } else {
                        self.start(Some(rest));
                    }
                } else if self.brain != "claude" {
                    self.start(None);
                }
            }
            return;
        }
        if let Some(t) = heard {
            if !self.on.load(Ordering::SeqCst) || self.stopping.load(Ordering::SeqCst) {
                return;
            }
            let busy = self.claude_running || self.state == State::Working || self.voice.speaking();
            if let Some(s) = t.strip_prefix("\u{0}stop:") {
                self.stop_heard(s.to_string());
                return;
            }
            if busy && let Some(s) = voice::heard_stop(&t, &self.spoken_now) {
                self.stop_heard(s);
                return;
            }
            if self.voice.speaking() {
                return; // its own voice coming back through the microphone
            }
            // a permission question waiting for a spoken yes or no
            // a spoken yes or no answers it whatever "Ask before risky steps" is set to
            if self.answer_by_voice(&t) {
                return;
            }
            if !self.step_done.is_empty() {
                // the first steps already started: only the rest is new
                let off = self.step_offset(&t);
                self.step_done.clear();
                if self.brain == "claude" && self.claude_running {
                    let rest = t[off..].trim();
                    let _ = self.claude_say(&format!("[done talking] {}{rest}", if rest.is_empty() { "" } else { "\u{2026}" }));
                    return;
                }
                let rest = voice::rest_after(&t[off..], 0);
                self.do_step(rest);
                return;
            }
            // talking with someone else? with "only when I say Zahra", ignore it
            let named = Self::called(&t);
            if self.named_only && named.is_none() && self.last_talk.elapsed() > Duration::from_secs(15) && !self.claude_running {
                self.caption = format!("Not for me: {}", short(&t, 60));
                return;
            }
            let t = named.unwrap_or(t);
            if t.trim().is_empty() {
                self.paint(State::Listening, "Yes? I\u{2019}m listening.", true);
                self.last_talk = Instant::now();
                return;
            }
            self.last_talk = Instant::now();
            if self.try_quick(&t) {
                return;
            }
            if self.brain == "claude" && self.claude_running {
                self.redirect_claude(t.trim().to_string());
                return;
            }
            self.paint(State::Working, &format!("Heard: {}", short(&t, 120)), false);
            // the reply right away is in the language you are speaking (even if a phrase came out English)
            let a = if self.arabic && !crate::overlay::has_arabic(&t) { "حاضر." } else { ack(&t) };
            self.give(t);
            // a reply at once, while it thinks
            self.action = a.into();
            if self.speak {
                self.voice.say(a);
            }
        } else if ended {
            self.ear = None;
            self.on.store(false, Ordering::SeqCst);
            if self.state == State::Listening {
                self.paint(State::Idle, "Stopped listening.", false);
            }
        }
    }

    /// While an answer is read out, a second listener reacts only to a short stop phrase.
    fn start_barge(&mut self) {
        if self.barge.is_some()
            || self.ear.is_some()
            || !self.on.load(Ordering::SeqCst)
            || self.stopping.load(Ordering::SeqCst)
            || !self.voice_input
            || self.route["runner"].as_str() != Some("claude")
        {
            return;
        }
        let ctx = self.ctx.clone();
        self.barge = Ear::start(&self.root, move || ctx.request_repaint()).ok();
    }

    fn poll_barge(&mut self) {
        let mut stop = None;
        let mut redirect = None;
        let mut answer = None;
        if let Some((_, rx)) = &self.barge {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Heard::Final(t) if self.ask.is_some() && Self::yes_no(&t).is_some() => {
                        answer = Some(t);
                        break;
                    }
                    // a card is up: nothing else said goes to Claude
                    Heard::Partial(_) | Heard::Final(_) if self.ask.is_some() => {}
                    Heard::Final(t) if self.claude_running && !self.voice.speaking() && voice::heard_stop(&t, &self.spoken_now).is_none() && t.trim().chars().count() > 3 => {
                        redirect = Some(t.trim().to_string());
                        break;
                    }
                    Heard::Partial(t) | Heard::Final(t) => {
                        if let Some(s) = voice::heard_stop(&t, &self.spoken_now) {
                            stop = Some(s);
                            break;
                        }
                    }
                    Heard::Closed => {
                        self.barge = None;
                        return;
                    }
                    _ => {}
                }
            }
        }
        if let Some(t) = answer {
            self.answer_by_voice(&t);
            return;
        }
        if let Some(said) = redirect {
            self.redirect_claude(said);
            return;
        }
        if let Some(said) = stop {
            self.stop_heard(said);
        }
    }

    /// The first words you say while Claude works: freeze DeskDive's hands and pause Claude at once.
    /// When the phrase is complete it goes on, in the same conversation, with what you said.
    fn interrupt_claude(&mut self) {
        if let Some(h) = &self.mcp_host {
            h.stop_actions();
        }
        self.wgen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut p) = self.procs.lock()
            && let Some(mut c) = p.claude.take()
        {
            p.claude_in = None;
            let _ = c.kill();
        }
        self.claude_running = false;
        self.step_done.clear();
        self.interrupted = Some(Instant::now());
        self.paint(State::Listening, "Paused for you \u{2026} listening.", true);
    }

    /// You spoke while Claude worked: drop the current step and act on the new words.
    /// The Claude conversation continues, so it still knows what it was doing.
    fn redirect_claude(&mut self, said: String) {
        self.barge = None;
        self.step_done.clear();
        self.then_do.clear();
        self.wgen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut p) = self.procs.lock()
            && let Some(mut c) = p.claude.take()
        {
            let _ = c.kill();
        }
        self.claude_running = false;
        self.paint(State::Working, &format!("Changing course: {}", short(&said, 80)), true);
        self.give(said);
    }

    /// "Stop" (or the like) was heard: end the current task and keep listening.
    fn stop_heard(&mut self, said: String) {
        self.barge = None;
        self.then_do.clear();
        self.step_done.clear();
        self.interrupted = None;
        if let Some(h) = &self.mcp_host {
            h.stop_actions();
            h.clear_drawings();
        }
        self.overlay.hide();
        self.voice.quiet();
        let was_running = self.claude_running;
        self.wgen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut p) = self.procs.lock()
            && let Some(mut c) = p.claude.take()
        {
            let _ = c.kill();
        }
        self.claude_running = false;
        self.show_answer = false;
        if self.brain != "claude" && self.agent_running() {
            // DeskDive: tell it to stop the current step; the session stays open.
            let _ = self.procs.lock().ok().and_then(|mut p| p.agent_in.as_mut().map(|i| writeln!(i, "stop").and_then(|_| i.flush())));
        }
        self.paint(State::Idle, &format!("Stopped (heard \"{}\").", short(&said, 30)), false);
        if (was_running || self.ear.is_some()) && self.on.load(Ordering::SeqCst) && self.voice_input && !self.stopping.load(Ordering::SeqCst) {
            self.hear();
        } else {
            self.listen_after_voice = self.on.load(Ordering::SeqCst) && self.voice_input;
        }
    }

    /// Which languages she hears ("auto" or "ar,en"); the microphone starts again with it.
    fn set_languages(&mut self, l: String) {
        *crate::voice::LANGS.lock().unwrap() = l;
        self.save_place();
        let was_on = self.ear.is_some();
        self.ear = None;
        self.wake_tried = false;
        if was_on && self.on.load(Ordering::SeqCst) {
            self.hear();
        }
    }

    fn set_mic(&mut self, on: bool) {
        self.voice_input = on;
        self.save_place();
        if self.on.load(Ordering::SeqCst) {
            self.stop_agent(None);
            self.on.store(true, Ordering::SeqCst);
            self.start(None);
        }
    }

    /// A click in the tray icon's menu (its item id).
    fn tray_click(&mut self, id: &str) {
        match id {
            "resume" => self.give("/resume".into()),
            "auto" => {
                self.auto = !self.auto;
                self.looked = Instant::now() - Duration::from_secs(5);
                self.save_place();
            }
            "brain:local" => {
                self.auto = false;
                self.set_brain("local", None);
            }
            "refresh" => self.refresh(),
            "cloudconnect" => {
                let _ = Command::new("explorer").arg("http://127.0.0.1:8082/admin").spawn();
            }
            "newclaude" => self.new_conversation(),
            "mic" => self.set_mic(!self.voice_input),
            "careful:0" | "careful:1" => {
                self.careful = id.ends_with('1');
                self.think = if self.careful { 3 } else { 1 };
                self.save_place();
            }
            "wake" => {
                self.wake = !self.wake;
                if !self.wake && !self.on.load(Ordering::SeqCst) {
                    self.ear = None;
                }
                self.wake_tried = false;
                self.save_place();
            }
            "askby:screen" | "askby:voice" | "askby:both" => {
                self.ask_by = id.trim_start_matches("askby:").to_string();
                self.save_place();
            }
            "named:0" | "named:1" => {
                self.named_only = id.ends_with('1');
                self.save_place();
            }
            "clear" => {
                if let Some(h) = &self.mcp_host {
                    h.clear_drawings();
                }
            }
            _ => {
                if let Some(rest) = id.strip_prefix("pick:")
                    && let Some((b, m)) = rest.split_once(':')
                {
                    self.auto = false;
                    let (b, m) = (b.to_string(), m.to_string());
                    self.set_brain(&b, Some(m));
                } else if let Some(code) = id.strip_prefix("lang:") {
                    let now = crate::voice::languages();
                    let l = if code == "auto" {
                        if now == "auto" { "ar,en".to_string() } else { "auto".to_string() }
                    } else {
                        let mut picked: Vec<String> = if now == "auto" { Vec::new() } else { now.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect() };
                        if picked.iter().any(|p| p == code) {
                            picked.retain(|p| p != code);
                        } else {
                            picked.push(code.to_string());
                        }
                        if picked.is_empty() { "auto".into() } else { picked.join(",") }
                    };
                    self.set_languages(l);
                }
            }
        }
    }

    /// What the tray menu should show now.
    fn tray_state(&self) -> crate::orbtray::TrayState {
        let models = [("claude", "claude_models", "Claude Code is not set up"), ("chatgpt", "chatgpt_models", "Not signed in: Accounts in Code Studio"), ("cloud", "cloud_models", "None connected yet")]
            .iter()
            .map(|(b, key, empty)| {
                let list = self.route[*key].as_array().cloned().unwrap_or_default().iter().map(|m| {
                    let id = m["id"].as_str().unwrap_or_default().to_string();
                    let label = m["label"].as_str().unwrap_or(&id).to_string();
                    (id, label)
                }).collect();
                (b.to_string(), list, empty.to_string())
            })
            .collect();
        let pick = if self.pick().is_empty() { self.route["id"].as_str().unwrap_or_default().to_string() } else { self.pick() };
        crate::orbtray::TrayState {
            on: self.on.load(Ordering::SeqCst),
            paused: matches!(self.state, State::Paused),
            auto: self.auto,
            brain: self.brain.clone(),
            pick,
            models,
            mic: self.voice_input,
            speak: self.speak,
            careful: self.careful,
            wake: self.wake,
            named_only: self.named_only,
            ask_by: self.ask_by.clone(),
            langs: crate::voice::languages(),
        }
    }

    fn set_speak(&mut self, speak: bool) {
        self.speak = speak;
        if speak {
            self.overlay.hide();
        } else {
            self.voice.quiet();
        }
        if let Some(t) = &self.tray {
            t.show_mode(speak);
        }
        self.save_place();
    }

    fn reply(&mut self, text: &str) {
        if !self.show_answer || self.answer.is_empty() {
            self.answer_at = Instant::now();
        }
        self.answer = text.to_string();
        // Written over the desktop, not in a box beside the orb.
        self.show_answer = false;
        // One way of answering at a time: voice, or text on the desktop.
        if !self.speak {
            let t = self.glass.top;
            self.overlay.show(text, [t[0] as u8, t[1] as u8, t[2] as u8]);
        } else {
            self.spoken_now = text.to_string();
            self.voice.say(text);
            self.start_barge();
        }
    }

    fn stop_agent(&mut self, say: Option<&str>) {
        self.overlay.hide();
        // stopping clears what it left on the desktop
        if let Some(h) = &self.mcp_host {
            h.stop_actions();
            h.clear_drawings();
        }
        self.stopping.store(true, Ordering::SeqCst);
        self.barge = None;
        self.ear = None;
        // the wake listener may start again once she is off
        self.wake_tried = false;
        self.queued.clear();
        self.listen_after_voice = false;
        self.wgen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut p) = self.procs.lock() {
            if let Some(mut c) = p.claude.take() {
                let _ = c.kill();
            }
            if let Some(mut i) = p.agent_in.take() {
                let _ = writeln!(i, "quit");
                let _ = i.flush();
            }
            if let Some(mut a) = p.agent.take() {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(2500));
                    let _ = a.kill();
                    let _ = a.wait();
                });
            }
        }
        self.claude_running = false;
        if let Some(s) = say {
            self.paint(State::Idle, s, false);
        }
    }

    fn handle(&mut self, m: Msg) {
        let current = self.wgen.load(Ordering::SeqCst);
        match m {
            Msg::Route { peek: true, result: Some(r), .. } => {
                if r["ok"].as_bool() == Some(true) {
                    self.brain_label = r["label"].as_str().unwrap_or_default().into();
                }
                self.route = r;
            }
            Msg::Route { peek: true, .. } => {}
            Msg::Route { peek: false, prompt, result } => self.on_route(prompt, result),
            Msg::Paint(s, t, keep) => self.paint(s, &t, keep),
            Msg::Status(g, l) if g == current => self.status(&l),
            // "…" means "waiting for more words": nothing to show
            Msg::Reply(g, t) if g == current => {
                if t.chars().any(|c| c.is_alphanumeric()) {
                    self.reply(&t);
                }
            }
            Msg::ClaudeAction(g, words) if g == current => self.action = words,
            Msg::ClaudeTool(g, name) if g == current => self.paint(State::Working, &doing(&name), false),
            Msg::ClaudeSession(s) => self.claude_session = Some(s),
            Msg::AgentExit { wgen, code, last_err } if wgen == current => {
                self.on.store(false, Ordering::SeqCst);
                if let Ok(mut p) = self.procs.lock() {
                    p.agent = None;
                    p.agent_in = None;
                }
                if code != 0 && !self.stopping.load(Ordering::SeqCst) && self.state != State::Problem {
                    let why = if last_err.is_empty() { "Zahra stopped.".to_string() } else { short(&last_err, 120) };
                    self.paint(State::Problem, &why, true);
                } else if !matches!(self.state, State::Problem | State::Done) {
                    self.paint(State::Idle, "Zahra stopped. Click the orb to start again.", false);
                }
            }
            Msg::ClaudeIdle(wgen) if wgen == current => {
                self.claude_done += 1;
                self.maybe_close_claude();
            }
            Msg::ClaudeEnd { wgen, failure, said, code, last_err } if wgen == current => {
                self.claude_running = false;
                if let Ok(mut p) = self.procs.lock() {
                    p.claude = None;
                }
                if self.stopping.load(Ordering::SeqCst) {
                    return;
                }
                if failure.is_some() || (code != 0 && !said) {
                    let mut why = failure.unwrap_or_else(|| if last_err.is_empty() { "Claude Code stopped.".into() } else { last_err });
                    if regex::Regex::new(r"(?i)login|log in|sign in|auth|401").expect("regex").is_match(&why) {
                        why = "Claude needs you to sign in again: Accounts in Code Studio.".into();
                    }
                    self.paint(State::Problem, &short(&why, 160), true);
                } else if !self.then_do.is_empty() && self.on.load(Ordering::SeqCst) {
                    // the next steps you said while it worked
                    let next = self.then_do.drain(..).collect::<Vec<_>>().join(", then ");
                    self.paint(State::Working, &format!("Doing: {}", short(&next, 120)), false);
                    self.give(next);
                    return;
                } else {
                    self.paint(State::Done, if said { "Claude answered." } else { "Done." }, true);
                }
                // Hands-free: listen for the next request once the answer has been read out.
                if self.on.load(Ordering::SeqCst) && self.voice_input {
                    self.listen_after_voice = true;
                } else {
                    self.on.store(false, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }

    fn brain_glyph(&self) -> (&'static str, Color32) {
        match self.brain.as_str() {
            "claude" => ("\u{E945}", Color32::from_rgb(0xE8, 0x8F, 0x5A)),
            "chatgpt" => ("\u{E8BD}", Color32::from_rgb(0x10, 0xA3, 0x7F)),
            "cloud" => (ic::CLOUD, theme::VIOLET),
            _ => (ic::CHIP, theme::accent2()),
        }
    }

    fn brain_name(&self) -> String {
        if !self.brain_label.is_empty() {
            return self.brain_label.clone();
        }
        match self.brain.as_str() {
            "claude" => "Claude (your sign-in)",
            "chatgpt" => "ChatGPT",
            "cloud" => "Cloud model",
            _ => "Local Qwen",
        }
        .into()
    }

    // -------------------------------------------------------------- drawing
    fn orb(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(88.0), egui::Sense::click_and_drag());
        let now = self.t0.elapsed().as_secs_f32();
        let g = &mut self.glass;
        let dt = (now - g.last).clamp(0.0, 0.1);
        g.last = now;
        // Your voice (microphone peak) or DeskDive's own speech drives the ripples.
        let peak = self.ear.as_ref().or(self.barge.as_ref()).map(|(e, _)| e.level.clone()).or_else(|| self.meter.as_ref().map(|m| m.level.clone()));
        let mic = peak.map(|l| (l.load(Ordering::Relaxed) as f32 - 600.0).max(0.0) / 8000.0).unwrap_or(0.0).min(1.0);
        // STUDIO_ORB_DEMO=hear|speak|work fakes the signals for screenshots and checks.
        let demo = std::env::var("STUDIO_ORB_DEMO").unwrap_or_default();
        let mic = if demo == "hear" { (0.55 + 0.45 * (now * 7.0).sin() * (now * 2.3).cos()).clamp(0.0, 1.0) } else { mic };
        g.voice += (mic - g.voice) * (1.0 - (-dt * if mic > g.voice { 20.0 } else { 5.0 }).exp());
        // DeskDive answering aloud: a separate, slower signal.
        let speaking = if self.voice.speaking() || demo == "speak" { 1.0 } else { 0.0 };
        g.speak += (speaking - g.speak) * (1.0 - (-dt * 3.0).exp());
        // Dragging the window tilts the liquid; a spring settles it.
        let x = ui.ctx().input(|i| i.viewport().outer_rect).map(|r| r.min.x);
        if let (Some(x), Some(px)) = (x, g.px) {
            g.slosh_v += (px - x) * 0.004;
        }
        g.px = x;
        g.slosh_v += (-g.slosh * 60.0 - g.slosh_v * 5.0) * dt;
        g.slosh = (g.slosh + g.slosh_v * dt).clamp(-0.6, 0.6);
        if resp.clicked() || resp.secondary_clicked() {
            g.squish = now;
        }
        let shown = match demo.as_str() {
            "hear" => State::Listening,
            "work" => State::Working,
            "done" => State::Done,
            "problem" => State::Problem,
            "idle" => State::Listening,
            "off" => State::Paused,
            _ if !self.on.load(Ordering::SeqCst) && !self.claude_running => State::Paused,
            _ => self.state,
        };
        let (top, deep) = liquid_colors(shown);
        for i in 0..3 {
            g.top[i] += (top[i] - g.top[i]) * (1.0 - (-dt * 4.0).exp());
            g.deep[i] += (deep[i] - g.deep[i]) * (1.0 - (-dt * 4.0).exp());
        }
        let busy = matches!(shown, State::Working | State::Starting | State::Review);
        let (voice, speak, slosh, squish_t) = (g.voice, g.speak, g.slosh, now - g.squish);
        let (ctop, cdeep) = (g.top, g.deep);

        let off = shown == State::Paused;
        let hovered = resp.hovered();
        // Still when nothing happens; lively while you talk, while it works or answers.
        let want_live = if off {
            0.0
        } else {
            match shown {
                State::Starting | State::Working | State::Review => 1.0,
                State::Problem => 0.6,
                _ => (voice * 1.6 + speak * 0.8).min(1.0),
            }
        };
        let g = &mut self.glass;
        g.live += (want_live - g.live) * (1.0 - (-dt * if want_live > g.live { 8.0 } else { 2.5 }).exp());
        let live = g.live;
        // rings: fast while working, with your voice while listening, a slow drift while answering
        let ring_speed = match shown {
            State::Starting | State::Working | State::Review => 2.6,
            _ => voice * 5.0 + speak * 0.9,
        };
        g.spin += dt * ring_speed;
        g.aura += dt * (0.25 + 1.2 * live);
        let (spin, aura_t) = (g.spin, g.aura);

        let p = ui.painter_at(rect);
        let c = rect.center();
        let col = |v: [f32; 3], a: f32| Color32::from_rgba_unmultiplied(v[0] as u8, v[1] as u8, v[2] as u8, (a.clamp(0.0, 1.0) * 255.0) as u8);
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| lerp3(a, b, t);
        // Click squish: a quick damped bounce.
        let sq = if squish_t < 0.6 { 0.08 * (-squish_t * 7.0).exp() * (squish_t * 24.0).cos() } else { 0.0 };
        let r = 26.0 * (1.0 + sq) + if hovered { 1.2 } else { 0.0 } + voice * 2.5 + speak * 1.2 * (now * 3.0).sin().abs()
            - if off { 1.5 } else { 0.0 };
        // a short shiver on a problem
        let c = if shown == State::Problem && live > 0.3 { c + Vec2::new((now * 40.0).sin() * 0.8, 0.0) } else { c };

        // ---- the aura: which brain is in charge
        let brain = std::env::var("STUDIO_ORB_DEMO_BRAIN").unwrap_or_else(|_| self.brain.clone());
        let (brain_a, brain_b) = match brain.as_str() {
            "claude" => ([240.0, 150.0, 100.0], [255.0, 205.0, 160.0]),
            "chatgpt" => ([30.0, 185.0, 140.0], [150.0, 240.0, 210.0]),
            "cloud" => ([170.0, 150.0, 255.0], [220.0, 210.0, 255.0]),
            _ => ([125.0, 95.0, 255.0], [110.0, 225.0, 255.0]),
        };
        let aura_a = if off { 0.28 } else { 0.55 + 0.35 * live } + if hovered { 0.12 } else { 0.0 };
        // soft glow just outside the body
        for (k, a) in [(9.0, 0.05), (6.0, 0.08), (3.5, 0.12)] {
            p.circle_filled(c, r + k, col(brain_a, a * aura_a));
        }
        let tau = std::f32::consts::TAU;
        match brain.as_str() {
            "claude" => {
                // warm rays, like a small sun around it
                for k in 0..14 {
                    let a = k as f32 / 14.0 * tau + aura_t * 0.35;
                    let len = 4.0 + 3.0 * ((k as f32 * 1.7 + aura_t * 2.0).sin() * 0.5 + 0.5) * (0.4 + live);
                    let (d, q) = (Vec2::angled(a), r + 4.5);
                    p.line_segment([c + d * q, c + d * (q + len)], Stroke::new(1.8, col(brain_b, 0.75 * aura_a)));
                }
            }
            "chatgpt" => {
                // a smooth six-lobed loop
                let pts: Vec<Pos2> = (0..120)
                    .map(|k| {
                        let a = k as f32 / 120.0 * tau;
                        let q = r + 6.0 + (1.6 + 1.6 * live) * (6.0 * a + aura_t * 1.5).sin();
                        c + Vec2::angled(a) * q
                    })
                    .collect();
                p.add(egui::Shape::closed_line(pts, Stroke::new(1.6, col(brain_b, 0.8 * aura_a))));
            }
            "cloud" => {
                // two soft wavy halos drifting against each other
                for (w, ph, a) in [(4.0, 1.0, 0.75), (5.0, -0.7, 0.45)] {
                    let pts: Vec<Pos2> = (0..120)
                        .map(|k| {
                            let ang = k as f32 / 120.0 * tau;
                            let q = r + 6.5 + (1.4 + live * 1.5) * (w * ang + aura_t * ph * 1.4).sin();
                            c + Vec2::angled(ang) * q
                        })
                        .collect();
                    p.add(egui::Shape::closed_line(pts, Stroke::new(1.4, col(brain_b, a * aura_a))));
                }
            }
            _ => {
                // local model: three small moons on an orbit, with short tails
                p.circle_stroke(c, r + 7.0, Stroke::new(0.8, col(brain_a, 0.35 * aura_a)));
                for k in 0..3 {
                    let a0 = aura_t * 0.9 + k as f32 * tau / 3.0;
                    for t in 0..7 {
                        let a = a0 - t as f32 * 0.07;
                        let f = 1.0 - t as f32 / 7.0;
                        let tint = mix(brain_b, brain_a, t as f32 / 7.0);
                        p.circle_filled(c + Vec2::angled(a) * (r + 7.0), 2.4 * f + 0.4, col(tint, aura_a * f));
                    }
                }
            }
        }

        // ---- the body: a soft, solid, flower-shaped blob (seven round petals)
        let petal = 0.075 + 0.05 * live + voice * 0.06;
        let turn = spin * 0.35;
        let shape = |k: f32, grow: f32| -> Vec<Pos2> {
            (0..120)
                .map(|n| {
                    let a = n as f32 / 120.0 * tau;
                    // rounded petals: |cos| keeps the dips soft and the lobes full
                    let lobe = (3.5 * (a + turn)).cos().abs() - 0.64;
                    let wob = live * 0.03 * (2.0 * a - now * 1.7).sin() + voice * 0.05 * (5.0 * a + now * 9.0).sin();
                    c + Vec2::angled(a) * (r * k * (1.0 + petal * lobe + wob) + grow)
                })
                .collect()
        };
        // a feathered edge: the outline fades out instead of a hard rim
        for (grow, a) in [(4.5, 0.10), (3.0, 0.18), (1.6, 0.32), (0.6, 0.55)] {
            let ring = shape(1.0, grow);
            fan(&p, c, &ring, col(cdeep, a), col(cdeep, 0.0));
        }
        let body = shape(1.0, 0.0);
        let light = mix(ctop, [255.0, 255.0, 255.0], if off { 0.1 } else { 0.25 });
        fan(&p, c + Vec2::new(-r * 0.18, -r * 0.22), &body, col(light, 1.0), col(cdeep, 1.0));
        // a deeper, slowly turning petal inside, like a fold of the same colour
        let inner = shape(0.55, 0.0);
        let inner: Vec<Pos2> = inner.iter().map(|q| {
            let v = *q - c;
            let a = 0.6 + spin * 0.5;
            c + Vec2::new(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos()) + Vec2::new(r * 0.06, r * 0.05)
        }).collect();
        fan(&p, c + Vec2::new(r * 0.05, r * 0.05), &inner, col(cdeep, if off { 0.35 } else { 0.55 }), col(mix(cdeep, ctop, 0.4), 0.15));
        // the heart: your own mouse pointer (Vision Cursor Black), drawn in the middle. It grows a
        // little with your voice and nods while she works.
        let tex = self.pointer_tex.get_or_insert_with(|| {
            let img = image::load_from_memory(include_bytes!("../assets/pointer.png")).expect("pointer").into_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            ui.ctx().load_texture("zahra-pointer", ci, egui::TextureOptions::LINEAR)
        });
        let busy_now = !off && matches!(shown, State::Starting | State::Working | State::Review);
        let ph = r * 0.72 * (1.0 + voice * 0.18 + speak * 0.05 * (now * 3.2).sin().abs());
        let pw = ph * 58.0 / 75.0;
        let nod = if busy_now { (now * 3.0).sin() * 0.12 } else { 0.0 };
        let mut m = egui::Mesh::with_texture(tex.id());
        let tint = Color32::from_white_alpha(if off { 150 } else { 255 });
        let corners = [(-0.5f32, -0.5f32, 0.0, 0.0), (0.5, -0.5, 1.0, 0.0), (0.5, 0.5, 1.0, 1.0), (-0.5, 0.5, 0.0, 1.0)];
        let (sn, cs) = nod.sin_cos();
        for (x, y, u, v) in corners {
            let (px, py) = (x * pw, y * ph);
            let q = c + Vec2::new(px * cs - py * sn, px * sn + py * cs) + Vec2::new(r * 0.04, 0.0);
            m.vertices.push(egui::epaint::Vertex { pos: q, uv: Pos2::new(u, v), color: tint });
        }
        m.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        // a soft shadow under it
        p.circle_filled(c + Vec2::new(r * 0.03, r * 0.06), ph * 0.36, Color32::from_black_alpha(if off { 25 } else { 45 }));
        p.add(egui::Shape::mesh(m));
        // working: light runs around the petals
        if live > 0.05 && !off && matches!(shown, State::Starting | State::Working | State::Review) {
            let head = ((spin * 0.45).fract() * 120.0) as usize;
            for t in 0..26 {
                let f = 1.0 - t as f32 / 26.0;
                p.circle_filled(c + (body[(head + 120 - t) % 120] - c) * 0.94, 1.5 * f + 0.3, col(mix(ctop, [255.0, 255.0, 255.0], 0.6), live * f * 0.55));
            }
        }
        // a soft sheen, top left
        p.add(egui::Shape::ellipse_filled(c + Vec2::new(-r * 0.36, -r * 0.42), Vec2::new(r * 0.30, r * 0.16), Color32::from_white_alpha(if off { 30 } else { 55 })));
        // the window is cut to plain rectangles: the drawing itself stays smooth
        self.outline.clear();
        let _ = (slosh, busy);

        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.dragging = true;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if resp.clicked() {
            self.toggle();
        }
        if resp.secondary_clicked() {
            self.menu = !self.menu;
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Zahra: click starts or stops, right-click for options"));
        self.orb_hover = resp.hovered();
        if false {
        }
        rect
    }

    /// Zahra's permission card: the app's dark style, the question, "Don't allow" and "Allow", and
    /// your pointer gliding between the two buttons with a soft trail (it goes to the one you hover).
    /// Returns the answer once a button is clicked.
    fn ask_card(&mut self, ui: &mut egui::Ui, card: egui::Rect, title: &str, body: &str, from: Pos2, since: Instant) -> Option<bool> {
        self.ask_card_as(ui, card, title, body, from, since, None)
    }

    /// `forced`: the answer was spoken; her pointer goes to that button and presses it (`secs` since).
    #[allow(clippy::too_many_arguments)]
    fn ask_card_as(&mut self, ui: &mut egui::Ui, card: egui::Rect, title: &str, body: &str, from: Pos2, since: Instant, forced: Option<(bool, f32)>) -> Option<bool> {
        let t = self.t0.elapsed().as_secs_f32();
        let p = ui.painter().clone();
        // card
        let appear = ((t - 0.0).min(1.0)).clamp(0.0, 1.0);
        p.rect_filled(card.translate(Vec2::new(0.0, 4.0)), CornerRadius::same(16), Color32::from_black_alpha(110));
        p.rect_filled(card, CornerRadius::same(16), Color32::from_rgb(0x14, 0x12, 0x26));
        // a slow light running along the border, like the app's edges
        let edge = Color32::from_rgb(0xFF, 0xB8, 0x6A);
        p.rect_stroke(card, CornerRadius::same(16), Stroke::new(1.0, Color32::from_white_alpha(38)), egui::StrokeKind::Inside);
        {
            let per = 2.0 * (card.width() + card.height());
            let head = (t * 160.0) % per;
            let at = |d: f32| -> Pos2 {
                let d = d.rem_euclid(per);
                let (w, h) = (card.width(), card.height());
                if d < w { Pos2::new(card.left() + d, card.top()) }
                else if d < w + h { Pos2::new(card.right(), card.top() + d - w) }
                else if d < 2.0 * w + h { Pos2::new(card.right() - (d - w - h), card.bottom()) }
                else { Pos2::new(card.left(), card.bottom() - (d - 2.0 * w - h)) }
            };
            for k in 0..28 {
                let f = 1.0 - k as f32 / 28.0;
                p.circle_filled(at(head - k as f32 * 4.0), 1.4 * f + 0.4, edge.gamma_multiply(0.55 * f * appear));
            }
        }
        // title with a small amber shield dot
        let pad = 16.0;
        p.circle_filled(Pos2::new(card.left() + pad + 5.0, card.top() + pad + 9.0), 5.0, edge);
        p.circle_filled(Pos2::new(card.left() + pad + 5.0, card.top() + pad + 9.0), 9.0, edge.gamma_multiply(0.18));
        p.text(Pos2::new(card.left() + pad + 18.0, card.top() + pad + 9.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(15.5), Color32::WHITE);
        // the question
        let inner = egui::Rect::from_min_max(Pos2::new(card.left() + pad, card.top() + pad + 26.0), Pos2::new(card.right() - pad, card.bottom() - 54.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            for line in body.lines() {
                label_any(ui, line, 12.8, Color32::from_rgb(0xC9, 0xCC, 0xDA));
            }
        });
        // buttons
        let bh = 34.0;
        let no_r = egui::Rect::from_min_size(Pos2::new(card.left() + pad, card.bottom() - pad - bh), Vec2::new(138.0, bh));
        let yes_r = egui::Rect::from_min_size(Pos2::new(card.right() - pad - 138.0, card.bottom() - pad - bh), Vec2::new(138.0, bh));
        // click_and_drag: a press and release on the button counts even if the mouse moved a little
        let no = ui.interact(no_r, ui.id().with("ask-no"), egui::Sense::click_and_drag());
        let yes = ui.interact(yes_r, ui.id().with("ask-yes"), egui::Sense::click_and_drag());
        // a spoken answer: the chosen button is pressed once her pointer reaches it
        let spoken_press = |want: bool| matches!(forced, Some((y, secs)) if y == want && (0.45..0.75).contains(&secs));
        let press_no = if no.is_pointer_button_down_on() || spoken_press(false) { 0.94 } else { 1.0 };
        let press_yes = if yes.is_pointer_button_down_on() || spoken_press(true) { 0.94 } else { 1.0 };
        let lit_no = no.hovered() || matches!(forced, Some((false, _)));
        let lit_yes = yes.hovered() || matches!(forced, Some((true, _)));
        // Don't allow: the safe default, outlined
        let nr = egui::Rect::from_center_size(no_r.center(), no_r.size() * press_no);
        p.rect_filled(nr, CornerRadius::same(17), if lit_no { Color32::from_rgb(0x2C, 0x2A, 0x44) } else { Color32::from_rgb(0x20, 0x1E, 0x34) });
        p.rect_stroke(nr, CornerRadius::same(17), Stroke::new(1.2, Color32::from_white_alpha(if lit_no { 120 } else { 60 })), egui::StrokeKind::Inside);
        p.text(nr.center(), egui::Align2::CENTER_CENTER, &self.card_labels.0, egui::FontId::proportional(14.0), Color32::WHITE);
        // Allow: warm, filled
        let yr = egui::Rect::from_center_size(yes_r.center(), yes_r.size() * press_yes);
        let warm = if lit_yes { Color32::from_rgb(0xFF, 0xC2, 0x7E) } else { Color32::from_rgb(0xF5, 0xA8, 0x5C) };
        if lit_yes {
            p.rect_filled(yr.expand(4.0), CornerRadius::same(21), warm.gamma_multiply(0.18));
        }
        // the press: a ripple spreading from the chosen button
        if let Some((y, secs)) = forced
            && secs > 0.45
        {
            let k = ((secs - 0.45) / 0.5).clamp(0.0, 1.0);
            let r = if y { yr } else { nr };
            p.rect_stroke(r.expand(2.0 + 14.0 * k), CornerRadius::same((17.0 + 14.0 * k) as u8), Stroke::new(2.0, (if y { warm } else { Color32::WHITE }).gamma_multiply(0.7 * (1.0 - k))), egui::StrokeKind::Outside);
        }
        p.rect_filled(yr, CornerRadius::same(17), warm);
        p.text(yr.center(), egui::Align2::CENTER_CENTER, &self.card_labels.1, egui::FontId::proportional(14.0), Color32::from_rgb(0x2A, 0x16, 0x06));
        // your pointer: glides from the orb to the buttons, back and forth, with a trail
        let target = if let Some((y, _)) = forced {
            if y { yes_r.center() } else { no_r.center() }
        } else if yes.hovered() {
            yes_r.center()
        } else if no.hovered() {
            no_r.center()
        } else if (t / 1.4) as i32 % 2 == 0 {
            no_r.center()
        } else {
            yes_r.center()
        } + Vec2::new(-6.0, 2.0);
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        let at = self.ask_ptr.unwrap_or(from);
        let next = at + (target - at) * (1.0 - (-dt * 7.0).exp());
        self.ask_ptr = Some(next);
        if let Some(tex) = &self.pointer_tex {
            let h = 24.0;
            let w = h * 58.0 / 75.0;
            glow_trail(&p, &mut self.ask_trail, next + Vec2::new(1.0, 1.0), 0.32, 1.2);
            // a small bob, like a finger hovering over the choice
            let bob = (t * 5.0).sin() * 1.5;
            let r = egui::Rect::from_min_size(next + Vec2::new(0.0, bob), Vec2::new(w, h));
            p.image(tex.id(), r, egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        // a card that just appeared ignores clicks for a moment: a click meant for the card before
        // it (or a double click) must not answer this one
        if forced.is_some() || since.elapsed() < Duration::from_millis(600) {
            return None;
        }
        if yes.clicked() || (yes.drag_stopped() && yes.hovered()) {
            return Some(true);
        }
        if no.clicked() || (no.drag_stopped() && no.hovered()) {
            return Some(false);
        }
        None
    }

    /// The orb's top-left corner inside the fixed window.
    fn orb_offset(&self) -> Vec2 {
        Vec2::new(if self.corner.0 { self.win.x - 94.0 - SIDE } else { 6.0 + SIDE }, if self.corner.1 { self.win.y - 94.0 } else { 6.0 })
    }

    /// A box of `size` next to the orb, toward the open side of the screen.
    fn beside(&self, orb: egui::Rect, size: Vec2) -> egui::Rect {
        let x = if self.corner.0 { orb.right() - size.x } else { orb.left() };
        let y = if self.corner.1 { orb.top() - 8.0 - size.y } else { orb.bottom() + 8.0 };
        egui::Rect::from_min_size(Pos2::new(x.max(0.0), y.max(0.0)), size)
    }

    /// Near the right or bottom edge of the screen, move the orb to that side of its window (the
    /// orb itself stays put on screen) so its menu and label open toward the free space.
    fn pick_corner(&mut self, ctx: &egui::Context) {
        if self.dragging {
            if ctx.input(|i| !i.pointer.any_down()) {
                self.dragging = false;
                self.save_place();
            }
            return;
        }
        let Some(win) = ctx.input(|i| i.viewport().outer_rect) else { return };
        // Wait until the last move has landed: deciding from a stale position made the window drift off screen.
        if let Some((target, at)) = self.pending {
            if (win.min - target).length() > 1.5 && at.elapsed() < Duration::from_millis(600) {
                return;
            }
            self.pending = None;
        }
        let ppp = ctx.pixels_per_point();
        let o = win.min + self.orb_offset();
        let Some(work) = work_area(o + Vec2::splat(44.0), ppp) else { return };
        // The orb itself always stays fully on screen.
        let at = Pos2::new(o.x.clamp(work.left(), work.right() - 88.0), o.y.clamp(work.top(), work.bottom() - 88.0));
        // Open toward the side with more room, only when the near side is too small. This depends on
        // where the orb is, not on the current side, so it cannot flip back and forth.
        let room = self.menu_size.max(Vec2::new(312.0, 300.0));
        let (below, above) = (work.bottom() - (at.y + 96.0), at.y - 8.0 - work.top());
        let (right, left) = (work.right() - at.x, at.x + 88.0 - work.left());
        let want = (right < room.x && left > right, below < room.y && above > below);
        if want != self.corner || (at - o).length() > 0.5 {
            self.corner = want;
            let min = at - self.orb_offset();
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(min));
            self.pos = Some(min);
            self.pending = Some((min, Instant::now()));
        }
    }

    /// One word for what DeskDive is doing, with its colour.
    fn status_word(&self) -> (Color32, &'static str) {
        if !(self.on.load(Ordering::SeqCst) || self.claude_running) {
            return (Color32::from_rgb(0x9A, 0xA3, 0xB8), "Stopped");
        }
        match self.state {
            State::Starting | State::Working | State::Review => (Color32::from_rgb(0xFF, 0xC8, 0x7A), "Working"),
            State::Problem => (Color32::from_rgb(0xFF, 0x8A, 0x8A), "Problem"),
            State::Paused => (Color32::from_rgb(0x9A, 0xA3, 0xB8), "Paused"),
            _ => (Color32::from_rgb(0x7D, 0xE3, 0xFF), "Running \u{00B7} listening"),
        }
    }

    /// What the small label says, or None when there is nothing going on.
    fn label_text(&self) -> Option<String> {
        let demo = std::env::var("STUDIO_ORB_DEMO").unwrap_or_default();
        if let Ok(t) = std::env::var("STUDIO_ORB_DEMO_LABEL") {
            return Some(if std::env::var("STUDIO_ORB_DEMO_AR").is_ok() { pill_arabic(&t) } else { t });
        }
        if demo == "off" {
            return None;
        }
        if self.paused {
            return Some("Paused".into());
        }
        let on = self.on.load(Ordering::SeqCst) || self.claude_running;
        if !on && !matches!(demo.as_str(), "hear" | "work") {
            return None;
        }
        Some(match (self.state, demo.as_str()) {
            (_, "work") | (State::Working | State::Starting | State::Review, _) => {
                if self.action.is_empty() { "Working".into() } else { self.action.clone() }
            }
            (State::Problem, _) => "Problem".into(),
            (State::Done, _) => "Done".into(),
            _ => "Listening".into(),
        })
        .map(|t| if self.arabic || std::env::var("STUDIO_ORB_DEMO_AR").is_ok() { pill_arabic(&t) } else { t })
    }

    fn pause(&mut self) {
        self.interrupt_claude();
        self.interrupted = None;
        self.paused = true;
        self.paint(State::Paused, "Paused. Press play or say what to do.", true);
    }

    fn resume(&mut self) {
        self.paused = false;
        self.on.store(true, Ordering::SeqCst);
        self.give("Continue what you were doing.".into());
    }

    /// A light, rounded caption with the current step and a round stop button.
    fn action_label(&mut self, ui: &mut egui::Ui, text: &str) -> egui::Rect {
        let font = egui::FontId::new(13.5, theme::bold());
        let h = 42.0;
        let can_pause = self.brain == "claude" && (self.claude_running || self.paused);
        // too long: keep the start, end with "…" (whole words; works the same for Arabic)
        let room = 346.0 - (14.0 + 8.0 + 22.0 + 6.0 + if can_pause { 26.0 } else { 0.0 }) - 6.0;
        let ink = Color32::from_rgb(0xF6, 0xF6, 0xFA);
        let arabic = crate::overlay::has_arabic(text);
        let mut shown = text.to_string();
        let mut galley = ui.painter().layout_no_wrap(shown.clone(), font.clone(), ink);
        let mut img = if arabic { shaped_b(ui.ctx(), &shown, 15.0, ink, f32::MAX, true) } else { None };
        let width = |g: &std::sync::Arc<egui::Galley>, im: &Option<(egui::TextureHandle, Vec2)>| im.as_ref().map(|i| i.1.x).unwrap_or(g.size().x);
        while width(&galley, &img) > room && shown.contains(' ') {
            shown = shown.trim_end_matches('\u{2026}').rsplit_once(' ').map(|(a, _)| a.trim_end_matches(['،', ',']).to_string()).unwrap_or_default() + "\u{2026}";
            galley = ui.painter().layout_no_wrap(shown.clone(), font.clone(), ink);
            if arabic {
                img = shaped_b(ui.ctx(), &shown, 15.0, ink, f32::MAX, true);
            }
        }
        let text_w = width(&galley, &img);
        let w = (text_w + 14.0 + 8.0 + 22.0 + 6.0 + if can_pause { 26.0 } else { 0.0 }).min(346.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
        let p = ui.painter();
        // Aurora rim, air pillow and soft puff: a dark body blown full of air, a glossy top,
        // a stitched seam just inside the edge, and a purple-cyan-pink rim with a soft glow
        let aurora = |f: f32| -> Color32 {
            let stops = [(0.0, [0x8B, 0x5C, 0xF6]), (0.5, [0x22, 0xD3, 0xEE]), (1.0, [0xF4, 0x72, 0xB6])];
            let f = f.clamp(0.0, 1.0);
            let (a, b) = if f < 0.5 { (stops[0], stops[1]) } else { (stops[1], stops[2]) };
            let k = (f - a.0) / (b.0 - a.0);
            let l = |i: usize| (a.1[i] as f32 + (b.1[i] as f32 - a.1[i] as f32) * k) as u8;
            Color32::from_rgb(l(0), l(1), l(2))
        };
        // glow and drop shadow
        for (grow, a) in [(8.0f32, 14u8), (5.0, 26), (2.5, 44)] {
            p.rect_filled(rect.expand(grow), CornerRadius::same((h / 2.0 + grow) as u8), Color32::from_rgba_unmultiplied(0x8B, 0x5C, 0xF6, a));
        }
        p.rect_filled(rect.translate(Vec2::new(0.0, 5.0)), CornerRadius::same(20), Color32::from_black_alpha(110));
        // the rim: a capsule of aurora colour, the body inset inside it
        capsule_h(p, rect, &aurora);
        let body = rect.shrink(2.0);
        capsule(p, body, Color32::from_rgb(0x3B, 0x2A, 0x63), Color32::from_rgb(0x08, 0x06, 0x10));
        // puff: lighter in the middle, darker toward the ends
        capsule(p, egui::Rect::from_min_max(Pos2::new(body.left() + body.width() * 0.18, body.top() + 2.0), Pos2::new(body.right() - body.width() * 0.18, body.bottom() - 3.0)), Color32::from_rgba_premultiplied(0x2A, 0x20, 0x4A, 70), Color32::from_rgba_premultiplied(0, 0, 0, 0));
        // shade underneath, like air pushing the bottom out
        capsule(p, egui::Rect::from_min_max(Pos2::new(body.left() + 4.0, body.center().y), Pos2::new(body.right() - 4.0, body.bottom() - 1.0)), Color32::from_rgba_premultiplied(0, 0, 0, 0), Color32::from_rgba_premultiplied(0, 0, 0, 120));
        // the glossy top
        let gloss = egui::Rect::from_min_max(Pos2::new(body.left() + 12.0, body.top() + 2.0), Pos2::new(body.right() - 12.0, body.top() + body.height() * 0.46));
        capsule(p, gloss, Color32::from_white_alpha(95), Color32::from_white_alpha(0));
        // the stitched seam of an air pillow
        seam(p, body.shrink(4.5), Color32::from_white_alpha(60));
        let clip = egui::Rect::from_min_max(rect.min, Pos2::new(rect.right() - if can_pause { 58.0 } else { 32.0 }, rect.bottom()));
        // pause / resume
        if can_pause {
            let pc = Pos2::new(rect.right() - 43.0, rect.center().y);
            let pr = egui::Rect::from_center_size(pc, Vec2::splat(22.0));
            let presp = ui.interact(pr, ui.id().with("orb-pause"), egui::Sense::click());
            let p = ui.painter();
            p.circle_filled(pc, if presp.hovered() { 11.5 } else { 10.5 }, Color32::from_white_alpha(if presp.hovered() { 60 } else { 34 }));
            let ink = Color32::from_rgb(0xF6, 0xF6, 0xFA);
            if self.paused {
                p.add(egui::Shape::convex_polygon(vec![pc + Vec2::new(-2.5, -4.5), pc + Vec2::new(4.5, 0.0), pc + Vec2::new(-2.5, 4.5)], ink, Stroke::NONE));
            } else {
                p.rect_filled(egui::Rect::from_center_size(pc - Vec2::new(2.2, 0.0), Vec2::new(2.4, 9.0)), CornerRadius::same(1), ink);
                p.rect_filled(egui::Rect::from_center_size(pc + Vec2::new(2.2, 0.0), Vec2::new(2.4, 9.0)), CornerRadius::same(1), ink);
            }
            let tip = if self.paused { "Resume" } else { "Pause" };
            let clicked = presp.on_hover_text(tip).clicked();
            if clicked {
                if self.paused { self.resume() } else { self.pause() }
            }
        }
        let p = ui.painter();
        // Arabic reads from the right: keep its start in view when it does not fit
        let mut span: Option<(f32, f32)> = None; // where reading starts and ends
        if let Some((tex, sz)) = &img {
            // shaped Arabic: right-aligned next to the buttons
            let x = (clip.right() - 6.0 - sz.x).max(rect.left() + 12.0);
            // centre the ink of the letters, not the image (it has room for marks above and below)
            let (t, b) = ink_rows(ui.ctx(), &shown, 15.0, ink, true);
            let r = egui::Rect::from_min_size(Pos2::new(x, rect.center().y - sz.y * (t + b) / 2.0), *sz);
            let uv = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let pc = p.with_clip_rect(clip);
            // shadow, then a dark outline all round, then the white letters
            pc.image(tex.id(), r.translate(Vec2::new(0.0, 2.0)), uv, Color32::from_black_alpha(150));
            for d in OUTLINE {
                pc.image(tex.id(), r.translate(d), uv, Color32::from_rgb(8, 6, 14));
            }
            pc.image(tex.id(), r, uv, Color32::WHITE);
            span = Some((r.right(), r.left().max(clip.left() + 8.0)));
        } else {
            // centre the capitals (from the top of "H" to the baseline), not the line box
            let cap = ui.painter().layout_no_wrap("H".into(), font.clone(), ink).mesh_bounds;
            let at = Pos2::new(rect.left() + 18.0, rect.center().y - cap.center().y);
            let pc = p.with_clip_rect(clip);
            pc.galley_with_override_text_color(at + Vec2::new(0.0, 2.0), galley.clone(), Color32::from_black_alpha(150));
            for d in OUTLINE {
                pc.galley_with_override_text_color(at + d, galley.clone(), Color32::from_rgb(8, 6, 14));
            }
            let end = (at.x + galley.size().x).min(clip.right() - 4.0);
            pc.galley(at, galley, ink);
            span = Some((at.x, end));
        }
        // your pointer reads along the words as they appear (right to left for Arabic), with a trail
        if self.read.0 != shown {
            self.read = (shown.clone(), Instant::now());
        }
        if let (Some((from, to)), Some(tex)) = (span, self.pointer_tex.clone()) {
            let n = shown.chars().count().max(1) as f32;
            let el = self.read.1.elapsed().as_secs_f32();
            let dur = (n / 26.0).clamp(0.6, 3.5);
            let k = (el / dur).clamp(0.0, 1.0);
            let k = 1.0 - (1.0 - k).powi(2);
            let fade = if el < dur + 0.5 { 1.0 } else { (1.0 - (el - dur - 0.5) / 0.4).max(0.0) };
            if fade > 0.0 {
                let y = rect.bottom() - 7.0;
                let x = from + (to - from) * k;
                let ph = 13.0;
                // the fine glowing line following the pointer (from its tip)
                glow_trail(p, &mut self.read_trail, Pos2::new(x, y - 2.0), 0.32, 1.0);
                let pr = egui::Rect::from_min_size(Pos2::new(x - 1.0, y - 3.0 + (el * 9.0).sin() * 1.2), Vec2::new(ph * 58.0 / 75.0, ph));
                p.image(tex.id(), pr, egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_white_alpha((255.0 * fade) as u8));
                ui.ctx().request_repaint();
            }
        }
        // the stop button
        let bc = Pos2::new(rect.right() - 19.0, rect.center().y);
        let br = egui::Rect::from_center_size(bc, Vec2::splat(22.0));
        let resp = ui.interact(br, ui.id().with("orb-stop"), egui::Sense::click());
        let hot = resp.hovered();
        p.circle_filled(bc, if hot { 12.0 } else { 11.0 }, Color32::from_rgb(0xF6, 0xF6, 0xFA));
        p.rect_filled(egui::Rect::from_center_size(bc, Vec2::splat(7.5)), CornerRadius::same(2), Color32::from_rgb(0x17, 0x15, 0x24));
        resp.clone().on_hover_text("Stop");
        if resp.clicked() {
            // working: stop the task and keep listening; only listening: turn the orb off
            if self.paused || self.claude_running || matches!(self.state, State::Working | State::Starting | State::Review) {
                self.paused = false;
                self.stop_heard("stop".into());
            } else if self.on.load(Ordering::SeqCst) {
                self.toggle();
            }
        }
        rect
    }

    #[allow(dead_code)]
    fn status_pill(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        let on = self.on.load(Ordering::SeqCst) || self.claude_running;
        let (dot, head) = if on { (Color32::from_rgb(0x7D, 0xE3, 0xFF), if self.caption.is_empty() { "Listening\u{2026}".to_string() } else { short(&self.caption, 60) }) } else { (Color32::from_rgb(0x9A, 0xA3, 0xB8), "Stopped".to_string()) };
        let auto = if self.auto && !self.following.is_empty() { format!(" \u{00B7} auto: {}", self.following) } else { String::new() };
        let hint = if on { "click to stop \u{00B7} right-click for options" } else { "click to start \u{00B7} right-click for options" };
        egui::Frame::new()
            .fill(Color32::from_rgb(0x12, 0x10, 0x24))
            .stroke(Stroke::new(1.0, Color32::from_white_alpha(40)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin { left: 12, right: 12, top: 7, bottom: 8 })
            .show(ui, |ui| {
                ui.set_max_width(300.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, dot);
                    label_any(ui, &head, 13.5, Color32::WHITE);
                });
                ui.label(RichText::new(format!("{}{auto}", self.brain_name())).size(11.5).color(theme::muted()));
                ui.label(RichText::new(hint).size(11.0).color(theme::muted()));
            })
            .response
            .rect
    }

    fn menu_ui(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        self.follow_theme();
        let pal = theme::pal();
        let glass = egui::Frame::new()
            .fill(Color32::from_rgb((pal.panel.r() as f32 * 0.8) as u8, (pal.panel.g() as f32 * 0.8) as u8, (pal.panel.b() as f32 * 0.8) as u8))
            .stroke(Stroke::new(1.0, pal.accent.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin { left: 12, right: 12, top: 12, bottom: 10 })
            .shadow(if self.menu_tray { egui::epaint::Shadow::NONE } else { egui::epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(150) } });
        glass
            .show(ui, |ui| {
                let tray = self.menu_tray;
                ui.set_width(if tray { 290.0 } else { 316.0 });
                menu_style(ui, &pal);
                if tray {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Zahra").size(15.0).color(Color32::WHITE).family(theme::bold()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::icon_button(ui, ic::CLOSE, "Close this menu").clicked() {
                                self.tray_menu_done = true;
                            }
                        });
                    });
                    soft_line(ui);
                }
                if !tray {
                let (dot, word) = self.status_word();
                // header: a soft glow behind the title, status dot, the brain in a chip
                let head = ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 7.0, dot.gamma_multiply(0.25));
                    ui.painter().circle_filled(r.center(), 4.0, dot);
                    ui.label(RichText::new("Zahra").size(16.0).color(Color32::WHITE).family(theme::bold()));
                    ui.label(RichText::new(word).size(12.5).color(pal.accent));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::Frame::new().fill(Color32::from_white_alpha(14)).corner_radius(CornerRadius::same(9)).inner_margin(Margin { left: 8, right: 8, top: 2, bottom: 3 }).show(ui, |ui| {
                            ui.label(RichText::new(self.brain_name()).size(11.5).color(theme::muted()));
                        });
                    });
                });
                let hr = head.response.rect;
                ui.painter().line_segment([Pos2::new(hr.left(), hr.bottom() + 5.0), Pos2::new(hr.right(), hr.bottom() + 5.0)], Stroke::new(1.0, pal.accent.gamma_multiply(0.25)));
                ui.add_space(6.0);
                label_any(ui, &self.caption.clone(), 12.5, theme::muted());
                // Arabic is shown joined and right to left while you type it
                let id = egui::Id::new("zahra-command");
                let mut layouter = crate::rtl::layouter(id, egui::FontId::proportional(14.5));
                let edit = egui::TextEdit::singleline(&mut self.command)
                    .id(id)
                    .hint_text("Type a command for Zahra\u{2026}")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 6))
                    .layouter(&mut layouter);
                let r = crate::rtl::show_edit(ui, edit, id).response;
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.command.trim().is_empty() {
                    let t = std::mem::take(&mut self.command).trim().to_string();
                    self.menu = false;
                    self.tray_menu_done = true;
                    self.give(t);
                }
                }
                // The list scrolls inside the room it has; Close stays visible below it.
                // a menu that was closed last frame opens at the top of its list
                let pass = ui.ctx().cumulative_pass_nr();
                let key = egui::Id::new("menu-last-pass");
                let last = ui.ctx().data_mut(|d| {
                    let l = d.get_temp::<u64>(key).unwrap_or(0);
                    d.insert_temp(key, pass);
                    l
                });
                let mut list = egui::ScrollArea::vertical().max_height(self.menu_max).auto_shrink([false, true]);
                if last == 0 || pass > last + 2 {
                    list = list.vertical_scroll_offset(0.0);
                }
                list.show(ui, |ui| {
                    soft_line(ui);
                    let on = self.on.load(Ordering::SeqCst);
                    if matches!(self.state, State::Paused) && ui.button("Resume Zahra").clicked() {
                        self.menu = false;
                        self.tray_menu_done = true;
                        self.give("/resume".into());
                    }
                    if ui.button(if on { "Stop Zahra" } else { "Start Zahra" }).clicked() {
                        self.menu = false;
                        self.tray_menu_done = true;
                        self.toggle();
                    }
                    if std::env::var_os("ZAHRA_STUDIO_PID").is_none() && self.link != "ask" {
                        let (label, to) = if self.link == "own" { ("Connect to Code Studio instead", "studio") } else { ("Run on her own instead", "own") };
                        if ui.button(label).on_hover_text(if self.link == "own" { "Now: her own engine. Restart her on Code Studio's engine." } else { "Now: Code Studio's engine. Restart her with her own engine." }).clicked() {
                            self.menu = false;
                            self.tray_menu_done = true;
                            let file = link_file(&self.root);
                            if file.is_file() {
                                let _ = std::fs::write(&file, to);
                            }
                            // closing runs her own exit (stops her helpers)
                            if relaunch(to) {
                                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    }
                    soft_line(ui);
                    let follow = if self.following.is_empty() { "Auto: follow the app I'm using".to_string() } else { format!("Auto: follow the app I'm using (now {})", self.following) };
                    if switch(ui, &mut self.auto, &follow).changed() {
                        self.looked = Instant::now() - Duration::from_secs(5);
                        self.save_place();
                    }
                    if drop_row(ui, "brain", "Brain", &self.brain_name()) {
                        // on her own (no Studio): Claude, and any model connected in her own FCC
                        let alone = self.route["standalone"].as_bool() == Some(true);
                        if !alone && ui.selectable_label(self.brain == "local", "Local Qwen (this PC)").clicked() {
                            self.auto = false;
                            self.set_brain("local", None);
                            close_drops(ui);
                        }
                        let no_fcc = alone && self.route["fcc"].as_bool() == Some(false);
                        let mut rows: Vec<(&str, &str, &str, &str)> = if alone {
                            vec![
                                ("local", "Local models (this PC)", "local_models", "No local model on this PC"),
                                ("claude", "Claude (your sign-in)", "claude_models", "Claude Code is not set up"),
                                ("cloud", "Your models (through FCC)", "cloud_models", if no_fcc { "Not installed: run the installer, tick Model providers" } else { "None connected yet" }),
                            ]
                        } else {
                            vec![
                                ("claude", "Claude (your sign-in)", "claude_models", "Claude Code is not set up"),
                                ("chatgpt", "ChatGPT (your sign-in)", "chatgpt_models", "Not signed in: Accounts in Code Studio"),
                                ("cloud", "Cloud through FCC", "cloud_models", "None connected yet"),
                            ]
                        };
                        // the group in use first, so its models show without scrolling
                        if let Some(i) = rows.iter().position(|r| r.0 == self.brain) {
                            let r = rows.remove(i);
                            rows.insert(0, r);
                        }
                        for (b, title, key, empty) in rows {
                            let models = self.route[key].as_array().cloned().unwrap_or_default();
                            ui.label(RichText::new(title).size(11.5).color(theme::muted()).strong());
                            if models.is_empty() {
                                ui.add_enabled(false, egui::Button::new(empty));
                            }
                            for m in &models {
                                let id = m["id"].as_str().unwrap_or_default().to_string();
                                let label = m["label"].as_str().unwrap_or(&id).to_string();
                                let sel = self.brain == b && (self.pick() == id || (self.pick().is_empty() && self.route["id"].as_str() == Some(id.as_str())));
                                if ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| ui.add(egui::Button::selectable(sel, format!("   {label}")).min_size(Vec2::new(0.0, 26.0)))).inner.clicked() {
                                    self.auto = false;
                                    self.set_brain(b, Some(id));
                                    close_drops(ui);
                                }
                            }
                            if b == "cloud" && alone && !no_fcc && ui.button("Add a model provider\u{2026}").on_hover_text("OpenAI, Gemini, OpenRouter, Ollama, LM Studio, any OpenAI-compatible server\u{2026}").clicked() {
                                self.open_providers();
                            }
                            if b == "cloud" && !alone && ui.button("Connect a provider (Qwen, Anthropic key\u{2026})").clicked() {
                                let _ = Command::new("explorer").arg("http://127.0.0.1:8082/admin").spawn();
                            }
                        }
                        if ui.button("Refresh the model lists").clicked() {
                            self.refresh();
                        }
                    }
                    // the local model's memory and speed (its presets: context size, reply length, speed)
                    if self.brain == "local" {
                        let cur = self.route["id"].as_str().unwrap_or_default().to_string();
                        let presets = self.route["local_models"].as_array().and_then(|a| a.iter().find(|m| m["id"].as_str() == Some(cur.as_str()))).and_then(|m| m["presets"].as_array().cloned()).unwrap_or_default();
                        if !presets.is_empty() {
                            let now = self.route["preset"].as_str().unwrap_or_default().to_string();
                            let name = presets.iter().find(|p| p["id"].as_str() == Some(now.as_str())).and_then(|p| p["label"].as_str()).unwrap_or(&now).to_string();
                            if drop_row(ui, "memory", "Memory & speed", &name) {
                                for p in &presets {
                                    let id = p["id"].as_str().unwrap_or_default().to_string();
                                    let r = ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| ui.add(egui::Button::selectable(id == now, format!("   {}", p["label"].as_str().unwrap_or(&id))).min_size(Vec2::new(0.0, 26.0)))).inner;
                                    let r = if let Some(d) = p["detail"].as_str().filter(|d| !d.is_empty()) { r.on_hover_text(d) } else { r };
                                    if r.clicked() {
                                        self.picks.insert("local_preset".into(), id.into());
                                        self.set_brain("local", None);
                                        close_drops(ui);
                                    }
                                }
                            }
                        }
                    }
                    soft_line(ui);
                    let mut mic = self.voice_input;
                    if switch(ui, &mut mic, "Listen with the microphone").changed() {
                        self.set_mic(mic);
                    }
                    if let Some(v) = choice(ui, "speak", "Answer with", self.speak, &[(false, "Text on the desktop", ""), (true, "Voice", "")]) {
                        self.set_speak(v);
                    }
                    if self.speak || self.ask_by != "screen" {
                        let modern = crate::voice::MODERN.load(Ordering::SeqCst);
                        if let Some(v) = choice(ui, "talkvoice", "Talking voice", modern, &[
                            (true, "Microsoft voices", "Clearer and more natural, with Egyptian Arabic (Hoda) and Arabic (Naayf)"),
                            (false, "Windows basic", "The classic Windows voices: on many PCs English only"),
                        ]) {
                            crate::voice::MODERN.store(v, Ordering::SeqCst);
                            self.save_place();
                            self.voice.say(if self.arabic { "ده صوتي دلوقتي." } else { "This is how I sound now." });
                        }
                    }
                    if let Some(v) = choice(ui, "thinking", "Thinking", self.think, &[
                        (0, "Off", "Acts right away: quickest"),
                        (1, "Low", "A little thinking before each step: fast"),
                        (2, "Medium", "More thinking: steadier on longer tasks"),
                        (3, "High", "Thinks most before each step: slowest, fewest mistakes"),
                    ]) {
                        self.think = v;
                        self.careful = v >= 2;
                        self.save_place();
                    }
                    if switch(ui, &mut self.wake, "Wake on \u{201C}Zahra, come to me\u{201D}").changed() {
                        if !self.wake && !self.on.load(Ordering::SeqCst) {
                            self.ear = None;
                        }
                        self.wake_tried = false;
                        self.save_place();
                    }
                    ui.add_space(-4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new("The mic stays on while she\u{2019}s off; speech stays on this PC").size(11.0).color(theme::muted()));
                    });
                    {
                        // which languages she hears: fewer = quicker and fewer mix-ups; one = quickest
                        let now = crate::voice::languages();
                        let any = now == "auto";
                        let mut picked: Vec<String> = if any { Vec::new() } else { now.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect() };
                        let names: Vec<&str> = LANGUAGES.iter().filter(|(c, _)| picked.iter().any(|p| p == c)).map(|(_, n)| *n).collect();
                        let title = if any { "Languages: any".to_string() } else { format!("Languages: {}", names.join(" + ")) };
                        let mut set: Option<String> = None;
                        let open = drop_row(ui, "langs", "Hears", &if any { "Any language".to_string() } else { names.join(" + ") });
                        let _ = &title;
                        if open {
                            if ui.checkbox(&mut any.clone(), "Any language (slower, may mix up languages)").clicked() {
                                set = Some(if any { "ar,en".into() } else { "auto".into() });
                            }
                            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                for (code, name) in LANGUAGES {
                                    let mut on = !any && picked.iter().any(|p| p == code);
                                    if ui.checkbox(&mut on, *name).clicked() {
                                        if on {
                                            picked.push(code.to_string());
                                        } else {
                                            picked.retain(|p| p != code);
                                        }
                                        set = Some(if picked.is_empty() { "auto".into() } else { picked.join(",") });
                                    }
                                }
                            });
                        }
                        if let Some(l) = set {
                            self.set_languages(l);
                        }
                    }
                    if let Some(v) = choice(ui, "named", "Reacts to", self.named_only, &[(false, "Everything I say", ""), (true, "Only when I say Zahra", "Talking with someone else is ignored; follow-ups within 15 s still count")]) {
                        self.named_only = v;
                        self.save_place();
                    }
                    let ask = self.ask_by.clone();
                    if let Some(v) = choice(ui, "askby", "Ask before risky steps", ask.as_str(), &[
                        ("screen", "On screen", "A card next to the bubble: click Allow or Don\u{2019}t allow"),
                        ("voice", "By voice", "She asks out loud; say \u{201C}yes\u{201D} or \u{201C}no\u{201D} (Arabic or English)"),
                        ("both", "Both", "The card and her voice; whichever you answer first"),
                    ]) {
                        self.ask_by = v.into();
                        self.save_place();
                    }
                    if ui.button("New conversation").on_hover_text("She forgets the earlier requests and starts fresh, whatever brain she uses").clicked() {
                        self.tray_menu_done = true;
                        self.new_conversation();
                    }
                });
                soft_line(ui);
                if let Some(r) = self.update.clone() {
                    if ui.button(format!("Update to version {}", r.version)).clicked() {
                        self.tray_menu_done = true;
                        self.menu = false;
                        self.start_update(r);
                    }
                } else if ui.button("Check for updates").clicked() {
                    self.check_update();
                }
                if let Some(h) = &self.mcp_host
                    && ui.button("Clear drawings from the desktop").clicked()
                {
                    h.clear_drawings();
                }
                ui.horizontal(|ui| {
                    if ui.button(if tray { "Quit Zahra" } else { "Close the bubble" }).clicked() {
                        self.ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("v{}", crate::update::current())).size(11.0).color(theme::muted()));
                    });
                });
            })
            .response
            .rect
    }

    /// The answer as text beside the orb: types out fast, then hides once there was time to read it.
    /// Opened on her own: run on Code Studio's engine (its models, chats and settings) or on her own engine.
    fn link_card(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        let pal = theme::pal();
        let mut pick: Option<&'static str> = None;
        let r = egui::Frame::new()
            .fill(Color32::from_rgb(0x12, 0x10, 0x24))
            .stroke(Stroke::new(1.0, pal.accent.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin { left: 14, right: 14, top: 12, bottom: 12 })
            .show(ui, |ui| {
                ui.set_width(350.0);
                menu_style(ui, &pal);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 7.0, pal.accent.gamma_multiply(0.25));
                    ui.painter().circle_filled(r.center(), 4.0, pal.accent);
                    ui.label(RichText::new("How should Zahra run?").size(15.5).color(Color32::WHITE).family(theme::bold()));
                });
                ui.add_space(6.0);
                let studio_up = std::net::TcpStream::connect_timeout(&"127.0.0.1:8765".parse().expect("addr"), Duration::from_millis(120)).is_ok();
                let choice = |ui: &mut egui::Ui, title: &str, about: &str| -> bool {
                    let resp = egui::Frame::new()
                        .fill(Color32::from_white_alpha(10))
                        .stroke(Stroke::new(1.0, Color32::from_white_alpha(28)))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(title).size(14.0).color(Color32::WHITE).family(theme::bold()));
                            ui.label(RichText::new(about).size(11.5).color(theme::muted()));
                        })
                        .response
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        ui.painter().rect_stroke(resp.rect, CornerRadius::same(12), Stroke::new(1.4, pal.accent), egui::StrokeKind::Inside);
                    }
                    resp.clicked()
                };
                let about = if studio_up {
                    "Code Studio is open: share its engine, local models, chats and settings."
                } else {
                    "Uses Code Studio's engine, local models and settings (started now; it stays while either app is open)."
                };
                if choice(ui, "Connect to Code Studio", about) {
                    pick = Some("studio");
                }
                ui.add_space(4.0);
                if choice(ui, "Run on her own", "Her own engine and port: opening or closing Code Studio never affects her.") {
                    pick = Some("own");
                }
                ui.add_space(4.0);
                ui.checkbox(&mut self.link_remember, RichText::new("Remember my choice (change it later in her menu)").size(11.5).color(theme::muted()));
            })
            .response
            .rect;
        if let Some(mode) = pick {
            let file = link_file(&self.root);
            if self.link_remember {
                let _ = std::fs::create_dir_all(file.parent().unwrap_or(&self.root));
                let _ = std::fs::write(&file, mode);
            }
            if mode == "studio" {
                self.link = "studio".into();
                self._net.start_engine(Some(self.root.clone()));
                self.paint(State::Idle, "Connected to Code Studio. Click the orb to start Zahra, or type a command below.", false);
                self.refresh();
            } else if relaunch("own") {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.paint(State::Problem, "Zahra could not restart on her own engine.", true);
            }
        }
        r
    }

    fn answer_card(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        let age = self.answer_at.elapsed().as_secs_f32();
        let total = self.answer.chars().count();
        let shown = ((age * 450.0) as usize).min(total);
        let text: String = self.answer.chars().take(shown).collect();
        let fade = (age * 6.0).min(1.0);
        let (top, _) = (self.glass.top, self.glass.deep);
        let accent = Color32::from_rgba_unmultiplied(top[0] as u8, top[1] as u8, top[2] as u8, (170.0 * fade) as u8);
        let r = egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(0x10, 0x0E, 0x22, (235.0 * fade) as u8))
            .stroke(Stroke::new(1.2, accent))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin { left: 16, right: 8, top: 12, bottom: 14 })
            .show(ui, |ui| {
                ui.set_width(440.0);
                ui.horizontal_top(|ui| {
                    egui::ScrollArea::vertical().max_height(340.0).max_width(400.0).stick_to_bottom(true).show(ui, |ui| {
                        let cursor = if shown < total { "\u{258D}" } else { "" };
                        ui.add(egui::Label::new(RichText::new(format!("{text}{cursor}")).size(15.0).color(Color32::from_rgb(0xF2, 0xF4, 0xFF))).wrap().selectable(true));
                    });
                    if theme::icon_button(ui, ic::CLOSE, "Hide the answer").clicked() {
                        self.show_answer = false;
                        self.voice.quiet();
                    }
                });
            });
        // Stay while the pointer is on it; otherwise hide after roughly reading time.
        if r.response.contains_pointer() {
            self.answer_at = Instant::now() - Duration::from_secs_f32(age.min(total as f32 / 450.0 + 0.1));
        } else if !self.voice.speaking() && age > 8.0 + total as f32 / 18.0 {
            self.show_answer = false;
        }
        if shown < total {
            ui.ctx().request_repaint();
        }
        r.response.rect
    }
}

/// The bubble's window handle, for shaping it.
pub fn frame_handle(frame: &eframe::Frame) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

impl Bubble {
    /// Cut the window to the orb circle and the rounded panels: everything else is neither drawn nor
    /// clickable, so the desktop shows (and works) around the bubble on any GPU swapchain.
    fn shape_window(&mut self, hwnd: Option<isize>, shapes: &[(egui::Rect, f32)], ppp: f32) {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::*;
        let Some(hwnd) = hwnd else { return };
        let pts: Vec<POINT> = self.outline.iter().map(|q| POINT { x: (q.x * ppp).round() as i32, y: (q.y * ppp).round() as i32 }).collect();
        let mut key: Vec<i32> = shapes.iter().flat_map(|(r, c)| [r.min.x, r.min.y, r.max.x, r.max.y, *c].map(|v| (v * ppp).round() as i32)).collect();
        key.extend(pts.iter().flat_map(|q| [q.x, q.y]));
        if key == self.shape_key {
            return;
        }
        self.shape_key = key;
        unsafe {
            let all = CreateRectRgn(0, 0, 0, 0);
            if pts.len() > 2 {
                let blob = CreatePolygonRgn(&pts, WINDING);
                CombineRgn(Some(all), Some(all), Some(blob), RGN_OR);
                let _ = DeleteObject(blob.into());
            }
            for (r, corner) in shapes {
                let (x0, y0, x1, y1) = ((r.min.x * ppp).floor() as i32, (r.min.y * ppp).floor() as i32, (r.max.x * ppp).ceil() as i32 + 1, (r.max.y * ppp).ceil() as i32 + 1);
                let part = if *corner < 0.0 {
                    CreateEllipticRgn(x0, y0, x1, y1)
                } else {
                    let d = (corner * 2.0 * ppp).round() as i32;
                    CreateRoundRectRgn(x0, y0, x1, y1, d, d)
                };
                CombineRgn(Some(all), Some(all), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
            }
            // The system owns the region after this call.
            SetWindowRgn(HWND(hwnd as *mut _), Some(all), true);
        }
    }
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgba_unmultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

impl eframe::App for Bubble {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        self.poll_ear();
        self.poll_barge();
        if let Some(at) = self.interrupted
            && at.elapsed() > Duration::from_secs(6)
            && self.on.load(Ordering::SeqCst)
        {
            // it was only noise: carry on
            self.interrupted = None;
            self.give("Continue what you were doing.".into());
        }
        if !self.queued.is_empty() && self.agent_running() {
            for t in std::mem::take(&mut self.queued) {
                self.give(t);
            }
        }
        if self.listen_after_voice && !self.voice.speaking() {
            self.listen_after_voice = false;
            if self.on.load(Ordering::SeqCst) && !self.claude_running {
                self.hear();
            }
        }
        if !self.voice.speaking() && self.barge.is_some() && !self.claude_running {
            self.barge = None;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.on.store(false, Ordering::SeqCst);
            self.stop_agent(Some("Stopped."));
            self.voice.quiet();
        }
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            self.pos = Some(r.min);
        }
        let hovering = ctx.input(|i| i.pointer.has_pointer());
        if hovering {
            self.hovered_at = Instant::now();
        }

        self.follow_app();
        let want_meter = self.ear.is_none() && self.voice_input && self.agent_running() && matches!(self.state, State::Listening | State::Idle | State::Done);
        if want_meter && self.meter.is_none() {
            self.meter = crate::voice::Mic::start(|_| true).ok();
        } else if !want_meter {
            self.meter = None;
        }
        let frame = egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::same(6));
        let mut shapes: Vec<(egui::Rect, f32)> = Vec::new();
        let real = ctx.content_rect().size();
        if (real - self.win).length() > 0.5 {
            // Keep the orb where it is on screen when the window size changes.
            let before = self.orb_offset();
            self.win = real;
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                let shift = self.orb_offset() - before;
                if shift.length() > 0.5 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(r.min - shift));
                }
            }
        }
        if (self.win - WIN).length() > 0.5 && !self.sized {
            self.sized = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(WIN));
        }
        if !self.placed {
            // Our own saved spot wins over the window library's remembered one.
            self.placed = true;
            if let Some([x, y]) = Bubble::saved_position(&self.root) {
                let min = Pos2::new(x, y) - self.orb_offset();
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(min));
                self.pos = Some(min);
                self.pending = Some((min, Instant::now()));
            }
        }
        self.pick_corner(&ctx);
        // test answer, once the orb is in its place
        if std::env::var("STUDIO_ORB_DEMO").as_deref() == Ok("ask")
            && self.ask.is_some()
            && self.t0.elapsed() > Duration::from_millis(2500)
            && let Ok(said) = std::env::var("STUDIO_ORB_DEMO_SAY")
        {
            self.answer_by_voice(&said);
        }
        if std::env::var("STUDIO_ORB_DEMO").as_deref() == Ok("answer") && !self.demo_answered && self.t0.elapsed() > Duration::from_millis(1500) {
            self.demo_answered = true;
            let sample = std::env::var("STUDIO_ORB_DEMO_TEXT").ok();
            self.reply(sample.as_deref().unwrap_or("Sure. Your Downloads folder has 214 files (38 GB). The three biggest are game installers from last month. I can move them to D:\\Archive or delete them: just say which."));
        }
        if self.wake && !self.asleep && !self.wake_tried && self.ear.is_none() && !self.on.load(Ordering::SeqCst) && !self.claude_running {
            self.wake_tried = true;
            self.wake_ear();
        }
        let out = egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let o = self.orb_offset();
            let orb_rect = egui::Rect::from_min_size(Pos2::new(o.x, o.y), Vec2::splat(88.0));
            let orb = ui.scope_builder(egui::UiBuilder::new().max_rect(orb_rect), |ui| self.orb(ui)).inner;
            // tell the answer overlay where the orb is (screen pixels)
            if let Some(win) = ui.ctx().input(|i| i.viewport().inner_rect) {
                let ppp = ui.ctx().pixels_per_point();
                let c = win.min + orb_rect.center().to_vec2();
                *crate::overlay::ORB.lock().unwrap() = Some(((c.x * ppp) as i32, (c.y * ppp) as i32, (30.0 * ppp) as i32));
            }
            // A fixed, roomy click area: the drawing itself is see-through, so edges stay smooth.
            shapes.push((egui::Rect::from_center_size(orb.center(), Vec2::splat(88.0)), -1.0));
            // The label and menu open on the side of the orb that has room on the screen.
            let since_click = self.t0.elapsed().as_secs_f32() - self.glass.squish;
            // A small label under the orb while it listens or works: the step, and a stop button.
            let _ = since_click;
            // a permission question waiting: it comes first
            if self.ask.is_none()
                && let Some(rx) = &self.ask_rx
                && let Ok((title, body, reply)) = rx.try_recv()
            {
                if self.ask_by != "screen" {
                    // ask out loud, and listen for the answer
                    let what = body.lines().next().unwrap_or_default().to_string();
                    self.action = format!("{title} Say yes or no.");
                    if self.arabic {
                        self.voice.say(&format!("محتاجة إذنك. {what} أعملها؟ قول آه أو لأ."));
                    } else {
                        self.voice.say(&format!("I need your permission. {what} Should I do it? Say yes or no."));
                    }
                    if self.ear.is_none() {
                        self.hear();
                    }
                } else if self.voice_input && self.ear.is_none() && self.barge.is_none() {
                    // on screen too: listen, so a spoken yes or no answers the card
                    self.hear();
                }
                self.ask = Some((title, body, reply, Instant::now()));
                self.ask_ptr = None;
                self.ask_trail.clear();
                self.menu = false;
            }
            // answered by voice: the card stays a moment while her pointer presses the chosen button
            if self.ask.is_none()
                && let Some((title, body, yes, at)) = self.ask_closing.clone()
            {
                let secs = at.elapsed().as_secs_f32();
                if secs > 1.1 || self.ask_by == "voice" {
                    self.ask_closing = None;
                } else {
                    let size = Vec2::new(330.0, 168.0);
                    let r = self.beside(orb, size);
                    let card = egui::Rect::from_min_size(Pos2::new(r.left().clamp(0.0, (self.win.x - size.x).max(0.0)), r.top()), size);
                    shapes.push((card, 16.0));
                    self.ask_card_as(ui, card, &title, &body, orb.center(), at, Some((yes, secs)));
                    ui.ctx().request_repaint();
                }
            }
            if let Some((title, body, reply, since)) = self.ask.clone() {
                self.ask_closing = None;
                if since.elapsed() > Duration::from_secs(120) {
                    self.ask = None;
                } else if self.ask_by != "voice" {
                    let size = Vec2::new(330.0, 168.0);
                    let r = self.beside(orb, size);
                    let card = egui::Rect::from_min_size(Pos2::new(r.left().clamp(0.0, (self.win.x - size.x).max(0.0)), r.top()), size);
                    shapes.push((card, 16.0));
                    if let Some(yes) = self.ask_card(ui, card, &title, &body, orb.center(), since) {
                        let _ = reply.send(yes);
                        self.ask = None;
                        self.answered_at = Some(Instant::now());
                        self.caption = if yes { "Allowed.".into() } else { "Not allowed: she will ask you what to do.".into() };
                    }
                    ui.ctx().request_repaint();
                }
            }
            // an update is out: a card beside the bubble (after any permission question)
            while let Ok(r) = self.upd_rx.try_recv() {
                match r {
                    Some(r) => {
                        self.caption = format!("Zahra {} is out.", r.version);
                        self.update = Some(r);
                        self.update_card = true;
                    }
                    None => self.caption = format!("Zahra is up to date (version {}).", crate::update::current()),
                }
            }
            // the update card waits until she is idle and a moment has passed since a permission answer,
            // so it never appears under a click meant for "Allow"
            let idle = !self.claude_running && self.state != State::Working && self.answered_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3));
            if !self.update_card || !idle {
                self.update_since = None;
            }
            if self.ask.is_none() && self.update_card && idle && !self.menu && let Some(r) = self.update.clone() {
                let since = *self.update_since.get_or_insert_with(Instant::now);
                let size = Vec2::new(330.0, 168.0);
                let rr = self.beside(orb, size);
                let card = egui::Rect::from_min_size(Pos2::new(rr.left().clamp(0.0, (self.win.x - size.x).max(0.0)), rr.top()), size);
                shapes.push((card, 16.0));
                self.card_labels = ("Later".into(), "Update now".into());
                let body = format!("Version {} is ready (you have {}). She closes for a moment, updates and opens again.", r.version, crate::update::current());
                let got = self.ask_card(ui, card, &format!("Zahra {} is out", r.version), &body, orb.center(), since);
                self.card_labels = ("Don\u{2019}t allow".into(), "Allow".into());
                if let Some(yes) = got {
                    self.update_card = false;
                    if yes {
                        self.start_update(r);
                    } else {
                        self.caption = "Update later: it\u{2019}s in the menu.".into();
                    }
                }
                ui.ctx().request_repaint();
            }
            let voice_ask = self.ask.as_ref().filter(|_| self.ask_by == "voice").map(|a| if self.arabic { format!("{} قول آه أو لأ.", a.0) } else { format!("{} Say yes or no.", a.0) });
            if !self.menu && (self.ask.is_none() || voice_ask.is_some()) && let Some(text) = voice_ask.or_else(|| self.label_text()) {
                let mut r = self.beside(orb, self.pill_size);
                // tucked a little under the orb, like a caption
                r = r.translate(Vec2::new(0.0, if self.corner.1 { 14.0 } else { -14.0 }));
                // centred under the orb, but always whole on the screen: near an edge it slides inward
                let w = self.pill_size.x;
                let (mut lo, mut hi) = (4.0f32, self.win.x - 4.0);
                if let Some(win) = ui.ctx().input(|i| i.viewport().outer_rect)
                    && let Some(area) = work_area(win.min + orb.center().to_vec2(), ui.ctx().pixels_per_point())
                {
                    lo = lo.max(area.left() - win.min.x + 8.0);
                    hi = hi.min(area.right() - win.min.x - 8.0);
                }
                let cx = (orb.center().x - w / 2.0).min(hi - w).max(lo);
                r = egui::Rect::from_min_size(Pos2::new(cx, r.top()), self.pill_size);
                let got = ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| self.action_label(ui, &text)).inner;
                self.pill_size = got.size();
                shapes.push((got, got.height() / 2.0));
            }
            if self.menu {
                // Room for the menu: inside the window and on the screen, minus its header and Close button.
                let win_room = if self.corner.1 { orb.top() - 14.0 } else { self.win.y - orb.bottom() - 14.0 };
                let screen_room = ctx.input(|i| i.viewport().outer_rect).and_then(|w| {
                    let o = w.min + orb.min.to_vec2();
                    work_area(o + Vec2::splat(44.0), ctx.pixels_per_point()).map(|a| if self.corner.1 { o.y - a.top() - 14.0 } else { a.bottom() - (o.y + 96.0) - 6.0 })
                });
                let room = screen_room.map_or(win_room, |s| s.min(win_room));
                self.menu_max = (room - 250.0).max(120.0);
                let r = self.beside(orb, self.menu_size);
                let got = ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| self.menu_ui(ui)).inner;
                self.menu_size = got.size();
                shapes.push((got, 12.0));
            }
            if self.link == "ask" {
                let r = self.beside(orb, self.link_size);
                let got = ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| self.link_card(ui)).inner;
                self.link_size = got.size();
                shapes.push((got, 18.0));
            }
            if self.show_answer && !self.answer.is_empty() {
                let r = self.beside(orb, self.card_size);
                let got = ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| self.answer_card(ui)).inner;
                self.card_size = got.size();
                shapes.push((got, 16.0));
            }
        });
        // The same dark text edge and drop shadow as the main window.
        crate::fx::deepen_text(&ctx, None, crate::ui::IDLE, 0.0);
        if let Some(t) = &self.tray {
            if let Some(h) = frame_handle(_frame) {
                t.hwnd.store(h, Ordering::SeqCst);
            }
            let flip = t.toggle.swap(false, Ordering::SeqCst);
            let mode = t.mode.swap(0, Ordering::SeqCst);
            let clicks: Vec<String> = std::mem::take(&mut *t.clicks.lock().unwrap());
            if flip {
                self.glass.squish = self.t0.elapsed().as_secs_f32();
                self.toggle();
            }
            if mode != 0 {
                self.set_speak(mode == 2);
            }
            for c in clicks {
                self.tray_click(&c);
            }
        }
        if let Some(t) = &self.tray {
            t.sync(&self.tray_state());
            if let Some((x, y)) = t.popup.lock().unwrap().take() {
                let ppp = ctx.pixels_per_point();
                self.tray_menu = Some((Pos2::new(x as f32 / ppp, y as f32 / ppp), self.tray_size, false));
                self.tray_shown = false;
            }
        }
        // test switch: open the tray menu as if the tray icon was right-clicked
        if std::env::var("STUDIO_ORB_DEMO").as_deref() == Ok("traymenu") && !self.demo_answered && self.t0.elapsed() > Duration::from_millis(1200) {
            self.demo_answered = true;
            let m = ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::new(1920.0, 1080.0));
            self.tray_menu = Some((Pos2::new(m.x - 120.0, m.y - 48.0), self.tray_size, false));
            self.tray_shown = false;
        }
        self.tray_popup(&ctx);
        if let Some(e) = self.update_fail.as_ref().and_then(|f| f.lock().unwrap().take()) {
            self.paint(State::Problem, &e, true);
        }
        if let Some(h) = frame_handle(_frame) {
            // The window library may put the hidden title-bar styles back: keep them off.
            let caption = unsafe {
                use windows::Win32::UI::WindowsAndMessaging::*;
                GetWindowLongPtrW(windows::Win32::Foundation::HWND(h as *mut _), GWL_STYLE) & WS_CAPTION.0 as isize != 0
            };
            if !self.see_through || caption {
                self.see_through = true;
                see_through(h);
            }
        }
        self.shape_window(frame_handle(_frame), &shapes, ctx.pixels_per_point());
        // The window follows its content, so empty corners never block clicks on the desktop.
        // The window keeps one fixed size: resizing it every frame made the menu jump and could
        // freeze the see-through drawing. Only the orb, label and menu areas take clicks (the
        // window region), so the empty, see-through rest never blocks the desktop.
        let _ = &out;
        let animating = !matches!(self.state, State::Idle | State::Done | State::Problem | State::Paused) || self.voice.speaking();
        // The liquid always drifts a little; it runs smoother while something is happening.
        let lively = animating || self.ear.is_some() || self.meter.is_some() || hovering || self.glass.slosh.abs() > 0.01;
        ctx.request_repaint_after(Duration::from_millis(if lively { 16 } else { 50 }));
    }

    fn on_exit(&mut self) {
        self.on.store(false, Ordering::SeqCst);
        self.stop_agent(None);
        self.voice.quiet();
        if let Ok(mut p) = self.procs.lock()
            && let Some(mut w) = p.whisper.take()
        {
            let _ = w.kill();
        }
        self.save_place();
    }
}

/// Zahra's own engine port when she runs on her own (the Studio's stays 8765).
pub const OWN_PORT: u16 = 8766;

fn link_file(root: &std::path::Path) -> PathBuf {
    root.join("app-data").join("deskdive").join("link.txt")
}

/// How Zahra runs: "studio" (on Code Studio's engine), "own" (her own engine) or "ask" (opened on her
/// own with no saved choice). Opened from the Studio she always uses the Studio's engine.
pub fn link_mode(root: &std::path::Path) -> &'static str {
    if std::env::var_os("ZAHRA_STUDIO_PID").is_some() {
        return "studio";
    }
    let pick = |v: &str| match v.trim() {
        "studio" => Some("studio"),
        "own" => Some("own"),
        _ => None,
    };
    if let Some(m) = std::env::var("ZAHRA_LINK").ok().as_deref().and_then(pick) {
        return m;
    }
    // no Code Studio on this PC: nothing to connect to
    if studio_core::Paths::studio_root().is_none() && !root.join("app").join("server.py").is_file() {
        return "own";
    }
    std::fs::read_to_string(link_file(root)).ok().as_deref().and_then(pick).unwrap_or("ask")
}

/// Open Zahra again in the other mode (this one closes; the new one waits for it to go).
fn relaunch(mode: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut cmd = Command::new(exe);
    cmd.arg("--deskdive").env("ZAHRA_LINK", mode).env("ZAHRA_RELAUNCH_WAIT", std::process::id().to_string());
    cmd.env_remove("ZAHRA_OWN").env_remove("ZAHRA_STUDIO_PID");
    if mode != "own" {
        cmd.env_remove("CODE_STUDIO_PORT");
    }
    cmd.spawn().is_ok()
}

pub fn run(root: PathBuf, port: u16) -> eframe::Result {
    // switching how she runs: the old Zahra is closing, wait for it so this one can take its place
    if let Some(pid) = std::env::var("ZAHRA_RELAUNCH_WAIT").ok().and_then(|p| p.parse::<u32>().ok()) {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
        // SAFETY: a handle we own, waited on and closed.
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(h, 10_000);
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
    // One orb at a time: a second launch brings the first one forward and quits.
    unsafe {
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _keep = windows::Win32::System::Threading::CreateMutexW(None, true, windows::core::w!("Local\\AlsamiDeskDiveOrb"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(None, windows::core::w!("Zahra")) {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            return Ok(());
        }
        std::mem::forget(_keep);
    }
    // SAFETY: set before any thread reads the environment.
    unsafe {
        std::env::set_var("STUDIO_BASE", format!("http://127.0.0.1:{port}"));
        // A truly see-through window: DirectX 12 presenting through DirectComposition gives the orb
        // soft anti-aliased edges with no window cut-out (the cut-out was jagged and slow).
        std::env::set_var("WGPU_BACKEND", "dx12");
        std::env::set_var("WGPU_DX12_PRESENTATION_SYSTEM", "Visual");
    }
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Zahra")
        .with_app_id("AlsamiDeskDive")
        .with_icon({
            let img = image::load_from_memory(include_bytes!("../assets/zahra.png")).expect("icon").into_rgba8();
            let (w, h) = img.dimensions();
            egui::IconData { rgba: img.into_raw(), width: w, height: h }
        })
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(false)
        .with_inner_size([WIN.x, WIN.y]);
    if let Some([x, y]) = Bubble::saved_position(&root) {
        vp = vp.with_position([x - 6.0, y - 6.0]);
    }
    let options = eframe::NativeOptions { viewport: vp, renderer: eframe::Renderer::Wgpu, persist_window: false, ..Default::default() };
    eframe::run_native("AlsamiDeskDive", options, Box::new(move |cc| Ok(Box::new(Bubble::new(cc, root, port)))))
}

/// The orb window's fixed size (points).
const WIN: Vec2 = Vec2::new(620.0, 720.0);
/// Room beside the orb inside its window, so the label can sit centred under it.
const SIDE: f32 = 140.0;

/// The work area (screen minus taskbar) of the monitor under `p`, in points.
fn work_area(p: Pos2, ppp: f32) -> Option<egui::Rect> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let m = MonitorFromPoint(POINT { x: (p.x * ppp) as i32, y: (p.y * ppp) as i32 }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut mi).as_bool() {
            return None;
        }
        let w = mi.rcWork;
        Some(egui::Rect::from_min_max(Pos2::new(w.left as f32 / ppp, w.top as f32 / ppp), Pos2::new(w.right as f32 / ppp, w.bottom as f32 / ppp)))
    }
}

/// The soft glass orb's moving parts.
struct Glass {
    last: f32,
    voice: f32,
    speak: f32,
    slosh: f32,
    slosh_v: f32,
    px: Option<f32>,
    squish: f32,
    top: [f32; 3],
    deep: [f32; 3],
    /// turn of the inner rings and of the aura (they only move while something happens)
    spin: f32,
    aura: f32,
    /// how lively the orb is right now, 0 (still) to 1
    live: f32,
}

impl Default for Glass {
    fn default() -> Self {
        let (top, deep) = liquid_colors(State::Idle);
        Self { last: 0.0, voice: 0.0, speak: 0.0, slosh: 0.0, slosh_v: 0.0, px: None, squish: -10.0, top, deep, spin: 0.0, aura: 0.0, live: 0.0 }
    }
}

/// Calm liquid colours per state: (surface, depth).
fn liquid_colors(s: State) -> ([f32; 3], [f32; 3]) {
    match s {
        State::Idle => ([120.0, 190.0, 255.0], [30.0, 70.0, 190.0]),
        State::Listening => ([150.0, 225.0, 255.0], [30.0, 115.0, 225.0]),
        State::Starting | State::Working | State::Review => ([255.0, 205.0, 130.0], [190.0, 110.0, 40.0]),
        State::Done => ([155.0, 240.0, 190.0], [30.0, 140.0, 90.0]),
        State::Problem => ([255.0, 150.0, 150.0], [175.0, 40.0, 55.0]),
        State::Paused => ([175.0, 185.0, 205.0], [70.0, 80.0, 105.0]),
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Top and bottom of a closed outline along a vertical line at `x`.
fn span(poly: &[egui::Pos2], x: f32) -> (f32, f32) {
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.x <= x && b.x >= x) || (b.x <= x && a.x >= x) {
            let t = if (b.x - a.x).abs() < 1e-4 { 0.0 } else { (x - a.x) / (b.x - a.x) };
            let y = a.y + (b.y - a.y) * t;
            lo = lo.min(y);
            hi = hi.max(y);
        }
    }
    (lo, hi)
}

/// A filled outline with one colour at the centre and another at the edge.
fn fan(p: &egui::Painter, c: egui::Pos2, pts: &[egui::Pos2], mid: Color32, edge: Color32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(c, mid);
    for q in pts {
        m.colored_vertex(*q, edge);
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(egui::Shape::mesh(m));
}

/// The program file name (lower case) of the window in front, if it is not this orb.
fn foreground_exe() -> Option<String> {
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let h = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(p);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        path.rsplit('\\').next().map(|s| s.to_lowercase())
    }
}

/// Let the window's own background be fully see-through, so only what egui draws shows: a black
/// class brush under DWM blur-behind counts as transparent, and DirectComposition draws on top.
fn see_through(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let h = HWND(hwnd as *mut _);
        // No hidden title bar: Windows drew a blue caption with buttons above the orb whenever
        // the window was activated (a right-click), so the window becomes a plain popup.
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        let plain = (style & !((WS_CAPTION.0 | WS_THICKFRAME.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) as isize)) | WS_POPUP.0 as isize;
        SetWindowLongPtrW(h, GWL_STYLE, plain);
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        // And no border line or rounded edge from the compositor.
        let none: u32 = 0xFFFF_FFFE;
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &none as *const _ as *const _, 4);
        let square = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &square as *const _ as *const _, 4);
        // Windows still paints a title strip on activation (WM_NCACTIVATE) and on title changes:
        // a small hook answers those itself, so nothing is drawn above the orb.
        let _ = windows::Win32::UI::Shell::SetWindowSubclass(h, Some(no_caption), 0xD1E, 0);
        let black = GetStockObject(BLACK_BRUSH);
        SetClassLongPtrW(h, GCLP_HBRBACKGROUND, black.0 as isize);
        let rgn = CreateRectRgn(0, 0, -1, -1);
        let bb = DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION, fEnable: true.into(), hRgnBlur: rgn, fTransitionOnMaximized: false.into() };
        let _ = DwmEnableBlurBehindWindow(h, &bb);
        let _ = DeleteObject(rgn.into());
        let _ = InvalidateRect(Some(h), None, true);
    }
}

unsafe extern "system" fn no_caption(h: windows::Win32::Foundation::HWND, msg: u32, wp: windows::Win32::Foundation::WPARAM, lp: windows::Win32::Foundation::LPARAM, _id: usize, _data: usize) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::{LPARAM, LRESULT};
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        match msg {
            // Keep the activation, skip the caption painting (lParam -1 tells Windows not to repaint the frame).
            WM_NCACTIVATE => windows::Win32::UI::Shell::DefSubclassProc(h, msg, wp, LPARAM(-1)),
            WM_NCPAINT => LRESULT(0),
            _ => windows::Win32::UI::Shell::DefSubclassProc(h, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod wake_tests {
    use super::Bubble;

    #[test]
    fn captions_in_arabic() {
        assert_eq!(super::line_arabic("Yes? I\u{2019}m listening."), "أيوه؟ بسمعك.");
        assert_eq!(super::line_arabic("Heard: open youtube"), "سمعت: open youtube");
        assert_eq!(super::line_arabic("On it: افتح يوتيوب"), "On it: افتح يوتيوب");
        assert_eq!(super::line_arabic("Done."), "خلصت.");
        assert_eq!(super::line_arabic("Clicking Save"), "بدوس على Save");
    }

    #[test]
    fn pill_words_in_arabic() {
        assert_eq!(super::pill_arabic("Clicking Save"), "بدوس على Save");
        assert_eq!(super::pill_arabic("Typing \u{201C}hello\u{201D}"), "بكتب: hello");
        assert_eq!(super::pill_arabic("Looking at the screen"), "ببص على الشاشة");
        assert_eq!(super::pill_arabic("Working"), "بشتغل\u{2026}");
        assert_eq!(super::pill_arabic("Opening youtube.com"), "بفتح youtube.com");
        assert_eq!(super::pill_arabic("Scrolling down"), "بنزل لتحت");
        assert_eq!(super::pill_arabic("Clicking"), "بدوس");
        assert_eq!(super::pill_arabic("حاضر، بفتحها."), "حاضر، بفتحها.");
    }

    #[test]
    fn wake_needs_name_and_call() {
        assert_eq!(Bubble::woken("Zahra, come to me.").as_deref(), Some(""));
        assert_eq!(Bubble::woken("Zahra come here").as_deref(), Some(""));
        assert_eq!(Bubble::woken("زهرة تعالي").as_deref(), Some(""));
        assert_eq!(Bubble::woken("يا زهره تعالى").as_deref(), Some(""));
        assert_eq!(Bubble::woken("Zahra, ta'ali").as_deref(), Some(""));
        assert_eq!(Bubble::woken("Zahra come to me, open YouTube").as_deref(), Some("open YouTube"));
        // the name alone, or talking about her, does not wake her
        assert_eq!(Bubble::woken("Zahra Tali").as_deref(), Some(""));
        assert_eq!(Bubble::woken("Zahra Ali").as_deref(), Some(""));
        assert_eq!(Bubble::woken("Zahra T Ali, open YouTube").as_deref(), Some("open YouTube"));
        assert_eq!(Bubble::woken("Zahra ta ali").as_deref(), Some(""));
        assert_eq!(Bubble::woken("زهرة تالي").as_deref(), Some(""));
        assert_eq!(Bubble::woken("زهرت علي").as_deref(), Some(""));
        assert_eq!(Bubble::yes_no("Yes, allow it."), Some(true));
        assert_eq!(Bubble::yes_no("No, don't allow it"), Some(false));
        assert_eq!(Bubble::yes_no("أيوه اعمليها"), Some(true));
        assert_eq!(Bubble::yes_no("نعم موافق"), Some(true));
        assert_eq!(Bubble::yes_no("لا متعمليش كده"), Some(false));
        assert_eq!(Bubble::yes_no("open the browser"), None);
        assert_eq!(Bubble::woken("زهرت علي افتحي يوتيوب").as_deref(), Some("افتحي يوتيوب"));
        assert!(Bubble::woken("Zahra").is_none());
        assert!(Bubble::woken("I was telling Zahra about it").is_none());
        assert!(Bubble::woken("come here please").is_none());
        assert_eq!(Bubble::woken("زهرا تعالى").as_deref(), Some(""));
        assert_eq!(Bubble::woken("زهرة، تعالي هنا").as_deref(), Some(""));
        assert!(Bubble::sleep_phrase("Stop listening to me."));
        assert!(Bubble::sleep_phrase("ما عدتش تسمعيني"));
        assert!(Bubble::sleep_phrase("اقفلي نفسك"));
        assert!(Bubble::sleep_phrase("بطلي تشتغلي"));
        assert!(!Bubble::sleep_phrase("وقفي كل حاجة"));
        assert!(!Bubble::sleep_phrase("stop"));
    }
}

#[cfg(test)]
mod ask_tests {
    use super::Bubble;

    #[test]
    fn spoken_answers() {
        for y in ["موافق على الصلاحية إنها تقفل والّا تمسح", "آه", "ايوه اعمليها", "تمام", "yes", "okay go ahead", "allow it"] {
            assert_eq!(Bubble::yes_no(y), Some(true), "{y}");
        }
        for n in ["لأ", "لا متعمليش", "مش موافق", "مش عايز", "no", "don't allow it", "no, don't"] {
            assert_eq!(Bubble::yes_no(n), Some(false), "{n}");
        }
        assert_eq!(Bubble::yes_no("what time is it"), None);
    }
}
