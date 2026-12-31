//! The chat wallpaper: a colour, the default doodles over it, or an image of
//! the reader's own in place of both.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

use egui::{Color32, ColorImage, Rect, TextureHandle, TextureOptions, Vec2, pos2};

/// The default doodle tile, drawn from Lucide icons (ISC, see
/// `assets/icons/LICENSE.txt`). It is embedded so the wallpaper works offline
/// and does not depend on a third-party request at runtime.
const DEFAULT_SVG: &[u8] = include_bytes!("../assets/wallpaper.svg");

/// The longest side a wallpaper image keeps, which bounds its texture to about
/// 26 MB even for a square picture while staying sharp on a 1440p display.
pub const MAX_SIDE: u32 = 2560;

/// The extensions a copied wallpaper image may have.
const EXTENSIONS: [&str; 4] = ["jpg", "png", "webp", "gif"];

#[derive(Clone, Default)]
struct Cache(Arc<Mutex<Option<TextureHandle>>>);

/// The uploaded custom image and which image it was made from.
#[derive(Clone)]
struct ImageTexture {
    generation: u64,
    texture: TextureHandle,
}

/// What the conversation shows behind its bubbles.
#[derive(Clone)]
pub struct Look {
    /// The background colour, with the Theme choice already resolved.
    pub color: Color32,
    /// Only monochrome waves take the accent. Photos keep their colours.
    pub waves: Option<Color32>,
    /// Whether the doodles are drawn over the colour.
    pub doodles: bool,
    /// A decoded image of the reader's, which wins over colour and doodles.
    pub image: Option<Ready>,
    /// True while a requested image is still decoding off-thread, so animated
    /// painters keep showing the previous wallpaper instead of flashing black.
    pub image_loading: bool,
    /// Darkness veil painted over the wallpaper (`0.0..=0.8`).
    pub dim: f32,
}

const TRANSITION_DURATION: f64 = 0.28;
const MAX_CACHED_TEXTURES: usize = 6;

pub fn window_transition_id() -> egui::Id {
    egui::Id::unique("window-wallpaper-transition")
}

pub fn chat_transition_id() -> egui::Id {
    egui::Id::unique("chat-wallpaper-transition")
}

/// Paint the wallpaper over the conversation panel with a smooth crossfade.
pub fn paint_animated(ui: &egui::Ui, look: &Look, id: egui::Id) {
    paint_rect_animated(ui, ui.max_rect(), look, id);
}

#[derive(Clone)]
enum SnapshotKind {
    Solid {
        color: Color32,
        doodles: bool,
    },
    Waves {
        color: Color32,
        accent: Color32,
    },
    Image {
        color: Color32,
        generation: u64,
        texture: TextureHandle,
    },
}

impl SnapshotKind {
    fn same_as(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Solid {
                    color: a,
                    doodles: da,
                },
                Self::Solid {
                    color: b,
                    doodles: db,
                },
            ) => a == b && da == db,
            (
                Self::Waves {
                    color: ca,
                    accent: aa,
                },
                Self::Waves {
                    color: cb,
                    accent: ab,
                },
            ) => ca == cb && aa == ab,
            (
                Self::Image {
                    generation: ga, ..
                },
                Self::Image {
                    generation: gb, ..
                },
            ) => ga == gb,
            _ => false,
        }
    }

    fn paint(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        alpha: f32,
    ) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.001 {
            return;
        }
        match self {
            Self::Solid { color, doodles } => {
                painter.rect_filled(rect, 0.0, color.gamma_multiply(a));
                if *doodles {
                    paint_doodles(ui, painter, rect, *color, a);
                }
            }
            Self::Waves { color, accent } => {
                painter.rect_filled(rect, 0.0, color.gamma_multiply(a));
                paint_waves_alpha(ui, rect, *accent, a);
            }
            Self::Image {
                color, texture, ..
            } => {
                // Only draw the backdrop colour when painting the base image at
                // full opacity; drawing it during a crossfade washes a solid
                // colour tint over the outgoing wallpaper and causes a flash.
                if a >= 0.999 {
                    painter.rect_filled(rect, 0.0, *color);
                }
                let uv = cover_uv(texture.resolution_vec2(), rect.size());
                let tint = if a >= 0.999 {
                    Color32::WHITE
                } else {
                    Color32::from_white_alpha((a * 255.0).round() as u8)
                };
                painter.image(texture.id(), rect, uv, tint);
            }
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    kind: SnapshotKind,
    dim: f32,
}

impl Snapshot {
    fn interpolate(&self, other: &Self, t: f32) -> Option<Self> {
        let dim = self.dim + (other.dim - self.dim) * t;
        match (&self.kind, &other.kind) {
            (
                SnapshotKind::Image {
                    color: ca,
                    generation: ga,
                    ..
                },
                SnapshotKind::Image {
                    color: cb,
                    generation: gb,
                    texture: tb,
                },
            ) if ga == gb => Some(Self {
                kind: SnapshotKind::Image {
                    color: crate::theme::blend(*ca, *cb, t),
                    generation: *ga,
                    texture: tb.clone(),
                },
                dim,
            }),
            (
                SnapshotKind::Waves {
                    color: ca,
                    accent: aa,
                },
                SnapshotKind::Waves {
                    color: cb,
                    accent: ab,
                },
            ) => Some(Self {
                kind: SnapshotKind::Waves {
                    color: crate::theme::blend(*ca, *cb, t),
                    accent: crate::theme::blend(*aa, *ab, t),
                },
                dim,
            }),
            (
                SnapshotKind::Solid {
                    color: ca,
                    doodles: da,
                },
                SnapshotKind::Solid {
                    color: cb,
                    doodles: db,
                },
            ) if da == db => Some(Self {
                kind: SnapshotKind::Solid {
                    color: crate::theme::blend(*ca, *cb, t),
                    doodles: *da,
                },
                dim,
            }),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct TransitionState {
    from: Option<Snapshot>,
    to: Snapshot,
    started: f64,
}

/// Paint the wallpaper into `rect` with smooth transitions between chats,
/// keeping the previous frame visible while a new wallpaper image decodes.
pub fn paint_rect_animated(ui: &egui::Ui, rect: Rect, look: &Look, id: egui::Id) {
    if cfg!(test) {
        paint_rect(ui, rect, look);
        return;
    }
    let dim = look.dim.clamp(0.0, 0.8);
    let target = if look.image_loading {
        None
    } else if let Some(ready) = &look.image {
        image_texture(ui.ctx(), ready).map(|texture| Snapshot {
            kind: SnapshotKind::Image {
                color: look.color,
                generation: ready.generation,
                texture,
            },
            dim,
        })
    } else {
        ui.ctx()
            .data_mut(|data| data.remove::<ImageTexture>(image_texture_id()));
        let kind = if let Some(accent) = look.waves {
            SnapshotKind::Waves {
                color: look.color,
                accent,
            }
        } else {
            SnapshotKind::Solid {
                color: look.color,
                doodles: look.doodles,
            }
        };
        Some(Snapshot { kind, dim })
    };

    let prev_state = ui.ctx().data(|data| data.get_temp::<TransitionState>(id));
    let now = ui.ctx().input(|input| input.time);
    let mut state = match (prev_state, target) {
        (Some(st), None) => st,
        (None, None) => {
            paint_rect(ui, rect, look);
            return;
        }
        (None, Some(target)) => TransitionState {
            from: None,
            to: target,
            started: now,
        },
        (Some(mut st), Some(target)) => {
            if !st.to.kind.same_as(&target.kind) || (st.to.dim - target.dim).abs() > 0.005 {
                let current_from = if let Some(from) = &st.from {
                    let raw = ((now - st.started) / TRANSITION_DURATION).clamp(0.0, 1.0) as f32;
                    let ease = 1.0 - (1.0 - raw).powi(3);
                    from.interpolate(&st.to, ease).unwrap_or_else(|| st.to.clone())
                } else {
                    st.to.clone()
                };
                st.from = Some(current_from);
                st.to = target;
                st.started = now;
            } else {
                // Identical wallpaper and dimming: keep the current state
                // untouched so switching chats never restarts or flashes it.
                st.to = target;
            }
            st
        }
    };

    let painter = ui.painter().with_clip_rect(rect);
    let veil_dim = if let Some(from) = &state.from {
        let raw = ((now - state.started) / TRANSITION_DURATION).clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - raw).powi(3);
        if let Some(mid) = from.interpolate(&state.to, ease) {
            mid.kind.paint(ui, &painter, rect, 1.0);
        } else {
            match (&from.kind, &state.to.kind) {
                (
                    SnapshotKind::Solid {
                        color: ca,
                        doodles: da,
                    },
                    SnapshotKind::Solid {
                        color: cb,
                        doodles: db,
                    },
                ) if ca == cb && da != db => {
                    painter.rect_filled(rect, 0.0, *ca);
                    let doodle_alpha = if *db { ease } else { 1.0 - ease };
                    paint_doodles(ui, &painter, rect, *ca, doodle_alpha);
                }
                _ => {
                    from.kind.paint(ui, &painter, rect, 1.0);
                    state.to.kind.paint(ui, &painter, rect, ease);
                }
            }
        }
        let dim = from.dim + (state.to.dim - from.dim) * ease;
        if raw >= 1.0 {
            state.from = None;
        } else {
            crate::motion::request_frame(ui.ctx());
        }
        dim
    } else {
        state.to.kind.paint(ui, &painter, rect, 1.0);
        state.to.dim
    };

    let veil_dim = veil_dim.clamp(0.0, 0.8);
    if veil_dim > 0.001 {
        painter.rect_filled(
            rect,
            0.0,
            Color32::from_black_alpha((veil_dim * 255.0).round() as u8),
        );
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, state));
}

/// Paint the wallpaper over the conversation panel.
pub fn paint(ui: &egui::Ui, look: &Look) {
    paint_rect(ui, ui.max_rect(), look);
}

/// Paint the wallpaper into a bounded rectangle: the image cover-fitted if
/// there is one, otherwise the colour with the SVG's intrinsic 374 x 666
/// logical-pixel doodle tile repeated in both axes.
pub fn paint_rect(ui: &egui::Ui, rect: Rect, look: &Look) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, look.color);
    paint_background(ui, &painter, rect, look);
    let dim = look.dim.clamp(0.0, 0.8);
    if dim > 0.001 {
        painter.rect_filled(
            rect,
            0.0,
            Color32::from_black_alpha((dim * 255.0).round() as u8),
        );
    }
}

/// Paint the wallpaper into a rounded rectangle (used by the Settings live preview).
pub fn paint_rect_rounded(ui: &egui::Ui, rect: Rect, radius: egui::CornerRadius, look: &Look) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, radius, look.color);
    if let Some(image) = &look.image {
        if let Some(texture) = image_texture(ui.ctx(), image) {
            let uv = cover_uv(texture.resolution_vec2(), rect.size());
            egui::Image::from_texture(&texture)
                .uv(uv)
                .fit_to_exact_size(rect.size())
                .corner_radius(radius)
                .paint_at(ui, rect);
        }
    } else {
        paint_background(ui, &painter, rect, look);
    }
    let dim = look.dim.clamp(0.0, 0.8);
    if dim > 0.001 {
        painter.rect_filled(
            rect,
            radius,
            Color32::from_black_alpha((dim * 255.0).round() as u8),
        );
    }
}

fn paint_background(ui: &egui::Ui, painter: &egui::Painter, rect: Rect, look: &Look) {
    match &look.image {
        Some(image) => {
            // Without a texture the image is being decoded again for this
            // window: the colour stands in for a moment.
            if let Some(texture) = image_texture(ui.ctx(), image) {
                let uv = cover_uv(texture.resolution_vec2(), rect.size());
                painter.image(texture.id(), rect, uv, Color32::WHITE);
            }
            return;
        }
        None => {
            // Clear only the active slot so the small LRU texture cache stays
            // warm when switching between chats.
            ui.ctx()
                .data_mut(|data| data.remove::<ImageTexture>(image_texture_id()));
        }
    }

    if let Some(accent) = look.waves {
        paint_waves(ui, rect, accent);
        return;
    }

    if !look.doodles {
        return;
    }

    paint_doodles(ui, painter, rect, look.color, 1.0);
}

fn paint_doodles(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    color: Color32,
    alpha: f32,
) {
    let Some(texture) = texture(ui.ctx()) else {
        return;
    };

    let tile = texture.resolution_vec2();
    if tile.x <= 0.0 || tile.y <= 0.0 {
        return;
    }

    let mut line = doodle_ink(color);
    if alpha < 0.999 {
        line = line.gamma_multiply(alpha.clamp(0.0, 1.0));
    }
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let origin = pos2(0.0, 0.0);
    let first_x = origin.x + (rect.left() - origin.x).div_euclid(tile.x) * tile.x;
    let first_y = origin.y + (rect.top() - origin.y).div_euclid(tile.y) * tile.y;

    let mut y = first_y;
    while y < rect.bottom() {
        let mut x = first_x;
        while x < rect.right() {
            let tile_rect = Rect::from_min_size(pos2(x, y), tile);
            if tile_rect.intersects(rect) {
                painter.image(texture.id(), tile_rect, uv, line);
            }
            x += tile.x;
        }
        y += tile.y;
    }
}

/// The bounded asynchronous image loader shares one texture across accents.
pub(crate) fn paint_waves(ui: &egui::Ui, rect: Rect, accent: Color32) {
    paint_waves_alpha(ui, rect, accent, 1.0);
}

pub(crate) fn paint_waves_alpha(ui: &egui::Ui, rect: Rect, accent: Color32, alpha: f32) {
    if !rect.is_positive() || !ui.is_rect_visible(rect) || alpha <= 0.001 {
        return;
    }
    let mut tint = crate::theme::blend(accent, Color32::WHITE, 0.25);
    if alpha < 0.999 {
        tint = tint.gamma_multiply(alpha.clamp(0.0, 1.0));
    }
    egui::Image::from_bytes(
        "bytes://niwami-liquid.png",
        include_bytes!("../assets/liquid.png").as_slice(),
    )
    .uv(cover_uv(Vec2::splat(1.0), rect.size()))
    .tint(tint)
    .show_loading_spinner(false)
    .paint_at(ui, rect);
}

/// How far a doodle line's luma stands below a light background, as in
/// WhatsApp Web's default light wallpaper: its beige doodle tile (ink
/// rgb(156, 105, 72)) at opacity 0.1 over #F5F1EB.
const DARK_INK_STEP: f32 = 12.8;
const LIGHT_INK_STEP: f32 = 14.0;

/// The doodles' tint over `background`: whichever of near-black or white
/// stands further from it, as opaque as it takes to differ from the
/// background by WhatsApp's own step. Any theme colour then shows the doodles
/// as faintly as WhatsApp's default wallpapers do, mid-tones included.
pub fn doodle_ink(background: Color32) -> Color32 {
    const DARK_INK: u8 = 30;
    const LIGHT_INK: u8 = 255;
    let luma = 0.2126 * f32::from(background.r())
        + 0.7152 * f32::from(background.g())
        + 0.0722 * f32::from(background.b());
    let (ink, step) = if luma - f32::from(DARK_INK) > f32::from(LIGHT_INK) - luma {
        (DARK_INK, -DARK_INK_STEP)
    } else {
        (LIGHT_INK, LIGHT_INK_STEP)
    };
    // The ink chosen is always the further one, at least half of 225 away,
    // so the alpha stays under a tenth.
    let ideal = step / (f32::from(ink) - luma) * 255.0;
    // egui stores and blends the tint premultiplied, rounded to a byte, so a
    // step this small is kept by whichever neighbouring alpha draws closer.
    let tint = |alpha: f32| Color32::from_rgba_unmultiplied(ink, ink, ink, alpha as u8);
    let drawn = |tint: Color32| f32::from(tint.r()) - f32::from(tint.a()) / 255.0 * luma;
    let (lower, upper) = (tint(ideal.floor()), tint(ideal.ceil()));
    if (drawn(lower) - step).abs() <= (drawn(upper) - step).abs() {
        lower
    } else {
        upper
    }
}

/// The part of an image of `image` size that covers `area` while keeping its
/// aspect ratio: the whole of its shorter dimension, centred on the longer.
pub fn cover_uv(image: Vec2, area: Vec2) -> Rect {
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if image.x <= 0.0 || image.y <= 0.0 || area.x <= 0.0 || area.y <= 0.0 {
        return full;
    }
    let image_aspect = image.x / image.y;
    let area_aspect = area.x / area.y;
    if image_aspect > area_aspect {
        let visible = area_aspect / image_aspect;
        let left = (1.0 - visible) / 2.0;
        Rect::from_min_max(pos2(left, 0.0), pos2(left + visible, 1.0))
    } else {
        let visible = image_aspect / area_aspect;
        let top = (1.0 - visible) / 2.0;
        Rect::from_min_max(pos2(0.0, top), pos2(1.0, top + visible))
    }
}

fn image_texture_id() -> egui::Id {
    egui::Id::unique("chat-wallpaper-image")
}

fn image_cache_id() -> egui::Id {
    egui::Id::unique("chat-wallpaper-image-cache")
}

/// The custom image's texture, uploaded once per image and window. A small LRU
/// cache keeps recently viewed chat wallpapers on the GPU so switching chats
/// never flashes black while re-decoding from disk.
fn image_texture(ctx: &egui::Context, ready: &Ready) -> Option<TextureHandle> {
    let cached = ctx.data(|data| data.get_temp::<ImageTexture>(image_texture_id()));
    if let Some(cached) = cached.filter(|cached| cached.generation == ready.generation) {
        return Some(cached.texture);
    }
    let lru_hit = ctx.data_mut(|data| {
        let cache = data.get_temp_mut_or_default::<Vec<ImageTexture>>(image_cache_id());
        let pos = cache
            .iter()
            .position(|entry| entry.generation == ready.generation)?;
        let entry = cache.remove(pos);
        cache.push(entry.clone());
        Some(entry)
    });
    if let Some(entry) = lru_hit {
        ctx.data_mut(|data| {
            data.insert_temp(image_texture_id(), entry.clone());
        });
        return Some(entry.texture);
    }
    let image = {
        let mut shared = ready.shared.lock().unwrap_or_else(|p| p.into_inner());
        if shared.generation != ready.generation {
            return None;
        }
        match shared.image.take() {
            Some(image) => image,
            None => {
                if !std::mem::replace(&mut shared.wanted, true) {
                    ctx.request_repaint();
                }
                return None;
            }
        }
    };
    let options = TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..TextureOptions::LINEAR
    };
    let texture = ctx.load_texture("chat-wallpaper-image", image, options);
    let entry = ImageTexture {
        generation: ready.generation,
        texture: texture.clone(),
    };
    ctx.data_mut(|data| {
        data.insert_temp(image_texture_id(), entry.clone());
        let cache = data.get_temp_mut_or_default::<Vec<ImageTexture>>(image_cache_id());
        cache.retain(|existing| existing.generation != entry.generation);
        cache.push(entry);
        while cache.len() > MAX_CACHED_TEXTURES {
            cache.remove(0);
        }
    });
    Some(texture)
}

/// Drops the custom image's texture cache and clears wallpaper transition state.
pub fn forget_image(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<ImageTexture>(image_texture_id());
        data.remove::<Vec<ImageTexture>>(image_cache_id());
        data.remove::<TransitionState>(window_transition_id());
        data.remove::<TransitionState>(chat_transition_id());
    });
}

/// The textures a window holds for the custom image and the doodle tile, for
/// telling them apart in painted shapes.
#[cfg(test)]
pub(crate) fn texture_ids(ctx: &egui::Context) -> (Option<egui::TextureId>, egui::TextureId) {
    let image = ctx.data(|data| data.get_temp::<ImageTexture>(image_texture_id()));
    let doodles = texture(ctx).expect("the doodle tile renders");
    (image.map(|image| image.texture.id()), doodles.id())
}

fn texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let cache = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Cache>(egui::Id::unique("chat-wallpaper"))
            .clone()
    });
    let mut cached = cache
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(texture) = cached.as_ref() {
        return Some(texture.clone());
    }

    let image = rasterize()?;
    let texture = ctx.load_texture("chat-wallpaper", image, TextureOptions::LINEAR);
    *cached = Some(texture.clone());
    Some(texture)
}

fn rasterize() -> Option<ColorImage> {
    // The source uses currentColor. Render a white mask once, then use the
    // painter tint to adapt the line colour and opacity to the active theme.
    let source = String::from_utf8_lossy(DEFAULT_SVG).replace("currentColor", "#ffffff");
    let tree =
        resvg::usvg::Tree::from_data(source.as_bytes(), &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let width = size.width().round() as u32;
    let height = size.height().round() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect::<Vec<u8>>();
    Some(ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        &rgba,
    ))
}

/// The wallpaper image named in the settings, decoded off the interface
/// thread. A file that is missing or cannot be decoded leaves the colour in
/// place and is not tried again until the setting changes.
///
/// The decoded pixels only wait here for a window to upload them, and go
/// with the upload: a window opened later has the file decoded again.
#[derive(Default)]
pub struct CustomImage {
    accent: Option<[u8; 3]>,
    /// The file last asked for.
    path: Option<PathBuf>,
    /// Generation of the currently active image (shared by identical bytes).
    generation: u64,
    /// Monotonic generation counter so reused generations never cause collisions.
    next_generation: u64,
    /// Whether the file decoded, so the conversation draws it.
    decoded: bool,
    /// Generation and accent remembered per path so switching back to a
    /// recently viewed chat hits the GPU texture cache immediately.
    seen: std::collections::HashMap<PathBuf, (u64, Option<[u8; 3]>)>,
    /// Content hashes (SHA-256 of raw file bytes) so identical wallpapers
    /// saved under separate per-chat paths share one generation and never blink.
    by_hash: std::collections::HashMap<[u8; 32], (u64, Option<[u8; 3]>)>,
    shared: Arc<Mutex<Shared>>,
    pending: Option<mpsc::Receiver<Result<(ColorImage, [u8; 32]), String>>>,
}

/// The pixels on their way to a window's texture.
#[derive(Default)]
struct Shared {
    /// The generation the pixels and the request are for.
    generation: u64,
    image: Option<Arc<ColorImage>>,
    /// A window has no texture and found no pixels: decode the file again.
    wanted: bool,
}

/// A decoded wallpaper image, for the windows to upload.
#[derive(Clone)]
pub struct Ready {
    generation: u64,
    shared: Arc<Mutex<Shared>>,
}

/// Sample once before upload. Group colours by hue so complementary
/// regions don't cancel each other out. Ignore grey and transparent pixels.
fn image_accent(image: &ColorImage) -> Option<[u8; 3]> {
    let pixels = image.pixels();
    let mut bins = [[0_u64; 4]; 24];
    for &pixel in pixels.iter().step_by(pixels.len().div_ceil(4096).max(1)) {
        if pixel.a() < 128 {
            continue;
        }
        let [r, g, b, _] = pixel.to_srgba_unmultiplied();
        let strength = r.max(g).max(b) - r.min(g).min(b);
        if strength < 24 {
            continue;
        }
        let hue = egui::ecolor::Hsva::from(pixel).h;
        let index = ((hue * 24.0).round() as usize) % bins.len();
        for (total, value) in bins[index].iter_mut().zip([r, g, b, 1]) {
            *total += u64::from(value) * u64::from(strength);
        }
    }
    let [r, g, b, w] = bins.into_iter().max_by_key(|bin| bin[3])?;
    (w > 0).then(|| [r, g, b].map(|v| (v / w) as u8))
}

impl CustomImage {
    pub(crate) fn accent(&self) -> Option<[u8; 3]> {
        self.accent
    }

    /// Follows the setting: decodes a newly named file on a thread, drops the
    /// image when the setting is cleared, and collects a finished decode.
    pub fn sync(&mut self, wanted: Option<&Path>, waker: &crate::backend::Waker) {
        let again =
            self.pending.is_none() && self.decoded && std::mem::take(&mut self.lock().wanted);
        if self.path.as_deref() != wanted || again {
            let path_changed = self.path.as_deref() != wanted;
            if path_changed {
                self.path = wanted.map(Path::to_path_buf);
                self.pending = None;
                if let Some(path) = self.path.clone() {
                    if let Some(&(generation, accent)) = self.seen.get(&path) {
                        self.generation = generation;
                        self.accent = accent;
                        self.decoded = true;
                        *self.lock() = Shared {
                            generation,
                            image: None,
                            wanted: false,
                        };
                        return;
                    }
                    // Keep the previous accent while decoding so Auto accent
                    // does not flicker to default mid-switch.
                    self.next_generation += 1;
                    self.generation = self.next_generation;
                    self.decoded = false;
                    *self.lock() = Shared {
                        generation: self.generation,
                        ..Shared::default()
                    };
                } else {
                    self.accent = None;
                    self.next_generation += 1;
                    self.generation = self.next_generation;
                    self.decoded = false;
                    *self.lock() = Shared {
                        generation: self.generation,
                        ..Shared::default()
                    };
                }
            }
            self.pending = None;
            if let Some(path) = self.path.clone() {
                let (sender, receiver) = mpsc::channel();
                let waker = waker.clone();
                let spawned = std::thread::Builder::new()
                    .name("wallpaper-image".into())
                    .spawn(move || {
                        let _ = sender.send(decode_with_hash(&path));
                        waker.wake();
                    });
                match spawned {
                    Ok(_) => self.pending = Some(receiver),
                    Err(error) => log::debug!("could not start decoding the wallpaper: {error}"),
                }
            }
        }
        let Some(pending) = &self.pending else {
            return;
        };
        match pending.try_recv() {
            Ok(Ok((image, hash))) => {
                let (generation, accent) = if let Some(&(existing_gen, existing_accent)) =
                    self.by_hash.get(&hash)
                {
                    (existing_gen, existing_accent)
                } else {
                    let accent = image_accent(&image);
                    self.by_hash.insert(hash, (self.generation, accent));
                    (self.generation, accent)
                };
                self.generation = generation;
                self.accent = accent;
                if let Some(path) = &self.path {
                    self.seen.insert(path.clone(), (generation, accent));
                }
                let mut shared = self.lock();
                shared.generation = generation;
                shared.image = Some(Arc::new(image));
                // A window that asked while this decode ran is answered by it.
                shared.wanted = false;
                drop(shared);
                self.decoded = true;
                self.pending = None;
            }
            Ok(Err(error)) => {
                if let Some(path) = &self.path {
                    self.seen.remove(path);
                }
                let name = self
                    .path
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                log::debug!("wallpaper image {name} is not shown: {error}");
                // Not tried again until the setting changes, even by a window that has no
                // texture: it draws the colour.
                self.accent = None;
                self.decoded = false;
                *self.lock() = Shared {
                    generation: self.generation,
                    ..Shared::default()
                };
                self.pending = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
        }
    }

    /// Decodes the file again at the next [`Self::sync`], for a new image
    /// copied over the old one's name.
    pub fn reload(&mut self) {
        // A decode from the previous account must not set the new accent.
        self.pending = None;
        self.path = None;
        self.accent = None;
        self.decoded = false;
        self.seen.clear();
        self.by_hash.clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The decoded image, once the file has decoded.
    pub fn ready(&self) -> Option<Ready> {
        self.decoded.then(|| Ready {
            generation: self.generation,
            shared: Arc::clone(&self.shared),
        })
    }

    /// The decoded image only when it matches `path`.
    pub fn ready_for(&self, path: &Path) -> Option<Ready> {
        (self.path.as_deref() == Some(path))
            .then(|| self.ready())
            .flatten()
    }

    /// Whether `path` is still waiting to be synced or decoded.
    pub fn is_loading_for(&self, path: &Path) -> bool {
        self.path.as_deref() != Some(path) || self.pending.is_some()
    }

    /// Shows `image` for `path` at once, for demos and layout tests.
    #[cfg(any(test, feature = "demo"))]
    pub fn show_now(&mut self, path: &Path, image: ColorImage) {
        self.path = Some(path.to_path_buf());
        self.accent = image_accent(&image);
        self.next_generation += 1;
        self.generation = self.next_generation;
        self.decoded = true;
        self.seen
            .insert(path.to_path_buf(), (self.generation, self.accent));
        *self.lock() = Shared {
            generation: self.generation,
            image: Some(Arc::new(image)),
            wanted: false,
        };
        self.pending = None;
    }
}

/// Reads an image for display, no larger than [`MAX_SIDE`], along with the
/// SHA-256 hash of its file bytes so identical images share one generation.
fn decode_with_hash(path: &Path) -> Result<(ColorImage, [u8; 32]), String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    let decoded = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?
        .decode()
        .map_err(|error| error.to_string())?;
    let rgba = bounded(decoded).to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok((ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), hash))
}

/// Reads an image for display, no larger than [`MAX_SIDE`].
pub fn decode(path: &Path) -> Result<ColorImage, String> {
    let decoded = image::ImageReader::open(path)
        .and_then(image::ImageReader::with_guessed_format)
        .map_err(|error| error.to_string())?
        .decode()
        .map_err(|error| error.to_string())?;
    let rgba = bounded(decoded).to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

fn bounded(image: image::DynamicImage) -> image::DynamicImage {
    if image.width().max(image.height()) > MAX_SIDE {
        image.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        image
    }
}

/// Copies a chosen image to Niwami's own `wallpaper.<ext>`, so the original
/// may move or go. An image larger than [`MAX_SIDE`] is scaled down first and
/// stored as JPEG, or PNG when it has transparency; a smaller one is copied as
/// it is. Earlier copies are removed once the new one is in place.
pub fn import(source: &Path, state: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let format = image::guess_format(&bytes).map_err(|_| "not an image".to_owned())?;
    let decoded =
        image::load_from_memory_with_format(&bytes, format).map_err(|error| error.to_string())?;
    let (contents, extension) = if decoded.width().max(decoded.height()) > MAX_SIDE {
        encode(&bounded(decoded))?
    } else {
        let extension = match format {
            image::ImageFormat::Jpeg => "jpg",
            image::ImageFormat::Png => "png",
            image::ImageFormat::WebP => "webp",
            image::ImageFormat::Gif => "gif",
            _ => return Err("unsupported image format".to_owned()),
        };
        (bytes, extension)
    };
    let target = state.join(format!("wallpaper.{extension}"));
    fastframe_file::write(&target, contents).map_err(|error| error.to_string())?;
    for other in EXTENSIONS.into_iter().filter(|other| *other != extension) {
        let _ = std::fs::remove_file(state.join(format!("wallpaper.{other}")));
    }
    remove_preset_files(state, "wallpaper", None);
    Ok(target)
}

fn encode(image: &image::DynamicImage) -> Result<(Vec<u8>, &'static str), String> {
    let mut contents = Vec::new();
    let extension = if image.color().has_alpha() {
        image
            .write_to(
                &mut std::io::Cursor::new(&mut contents),
                image::ImageFormat::Png,
            )
            .map_err(|error| error.to_string())?;
        "png"
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut contents, 90)
            .encode_image(&image.to_rgb8())
            .map_err(|error| error.to_string())?;
        "jpg"
    };
    Ok((contents, extension))
}

/// Deletes Niwami's copy of the wallpaper image, whatever its extension.
pub fn remove(state: &Path) {
    remove_named(state, "wallpaper");
}

/// Deterministic filename stem for a chat's custom wallpaper image.
pub fn chat_wallpaper_stem(chat: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(chat.as_bytes());
    let mut out = String::from("chat-");
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Copies a chosen image into `dir/{stem}.{ext}`, scaling down past [`MAX_SIDE`]
/// and removing any older copy under a different extension.
pub fn import_named(source: &Path, dir: &Path, stem: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let format = image::guess_format(&bytes).map_err(|_| "not an image".to_owned())?;
    let decoded =
        image::load_from_memory_with_format(&bytes, format).map_err(|error| error.to_string())?;
    let (contents, extension) = if decoded.width().max(decoded.height()) > MAX_SIDE {
        encode(&bounded(decoded))?
    } else {
        let extension = match format {
            image::ImageFormat::Jpeg => "jpg",
            image::ImageFormat::Png => "png",
            image::ImageFormat::WebP => "webp",
            image::ImageFormat::Gif => "gif",
            _ => return Err("unsupported image format".to_owned()),
        };
        (bytes, extension)
    };
    let target = dir.join(format!("{stem}.{extension}"));
    fastframe_file::write(&target, contents).map_err(|error| error.to_string())?;
    for other in EXTENSIONS.into_iter().filter(|other| *other != extension) {
        let _ = std::fs::remove_file(dir.join(format!("{stem}.{other}")));
    }
    remove_preset_files(dir, stem, None);
    Ok(target)
}

/// Writes an embedded preset wallpaper JPEG into `dir/{stem}-preset-{preset_id}.jpg`
/// and deletes any previous custom or preset image for `stem`.
pub fn write_preset(
    dir: &Path,
    stem: &str,
    preset_id: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let name = format!("{stem}-preset-{preset_id}.jpg");
    let target = dir.join(&name);
    fastframe_file::write(&target, bytes).map_err(|error| error.to_string())?;
    for extension in EXTENSIONS {
        let _ = std::fs::remove_file(dir.join(format!("{stem}.{extension}")));
    }
    remove_preset_files(dir, stem, Some(&name));
    Ok(target)
}

fn remove_preset_files(dir: &Path, stem: &str, keep: Option<&str>) {
    let prefix = format!("{stem}-preset-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if keep == Some(name) {
            continue;
        }
        if name.starts_with(&prefix) && name.ends_with(".jpg") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Cache path for a built-in preset wallpaper used by random per-chat themes.
pub fn preset_cache_path(cache_dir: &Path, preset_id: &str) -> PathBuf {
    cache_dir
        .join("random_presets")
        .join(format!("{preset_id}.jpg"))
}

/// Writes any missing embedded preset wallpaper JPEGs into the cache directory
/// so random per-chat themes share the existing LRU texture cache and crossfade.
pub fn ensure_preset_cache(cache_dir: &Path, presets: &[(&str, &[u8])]) -> bool {
    let dir = cache_dir.join("random_presets");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut wrote = false;
    for &(id, bytes) in presets {
        let target = dir.join(format!("{id}.jpg"));
        if target.is_file() {
            continue;
        }
        if fastframe_file::write(&target, bytes).is_ok() {
            wrote = true;
        }
    }
    wrote
}

/// Deletes `dir/{stem}.*` and any preset copy for `stem`.
pub fn remove_named(dir: &Path, stem: &str) {
    for extension in EXTENSIONS {
        match std::fs::remove_file(dir.join(format!("{stem}.{extension}"))) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::debug!("could not delete the wallpaper image: {error}"),
        }
    }
    remove_preset_files(dir, stem, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppDirs;
    use egui::vec2;

    #[test]
    fn default_tile_keeps_its_intrinsic_dimensions() {
        let image = rasterize().expect("default wallpaper SVG renders");
        assert_eq!(image.resolution(), [374, 666]);
        assert!(image.pixels().iter().any(|pixel| pixel.a() != 0));
    }

    #[test]
    fn cover_fit_fills_the_area_and_crops_the_centre() {
        let close = |a: Rect, b: Rect| {
            assert!(
                (a.min - b.min).length() < 1e-5 && (a.max - b.max).length() < 1e-5,
                "{a:?} != {b:?}"
            );
        };
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        close(cover_uv(vec2(1600.0, 900.0), vec2(800.0, 450.0)), full);
        // A wide image in a square keeps its middle square.
        close(
            cover_uv(vec2(2000.0, 1000.0), vec2(500.0, 500.0)),
            Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)),
        );
        // A tall image in a wide area keeps its middle band.
        close(
            cover_uv(vec2(1000.0, 2000.0), vec2(800.0, 400.0)),
            Rect::from_min_max(pos2(0.0, 0.375), pos2(1.0, 0.625)),
        );
        // The shown part always has the area's aspect ratio.
        let uv = cover_uv(vec2(1234.0, 567.0), vec2(300.0, 700.0));
        let shown = vec2(uv.width() * 1234.0, uv.height() * 567.0);
        assert!((shown.x / shown.y - 300.0 / 700.0).abs() < 1e-4);
        close(cover_uv(vec2(0.0, 10.0), vec2(10.0, 10.0)), full);
        close(cover_uv(vec2(10.0, 10.0), vec2(0.0, 0.0)), full);
    }

    fn luma(r: f32, g: f32, b: f32) -> f32 {
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    #[test]
    fn automatic_accent_ignores_transparent_and_neutral_pixels() {
        let neutral = ColorImage::filled([4, 4], Color32::GRAY);
        assert_eq!(image_accent(&neutral), None);
        let blue = Color32::from_rgb(40, 120, 230);
        let sample = ColorImage::new(
            [5, 1],
            vec![
                blue,
                Color32::WHITE,
                Color32::TRANSPARENT,
                blue,
                Color32::RED,
            ],
        );
        assert_eq!(image_accent(&sample), Some([40, 120, 230]));
    }

    /// How far a doodle line's luma moves from `background` once its tint is
    /// drawn over it as egui draws it: premultiplied, blended in gamma space.
    fn doodle_step(background: Color32) -> f32 {
        let tint = doodle_ink(background);
        let alpha = f32::from(tint.a()) / 255.0;
        let over = |channel: u8, tint: u8| f32::from(tint) + f32::from(channel) * (1.0 - alpha);
        let before = luma(
            f32::from(background.r()),
            f32::from(background.g()),
            f32::from(background.b()),
        );
        let after = luma(
            over(background.r(), tint.r()),
            over(background.g(), tint.g()),
            over(background.b(), tint.b()),
        );
        after - before
    }

    #[test]
    fn doodles_show_equally_faintly_on_every_background() {
        for level in 0..=255u8 {
            for background in [
                Color32::from_rgb(level, level, level),
                Color32::from_rgb(level, 0, 0),
                Color32::from_rgb(0, level, level / 2),
            ] {
                let step = doodle_step(background);
                // Dark lines on light colours, light lines on dark ones, each
                // within the half step of alpha a byte cannot resolve.
                let light = luma(
                    f32::from(background.r()),
                    f32::from(background.g()),
                    f32::from(background.b()),
                ) > 142.5;
                let wanted = if light {
                    -DARK_INK_STEP
                } else {
                    LIGHT_INK_STEP
                };
                assert!(
                    (step - wanted).abs() <= 0.5,
                    "doodles on {background:?} move luma by {step}, not {wanted}"
                );
            }
        }
    }

    #[test]
    fn doodles_match_whatsapp_webs_default_wallpapers() {
        // WhatsApp Web's own defaults, from its doodle tiles and the opacity
        // its WAWebWallpaper module gives them: its white tile at 0.06 moves
        // luma by +13.9 over #161717 (+14.2 over the earlier #0B141A, our
        // dark theme's), its beige tile (ink rgb(156, 105, 72)) at 0.1 by
        // -12.8 over #F5F1EB.
        let close = |background: Color32, whatsapp: f32| {
            let step = doodle_step(background);
            assert!(
                (step - whatsapp).abs() <= 0.5,
                "doodles on {background:?} move luma by {step}, WhatsApp's by {whatsapp}"
            );
        };
        close(Color32::from_rgb(0x16, 0x17, 0x17), 13.9);
        close(Color32::from_rgb(0x0b, 0x14, 0x1a), 14.2);
        close(Color32::from_rgb(0xf5, 0xf1, 0xeb), -12.8);
        // Our light theme keeps WhatsApp's earlier #EFEAE2, at the same step.
        close(Color32::from_rgb(0xef, 0xea, 0xe2), -12.8);
        assert_eq!(ink_alpha(doodle_ink(Color32::from_rgb(22, 23, 23))), 15);
        assert_eq!(ink_alpha(doodle_ink(Color32::from_rgb(11, 20, 26))), 15);
        assert_eq!(ink_alpha(doodle_ink(Color32::from_rgb(245, 241, 235))), 16);
        assert_eq!(ink_alpha(doodle_ink(Color32::from_rgb(239, 234, 226))), 16);
    }

    fn ink_alpha(ink: Color32) -> u8 {
        ink.to_srgba_unmultiplied()[3]
    }

    fn write_image(path: &Path, width: u32, height: u32) {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        image.save(path).unwrap();
    }

    #[test]
    fn a_chosen_image_is_copied_scaled_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under(&root.path().join("app"));
        let chosen = root.path().join("holiday.png");
        write_image(&chosen, 64, 32);

        let small = import(&chosen, &dirs.state).unwrap();
        assert_eq!(small, dirs.wallpaper_file("png"));
        assert_eq!(
            std::fs::read(&small).unwrap(),
            std::fs::read(&chosen).unwrap()
        );
        assert_eq!(decode(&small).unwrap().resolution(), [64, 32]);
        assert!(chosen.exists(), "the original stays where it was");

        // A large photo is scaled to the bound, keeps its shape, and
        // replaces the earlier copy.
        let large = root.path().join("panorama.jpg");
        write_image(&large, 4000, 1000);
        let copy = import(&large, &dirs.state).unwrap();
        assert_eq!(copy, dirs.wallpaper_file("jpg"));
        assert!(!small.exists(), "the earlier copy is gone");
        let (width, height) = image::image_dimensions(&copy).unwrap();
        assert_eq!((width, height), (MAX_SIDE, 640));
        assert_eq!(decode(&copy).unwrap().resolution(), [2560, 640]);

        // Something that is not an image is refused and the copy survives.
        let text = root.path().join("notes.png");
        std::fs::write(&text, "not a picture").unwrap();
        assert!(import(&text, &dirs.state).is_err());
        assert!(copy.exists());

        remove(&dirs.state);
        assert!(!copy.exists());
        assert!(
            std::fs::read_dir(&dirs.state).unwrap().next().is_none(),
            "nothing is left behind"
        );
        remove(&dirs.state);
    }

    #[test]
    fn a_missing_or_damaged_image_falls_back_to_the_colour() {
        let root = tempfile::tempdir().unwrap();
        let damaged = root.path().join("wallpaper.png");
        std::fs::write(&damaged, "damaged").unwrap();
        let waker = crate::backend::Waker::default();
        for path in [damaged, root.path().join("missing.jpg")] {
            let mut custom = CustomImage::default();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            custom.sync(Some(&path), &waker);
            while custom.pending.is_some() && std::time::Instant::now() < deadline {
                std::thread::yield_now();
                custom.sync(Some(&path), &waker);
            }
            assert!(custom.pending.is_none());
            assert!(custom.ready().is_none());
        }
    }

    #[test]
    fn switching_to_an_account_without_wallpaper_discards_a_late_decode() {
        let mut custom = CustomImage::default();
        let (tx, rx) = mpsc::channel();
        custom.pending = Some(rx);
        tx.send(Ok((ColorImage::filled([1, 1], Color32::RED), [0; 32])))
            .unwrap();
        custom.reload();
        custom.sync(None, &crate::backend::Waker::default());
        assert_eq!(custom.accent(), None);
        assert!(custom.ready().is_none());
    }

    #[test]
    fn the_image_follows_the_setting() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("wallpaper.png");
        write_image(&path, 20, 10);
        let waker = crate::backend::Waker::default();
        let mut custom = CustomImage::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        custom.sync(Some(&path), &waker);
        while custom.ready().is_none() && std::time::Instant::now() < deadline {
            std::thread::yield_now();
            custom.sync(Some(&path), &waker);
        }
        let generation = custom.ready().expect("decoded").generation;
        assert_eq!(
            custom.lock().image.as_ref().map(|image| image.resolution()),
            Some([20, 10])
        );
        custom.reload();
        custom.sync(Some(&path), &waker);
        assert!(
            custom
                .ready()
                .is_none_or(|next| next.generation > generation)
        );
        custom.sync(None, &waker);
        assert!(custom.ready().is_none());
    }

    #[test]
    fn the_pixels_go_with_the_upload_and_a_window_without_them_decodes_again() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("wallpaper.png");
        write_image(&path, 20, 10);
        let waker = crate::backend::Waker::default();
        let mut custom = CustomImage::default();
        let decode = |custom: &mut CustomImage| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            custom.sync(Some(&path), &waker);
            while custom.lock().image.is_none() && std::time::Instant::now() < deadline {
                std::thread::yield_now();
                custom.sync(Some(&path), &waker);
            }
        };
        decode(&mut custom);
        let ready = custom.ready().expect("decoded");
        let window = egui::Context::default();
        let texture = image_texture(&window, &ready).expect("uploaded");
        assert_eq!(texture.resolution(), [20, 10]);
        assert!(
            custom.lock().image.is_none(),
            "the pixels stayed beside the texture"
        );
        // The same window draws from its texture without asking for anything.
        assert!(image_texture(&window, &ready).is_some());
        assert!(!custom.lock().wanted);

        // A second window finds no pixels: it has none for now, and the file
        // decodes again for it. It keeps asking while the decode runs.
        let other = egui::Context::default();
        assert!(image_texture(&other, &ready).is_none());
        custom.sync(Some(&path), &waker);
        if custom.pending.is_some() {
            assert!(image_texture(&other, &ready).is_none());
        } else {
            // A file this small can be decoded within that same call.
            assert!(custom.lock().image.is_some(), "decoding again");
        }
        decode(&mut custom);
        let ready = custom.ready().expect("still decoded");
        assert_eq!(ready.generation, texture_generation(&window));
        assert!(image_texture(&other, &ready).is_some());
        assert!(custom.lock().image.is_none());
        // Both windows have their texture: that decode answered the asking, and no third one
        // starts to leave its pixels behind.
        custom.sync(Some(&path), &waker);
        assert!(custom.pending.is_none(), "decoded a third time");
    }

    /// A file that stopped decoding since it was shown is not decoded again and again for a
    /// window that has no texture: that window draws the colour until the setting changes.
    #[test]
    fn a_wallpaper_that_no_longer_decodes_is_not_tried_again() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("wallpaper.png");
        write_image(&path, 20, 10);
        let waker = crate::backend::Waker::default();
        let mut custom = CustomImage::default();
        let settle = |custom: &mut CustomImage| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            custom.sync(Some(&path), &waker);
            while custom.pending.is_some() && std::time::Instant::now() < deadline {
                std::thread::yield_now();
                custom.sync(Some(&path), &waker);
            }
        };
        settle(&mut custom);
        let ready = custom.ready().expect("decoded");
        assert!(image_texture(&egui::Context::default(), &ready).is_some());
        std::fs::write(&path, b"not a picture any more").unwrap();
        let other = egui::Context::default();
        assert!(image_texture(&other, &ready).is_none());
        settle(&mut custom);
        assert!(custom.ready().is_none(), "the colour, not a half image");
        assert!(image_texture(&other, &ready).is_none());
        custom.sync(Some(&path), &waker);
        assert!(custom.pending.is_none(), "tried again");
    }

    fn texture_generation(ctx: &egui::Context) -> u64 {
        ctx.data(|data| data.get_temp::<ImageTexture>(image_texture_id()))
            .expect("a texture")
            .generation
    }

    #[test]
    fn seen_cache_restores_generation_and_accent_without_redisk_decode() {
        let root = tempfile::tempdir().unwrap();
        let path_a = root.path().join("a.png");
        let path_b = root.path().join("b.png");
        write_image(&path_a, 16, 16);
        write_image(&path_b, 16, 16);
        let waker = crate::backend::Waker::default();
        let mut custom = CustomImage::default();
        let settle = |custom: &mut CustomImage, path: &Path| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            custom.sync(Some(path), &waker);
            while custom.pending.is_some() && std::time::Instant::now() < deadline {
                std::thread::yield_now();
                custom.sync(Some(path), &waker);
            }
        };
        settle(&mut custom, &path_a);
        let gen_a = custom.ready_for(&path_a).expect("a ready").generation;
        settle(&mut custom, &path_b);
        assert!(custom.ready_for(&path_b).is_some());
        custom.sync(Some(&path_a), &waker);
        assert!(!custom.is_loading_for(&path_a));
        assert_eq!(custom.ready_for(&path_a).expect("a cached").generation, gen_a);
    }

    #[test]
    fn is_loading_for_reports_true_while_switching_and_false_on_error() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("missing.png");
        let waker = crate::backend::Waker::default();
        let mut custom = CustomImage::default();
        assert!(custom.is_loading_for(&missing));
        custom.sync(Some(&missing), &waker);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while custom.pending.is_some() && std::time::Instant::now() < deadline {
            std::thread::yield_now();
            custom.sync(Some(&missing), &waker);
        }
        assert!(!custom.is_loading_for(&missing));
        assert!(custom.ready_for(&missing).is_none());
    }
}
