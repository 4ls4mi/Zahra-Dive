//! Photo "cinema": rest the pointer on a chat picture and, after a short pause, it opens large in
//! the middle of the window over a dark shade, growing out of the thumbnail. Moving off the photo
//! (with a short grace to cross the gap), scrolling away, any key, or leaving the window closes it;
//! clicking the large photo opens the full viewer. The thumbnail itself stays clickable.
//!
//! Call `hover` for each chat picture right after adding it (it needs `Sense::click`).
use crate::theme::{self, ic};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Vec2, pos2, vec2};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

/// How long the pointer rests (after really moving) before the photo opens.
const DELAY: f64 = 0.28;
/// Largest edge of the enlarged picture.
const EDGE: u32 = 2560;

static CINEMA: Mutex<Option<Cinema>> = parking_lot::const_mutex(None);
/// The last enlarged picture, so hovering it again opens at once.
static LAST: Mutex<Option<(String, egui::TextureHandle, Color32)>> = parking_lot::const_mutex(None);

type Loaded = Option<Result<(egui::ColorImage, Color32), String>>;

struct Cinema {
    thumb: egui::Id,
    path: String,
    origin: Rect,
    tex: Option<(egui::TextureHandle, Color32)>,
    loading: Option<Arc<Mutex<Loaded>>>,
    aspect: f32,
    born: f64,
    closing: Option<f64>,
    leave: Option<f64>,
    seen: u64,
    bounds: Rect,
}

#[derive(Clone, Copy, Default)]
struct Thumb {
    prev: Option<Pos2>,
    moved_at: Option<f64>,
    /// Esc, a click or a failed load: don't reopen until the pointer leaves the picture.
    dismissed: bool,
}

/// Hover zoom for one chat picture. `texture` is its on-screen picture (used for the shape), `path`
/// the picture file. Returns the response with the `tip` tooltip, left out while the enlargement is
/// showing or about to (it would sit on top of the photo).
pub fn hover(ui: &egui::Ui, response: egui::Response, texture: &egui::TextureHandle, path: &str, tip: &str) -> egui::Response {
    let ctx = ui.ctx().clone();
    hooks(&ctx);
    let t = ctx.input(|i| i.time);
    let key = response.id.with("cinema");
    let mut st: Thumb = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut busy = false;
    {
        let mut g = CINEMA.lock();
        if let Some(c) = g.as_mut()
            && c.thumb == response.id
        {
            busy = true;
            c.origin = response.rect;
            c.seen = ctx.cumulative_pass_nr();
            if response.is_pointer_button_down_on() {
                // a click on the thumbnail itself goes on to the thumbnail's own action
                g.take();
                st.dismissed = true;
            } else if !present(&ctx, c, t) {
                g.take();
                st.dismissed = true;
            }
        }
    }

    if response.hovered() && !busy {
        let (pos, scrolled, buttons, focused) = ctx.input(|i| (i.pointer.hover_pos(), i.smooth_scroll_delta != Vec2::ZERO, i.pointer.any_down(), i.focused));
        if scrolled || buttons {
            // scrolling a picture under a still pointer must never summon it
            st.moved_at = None;
            st.prev = None;
        } else if let Some(p) = pos {
            if let Some(last) = st.prev
                && (p - last).length_sq() >= 4.0
                && st.moved_at.is_none()
                && !st.dismissed
            {
                st.moved_at = Some(t);
            }
            st.prev = Some(p);
        }
        if let Some(at) = st.moved_at {
            busy = true;
            let free = CINEMA.lock().is_none() && !crate::viewer::is_open();
            if t - at >= DELAY {
                st.moved_at = None;
                if free && focused && !buttons {
                    start(&ctx, response.id, response.rect, texture, path);
                    st.dismissed = true; // closing must not immediately reopen the same picture
                }
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(DELAY - (t - at) + 0.01));
            }
        }
    } else if !response.hovered() {
        st.prev = None;
        st.moved_at = None;
        st.dismissed = false;
    }
    ctx.data_mut(|d| d.insert_temp(key, st));
    if busy { response } else { response.on_hover_text(tip) }
}

fn start(ctx: &egui::Context, thumb: egui::Id, origin: Rect, small: &egui::TextureHandle, path: &str) {
    let s = small.resolution_vec2();
    let mut c = Cinema {
        thumb,
        path: path.to_string(),
        origin,
        tex: None,
        loading: None,
        aspect: s.x / s.y.max(1.0),
        born: 0.0,
        closing: None,
        leave: None,
        seen: ctx.cumulative_pass_nr(),
        bounds: Rect::NOTHING,
    };
    if let Some((p, tex, glow)) = LAST.lock().as_ref()
        && p == path
    {
        c.aspect = tex.aspect_ratio();
        c.tex = Some((tex.clone(), *glow));
        c.born = ctx.input(|i| i.time);
    } else {
        let screen = ctx.content_rect();
        let edge = ((screen.width().max(screen.height()) * ctx.pixels_per_point()) as u32).clamp(640, EDGE);
        let slot = Arc::new(Mutex::new(None));
        let (out, cx, p) = (slot.clone(), ctx.clone(), path.to_string());
        let _ = std::thread::Builder::new().name("cinema-decode".into()).spawn(move || {
            *out.lock() = Some(read_preview(&p, edge));
            cx.request_repaint();
        });
        c.loading = Some(slot);
    }
    *CINEMA.lock() = Some(c);
}

/// The picture at most `edge` pixels on its long side, and its average colour for the edge light.
fn read_preview(path: &str, edge: u32) -> Result<(egui::ColorImage, Color32), String> {
    let im = image::open(path).map_err(|e| e.to_string())?;
    let im = if im.width().max(im.height()) > edge { im.resize(edge, edge, image::imageops::FilterType::Triangle) } else { im };
    let rgba = im.to_rgba8();
    let tiny = image::imageops::thumbnail(&rgba, 1, 1);
    let [r, g, b, _] = tiny.get_pixel(0, 0).0;
    Ok((egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()), Color32::from_rgb(r, g, b)))
}

fn ease(x: f64) -> f32 {
    egui::emath::easing::cubic_out(x.clamp(0.0, 1.0) as f32)
}

fn near(c: &Cinema, p: Pos2) -> bool {
    c.bounds.expand2(vec2(46.0, 28.0)).contains(p) || c.origin.contains(p)
}

/// Draw (or keep waiting for) the enlarged photo. False when it should go away.
fn present(ctx: &egui::Context, c: &mut Cinema, t: f64) -> bool {
    if let Some(slot) = &c.loading {
        let r = slot.lock().take();
        if let Some(r) = r {
            c.loading = None;
            match r {
                Ok((img, glow)) => {
                    let tex = ctx.load_texture("cinema", img, egui::TextureOptions::LINEAR);
                    c.aspect = tex.aspect_ratio();
                    *LAST.lock() = Some((c.path.clone(), tex.clone(), glow));
                    c.tex = Some((tex, glow));
                    c.born = t;
                }
                Err(_) => return false, // missing, busy or unsupported: the click still works
            }
        }
    }
    let Some((tex, glow)) = c.tex.clone() else {
        // still loading: give up if the pointer has left the thumbnail
        return ctx.pointer_hover_pos().is_some_and(|p| c.origin.contains(p));
    };
    if crate::viewer::is_open() {
        return false;
    }

    // layout: centred, about three quarters of the window
    let screen = ctx.content_rect();
    let mut w = (screen.width() * 0.76).min(screen.width() - 100.0).max(1.0);
    let mut h = (screen.height() * 0.78).min(screen.height() - 60.0).max(1.0);
    w = w.min(h * c.aspect);
    h = w / c.aspect.max(0.01);
    c.bounds = Rect::from_center_size(screen.center(), vec2(w, h));

    // fade and grow out of the thumbnail; fade out when closing
    let enter = ease((t - c.born) / 0.215);
    let alpha = match c.closing {
        Some(at) => {
            let k = ((t - at) / 0.135) as f32;
            if k >= 1.0 {
                return false;
            }
            (1.0 - k) * enter
        }
        None => enter,
    };
    if enter < 1.0 || c.closing.is_some() {
        ctx.request_repaint();
    }
    let start = (c.origin.width() / w).max(c.origin.height() / h).clamp(0.25, 0.96);
    let scale = start + (1.0 - start) * enter;
    let offset = (c.origin.center() - screen.center()) * (1.0 - enter);
    let photo = Rect::from_center_size(c.bounds.center() + offset, c.bounds.size() * scale);

    // leaving: a short grace lets the pointer cross the gap between the thumbnail and the photo
    let pointer = ctx.pointer_hover_pos();
    match pointer {
        Some(p) if near(c, p) => c.leave = None,
        _ if c.closing.is_none() => {
            let at = *c.leave.get_or_insert(t);
            if t - at >= 0.18 {
                c.closing = Some(t);
            } else {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
        _ => {}
    }
    let over_thumb = pointer.is_some_and(|p| c.origin.contains(p));
    let mut open = false;
    let mut close = false;
    egui::Area::new(egui::Id::unique("photo-cinema"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        // the thumbnail underneath stays hoverable and clickable
        .interactable(!over_thumb && c.closing.is_none())
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let hit = ui.interact(screen, egui::Id::unique("photo-cinema-shade"), Sense::click());
            let p = ui.painter();
            p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(2, 4, 10, (0xCE as f32 * alpha) as u8));
            // a soft light in the picture's own colour around its edge
            let light = egui::epaint::Shadow { offset: [0, 0], blur: 56, spread: 4, color: glow.gamma_multiply(0.5 * alpha) };
            p.add(light.as_shape(photo, CornerRadius::same(12)));
            p.add(egui::Shape::Rect(
                egui::epaint::RectShape::filled(photo, CornerRadius::same(12), Color32::WHITE.gamma_multiply(alpha)).with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))),
            ));
            if photo.contains(pointer.unwrap_or(Pos2::ZERO)) && !over_thumb {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if hit.clicked() {
                if hit.interact_pointer_pos().is_some_and(|p| c.bounds.contains(p)) {
                    open = true;
                } else {
                    close = true;
                }
            }
            let x = Rect::from_min_size(pos2(c.bounds.right() + 3.0, (c.bounds.top() - 12.0).max(screen.top())), vec2(42.0, 42.0));
            if c.closing.is_none() && enter > 0.5 {
                let b = ui.put(x, egui::Button::new(theme::icon(ic::CLOSE, 18.0).color(theme::DANGER)).corner_radius(CornerRadius::same(10)));
                if b.on_hover_text("Close preview (Esc)").clicked() {
                    close = true;
                }
            }
        });
    if open {
        crate::viewer::open(ctx, &c.path);
        return false;
    }
    if close && c.closing.is_none() {
        c.closing = Some(t);
    }
    true
}

/// At the start of each pass: drop a photo whose thumbnail is no longer drawn, and close it on
/// a key, on the wheel away from the photo, when the window loses focus or the pointer leaves it.
fn hooks(ctx: &egui::Context) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| ctx.on_begin_pass("photo-cinema", Arc::new(|ui: &mut egui::Ui| begin(ui.ctx()))));
}

fn begin(ctx: &egui::Context) {
    if ctx.viewport_id() != egui::ViewportId::ROOT {
        return;
    }
    let mut g = CINEMA.lock();
    let Some(c) = g.as_mut() else { return };
    if ctx.cumulative_pass_nr() > c.seen + 2 {
        g.take();
        return;
    }
    if c.tex.is_none() || c.closing.is_some() {
        return;
    }
    let t = ctx.input(|i| i.time);
    let mut drop_now = false;
    ctx.input_mut(|i| {
        if !i.focused || !i.pointer.has_pointer() {
            drop_now = true;
            return;
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
            c.closing = Some(t);
            return;
        }
        if i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. })) {
            drop_now = true;
            return;
        }
        if i.smooth_scroll_delta != Vec2::ZERO || i.zoom_delta() != 1.0 {
            if i.pointer.hover_pos().is_some_and(|p| near(c, p)) {
                i.smooth_scroll_delta = Vec2::ZERO; // the chat stays put under the photo
            } else {
                drop_now = true;
            }
        }
    });
    if drop_now {
        g.take();
    }
}
