//! Frosted glass under a vibrant header: what egui has already drawn beneath
//! a rectangle is blurred in place, as macOS blurs content scrolling under a
//! toolbar. egui has no blur of its own, so this is an OpenGL paint callback
//! that runs just before the header is drawn over it.
//!
//! The region is copied twice: sharp at full size, and at half of it,
//! where separable Gaussian passes blur it lightly, as macOS does: the
//! letters under a toolbar stay faintly legible. The last pass
//! writes it back, blurred at the top and easing to sharp over the bottom
//! `fade`, so the messages do not stop at a line. Callers keep it within
//! the header, as macOS does. Liquid Glass uses the same passes, with a
//! rounded lens instead of the fade. The egui tint and edge are independent
//! of the shader, so an older driver still shows a legible control.
//! Messages use a smaller single-pass lens with a shared scratch texture.

use std::sync::{Arc, Mutex};

mod bubble;
pub(super) use bubble::{bubble_shape, card_shape};

use eframe::egui_glow;
use eframe::glow::{self, HasContext};

/// How much smaller the blurred copy is than the region.
const DOWNSCALE: i32 = 4;
/// Horizontal and vertical passes over the small copy. Each widens the blur.
const PASSES: usize = 1;
/// Extra passes for floating menus so chat bubbles and wallpaper soften smoothly.
const MENU_BLUR_PASSES: usize = 3;
/// Downscale factor for the full-window privacy blur.
const PRIVACY_DOWNSCALE: i32 = 8;
/// Separable Gaussian passes over the 1/8-scale copy so nothing stays legible.
const PRIVACY_BLUR_PASSES: usize = 8;
/// How much more saturated the blur is than what it covers, as glass that
/// gathers the colours behind it.
const SATURATION: f32 = 1.3;

/// A paint callback that frosts `rect`, the bottom `fade` points easing from
/// blurred to sharp.
pub fn shape(rect: egui::Rect, fade: f32) -> egui::Shape {
    callback(
        rect,
        Surface::Header,
        fade,
        0.0,
        egui::Vec2::splat(-1000.0),
        1.0,
    )
}

pub(super) fn spotlight(rect: egui::Rect, alpha: f32) -> egui::Shape {
    callback(rect, Surface::Spotlight, 0.0, 0.0, egui::Vec2::ZERO, alpha)
}

/// Captures the current window frame into the 1/8-scale blur buffer and draws it.
pub(super) fn capture_privacy_blur(rect: egui::Rect) -> egui::Shape {
    callback(rect, Surface::PrivacyBlur, 0.0, 0.0, egui::Vec2::ZERO, 1.0)
}

/// Redraws the captured privacy blur snapshot without touching the scene behind it.
pub(super) fn draw_privacy_blur(rect: egui::Rect) -> egui::Shape {
    callback(rect, Surface::PrivacyBlur, 0.0, 0.0, egui::Vec2::ZERO, 0.0)
}

/// Whether a frozen privacy blur snapshot is ready to draw for the current GL context.
pub(super) fn privacy_blur_ready() -> bool {
    GLASS.lock().is_ok_and(|state| {
        matches!(state.as_ref(), Some((_, Some(glass))) if glass.privacy_blur_ready)
    })
}

/// Drops the frozen privacy blur snapshot after unlocking.
pub(super) fn clear_privacy_blur() {
    if let Ok(mut state) = GLASS.lock()
        && let Some((_, Some(glass))) = state.as_mut()
    {
        glass.privacy_blur_ready = false;
    }
}

/// Frost the top edge and ease into sharp content below it.
pub(super) fn top_fade(rect: egui::Rect, fade: f32) -> egui::Shape {
    callback(
        rect,
        Surface::TopFade,
        fade,
        0.0,
        egui::Vec2::splat(-1000.0),
        1.0,
    )
}

/// Mirror the fade, leaving the sampled image upright. Separate scratch
/// textures keep a growing composer from resizing the header's buffers.
pub(super) fn bottom_fade(rect: egui::Rect, fade: f32) -> egui::Shape {
    callback(
        rect,
        Surface::BottomFade,
        -fade,
        0.0,
        egui::Vec2::splat(-1000.0),
        1.0,
    )
}

/// Keep each surface's scratch textures at its own size across frames.
#[derive(Clone, Copy)]
pub(super) enum Surface {
    Header,
    Composer,
    Rail,
    Sidebar,
    Caption,
    Menu,
    Submenu,
    MenuClose,
    Inspector,
    TopFade,
    Welcome,
    Spotlight,
    BottomFade,
    PrivacyBlur,
}

/// Reserve slots before the content. The composer may grow by several
/// lines, so its final bounds are only known after laying out the text.
pub(super) struct Plate {
    lens: egui::layers::ShapeIdx,
    tint: egui::layers::ShapeIdx,
    surface: Surface,
}

/// Shared white rim alpha matching the composer (`Surface::Composer`).
pub(super) const PLATE_EDGE: u8 = 100;
pub(super) const PLATE_EDGE_GL: u8 = PLATE_EDGE / 4;

pub(super) fn plate_edge(fallback: bool) -> u8 {
    if fallback { PLATE_EDGE } else { PLATE_EDGE_GL }
}

pub(super) fn plate_stroke(fallback: bool) -> egui::Stroke {
    egui::Stroke::new(1.0, egui::Color32::from_white_alpha(plate_edge(fallback)))
}

impl Plate {
    pub(super) fn begin(ui: &egui::Ui, surface: Surface) -> Self {
        Self {
            lens: ui.painter().add(egui::Shape::Noop),
            tint: ui.painter().add(egui::Shape::Noop),
            surface,
        }
    }

    pub(super) fn finish(self, ui: &egui::Ui, palette: &crate::theme::Palette, rect: egui::Rect) {
        if !rect.is_positive() || !ui.is_rect_visible(rect) {
            return;
        }
        let (radius, opacity, edge) = match self.surface {
            Surface::Sidebar | Surface::Welcome => (22.0, 0.40, PLATE_EDGE),
            Surface::Rail => (28.0, 0.34, PLATE_EDGE),
            Surface::Header | Surface::Composer | Surface::Caption => (28.0, 0.43, PLATE_EDGE),
            Surface::Menu | Surface::Submenu | Surface::MenuClose => (16.0, 0.30, PLATE_EDGE),
            Surface::Inspector => (22.0, 0.40, PLATE_EDGE),
            Surface::Spotlight | Surface::TopFade | Surface::BottomFade | Surface::PrivacyBlur => {
                (0.0, 0.0, 0)
            }
        };
        let corners = egui::CornerRadius::same(radius as u8);
        let painter = ui.painter();
        let shader = lens(ui, rect, self.surface, radius);
        let fallback = matches!(shader, egui::Shape::Noop)
            || GLASS
                .lock()
                .is_ok_and(|state| matches!(state.as_ref(), Some((_, None))));
        let opacity = match (fallback, self.surface) {
            (true, Surface::Sidebar | Surface::Rail | Surface::Inspector | Surface::Welcome) => 0.76,
            (true, _) => 0.91,
            _ => opacity,
        };
        painter.set(self.lens, shader);
        // Let the shader draw the highlights when available; keep the crisp
        // composer rim strength uniform across every glass surface.
        let edge = if edge == 0 {
            0
        } else if fallback {
            edge
        } else {
            PLATE_EDGE_GL
        };
        painter.set(
            self.tint,
            egui::Shape::Vec(vec![
                egui::Shape::rect_filled(rect, corners, palette.panel.gamma_multiply(opacity)),
                egui::Shape::rect_stroke(
                    rect,
                    corners,
                    egui::Stroke::new(1.0, egui::Color32::from_white_alpha(edge)),
                    egui::StrokeKind::Inside,
                ),
            ]),
        );
    }
}

/// Shared outer edge of the rail, chat list, header and composer.
pub(super) const FLOAT_GAP: i8 = 16;
/// Horizontal distance from the rail's panel boundary to its glass rim.
pub(super) const RAIL_INSET: f32 = 5.0;
// Keep scrolling rows and buttons inside the rounded ends.
const END_PADDING: i8 = 6;

pub(super) fn panel_frame(surface: Surface) -> egui::Frame {
    let side = if matches!(surface, Surface::Rail) {
        0
    } else {
        4
    };
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(side, FLOAT_GAP + END_PADDING))
}

pub(super) fn panel(ui: &mut egui::Ui, palette: &crate::theme::Palette, surface: Surface) {
    let content = ui.max_rect();
    let mut plate = content.expand2(egui::vec2(0.0, f32::from(END_PADDING)));
    if matches!(surface, Surface::Rail) {
        // Keep the full width available for badges and compact chat avatars.
        plate = plate.shrink2(egui::vec2(RAIL_INSET, 0.0));
    }
    Plate::begin(ui, surface).finish(ui, palette, plate);
    ui.shrink_clip_rect(content);
}

pub(super) fn unavailable() -> bool {
    GLASS
        .lock()
        .is_ok_and(|state| matches!(state.as_ref(), Some((_, None))))
}

pub(super) fn menu_lens(
    content_rect: egui::Rect,
    pointer_pos: Option<egui::Pos2>,
    rect: egui::Rect,
    surface: Surface,
    radius: f32,
    alpha: f32,
) -> egui::Shape {
    if alpha <= 0.005 || !rect.is_positive() || !content_rect.expand(1.0).contains_rect(rect) {
        return egui::Shape::Noop;
    }
    let pointer = pointer_pos.map_or(egui::Vec2::splat(-1000.0), |pos| pos - rect.min);
    callback(rect, surface, 0.0, radius, pointer, alpha)
}

fn lens(ui: &egui::Ui, rect: egui::Rect, surface: Surface, radius: f32) -> egui::Shape {
    // A clipped callback has a different viewport. Keep its ordinary tint
    // instead of bending the edge against the wrong side of the window.
    if !rect.is_positive() || !ui.ctx().content_rect().expand(1.0).contains_rect(rect) {
        return egui::Shape::Noop;
    }
    let pointer = ui
        .ctx()
        .pointer_hover_pos()
        .map_or(egui::Vec2::splat(-1000.0), |pos| pos - rect.min);
    callback(rect, surface, 0.0, radius, pointer, 1.0)
}

fn callback(
    rect: egui::Rect,
    surface: Surface,
    fade: f32,
    radius: f32,
    pointer: egui::Vec2,
    alpha: f32,
) -> egui::Shape {
    paint_callback(rect, move |glass, gl, info| {
        let lens = Lens {
            surface,
            fade,
            radius,
            pointer,
            alpha,
        };
        // SAFETY: the paint callback runs with this context current.
        unsafe { glass.frost(gl, info, lens) };
    })
}

fn paint_callback(
    rect: egui::Rect,
    paint: impl Fn(&mut Glass, &glow::Context, &egui::PaintCallbackInfo) + Send + Sync + 'static,
) -> egui::Shape {
    egui::Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            let mut glass = GLASS.lock().unwrap_or_else(|p| p.into_inner());
            // A window made anew has a new context; the old one took its
            // objects with it. A context that cannot frost is asked once.
            if is_stale(glass.as_ref().map(|(made_for, _)| made_for), gl) {
                // SAFETY: called on the painting thread with its context current.
                *glass = Some((Arc::clone(gl), unsafe { Glass::new(gl) }));
            }
            if let Some((_, Some(glass))) = glass.as_mut() {
                paint(glass, gl, &info);
            }
        })),
    })
}

/// Whether objects made for `made_for` cannot be used with `context`. The
/// `Arc` is compared, not its address: holding it keeps a closed window's
/// context from being replaced at the same address, which reused its dead
/// framebuffers on a window reopened from the tray (#638).
fn is_stale<T>(made_for: Option<&Arc<T>>, context: &Arc<T>) -> bool {
    made_for.is_none_or(|made_for| !Arc::ptr_eq(made_for, context))
}

/// The objects for the current context, kept with it, or nothing where it
/// cannot run them.
static GLASS: Mutex<Option<(Arc<glow::Context>, Option<Glass>)>> = Mutex::new(None);

struct Lens {
    surface: Surface,
    fade: f32,
    radius: f32,
    pointer: egui::Vec2,
    alpha: f32,
}
struct Glass {
    blur: glow::Program,
    compose: glow::Program,
    vao: glow::VertexArray,
    targets: [Option<Targets>; Surface::PrivacyBlur as usize + 1],
    privacy_blur_ready: bool,
    bubbles: Option<bubble::Renderer>,
    blur_texture: Option<glow::UniformLocation>,
    blur_step: Option<glow::UniformLocation>,
    compose_sharp: Option<glow::UniformLocation>,
    compose_blur: Option<glow::UniformLocation>,
    compose_size: Option<glow::UniformLocation>,
    compose_pointer: Option<glow::UniformLocation>,
    compose_radius: Option<glow::UniformLocation>,
    compose_alpha: Option<glow::UniformLocation>,
    compose_fade: Option<glow::UniformLocation>,
    compose_saturation: Option<glow::UniformLocation>,
}

struct Targets {
    sharp: Target,
    small: [Target; 2],
}

struct Target {
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
    size: (i32, i32),
}

const VERTEX: &str = r"
out vec2 v_uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";

/// Nine taps folded into five linear samples.
const BLUR: &str = r"
uniform sampler2D u_texture;
uniform vec2 u_step;
in vec2 v_uv;
out vec4 o_color;
void main() {
    vec2 near = u_step * 1.3846153846;
    vec2 far = u_step * 3.2307692308;
    o_color = texture(u_texture, v_uv) * 0.2270270270
        + (texture(u_texture, v_uv + near) + texture(u_texture, v_uv - near)) * 0.3162162162
        + (texture(u_texture, v_uv + far) + texture(u_texture, v_uv - far)) * 0.0702702703;
}
";

const COMPOSE: &str = r"
uniform sampler2D u_sharp;
uniform sampler2D u_blur;
uniform float u_fade;
uniform float u_saturation;
uniform vec2 u_size;
uniform vec2 u_pointer;
uniform float u_radius;
uniform float u_alpha;
in vec2 v_uv;
out vec4 o_color;
void main() {
    // Distances in logical points, origin at the bottom left. Keep the
    // centre flat. Only bend the last few points along the curved edge.
    if (u_radius > 0.0) {
        vec2 p = (v_uv - 0.5) * u_size;
        float r = min(u_radius, min(u_size.x, u_size.y) * 0.5);
        vec2 q = abs(p) - u_size * 0.5 + r;
        vec2 outside = max(q, vec2(0.0));
        float depth = r - length(outside) - min(max(q.x, q.y), 0.0);
        if (depth < 0.0) discard;
        float band = 1.0 - smoothstep(0.0, min(r, 10.0), depth);
        float glow = 1.0 - smoothstep(0.0, 115.0, length(v_uv * u_size - u_pointer));
        vec3 base;
        float shine;
        if (band > 0.001) {
            vec2 n = sign(p) * normalize(outside + vec2(0.00001));
            vec3 normal = normalize(vec3(n * band * 1.9, 1.0));
            vec3 ray = refract(vec3(0.0, 0.0, -1.0), normal, 1.0 / 1.45);
            vec2 uv = v_uv + ray.xy * (11.0 / max(-ray.z, 0.1)) / u_size;
            vec2 disp = n * (band * 0.54) / u_size;
            vec3 blur_col = vec3(
                texture(u_blur, uv + disp).r,
                texture(u_blur, uv).g,
                texture(u_blur, uv - disp).b
            );
            vec3 sharp_col = vec3(
                texture(u_sharp, uv + disp).r,
                texture(u_sharp, uv).g,
                texture(u_sharp, uv - disp).b
            );
            base = mix(blur_col, sharp_col, band * 0.6);
            float lum = dot(base, vec3(0.2126, 0.7152, 0.0722));
            base = mix(vec3(lum), base, 1.15) / (1.0 + 1.6 * lum);
            float light = abs(dot(n, normalize(vec2(-0.64, 0.77))));
            float glint = pow(min(light, 1.0), 10.0);
            float rim = 1.0 - smoothstep(0.0, 1.25, abs(depth - 0.67));
            base *= 1.0 - 0.32 * exp(-1.3 * abs(depth - 2.1));
            shine = rim * (0.31 + 0.65 * glint + 0.25 * glow)
                  + band * (0.08 + 0.2 * glint) + 0.06 * glow + 0.045 * v_uv.y;
        } else {
            // Flat interior: skip chromatic dispersion, sharp sampling and trig.
            base = texture(u_blur, v_uv).rgb;
            float lum = dot(base, vec3(0.2126, 0.7152, 0.0722));
            base = mix(vec3(lum), base, 1.15) / (1.0 + 1.6 * lum);
            shine = 0.06 * glow + 0.045 * v_uv.y;
        }
        vec3 glass_col = clamp(base + shine, 0.0, 1.0);
        if (u_alpha >= 0.999) {
            o_color = vec4(glass_col, 1.0);
        } else {
            vec3 bg_col = texture(u_sharp, v_uv).rgb;
            o_color = vec4(mix(bg_col, glass_col, clamp(u_alpha, 0.0, 1.0)), 1.0);
        }
        return;
    }
    vec4 blur = texture(u_blur, v_uv);
    float luma = dot(blur.rgb, vec3(0.2126, 0.7152, 0.0722));
    // Colours are premultiplied, so they stay within their alpha.
    blur.rgb = clamp(mix(vec3(luma), blur.rgb, u_saturation), 0.0, blur.a);
    float from_sharp = u_fade < 0.0 ? 1.0 - v_uv.y : v_uv.y;
    float frost = u_fade != 0.0 ? smoothstep(0.0, abs(u_fade), from_sharp) : 1.0;
    o_color = mix(texture(u_sharp, v_uv), blur, frost);
}
";

impl Glass {
    /// The programs and an empty vertex array, or nothing where the context
    /// cannot run them; the header then goes without the blur.
    unsafe fn new(gl: &glow::Context) -> Option<Self> {
        let version = egui_glow::ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            log::info!("frosted header unavailable: {version:?} shaders");
            return None;
        }
        let header = version.version_declaration();
        unsafe {
            let blur = program(gl, header, BLUR)?;
            let compose = program(gl, header, COMPOSE)?;
            let vao = gl.create_vertex_array().ok()?;
            Some(Self {
                blur_texture: gl.get_uniform_location(blur, "u_texture"),
                blur_step: gl.get_uniform_location(blur, "u_step"),
                compose_sharp: gl.get_uniform_location(compose, "u_sharp"),
                compose_blur: gl.get_uniform_location(compose, "u_blur"),
                compose_size: gl.get_uniform_location(compose, "u_size"),
                compose_pointer: gl.get_uniform_location(compose, "u_pointer"),
                compose_radius: gl.get_uniform_location(compose, "u_radius"),
                compose_alpha: gl.get_uniform_location(compose, "u_alpha"),
                compose_fade: gl.get_uniform_location(compose, "u_fade"),
                compose_saturation: gl.get_uniform_location(compose, "u_saturation"),
                blur,
                compose,
                vao,
                targets: Default::default(),
                privacy_blur_ready: false,
                bubbles: bubble::Renderer::new(gl, header),
            })
        }
    }

    /// Blurs the region of the bound framebuffer under `info`'s rectangle.
    unsafe fn frost(&mut self, gl: &glow::Context, info: &egui::PaintCallbackInfo, lens: Lens) {
        let region = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        let (x, y, w, h) = (
            region.left_px,
            region.from_bottom_px,
            region.width_px,
            region.height_px,
        );
        if w <= 0 || h <= 0 {
            return;
        }
        // The larger step softens high-contrast text under a glass capsule.
        let scale = if matches!(lens.surface, Surface::PrivacyBlur) {
            PRIVACY_DOWNSCALE
        } else if lens.radius > 0.0 {
            4
        } else {
            DOWNSCALE
        };
        let small = ((w / scale).max(1), (h / scale).max(1));
        unsafe {
            if matches!(lens.surface, Surface::PrivacyBlur) {
                let slot = &mut self.targets[lens.surface as usize];
                if slot.is_none() {
                    *slot = Targets::new(gl);
                }
                let Some(targets) = slot else {
                    return;
                };
                let screen = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
                if lens.alpha > 0.5 {
                    targets.small[0].resize(gl, small);
                    targets.small[1].resize(gl, small);
                    gl.disable(glow::SCISSOR_TEST);
                    gl.disable(glow::BLEND);
                    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, screen);
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(targets.small[0].framebuffer));
                    gl.blit_framebuffer(
                        x,
                        y,
                        x + w,
                        y + h,
                        0,
                        0,
                        targets.small[0].size.0,
                        targets.small[0].size.1,
                        glow::COLOR_BUFFER_BIT,
                        glow::LINEAR,
                    );
                    gl.bind_vertex_array(Some(self.vao));
                    gl.use_program(Some(self.blur));
                    gl.active_texture(glow::TEXTURE0);
                    gl.uniform_1_i32(self.blur_texture.as_ref(), 0);
                    let step = self.blur_step.as_ref();
                    gl.viewport(0, 0, small.0, small.1);
                    for _ in 0..PRIVACY_BLUR_PASSES {
                        for (from, to, direction) in [(0, 1, (1.0, 0.0)), (1, 0, (0.0, 1.0))] {
                            gl.bind_framebuffer(
                                glow::DRAW_FRAMEBUFFER,
                                Some(targets.small[to].framebuffer),
                            );
                            gl.bind_texture(glow::TEXTURE_2D, Some(targets.small[from].texture));
                            gl.uniform_2_f32(
                                step,
                                direction.0 / small.0 as f32,
                                direction.1 / small.1 as f32,
                            );
                            gl.draw_arrays(glow::TRIANGLES, 0, 3);
                        }
                    }
                    self.privacy_blur_ready = true;
                } else if !self.privacy_blur_ready {
                    return;
                }
                gl.disable(glow::BLEND);
                gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
                gl.viewport(x, y, w, h);
                gl.enable(glow::SCISSOR_TEST);
                gl.scissor(
                    clip.left_px,
                    clip.from_bottom_px,
                    clip.width_px,
                    clip.height_px,
                );
                gl.bind_vertex_array(Some(self.vao));
                gl.use_program(Some(self.compose));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(targets.small[0].texture));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(targets.small[0].texture));
                gl.uniform_1_i32(self.compose_sharp.as_ref(), 0);
                gl.uniform_1_i32(self.compose_blur.as_ref(), 1);
                let width = w as f32 / info.pixels_per_point;
                let height = h as f32 / info.pixels_per_point;
                gl.uniform_2_f32(self.compose_size.as_ref(), width, height);
                gl.uniform_2_f32(self.compose_pointer.as_ref(), -1000.0, -1000.0);
                gl.uniform_1_f32(self.compose_radius.as_ref(), 0.0);
                gl.uniform_1_f32(self.compose_alpha.as_ref(), 1.0);
                gl.uniform_1_f32(self.compose_fade.as_ref(), 0.0);
                gl.uniform_1_f32(self.compose_saturation.as_ref(), SATURATION);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, None);
                return;
            }
            let slot = &mut self.targets[lens.surface as usize];
            if slot.is_none() {
                *slot = Targets::new(gl);
            }
            let Some(targets) = slot else {
                return;
            };
            let screen = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            targets.sharp.resize(gl, (w, h));
            for target in &mut targets.small {
                target.resize(gl, small);
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            // The sharp copy, and the small one to blur.
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, screen);
            for (target, filter) in [
                (&targets.sharp, glow::NEAREST),
                (&targets.small[0], glow::LINEAR),
            ] {
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.framebuffer));
                gl.blit_framebuffer(
                    x,
                    y,
                    x + w,
                    y + h,
                    0,
                    0,
                    target.size.0,
                    target.size.1,
                    glow::COLOR_BUFFER_BIT,
                    filter,
                );
            }
            gl.bind_vertex_array(Some(self.vao));
            gl.use_program(Some(self.blur));
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_i32(self.blur_texture.as_ref(), 0);
            let step = self.blur_step.as_ref();
            gl.viewport(0, 0, small.0, small.1);
            let passes = match lens.surface {
                Surface::Menu | Surface::Submenu | Surface::MenuClose => MENU_BLUR_PASSES,
                _ => PASSES,
            };
            for _ in 0..passes {
                for (from, to, direction) in [(0, 1, (1.0, 0.0)), (1, 0, (0.0, 1.0))] {
                    gl.bind_framebuffer(
                        glow::DRAW_FRAMEBUFFER,
                        Some(targets.small[to].framebuffer),
                    );
                    gl.bind_texture(glow::TEXTURE_2D, Some(targets.small[from].texture));
                    gl.uniform_2_f32(
                        step,
                        direction.0 / small.0 as f32,
                        direction.1 / small.1 as f32,
                    );
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
            }
            // Back onto the screen, within the clip.
            gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
            gl.viewport(x, y, w, h);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                clip.left_px,
                clip.from_bottom_px,
                clip.width_px,
                clip.height_px,
            );
            gl.use_program(Some(self.compose));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(targets.sharp.texture));
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(targets.small[0].texture));
            gl.uniform_1_i32(self.compose_sharp.as_ref(), 0);
            gl.uniform_1_i32(self.compose_blur.as_ref(), 1);
            let width = w as f32 / info.pixels_per_point;
            let height = h as f32 / info.pixels_per_point;
            gl.uniform_2_f32(self.compose_size.as_ref(), width, height);
            gl.uniform_2_f32(
                self.compose_pointer.as_ref(),
                lens.pointer.x,
                height - lens.pointer.y,
            );
            gl.uniform_1_f32(self.compose_radius.as_ref(), lens.radius);
            gl.uniform_1_f32(self.compose_alpha.as_ref(), lens.alpha);
            gl.uniform_1_f32(self.compose_fade.as_ref(), lens.fade / height);
            gl.uniform_1_f32(self.compose_saturation.as_ref(), SATURATION);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, None);
            // egui restores the rest of its state after a callback.
        }
    }
}

impl Targets {
    unsafe fn new(gl: &glow::Context) -> Option<Self> {
        unsafe {
            Some(Self {
                sharp: Target::new(gl)?,
                small: [Target::new(gl)?, Target::new(gl)?],
            })
        }
    }
}

impl Target {
    unsafe fn new(gl: &glow::Context) -> Option<Self> {
        unsafe {
            let texture = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (parameter, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let framebuffer = gl.create_framebuffer().ok()?;
            Some(Self {
                texture,
                framebuffer,
                size: (0, 0),
            })
        }
    }

    /// Gives the texture `size` pixels, when it has another size.
    unsafe fn resize(&mut self, gl: &glow::Context, size: (i32, i32)) {
        if self.size == size {
            return;
        }
        self.size = size;
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                size.0,
                size.1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.framebuffer));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.texture),
                0,
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
    }
}

/// Compiles and links the shared vertex shader with `fragment`.
unsafe fn program(gl: &glow::Context, header: &str, fragment: &str) -> Option<glow::Program> {
    unsafe {
        let program = gl.create_program().ok()?;
        let mut shaders = Vec::new();
        for (kind, source) in [
            (glow::VERTEX_SHADER, VERTEX),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(kind).ok()?;
            gl.shader_source(shader, &format!("{header}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                log::warn!("frosted header shader: {}", gl.get_shader_info_log(shader));
                return None;
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.link_program(program);
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(program) {
            log::warn!(
                "frosted header program: {}",
                gl.get_program_info_log(program)
            );
            return None;
        }
        Some(program)
    }
}

#[cfg(test)]
mod context_tests {
    use super::*;

    #[test]
    fn objects_stay_with_the_context_they_were_made_for() {
        let first = Arc::new(1);
        assert!(is_stale(None, &first));
        assert!(!is_stale(Some(&first), &first));
        assert!(!is_stale(Some(&first), &Arc::clone(&first)));
        // A new context, equal or not, is another one.
        assert!(is_stale(Some(&first), &Arc::new(1)));
    }
}
