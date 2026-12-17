//! Artwork on the desktop: Claude draws real illustrations (SVG: brush-like strokes, curves,
//! gradients, blur, transparency, text) and they appear on a see-through, click-through layer
//! over the desktop, drawn in piece by piece like an artist at work. Drawings stay until they are
//! cleared or the orb closes, and several can be on screen at once.

use resvg::tiny_skia::{self, Pixmap, PixmapPaint, Transform};
use resvg::usvg::{self, TreeParsing};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// One moving part: the element with this id turns, slides, grows or fades, back and forth
/// (smoothly) or round and round (`linear`), every `period` seconds.
#[derive(Clone, Debug, Default)]
pub struct Anim {
    pub target: String,
    pub rotate: Option<[f32; 2]>,
    pub translate: Option<[[f32; 2]; 2]>,
    pub scale: Option<[[f32; 2]; 2]>,
    pub opacity: Option<[f32; 2]>,
    pub origin: Option<[f32; 2]>,
    pub period: f32,
    pub delay: f32,
    pub linear: bool,
}

/// The whole drawing travels to (x, y) on screen and back (or starts over), every `period` seconds.
#[derive(Clone, Copy, Debug)]
pub struct Travel {
    pub x: i32,
    pub y: i32,
    pub period: f32,
    pub pingpong: bool,
}

pub enum Cmd {
    /// svg, where (screen pixels: x, y, width), how long the drawing-in takes, a name, and motion:
    /// moving parts, flipbook frames (with frames per second) and travel across the screen
    Draw { svg: String, x: i32, y: i32, w: i32, reveal: f32, id: String, anims: Vec<Anim>, frames: Vec<String>, fps: f32, travel: Option<Travel> },
    /// remove one drawing by name, or all of them
    Clear(Option<String>),
}

pub struct Art {
    pub tx: Sender<Cmd>,
}

impl Art {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || run(rx));
        Self { tx }
    }
}

/// The SVG cut into its drawable pieces, so it can be drawn in one piece at a time.
struct Pieces {
    head: String,
    parts: Vec<String>,
    tail: String,
}

fn split(svg: &str) -> Pieces {
    let whole = || Pieces { head: String::new(), parts: vec![svg.to_string()], tail: String::new() };
    let Ok(doc) = roxmltree::Document::parse(svg) else { return whole() };
    let root = doc.root_element();
    let kids: Vec<_> = root.children().filter(|n| n.is_element()).collect();
    let Some(first) = root.children().next() else { return whole() };
    let open = &svg[root.range().start..first.range().start];
    let keep = |n: &roxmltree::Node| matches!(n.tag_name().name(), "defs" | "style" | "title" | "desc" | "metadata" | "linearGradient" | "radialGradient" | "filter" | "clipPath" | "mask" | "pattern" | "symbol");
    let fixed: String = kids.iter().filter(|n| keep(n)).map(|n| &svg[n.range()]).collect();
    let draw: Vec<_> = kids.iter().filter(|n| !keep(n)).collect();
    // One big group: open it and reveal what is inside.
    if draw.len() == 1
        && draw[0].tag_name().name() == "g"
        && let Some(gfirst) = draw[0].children().next()
    {
        let g = draw[0];
        let inner: Vec<String> = g.children().filter(|n| n.is_element()).map(|n| svg[n.range()].to_string()).collect();
        if inner.len() > 1 {
            let gopen = &svg[g.range().start..gfirst.range().start];
            return Pieces { head: format!("{open}{fixed}{gopen}"), parts: inner, tail: "</g></svg>".into() };
        }
    }
    if draw.len() < 2 {
        return whole();
    }
    Pieces { head: format!("{open}{fixed}"), parts: draw.iter().map(|n| svg[n.range()].to_string()).collect(), tail: "</svg>".into() }
}

struct Drawing {
    id: String,
    svg: String,
    anims: Vec<Anim>,
    frames: Vec<String>,
    fps: f32,
    travel: Option<Travel>,
    /// where it is drawn now (moves with `travel`)
    at: (i32, i32),
    pieces: Pieces,
    x: i32,
    y: i32,
    w: i32,
    start: Instant,
    reveal: f32,
    shown: usize,
    pix: Option<Pixmap>,
}

impl Drawing {
    /// How many pieces should show now (all of them once the drawing-in is over).
    fn due(&self) -> usize {
        let n = self.pieces.parts.len();
        if self.reveal <= 0.0 || n <= 1 {
            return n;
        }
        let t = self.start.elapsed().as_secs_f32() / self.reveal;
        ((t * n as f32).ceil() as usize).clamp(1, n)
    }

    fn moving(&self) -> bool {
        !self.anims.is_empty() || self.frames.len() > 1 || self.travel.is_some()
    }

    /// One frame of the animation at time `t` (seconds since the drawing finished appearing).
    fn render_motion(&mut self, t: f32, fonts: &usvg::fontdb::Database) {
        let base = if self.frames.len() > 1 { &self.frames[((t * self.fps.max(0.5)) as usize) % self.frames.len()] } else { &self.svg };
        let text = if self.anims.is_empty() { base.clone() } else { apply(base, &self.anims, t) };
        if let Some(tr) = self.travel {
            let ph = (t / tr.period.max(0.2)).fract();
            let w = if tr.pingpong { (1.0 - (ph * std::f32::consts::TAU).cos()) / 2.0 } else { ph };
            self.at = (self.x + ((tr.x - self.x) as f32 * w) as i32, self.y + ((tr.y - self.y) as f32 * w) as i32);
        }
        self.paint(&text, fonts);
    }

    fn render(&mut self, k: usize, fonts: &usvg::fontdb::Database) {
        let p = &self.pieces;
        let text = if p.head.is_empty() { p.parts.concat() } else { format!("{}{}{}", p.head, p.parts[..k].concat(), p.tail) };
        self.shown = k;
        self.paint(&text, fonts);
    }

    fn paint(&mut self, text: &str, fonts: &usvg::fontdb::Database) {
        let opt = usvg::Options::default();
        let Ok(mut tree) = usvg::Tree::from_str(text, &opt) else { return };
        usvg::TreeTextToPath::convert_text(&mut tree, fonts);
        let size = tree.size;
        let scale = self.w as f32 / size.width().max(1.0);
        let h = (size.height() * scale).ceil().max(1.0) as u32;
        let Some(mut pix) = Pixmap::new(self.w.max(1) as u32, h) else { return };
        resvg::Tree::from_usvg(&tree).render(Transform::from_scale(scale, scale), &mut pix.as_mut());
        self.pix = Some(pix);
    }
}

/// Wrap each animated element in a group whose transform follows time `t`.
fn apply(svg: &str, anims: &[Anim], t: f32) -> String {
    let Ok(doc) = roxmltree::Document::parse(svg) else { return svg.to_string() };
    let mut inserts: Vec<(usize, u8, String)> = Vec::new(); // (position, 0 = close first / 1 = open, text)
    for a in anims {
        let Some(n) = doc.descendants().find(|n| n.attribute("id") == Some(a.target.as_str())) else { continue };
        let ph = ((t - a.delay).max(0.0) / a.period.max(0.05)).fract();
        let w = if a.linear { ph } else { (1.0 - (ph * std::f32::consts::TAU).cos()) / 2.0 };
        let mix = |p: [f32; 2]| p[0] + (p[1] - p[0]) * w;
        let [ox, oy] = a.origin.unwrap_or([0.0, 0.0]);
        let mut tf = String::new();
        if let Some([p0, p1]) = a.translate {
            tf += &format!("translate({} {}) ", mix([p0[0], p1[0]]), mix([p0[1], p1[1]]));
        }
        if let Some(r) = a.rotate {
            tf += &format!("rotate({} {ox} {oy}) ", mix(r));
        }
        if let Some([s0, s1]) = a.scale {
            tf += &format!("translate({ox} {oy}) scale({} {}) translate({} {}) ", mix([s0[0], s1[0]]), mix([s0[1], s1[1]]), -ox, -oy);
        }
        let op = a.opacity.map(|o| format!(" opacity=\"{}\"", mix(o).clamp(0.0, 1.0))).unwrap_or_default();
        let r = n.range();
        inserts.push((r.start, 1, format!("<g transform=\"{}\"{op}>", tf.trim())));
        inserts.push((r.end, 0, "</g>".into()));
    }
    inserts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut out = String::with_capacity(svg.len() + inserts.len() * 60);
    let mut last = 0;
    for (pos, _, text) in inserts {
        out.push_str(&svg[last..pos]);
        out.push_str(&text);
        last = pos;
    }
    out.push_str(&svg[last..]);
    out
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn run(rx: Receiver<Cmd>) {
    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_system_fonts();
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let hwnd = unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: w!("AlsamiOrbArt"), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("AlsamiOrbArt"),
            w!("DeskDive art"),
            WS_POPUP,
            0,
            0,
            sw,
            sh,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .ok()
    };
    let Some(hwnd) = hwnd else { return };
    let mut drawings: Vec<Drawing> = Vec::new();
    let mut dirty = false;
    loop {
        let animating = drawings.iter().any(|d| d.shown < d.pieces.parts.len() || d.moving());
        let wait = if animating { Duration::from_millis(40) } else { Duration::from_millis(500) };
        match rx.recv_timeout(wait) {
            Ok(Cmd::Draw { svg, x, y, w, reveal, id, anims, frames, fps, travel }) => {
                drawings.retain(|d| d.id != id || id.is_empty());
                let pieces = split(frames.first().unwrap_or(&svg));
                drawings.push(Drawing { id, svg, anims, frames, fps, travel, at: (x, y), pieces, x, y, w, start: Instant::now(), reveal, shown: 0, pix: None });
                dirty = true;
            }
            Ok(Cmd::Clear(which)) => {
                match which {
                    Some(id) => drawings.retain(|d| d.id != id),
                    None => drawings.clear(),
                }
                dirty = true;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        for d in &mut drawings {
            let k = d.due();
            let n = d.pieces.parts.len();
            if k == n && d.moving() {
                // fully drawn: now it moves
                let t = d.start.elapsed().as_secs_f32() - if d.reveal > 0.0 && n > 1 { d.reveal } else { 0.0 };
                d.shown = n;
                d.render_motion(t.max(0.0), &fonts);
                dirty = true;
            } else if k != d.shown {
                d.render(k, &fonts);
                dirty = true;
            }
        }
        if dirty {
            dirty = false;
            show(hwnd, &drawings, sw, sh);
        }
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// Compose every drawing onto one screen-sized layer and hand it to Windows.
fn show(hwnd: HWND, drawings: &[Drawing], sw: i32, sh: i32) {
    if drawings.iter().all(|d| d.pix.is_none()) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        return;
    }
    // Only the area the drawings cover: far less to hand to Windows on every animation frame.
    let mut area: Option<(i32, i32, i32, i32)> = None;
    for d in drawings {
        if let Some(p) = &d.pix {
            let (x0, y0, x1, y1) = (d.at.0, d.at.1, d.at.0 + p.width() as i32, d.at.1 + p.height() as i32);
            area = Some(area.map_or((x0, y0, x1, y1), |a| (a.0.min(x0), a.1.min(y0), a.2.max(x1), a.3.max(y1))));
        }
    }
    let Some((ax0, ay0, ax1, ay1)) = area else { return };
    let (ax0, ay0, ax1, ay1) = (ax0.max(0), ay0.max(0), ax1.min(sw), ay1.min(sh));
    if ax1 <= ax0 || ay1 <= ay0 {
        return;
    }
    let (sw, sh) = (ax1 - ax0, ay1 - ay0);
    let Some(mut canvas) = Pixmap::new(sw as u32, sh as u32) else { return };
    for d in drawings {
        if let Some(p) = &d.pix {
            canvas.draw_pixmap(d.at.0 - ax0, d.at.1 - ay0, p.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: sw, biHeight: -sh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            // tiny-skia is premultiplied RGBA; the layered window wants premultiplied BGRA
            let src = canvas.data();
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, src.len());
            for (o, i) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                o[0] = i[2];
                o[1] = i[1];
                o[2] = i[0];
                o[3] = i[3];
            }
            let old = SelectObject(mem, bmp.into());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let (pos, size, origin) = (POINT { x: ax0, y: ay0 }, SIZE { cx: sw, cy: sh }, POINT { x: 0, y: 0 });
            let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&pos), Some(&size), Some(mem), Some(&origin), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            // keep drawings just under the written answer, so the answer is always readable
            if let Ok(answer) = FindWindowW(w!("AlsamiAnswerOverlay"), None)
                && IsWindowVisible(answer).as_bool()
            {
                let _ = SetWindowPos(hwnd, Some(answer), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
    let _ = tiny_skia::Color::TRANSPARENT;
}
