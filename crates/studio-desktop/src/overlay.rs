//! DeskDive's answers drawn straight onto the desktop: large glowing text that writes itself in and
//! fades away. No box and no background: a per-pixel-alpha layered window that every click passes
//! through, painted on the CPU and handed to Windows with UpdateLayeredWindow.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::sync::mpsc;
use std::time::{Duration, Instant};

enum Cmd {
    Show(String, [u8; 3]),
    Hide,
}

pub struct Overlay {
    tx: mpsc::Sender<Cmd>,
}

impl Overlay {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("answer-overlay".into()).spawn(move || run(rx));
        Self { tx }
    }
    /// Write `text` on the desktop with a glow in `tint`.
    pub fn show(&self, text: &str, tint: [u8; 3]) {
        let _ = self.tx.send(Cmd::Show(text.to_string(), tint));
    }
    pub fn hide(&self) {
        let _ = self.tx.send(Cmd::Hide);
    }
}

/// Where the orb is on screen (centre x, y and radius, in pixels), kept up to date by the bubble,
/// so answers sit beside it and an arrow points from it to the words.
pub static ORB: std::sync::Mutex<Option<(i32, i32, i32)>> = std::sync::Mutex::new(None);

const WRITE_RATE: f32 = 140.0; // characters a second
const FADE_IN: f32 = 0.12; // seconds for each new character

struct Layout {
    /// (char index, glyph id, x, baseline y) per drawn glyph
    glyphs: Vec<(usize, ab_glyph::GlyphId, f32, f32)>,
    w: i32,
    h: i32,
    chars: usize,
    px: f32,
}

/// Shape one run of text: Arabic letters join, marks sit in place, right-to-left runs come out
/// in display order. Returns (glyph, x advance, x offset, y offset, byte cluster) in font units.
fn shape(face: &rustybuzz::Face, s: &str, rtl: bool) -> Vec<(u16, i32, i32, i32, usize)> {
    let mut b = rustybuzz::UnicodeBuffer::new();
    b.push_str(s);
    b.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
    b.guess_segment_properties();
    let out = rustybuzz::shape(face, &[], b);
    out.glyph_infos().iter().zip(out.glyph_positions()).map(|(i, p)| (i.glyph_id as u16, p.x_advance, p.x_offset, p.y_offset, i.cluster as usize)).collect()
}

/// Lay the answer out in lines: words wrap in reading order, each line is put in display order
/// with the Unicode bidi rules (Arabic right to left, English and numbers left to right inside it),
/// and right-to-left paragraphs are right-aligned.
fn layout(font: &FontVec, face: &rustybuzz::Face, text: &str, px: f32, max_w: f32, pad: f32) -> Layout {
    use unicode_bidi::ParagraphBidiInfo;
    let f = font.as_scaled(PxScale::from(px));
    let k = f.h_scale_factor();
    let line_h = f.height() + f.line_gap() + px * 0.18;
    let width = |s: &str| -> f32 {
        let info = ParagraphBidiInfo::new(s, None);
        let (levels, runs) = info.visual_runs(0..s.len());
        runs.iter().map(|r| shape(face, &s[r.clone()], levels[r.start].is_rtl()).iter().map(|g| g.1 as f32 * k).sum::<f32>()).sum()
    };
    let space = width(" ");
    // (glyphs, line width, right-to-left paragraph)
    let mut lines: Vec<(Vec<(usize, ab_glyph::GlyphId, f32, f32)>, f32, bool)> = Vec::new();
    let mut y = f.ascent();
    let mut chars_before = 0usize;
    for (pi, para) in text.split('\n').enumerate() {
        if pi > 0 {
            y += line_h;
        }
        let rtl_para = ParagraphBidiInfo::new(para, None).paragraph_level.is_rtl();
        // wrap in reading order: (byte start, byte end) of each line inside the paragraph
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let (mut start, mut end, mut w) = (0usize, 0usize, 0.0f32);
        let mut at = 0usize;
        for word in para.split(' ') {
            let ws = at;
            let we = at + word.len();
            at = we + 1;
            let ww = width(word);
            if end > start && w + space + ww > max_w {
                spans.push((start, end));
                start = ws;
                w = ww;
            } else {
                w += if end > start { space + ww } else { ww };
                if end == start {
                    start = ws;
                }
            }
            end = we;
        }
        spans.push((start, end));
        for (li, (s0, s1)) in spans.into_iter().enumerate() {
            if li > 0 {
                y += line_h;
            }
            let line = &para[s0..s1];
            let base = chars_before + para[..s0].chars().count();
            let info = ParagraphBidiInfo::new(line, Some(if rtl_para { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() }));
            let (levels, runs) = info.visual_runs(0..line.len());
            let mut x = 0.0f32;
            let mut gl = Vec::new();
            for r in runs {
                for (g, adv, xo, yo, cl) in shape(face, &line[r.clone()], levels[r.start].is_rtl()) {
                    let idx = base + line[..(r.start + cl).min(line.len())].chars().count();
                    gl.push((idx, ab_glyph::GlyphId(g), x + xo as f32 * k, y - yo as f32 * k));
                    x += adv as f32 * k;
                }
            }
            lines.push((gl, x, rtl_para));
        }
        chars_before += para.chars().count() + 1;
    }
    let widest = lines.iter().map(|l| l.1).fold(0.0f32, f32::max);
    let mut glyphs = Vec::new();
    for (gl, w, rtl) in lines {
        let dx = if rtl { widest - w } else { 0.0 };
        glyphs.extend(gl.into_iter().map(|(i, g, gx, gy)| (i, g, gx + dx + pad, gy + pad)));
    }
    let h = y + f.descent().abs();
    Layout { glyphs, w: (widest + 2.0 * pad).ceil() as i32, h: (h + 2.0 * pad).ceil() as i32, chars: text.chars().count(), px }
}

/// Box blur, run three times: close to a Gaussian, cheap enough to do every frame.
fn blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut a = src.to_vec();
    let mut b = vec![0.0f32; a.len()];
    for _ in 0..3 {
        for y in 0..h {
            let row = &a[y * w..(y + 1) * w];
            let mut acc = 0.0;
            for x in 0..=r.min(w - 1) {
                acc += row[x];
            }
            for x in 0..w {
                b[y * w + x] = acc / (2 * r + 1) as f32;
                if x + r + 1 < w {
                    acc += row[x + r + 1];
                }
                if x >= r {
                    acc -= row[x - r];
                }
            }
        }
        for x in 0..w {
            let mut acc = 0.0;
            for y in 0..=r.min(h - 1) {
                acc += b[y * w + x];
            }
            for y in 0..h {
                a[y * w + x] = acc / (2 * r + 1) as f32;
                if y + r + 1 < h {
                    acc += b[(y + r + 1) * w + x];
                }
                if y >= r {
                    acc -= b[(y - r) * w + x];
                }
            }
        }
    }
    a
}

fn load_font() -> Option<(FontVec, Vec<u8>)> {
    for name in ["segoeuib.ttf", "segoeui.ttf"] {
        let p = std::path::Path::new(r"C:\Windows\Fonts").join(name);
        if let Ok(bytes) = std::fs::read(&p)
            && let Ok(f) = FontVec::try_from_vec(bytes.clone())
        {
            return Some((f, bytes));
        }
    }
    None
}

unsafe extern "system" fn wndproc(h: windows::Win32::Foundation::HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
    unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, w, l) }
}

fn run(rx: mpsc::Receiver<Cmd>) {
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    let Some((font, font_bytes)) = load_font() else { return };
    let Some(face) = rustybuzz::Face::from_slice(&font_bytes, 0) else { return };
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("AlsamiAnswerOverlay");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(hwnd) = CreateWindowExW(ex, class, w!("DeskDive answer"), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None) else {
            return;
        };
        let screen = GetDC(None);
        let dpi = GetDeviceCaps(Some(screen), LOGPIXELSX) as f32 / 96.0;
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN) as f32, GetSystemMetrics(SM_CYSCREEN) as f32);

        let mut current: Option<(Layout, [u8; 3], Instant, f32, bool, (i32, i32), bool)> = None; // layout, tint, start, linger, bright background, place, stronger haze
        // the last answer's spot: the next one goes there again while it is still clear
        let mut last_spot: Option<(i32, i32)> = None;
        loop {
            // pump our window's messages and the command queue
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let wait = if current.is_some() { Duration::from_millis(16) } else { Duration::from_millis(200) };
            match rx.recv_timeout(wait) {
                Ok(Cmd::Show(text, tint)) => {
                    let pad = 28.0 * dpi;
                    let linger_for = |l: &Layout| 6.0 + l.chars as f32 / 16.0;
                    // Look at the screen with our own window out of the way.
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    std::thread::sleep(Duration::from_millis(40));
                    let scene = Scene::look(hwnd);
                    // Largest text that finds a clear spot wins; each size tries wide-and-short to
                    // narrow-and-tall shapes. Clear = no app window, or a plain part of the screen.
                    let mut chosen: Option<(Layout, (i32, i32))> = None;
                    'sizes: for size in [30.0f32, 25.0, 21.0] {
                        let mut best: Option<(f64, f64, Layout, (i32, i32))> = None;
                        // a compact block that fits beside the orb
                        for frac in [0.3f32, 0.24, 0.18] {
                            let l = layout(&font, &face, text.trim(), size * dpi, (sw * frac).min(640.0 * dpi), pad);
                            if l.h as f32 > sh * 0.8 {
                                continue;
                            }
                            let (spot, score, clutter) = scene.pick(l.w, l.h, last_spot);
                            let score = score + frac as f64 * -4.0; // a little preference for wider lines
                            if best.as_ref().is_none_or(|b| score < b.0) {
                                best = Some((score, clutter, l, spot));
                            }
                        }
                        if let Some((_, clutter, l, spot)) = best
                            && clutter < 0.25
                        {
                            chosen = Some((l, spot));
                            break 'sizes;
                        }
                    }
                    // Nowhere clear: sit beside the orb, with a stronger haze to stand out.
                    let strong = chosen.is_none();
                    let (l, (x0, y0)) = match chosen {
                        Some(c) => c,
                        None => {
                            let l = layout(&font, &face, text.trim(), 25.0 * dpi, (sw * 0.3).min(1000.0 * dpi), pad);
                            let spot = scene.beside_orb(l.w, l.h);
                            (l, spot)
                        }
                    };
                    last_spot = Some((x0, y0));
                    if std::env::var_os("STUDIO_OVERLAY_DEBUG").is_some() {
                        let _ = std::fs::write(std::env::temp_dir().join("overlay-debug.txt"), format!("spot {x0},{y0} size {}x{} strong {strong} orb {:?} scene_orb {:?}", l.w, l.h, *ORB.lock().unwrap(), scene.orb.map(|r| (r.left, r.top, r.right, r.bottom))));
                    }
                    let linger = linger_for(&l);
                    let bright = brightness(screen, x0, y0, l.w, l.h) > 0.5;
                    current = Some((l, tint, Instant::now(), linger, bright, (x0, y0), strong));
                }
                Ok(Cmd::Hide) => {
                    if let Some((_, _, start, linger, _, _, _)) = &mut current {
                        // fade out from now
                        let shown = start.elapsed().as_secs_f32();
                        *linger = shown.min(*linger);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let Some((l, tint, start, linger, bright, place, strong)) = &current else { continue };
            let (bright, place, strong) = (*bright, *place, *strong);
            let t = start.elapsed().as_secs_f32();
            let write_time = l.chars as f32 / WRITE_RATE;
            let end = (write_time + FADE_IN).max(*linger);
            let fade = if t > end { 1.0 - (t - end) / 0.6 } else { 1.0 };
            if fade <= 0.0 {
                let _ = ShowWindow(hwnd, SW_HIDE);
                current = None;
                continue;
            }
            let (w, h) = (l.w.max(1) as usize, l.h.max(1) as usize);
            // text coverage, written in character by character
            let mut mask = vec![0.0f32; w * h];
            let f = font.as_scaled(PxScale::from(l.px));
            for (i, id, gx, gy) in &l.glyphs {
                let a = ((t - *i as f32 / WRITE_RATE) / FADE_IN).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let rise = (1.0 - a) * 6.0 * dpi;
                let g = id.with_scale_and_position(f.scale(), ab_glyph::point(*gx, *gy + rise));
                if let Some(o) = font.outline_glyph(g) {
                    let b = o.px_bounds();
                    o.draw(|x, y, c| {
                        let (px, py) = (b.min.x as i32 + x as i32, b.min.y as i32 + y as i32);
                        if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                            let k = py as usize * w + px as usize;
                            mask[k] = (mask[k] + c * a).min(1.0);
                        }
                    });
                }
            }
            let glow = blur(&mask, w, h, (7.0 * dpi) as usize);
            // Subtitle style: white letters with a crisp dark outline and a soft shadow, over a faint
            // see-through haze that fades smoothly into whatever is behind (a little stronger on bright pictures).
            let edge = dilate(&mask, w, h, (1.6 * dpi).round().max(1.0) as usize);
            let edge = blur(&edge, w, h, 1);
            let haze = blur(&mask, w, h, (22.0 * dpi) as usize);
            let (haze_a, glow_k) = match (bright, strong) {
                (_, true) => (0.8, 0.2),
                (true, false) => (0.42, 0.0),
                (false, false) => (0.30, 0.35),
            };
            let shadow = blur(&mask, w, h, (3.0 * dpi) as usize);
            let (so, sx) = ((3.0 * dpi) as usize, (1.0 * dpi) as usize);
            // compose premultiplied BGRA: coloured glow, dark shadow, white text
            let mut px = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let k = y * w + x;
                    let sh = if y >= so && x >= sx { shadow[(y - so) * w + (x - sx)] } else { 0.0 };
                    let tx = mask[k];
                    // layers, back to front: haze, tinted glow, shadow, outline, letters
                    let ha = (haze[k] * 2.2).min(1.0).powf(1.5) * haze_a;
                    let mut a = ha;
                    let mut c = [10.0 * ha, 9.0 * ha, 20.0 * ha];
                    let gl = (glow[k] * 1.6).min(1.0) * glow_k;
                    c = [tint[0] as f32 * gl + c[0] * (1.0 - gl), tint[1] as f32 * gl + c[1] * (1.0 - gl), tint[2] as f32 * gl + c[2] * (1.0 - gl)];
                    a = gl + a * (1.0 - gl);
                    let sa = (sh * 0.85).min(1.0);
                    c = [c[0] * (1.0 - sa), c[1] * (1.0 - sa), c[2] * (1.0 - sa)];
                    a = sa + a * (1.0 - sa);
                    let ea = edge[k].min(1.0) * 0.95;
                    c = [8.0 * ea + c[0] * (1.0 - ea), 8.0 * ea + c[1] * (1.0 - ea), 14.0 * ea + c[2] * (1.0 - ea)];
                    a = ea + a * (1.0 - ea);
                    c = [255.0 * tx + c[0] * (1.0 - tx), 252.0 * tx + c[1] * (1.0 - tx), 248.0 * tx + c[2] * (1.0 - tx)];
                    a = tx + a * (1.0 - tx);
                    let o = k * 4;
                    px[o] = (c[2] * fade) as u8;
                    px[o + 1] = (c[1] * fade) as u8;
                    px[o + 2] = (c[0] * fade) as u8;
                    px[o + 3] = (a * 255.0 * fade) as u8;
                }
            }
            // your pointer follows the writing, glyph by glyph (right to left in Arabic), with a trail
            if let Some(ptr) = pointer_sprite((22.0 * dpi) as u32) {
                let written = (t * WRITE_RATE) as usize;
                // in writing order (by character), so the head is the newest word, left or right
                let mut order: Vec<&(usize, ab_glyph::GlyphId, f32, f32)> = l.glyphs.iter().filter(|g| g.0 < written).collect();
                order.sort_by_key(|g| g.0);
                let mut heads: Vec<(f32, f32)> = order.iter().map(|g| (g.2, g.3)).collect();
                let left = (t - write_time).max(0.0);
                let pf = if t < write_time { 1.0 } else { (1.0 - left / 0.7).max(0.0) } * fade;
                if pf > 0.0 && !heads.is_empty() {
                    let take = heads.len().saturating_sub(10);
                    let trail = heads.split_off(take);
                    // the fine glowing line following the pointer, like Zahra's desktop cursor:
                    // where the pointer was over the last third of a second, fading and thinning
                    if t < write_time + 0.35 {
                        let life = 0.32f32;
                        let head_at = |tt: f32| -> Option<(f32, f32)> {
                            let wr = (tt.max(0.0) * WRITE_RATE) as usize;
                            l.glyphs.iter().filter(|g| g.0 < wr).max_by_key(|g| g.0).map(|g| (g.2, g.3))
                        };
                        let steps = 24;
                        let mut prev: Option<(f32, f32)> = None;
                        for j in (0..=steps).rev() {
                            let age = j as f32 / steps as f32;
                            let Some(q) = head_at(t.min(write_time) - age * life) else { continue };
                            if let Some(pq) = prev
                                && (pq.1 - q.1).abs() < 1.0
                            {
                                let f = (1.0 - age) * (0.35 + 0.65 * (1.0 - age));
                                let col = [130 + (110.0 * f) as u8, 200, 255];
                                let n = ((q.0 - pq.0).abs() / (0.5 * dpi)).ceil().max(1.0) as i32;
                                for s in 0..=n {
                                    let x = pq.0 + (q.0 - pq.0) * s as f32 / n as f32;
                                    dot(&mut px, w, h, x + 3.0 * dpi, q.1 - 2.0 * dpi, 0.8 * dpi * (0.4 + 0.6 * f), &col, 0.6 * f * pf);
                                }
                            }
                            prev = Some(q);
                        }
                    }
                    let (gx, gy) = *trail.last().unwrap();
                    blit_sprite(&mut px, w, h, &ptr, gx as i32 + (3.0 * dpi) as i32, (gy - 2.0 * dpi) as i32, pf);
                }
            }
            let (x0, y0) = place;
            // An arrow from the orb to the words, grown in at the start.
            let orb = *ORB.lock().unwrap();
            let (w, h, x0, y0, px) = match orb {
                Some(o) => with_arrow(px, w, h, x0, y0, o, tint, t, fade, pad_px(dpi)),
                None => (w, h, x0, y0, px),
            };
            let mem = CreateCompatibleDC(Some(screen));
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
                let old = SelectObject(mem, bmp.into());
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                let pos = POINT { x: x0, y: y0 };
                let size = SIZE { cx: w as i32, cy: h as i32 };
                let src = POINT { x: 0, y: 0 };
                let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&pos), Some(&size), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
                SelectObject(mem, old);
                let _ = DeleteObject(bmp.into());
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                // the answer always sits above the orb's drawings
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            let _ = DeleteDC(mem);
        }
        ReleaseDC(None, screen);
        let _ = DestroyWindow(hwnd);
    }
}

/// The owner's mouse pointer, scaled to `h` pixels tall (premultiplied BGRA), made once.
fn pointer_sprite(h: u32) -> Option<std::sync::Arc<(Vec<u8>, usize, usize)>> {
    static CACHE: std::sync::Mutex<Option<(u32, std::sync::Arc<(Vec<u8>, usize, usize)>)>> = std::sync::Mutex::new(None);
    let mut c = CACHE.lock().ok()?;
    if let Some((ch, s)) = c.as_ref()
        && *ch == h
    {
        return Some(s.clone());
    }
    let img = image::load_from_memory(include_bytes!("../assets/pointer.png")).ok()?;
    let w = (h as f32 * img.width() as f32 / img.height() as f32).round().max(1.0) as u32;
    let img = img.resize_exact(w, h.max(1), image::imageops::FilterType::Lanczos3).into_rgba8();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for p in img.pixels() {
        let a = p[3] as u32;
        out.extend_from_slice(&[(p[2] as u32 * a / 255) as u8, (p[1] as u32 * a / 255) as u8, (p[0] as u32 * a / 255) as u8, p[3]]);
    }
    let s = std::sync::Arc::new((out, w as usize, h as usize));
    *c = Some((h, s.clone()));
    Some(s)
}

/// Draw a premultiplied BGRA sprite over a premultiplied BGRA picture, at (x, y), faded by `k`.
fn blit_sprite(px: &mut [u8], w: usize, h: usize, s: &(Vec<u8>, usize, usize), x: i32, y: i32, k: f32) {
    let (sp, sw, sh) = (&s.0, s.1, s.2);
    for j in 0..sh {
        for i in 0..sw {
            let (dx, dy) = (x + i as i32, y + j as i32);
            if dx < 0 || dy < 0 || dx as usize >= w || dy as usize >= h {
                continue;
            }
            let si = (j * sw + i) * 4;
            let a = sp[si + 3] as f32 / 255.0 * k;
            if a <= 0.0 {
                continue;
            }
            let di = (dy as usize * w + dx as usize) * 4;
            for c in 0..4 {
                px[di + c] = (sp[si + c] as f32 * k + px[di + c] as f32 * (1.0 - a)).min(255.0) as u8;
            }
        }
    }
}

/// A soft round dot in `tint` (premultiplied BGRA).
fn dot(px: &mut [u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, tint: &[u8; 3], k: f32) {
    let rr = r.ceil() as i32 + 1;
    for dy in -rr..=rr {
        for dx in -rr..=rr {
            let (x, y) = (cx as i32 + dx, cy as i32 + dy);
            if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                continue;
            }
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            let a = ((r - d + 0.5).clamp(0.0, 1.0)) * k;
            if a <= 0.0 {
                continue;
            }
            let i = (y as usize * w + x as usize) * 4;
            let c = [tint[2], tint[1], tint[0]];
            for n in 0..3 {
                px[i + n] = (c[n] as f32 * a + px[i + n] as f32 * (1.0 - a)) as u8;
            }
            px[i + 3] = (255.0 * a + px[i + 3] as f32 * (1.0 - a)) as u8;
        }
    }
}

fn pad_px(dpi: f32) -> f32 {
    28.0 * dpi
}

/// Put the text picture on a larger canvas that also reaches the orb, and draw a soft curved
/// arrow from the orb's edge to the words. Returns the new size, corner and pixels.
fn with_arrow(px: Vec<u8>, w: usize, h: usize, x0: i32, y0: i32, orb: (i32, i32, i32), tint: &[u8; 3], t: f32, fade: f32, pad: f32) -> (usize, usize, i32, i32, Vec<u8>) {
    use resvg::tiny_skia::{LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let (ox, oy, r) = orb;
    // the target: the nearest point of the text block (inside its soft margin)
    let inset = pad * 0.55;
    let (l, tp, rt, bt) = (x0 as f32 + inset, y0 as f32 + inset, (x0 + w as i32) as f32 - inset, (y0 + h as i32) as f32 - inset);
    let tx = (ox as f32).clamp(l, rt);
    let ty = (oy as f32).clamp(tp, bt);
    let (dx, dy) = (tx - ox as f32, ty - oy as f32);
    let dist = (dx * dx + dy * dy).sqrt();
    // the orb touches the words already: no arrow
    if dist < r as f32 * 1.6 {
        return (w, h, x0, y0, px);
    }
    let (ux, uy) = (dx / dist, dy / dist);
    let sx = ox as f32 + ux * (r as f32 * 1.15);
    let sy = oy as f32 + uy * (r as f32 * 1.15);
    let ex = tx - ux * 6.0;
    let ey = ty - uy * 6.0;
    // canvas: text block plus the arrow, with room for its width
    let m = 24;
    let cx0 = x0.min(sx as i32 - m).min(ex as i32 - m);
    let cy0 = y0.min(sy as i32 - m).min(ey as i32 - m);
    let cx1 = (x0 + w as i32).max(sx as i32 + m).max(ex as i32 + m);
    let cy1 = (y0 + h as i32).max(sy as i32 + m).max(ey as i32 + m);
    let (cw, ch) = ((cx1 - cx0) as usize, (cy1 - cy0) as usize);
    let Some(mut pm) = Pixmap::new(cw as u32, ch as u32) else { return (w, h, x0, y0, px) };
    // grow from the orb over 0.35 s
    let grow = (t / 0.35).clamp(0.0, 1.0);
    let grow = 1.0 - (1.0 - grow).powi(3);
    let (ax, ay) = (sx - cx0 as f32, sy - cy0 as f32);
    let (bx, by) = (ax + (ex - sx) * grow, ay + (ey - sy) * grow);
    // a gentle bend to one side
    let (nx, ny) = (-uy, ux);
    let bend = (dist * 0.12).min(60.0);
    let (qx, qy) = ((ax + bx) / 2.0 + nx * bend, (ay + by) / 2.0 + ny * bend);
    let mut pb = PathBuilder::new();
    pb.move_to(ax, ay);
    pb.quad_to(qx, qy, bx, by);
    let line = pb.finish();
    // arrow head, along the curve's end direction
    let (hx, hy) = {
        let (vx, vy) = (bx - qx, by - qy);
        let n = (vx * vx + vy * vy).sqrt().max(1e-3);
        (vx / n, vy / n)
    };
    let hs = 14.0;
    let mut hb = PathBuilder::new();
    hb.move_to(bx - hx * hs + hy * hs * 0.6, by - hy * hs - hx * hs * 0.6);
    hb.line_to(bx, by);
    hb.line_to(bx - hx * hs - hy * hs * 0.6, by - hy * hs + hx * hs * 0.6);
    let head = hb.finish();
    let a = (fade * 255.0) as u8;
    let mut dark = Paint::default();
    dark.set_color_rgba8(8, 8, 14, (a as f32 * 0.75) as u8);
    dark.anti_alias = true;
    let mut lit = Paint::default();
    lit.set_color_rgba8(tint[0].saturating_add(40), tint[1].saturating_add(40), tint[2].saturating_add(40), a);
    lit.anti_alias = true;
    for (paint, width) in [(&dark, 7.0f32), (&lit, 3.2)] {
        let st = Stroke { width, line_cap: LineCap::Round, line_join: resvg::tiny_skia::LineJoin::Round, ..Default::default() };
        if let Some(p) = &line {
            pm.stroke_path(p, paint, &st, Transform::identity(), None);
        }
        if grow > 0.6
            && let Some(p) = &head
        {
            pm.stroke_path(p, paint, &st, Transform::identity(), None);
        }
    }
    // the text picture on top (both premultiplied; tiny-skia is RGBA, ours BGRA)
    let mut out = vec![0u8; cw * ch * 4];
    for (i, p) in pm.pixels().iter().enumerate() {
        let o = i * 4;
        out[o] = p.blue();
        out[o + 1] = p.green();
        out[o + 2] = p.red();
        out[o + 3] = p.alpha();
    }
    let (offx, offy) = ((x0 - cx0) as usize, (y0 - cy0) as usize);
    for y in 0..h {
        for x in 0..w {
            let s = (y * w + x) * 4;
            let d = ((y + offy) * cw + x + offx) * 4;
            let sa = px[s + 3] as u32;
            if sa == 0 {
                continue;
            }
            for k in 0..4 {
                out[d + k] = (px[s + k] as u32 + out[d + k] as u32 * (255 - sa) / 255).min(255) as u8;
            }
        }
    }
    (cw, ch, cx0, cy0, out)
}

/// Share of bright pixels on screen in this rectangle (0 = all dark, 1 = all bright).
fn brightness(screen: windows::Win32::Graphics::Gdi::HDC, x: i32, y: i32, w: i32, h: i32) -> f32 {
    use windows::Win32::Graphics::Gdi::*;
    let (w, h) = (w.max(1), h.max(1));
    unsafe {
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let _ = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let got = GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        if got == 0 {
            return 0.0;
        }
        let (mut bright, mut n) = (0u32, 0u32);
        for px in buf.chunks_exact(4).step_by(7) {
            let lum = 0.11 * px[0] as f32 + 0.59 * px[1] as f32 + 0.3 * px[2] as f32;
            if lum > 165.0 {
                bright += 1;
            }
            n += 1;
        }
        bright as f32 / n.max(1) as f32
    }
}

/// Grow the letters by `r` pixels in every direction (for the outline stroke).
fn dilate(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut a = vec![0.0f32; src.len()];
    for y in 0..h {
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(r), (x + r).min(w - 1));
            let mut m = 0.0f32;
            for xx in x0..=x1 {
                m = m.max(src[y * w + xx]);
            }
            a[y * w + x] = m;
        }
    }
    let mut b = vec![0.0f32; src.len()];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(r), (y + r).min(h - 1));
        for x in 0..w {
            let mut m = 0.0f32;
            for yy in y0..=y1 {
                m = m.max(a[yy * w + x]);
            }
            b[y * w + x] = m;
        }
    }
    b
}

/// The open app windows on screen (visible, not minimized, not cloaked), the one in front first.
fn app_windows(skip: windows::Win32::Foundation::HWND) -> Vec<(windows::Win32::Foundation::RECT, bool)> {
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    struct Ctx {
        out: Vec<(RECT, bool)>,
        skip: HWND,
        front: HWND,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        unsafe {
            let c = &mut *(l.0 as *mut Ctx);
            if h == c.skip || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                return windows::core::BOOL(1);
            }
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW.0 != 0 || ex & WS_EX_TRANSPARENT.0 != 0 {
                return windows::core::BOOL(1);
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
            if cloaked != 0 || GetWindowTextLengthW(h) == 0 {
                return windows::core::BOOL(1);
            }
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, &mut cls);
            let cls = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
            if matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                return windows::core::BOOL(1);
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_err() {
                let _ = GetWindowRect(h, &mut r);
            }
            if r.right - r.left > 40 && r.bottom - r.top > 40 {
                c.out.push((r, h == c.front));
            }
            windows::core::BOOL(1)
        }
    }
    let mut c = Ctx { out: Vec::new(), skip, front: unsafe { GetForegroundWindow() } };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut c as *mut Ctx as isize));
    }
    c.out
}

/// What is on screen right now: the work area, open app windows and how busy each part looks.
struct Scene {
    work: windows::Win32::Foundation::RECT,
    wins: Vec<(windows::Win32::Foundation::RECT, bool)>,
    detail: Option<DetailMap>,
    orb: Option<windows::Win32::Foundation::RECT>,
}

impl Scene {
    fn look(own: windows::Win32::Foundation::HWND) -> Self {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::*;
        let mut work = RECT::default();
        let mut orb = None;
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            if let Ok(h) = FindWindowW(None, windows::core::w!("DeskDive")) {
                let mut r = RECT::default();
                if GetWindowRect(h, &mut r).is_ok() {
                    orb = Some(r);
                }
            }
        }
        let wins = app_windows(own);
        let detail = DetailMap::capture(work.left, work.top, work.right - work.left, work.bottom - work.top);
        Self { work, wins, detail, orb }
    }

    /// Top-left corner for a `w` x `h` block that covers as little of your open apps as possible
    /// (the app in front counts most), preferring the upper middle of the screen when it is free.
    /// Returns the spot, its score (lower is better) and how cluttered it is (0 = clear).
    fn pick(&self, w: i32, h: i32, last: Option<(i32, i32)>) -> ((i32, i32), f64, f64) {
        let work = self.work;
        // the same place as last time, else right beside the orb: answers don't jump around
        let pref = last.map(|(x, y)| (x.clamp(work.left, (work.right - w).max(work.left)), y.clamp(work.top, (work.bottom - h).max(work.top)))).unwrap_or_else(|| self.beside_orb(w, h));
        let area = w as f64 * h as f64;
        let overlap = |x: i32, y: i32| -> f64 {
            self.wins
                .iter()
                .map(|(r, front)| {
                    let ox = (x + w).min(r.right) - x.max(r.left);
                    let oy = (y + h).min(r.bottom) - y.max(r.top);
                    if ox > 0 && oy > 0 { (ox as f64 * oy as f64) * if *front { 4.0 } else { 1.0 } } else { 0.0 }
                })
                .sum::<f64>()
                / area
        };
        let mut best = (f64::MAX, (pref.0.max(work.left), pref.1), 1.0);
        let step = 32;
        let mut y = work.top + 16;
        while y + h <= work.bottom - 8 {
            let mut x = work.left + 16;
            while x + w <= work.right - 16 {
                let d = (((x - pref.0) as f64).powi(2) + ((y - pref.1) as f64).powi(2)).sqrt();
                // stay near the orb: a far corner of the screen is harder to find than a busy spot nearby
                if d > 700.0 {
                    x += step;
                    continue;
                }
                let busy = self.detail.as_ref().map(|m| m.mean(x - work.left, y - work.top, w, h)).unwrap_or(0.0);
                let ov = overlap(x, y);
                let score = ov * 1000.0 + busy * 2500.0 + d * 0.35;
                if score < best.0 {
                    best = (score, (x, y), ov.min(1.0) * 0.08 + busy * 2.5);
                }
                x += step;
            }
            y += step;
        }
        (best.1, best.0, best.2)
    }

    /// Next to the orb: to its left if there is room, else to its right, kept on screen.
    fn beside_orb(&self, w: i32, h: i32) -> (i32, i32) {
        let work = self.work;
        let orb = (*ORB.lock().unwrap()).map(|(x, y, r)| windows::Win32::Foundation::RECT { left: x - r, top: y - r, right: x + r, bottom: y + r }).or(self.orb);
        let gap = 40;
        let (x, y) = match orb {
            Some(r) if r.left - w - gap >= work.left => (r.left - w - gap, (r.top + r.bottom) / 2 - h / 2),
            Some(r) => (r.right + gap, (r.top + r.bottom) / 2 - h / 2),
            None => (work.right - w - 24, work.top + 24),
        };
        (x.clamp(work.left, (work.right - w).max(work.left)), y.clamp(work.top, (work.bottom - h).max(work.top)))
    }
}

/// Screen detail (brightness changes) on an 8 px grid, as a summed-area table for fast box means.
struct DetailMap {
    sum: Vec<f64>,
    gw: usize,
    gh: usize,
}

const CELL: i32 = 8;

impl DetailMap {
    fn capture(x: i32, y: i32, w: i32, h: i32) -> Option<Self> {
        use windows::Win32::Graphics::Gdi::*;
        let (gw, gh) = ((w / CELL).max(2) as usize, (h / CELL).max(2) as usize);
        let mut buf = vec![0u8; gw * gh * 4];
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, gw as i32, gh as i32);
            let old = SelectObject(mem, bmp.into());
            SetStretchBltMode(mem, HALFTONE);
            let _ = StretchBlt(mem, 0, 0, gw as i32, gh as i32, Some(screen), x, y, w, h, SRCCOPY);
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: gw as i32, biHeight: -(gh as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
                ..Default::default()
            };
            let got = GetDIBits(mem, bmp, 0, gh as u32, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            if got == 0 {
                return None;
            }
        }
        let lum: Vec<f32> = buf.chunks_exact(4).map(|p| 0.11 * p[0] as f32 + 0.59 * p[1] as f32 + 0.3 * p[2] as f32).collect();
        let mut sum = vec![0.0f64; (gw + 1) * (gh + 1)];
        for yy in 0..gh {
            for xx in 0..gw {
                let c = lum[yy * gw + xx];
                let gx = if xx + 1 < gw { (lum[yy * gw + xx + 1] - c).abs() } else { 0.0 };
                let gy = if yy + 1 < gh { (lum[(yy + 1) * gw + xx] - c).abs() } else { 0.0 };
                let v = ((gx + gy) / 64.0).min(1.0) as f64;
                sum[(yy + 1) * (gw + 1) + xx + 1] = v + sum[yy * (gw + 1) + xx + 1] + sum[(yy + 1) * (gw + 1) + xx] - sum[yy * (gw + 1) + xx];
            }
        }
        Some(Self { sum, gw, gh })
    }

    /// Average detail (0 = flat, 1 = busy) in a rectangle given in pixels from the capture's corner.
    fn mean(&self, x: i32, y: i32, w: i32, h: i32) -> f64 {
        let x0 = (x / CELL).clamp(0, self.gw as i32) as usize;
        let y0 = (y / CELL).clamp(0, self.gh as i32) as usize;
        let x1 = ((x + w) / CELL).clamp(0, self.gw as i32) as usize;
        let y1 = ((y + h) / CELL).clamp(0, self.gh as i32) as usize;
        if x1 <= x0 || y1 <= y0 {
            return 1.0;
        }
        let s = |xx: usize, yy: usize| self.sum[yy * (self.gw + 1) + xx];
        (s(x1, y1) - s(x0, y1) - s(x1, y0) + s(x0, y0)) / ((x1 - x0) * (y1 - y0)) as f64
    }
}

/// Arabic (or mixed) text drawn with real shaping: joined letters, right to left, English and
/// numbers in place. One line, coloured; returned as straight-alpha RGBA with its size.
/// Used where egui's own text cannot join Arabic letters.
pub fn text_image(text: &str, px: f32, rgb: [u8; 3], max_w: f32, bold: bool) -> Option<(Vec<u8>, usize, usize)> {
    static FONT: std::sync::OnceLock<Option<(FontVec, Vec<u8>)>> = std::sync::OnceLock::new();
    static BOLD: std::sync::OnceLock<Option<(FontVec, Vec<u8>)>> = std::sync::OnceLock::new();
    let names: &[&str] = if bold { &["segoeuib.ttf", "tahomabd.ttf", "arialbd.ttf", "segoeui.ttf"] } else { &["segoeui.ttf", "tahoma.ttf", "arial.ttf"] };
    let (font, bytes) = (if bold { &BOLD } else { &FONT })
        .get_or_init(|| {
            for name in names {
                let p = std::path::Path::new(r"C:\Windows\Fonts").join(name);
                if let Ok(b) = std::fs::read(&p)
                    && let Ok(f) = FontVec::try_from_vec(b.clone())
                {
                    return Some((f, b));
                }
            }
            None
        })
        .as_ref()?;
    let face = rustybuzz::Face::from_slice(bytes, 0)?;
    let l = layout(font, &face, text, px, max_w, 1.0);
    let (w, h) = (l.w.max(1) as usize, l.h.max(1) as usize);
    let mut a = vec![0.0f32; w * h];
    let f = font.as_scaled(PxScale::from(px));
    for (_, id, gx, gy) in &l.glyphs {
        let g = id.with_scale_and_position(f.scale(), ab_glyph::point(*gx, *gy));
        if let Some(o) = font.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|x, y, c| {
                let (px_, py) = (b.min.x as i32 + x as i32, b.min.y as i32 + y as i32);
                if px_ >= 0 && py >= 0 && (px_ as usize) < w && (py as usize) < h {
                    let k = py as usize * w + px_ as usize;
                    a[k] = (a[k] + c).min(1.0);
                }
            });
        }
    }
    let mut out = vec![0u8; w * h * 4];
    for (i, v) in a.iter().enumerate() {
        out[i * 4] = rgb[0];
        out[i * 4 + 1] = rgb[1];
        out[i * 4 + 2] = rgb[2];
        out[i * 4 + 3] = (v * 255.0) as u8;
    }
    Some((out, w, h))
}

pub fn has_arabic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c) || ('\u{0750}'..='\u{077F}').contains(&c))
}
