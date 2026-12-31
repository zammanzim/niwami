//! Scrollable message bubbles and settings cards, painted between the
//! wallpaper and their contents.
//! Each visible lens samples just its clipped rectangle. All rows share one
//! scratch texture, with no full-window copy or blur passes per message.

use eframe::glow::{self, HasContext};
use egui::{Color32, Rect, Shape};
use fastframe_ui::paint::{Side, fill_outline, messages_balloon};

use super::{GLASS, Target};
use crate::theme::Palette;

// Include the curved tip, its antialiasing and a little space for the shadow.
const PAD: f32 = 9.0;

pub(in crate::ui) fn bubble_shape(
    palette: &Palette,
    rect: Rect,
    fill: Color32,
    tail: Option<Side>,
    pixels_per_point: f32,
    opacity: f32,
) -> Shape {
    if !rect.is_positive() || fill == Color32::TRANSPARENT {
        return Shape::Noop;
    }
    let own = fill == palette.bubble_out
        && !(palette.custom_bubble_in && fill == palette.bubble_in && !palette.custom_bubble_out);
    let custom = if own {
        palette.custom_bubble_out
    } else {
        palette.custom_bubble_in
    };
    let (tint, mode) = if custom {
        (fill, 2.0)
    } else if own {
        (palette.accent, 1.0)
    } else {
        (Color32::from_rgb(167, 197, 222), 0.0)
    };
    if available() != Some(true) {
        // Also used before the first GL frame and in headless rendering.
        let outline = messages_balloon(rect, tail, 1.25);
        let edge = |p: egui::Pos2| {
            let diagonal =
                ((p.x - rect.left()) / rect.width() + (p.y - rect.top()) / rect.height() - 1.0)
                    .abs();
            Color32::from_white_alpha((45.0 + 142.0 * diagonal.powi(4)).min(230.0) as u8)
        };
        let mesh = fill_outline(
            &outline,
            |p| {
                let level = (1.0 - (p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                fill.lerp_to_gamma(tint, level * 0.08).gamma_multiply(0.84)
            },
            1.0 / pixels_per_point,
        );
        let mut shapes = vec![Shape::mesh(mesh)];
        for (&a, &b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
            shapes.push(Shape::line_segment([a, b], (0.9, edge(a.lerp(b, 0.5)))));
        }
        return Shape::Vec(shapes);
    }
    scrolling_lens(
        rect,
        tail,
        tint,
        mode,
        18.0,
        opacity,
        egui::Vec2::splat(-10000.0),
    )
}

// None until a paint callback has initialised the context.
fn available() -> Option<bool> {
    let state = GLASS.lock().unwrap_or_else(|p| p.into_inner());
    state
        .as_ref()
        .map(|(_, glass)| glass.as_ref().is_some_and(|glass| glass.bubbles.is_some()))
}

/// The same clipped lens as a message for selected chips, and a panel lens
/// matching `glass::Plate` (tint, corner radius, blur, and pointer hover glow)
/// for Settings cards so they stay consistent while scrolling.
pub(in crate::ui) fn card_shape(
    ui: &egui::Ui,
    palette: &Palette,
    rect: Rect,
    selected: bool,
) -> Shape {
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return Shape::Noop;
    }
    let (radius, tint, mode, pointer) = if selected {
        (
            rect.height() * 0.5,
            palette.accent,
            1.0,
            egui::Vec2::splat(-10000.0),
        )
    } else {
        // Match `Surface::Sidebar` / `Surface::Welcome` geometry and hover glow.
        let pointer = ui.ctx().pointer_hover_pos().map_or(
            egui::Vec2::splat(-10000.0),
            |pos| egui::vec2(pos.x - rect.center().x, rect.center().y - pos.y),
        );
        (22.0, palette.panel, 3.0, pointer)
    };
    let available = available();
    if available == Some(true) {
        return scrolling_lens(rect, None, tint, mode, radius, ui.opacity(), pointer);
    }
    let mut shapes = Vec::new();
    if available.is_none() {
        // Narrow Settings can open without a rail or sidebar to initialise GL.
        let ctx = ui.ctx().clone();
        shapes.push(super::paint_callback(rect, move |_, _, _| {
            ctx.request_repaint()
        }));
    }
    let (fill, stroke) = if selected {
        (
            palette.bubble_out.gamma_multiply(0.84),
            tint.gamma_multiply(0.55),
        )
    } else {
        // Match `Plate::finish` fallback with the composer's rim.
        (
            palette.panel.gamma_multiply(0.76),
            Color32::from_white_alpha(super::PLATE_EDGE),
        )
    };
    shapes.push(Shape::rect_filled(rect, radius, fill));
    shapes.push(Shape::rect_stroke(
        rect,
        radius,
        (1.0, stroke),
        egui::StrokeKind::Inside,
    ));
    Shape::Vec(shapes)
}

fn scrolling_lens(
    rect: Rect,
    tail: Option<Side>,
    tint: Color32,
    mode: f32,
    radius: f32,
    opacity: f32,
    pointer: egui::Vec2,
) -> Shape {
    let side = match tail {
        Some(Side::Left) => -1.0,
        Some(Side::Right) => 1.0,
        None => 0.0,
    };
    let pigment = tint.to_normalized_gamma_f32();
    let tint = [pigment[0], pigment[1], pigment[2], mode];
    let pointer = [pointer.x, pointer.y];
    super::paint_callback(rect.expand(PAD), move |glass, gl, info| {
        if let Some(renderer) = &mut glass.bubbles {
            // SAFETY: the renderer and VAO belong to this current context.
            unsafe { renderer.paint(gl, glass.vao, info, [side, radius, opacity], tint, pointer) };
        }
    })
}

pub(super) struct Renderer {
    program: glow::Program,
    scratch: Target,
    capture: Option<glow::UniformLocation>,
    body: Option<glow::UniformLocation>,
    tint: Option<glow::UniformLocation>,
    side: Option<glow::UniformLocation>,
    pointer: Option<glow::UniformLocation>,
}

impl Renderer {
    pub(super) unsafe fn new(gl: &glow::Context, header: &str) -> Option<Self> {
        unsafe {
            let program = super::program(gl, header, BUBBLE)?;
            Some(Self {
                program,
                scratch: Target::new(gl)?,
                capture: gl.get_uniform_location(program, "u_capture"),
                body: gl.get_uniform_location(program, "u_body"),
                tint: gl.get_uniform_location(program, "u_tint"),
                side: gl.get_uniform_location(program, "u_side"),
                pointer: gl.get_uniform_location(program, "u_pointer"),
            })
        }
    }

    unsafe fn paint(
        &mut self,
        gl: &glow::Context,
        vao: glow::VertexArray,
        info: &egui::PaintCallbackInfo,
        [side, radius, opacity]: [f32; 3],
        tint: [f32; 4],
        pointer: [f32; 2],
    ) {
        let viewport = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        let x = viewport.left_px.max(clip.left_px);
        let y = viewport.from_bottom_px.max(clip.from_bottom_px);
        let w = (viewport.left_px + viewport.width_px).min(clip.left_px + clip.width_px) - x;
        let h = (viewport.from_bottom_px + viewport.height_px)
            .min(clip.from_bottom_px + clip.height_px)
            - y;
        if w <= 0 || h <= 0 {
            return;
        }
        // Keep the true centre while a long message scrolls off-screen.
        // Only the capture is clipped, so the viewport never grows a new rim.
        let body = info.viewport.shrink(PAD);
        let scale = info.pixels_per_point;
        let center = body.center() * scale;
        let center_y = info.screen_size_px[1] as f32 - center.y;
        let target = &mut self.scratch;
        unsafe {
            let screen = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            target.resize(gl, (w.max(target.size.0), h.max(target.size.1)));
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, screen);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.framebuffer));
            gl.blit_framebuffer(
                x,
                y,
                x + w,
                y + h,
                0,
                0,
                w,
                h,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(x, y, w, h);
            gl.bind_vertex_array(Some(vao));
            gl.use_program(Some(self.program));
            // The only sampler in this program uses texture unit zero.
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(target.texture));
            gl.uniform_4_f32(
                self.capture.as_ref(),
                x as f32,
                y as f32,
                w as f32,
                h as f32,
            );
            gl.uniform_4_f32(
                self.body.as_ref(),
                center.x,
                center_y,
                body.width() * 0.5,
                body.height() * 0.5,
            );
            gl.uniform_4_f32(self.tint.as_ref(), tint[0], tint[1], tint[2], tint[3]);
            gl.uniform_4_f32(self.side.as_ref(), side, scale, radius, opacity);
            gl.uniform_2_f32(self.pointer.as_ref(), pointer[0], pointer[1]);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_texture(glow::TEXTURE_2D, None);
            // The egui_glow painter restores its render state after callbacks.
        }
    }
}

const BUBBLE: &str = r"
uniform sampler2D u_back;
uniform vec4 u_capture; // clipped origin and extent, physical pixels
uniform vec4 u_body;    // centre in pixels, half size in points
uniform vec4 u_tint;    // pigment RGB, mode (0=in, 1=out, 2=custom, 3=panel)
uniform vec4 u_side;    // signed tail direction, pixels per point, radius, opacity
uniform vec2 u_pointer; // pointer relative to card centre in logical points, +y up
out vec4 o_color;

vec3 behind(vec2 pixel) {
    vec2 uv = clamp(pixel, vec2(0.5), u_capture.zw - 0.5);
    return texture(u_back, uv / vec2(textureSize(u_back, 0))).rgb;
}

// Signed distance to the capsule and its curved lower tip. One contour
// carries both the refraction and the highlight along the join.
float balloon(vec2 p, vec2 halfSize) {
    float r = min(u_side.z, min(halfSize.x, halfSize.y));
    vec2 q = abs(p) - halfSize + r;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
    float x = p.x * u_side.x - halfSize.x;
    float y = p.y + halfSize.y;
    if (u_side.x != 0.0 && x > -r && y < r) {
        float reach = min(11.0, r);
        float arc = reach - length(vec2(x - reach, min(y - reach, 0.0)));
        float base = 0.30 + 2.5 * (1.0 - smoothstep(-7.0, 7.0, x));
        float tip = max(max(arc, base - y), max(x - 7.5, -x - r));
        float blend = max(2.2 - abs(d - tip), 0.0);
        float weight = smoothstep(-r, -r * 0.5, x)
                     * (1.0 - smoothstep(reach * 0.45, reach, y));
        d = min(d, tip) - weight * blend * blend / 8.8;
    }
    return d;
}

void main() {
    float scale = u_side.y;
    vec2 p = (gl_FragCoord.xy - u_body.xy) / scale;
    vec2 local = gl_FragCoord.xy - u_capture.xy;
    float d = balloon(p, u_body.zw);
    vec2 slope = vec2(dFdx(d), dFdy(d));
    vec2 n = slope / max(length(slope), 0.0001);
    float aa = 0.65 / scale;
    if (d > 7.0) discard;
    float mode = u_tint.a;
    if (mode > 2.5) {
        if (d >= aa) discard;
        float depth = max(-d, 0.0);
        float bevel = 1.0 - smoothstep(0.0, min(min(u_side.z, min(u_body.z, u_body.w)), 10.0), depth);
        float vy = clamp((p.y + u_body.w) / max(u_body.w * 2.0, 1.0), 0.0, 1.0);
        float glow = 1.0 - smoothstep(0.0, 115.0, length(p - u_pointer));
        vec2 c1 = vec2(3.6, 1.4) * scale;
        vec2 c2 = vec2(-c1.y, c1.x);
        vec2 c3 = vec2(7.0, 3.0) * scale;
        vec2 c4 = vec2(-c3.y, c3.x);
        vec3 base;
        float rim = 0.0;
        float shine;
        if (bevel > 0.001) {
            vec3 normal = normalize(vec3(n * bevel * 1.9, 1.0));
            vec3 ray = refract(vec3(0.0, 0.0, -1.0), normal, 1.0 / 1.45);
            vec2 at = local + ray.xy * (11.0 * scale / max(-ray.z, 0.1));
            vec2 spread = n * (0.54 * bevel * scale);
            vec3 sharp = vec3(behind(at + spread).r, behind(at).g, behind(at - spread).b);
            vec3 soft = behind(at) * 0.20
                + (behind(at + c1) + behind(at - c1) + behind(at + c2) + behind(at - c2)) * 0.12
                + (behind(at + c3) + behind(at - c3) + behind(at + c4) + behind(at - c4)) * 0.08;
            base = mix(soft, sharp, bevel * 0.6);
            float lum = dot(base, vec3(0.2126, 0.7152, 0.0722));
            base = mix(vec3(lum), base, 1.15) / (1.0 + 1.6 * lum);
            float light = abs(dot(n, normalize(vec2(-0.64, 0.77))));
            float glint = pow(min(light, 1.0), 10.0);
            rim = 1.0 - smoothstep(0.0, 1.25, abs(depth - 0.67));
            base *= 1.0 - 0.32 * exp(-1.3 * abs(depth - 2.1));
            shine = rim * (0.31 + 0.65 * glint + 0.25 * glow)
                  + bevel * (0.08 + 0.2 * glint) + 0.06 * glow + 0.045 * vy;
        } else {
            // Flat card interior: skip sharp dispersion, refraction and trig.
            base = behind(local) * 0.20
                + (behind(local + c1) + behind(local - c1) + behind(local + c2) + behind(local - c2)) * 0.12
                + (behind(local + c3) + behind(local - c3) + behind(local + c4) + behind(local - c4)) * 0.08;
            float lum = dot(base, vec3(0.2126, 0.7152, 0.0722));
            base = mix(vec3(lum), base, 1.15) / (1.0 + 1.6 * lum);
            shine = 0.06 * glow + 0.045 * vy;
        }
        vec3 panelGlass = clamp(base + shine, 0.0, 1.0);
        // Match Plate::finish's palette.panel.gamma_multiply(0.40) + composer rim.
        panelGlass = mix(panelGlass, u_tint.rgb, 0.40);
        panelGlass = mix(panelGlass, vec3(1.0), rim * (25.0 / 255.0));
        if (d <= -aa && u_side.w >= 0.999) {
            o_color = vec4(panelGlass, 1.0);
        } else {
            vec3 original = behind(local);
            vec3 panelOut = mix(panelGlass, original, smoothstep(-aa, aa, d));
            o_color = vec4(mix(original, panelOut, u_side.w), 1.0);
        }
        return;
    }
    bool need_original = (d > -aa) || (u_side.w < 0.999);
    vec3 original = need_original ? behind(local) : vec3(0.0);
    float shadow = (1.0 - smoothstep(0.0, 7.0, d)) * (0.13 - 0.07 * n.y);
    vec3 floorColor = original * (1.0 - shadow);
    if (d >= aa) {
        o_color = vec4(mix(original, floorColor, u_side.w), 1.0);
        return;
    }
    float depth = max(-d, 0.0);
    float bevel = 1.0 - smoothstep(0.0, 8.0, depth);
    vec2 a = vec2(1.7, 0.55) * scale;
    vec2 b = vec2(-a.y, a.x);
    vec3 scene;
    vec3 normal = vec3(0.0, 0.0, 1.0);
    if (bevel > 0.001) {
        // Refract the view ray through a convex bevel, flat in the centre.
        normal = normalize(vec3(n * bevel * 1.9, 1.0));
        vec3 ray = refract(vec3(0.0, 0.0, -1.0), normal, 1.0 / 1.45);
        vec2 at = local + ray.xy * (10.0 * scale / max(-ray.z, 0.1));
        vec2 spread = n * (0.54 * bevel * scale);
        vec3 sharp = vec3(behind(at + spread).r, behind(at).g, behind(at - spread).b);
        vec3 blur = (behind(at+a) + behind(at-a) + behind(at+b) + behind(at-b)) * 0.25;
        scene = mix(blur, sharp, 0.24 + 0.50 * bevel);
    } else {
        // Flat bubble interior: avoid refraction and RGB dispersion fetches.
        vec3 sharp = need_original ? original : behind(local);
        vec3 blur = (behind(local+a) + behind(local-a) + behind(local+b) + behind(local-b)) * 0.25;
        scene = mix(blur, sharp, 0.24);
    }
    float lum = dot(scene, vec3(0.2126, 0.7152, 0.0722));
    // Preserve dark wallpaper detail and compress highlights under white text.
    float custom = clamp(mode - 1.0, 0.0, 1.0);
    float own = clamp(mode, 0.0, 1.0);
    vec3 transmitted = scene / (1.0 + 3.1 * lum);
    vec3 pigment = u_tint.rgb;
    vec3 defaultGlass = transmitted * mix(vec3(0.78), 0.28 + pigment * 0.58, own);
    defaultGlass += pigment * mix(0.13, 0.235, own) + vec3(0.006, 0.014, 0.021);
    float y = p.y / max(u_body.w, 1.0);
    defaultGlass += (0.014 + 0.014 * y) * mix(vec3(1.0), pigment, own);
    defaultGlass *= min(1.0, 0.305 / max(dot(defaultGlass, vec3(0.2126, 0.7152, 0.0722)), 0.001));
    vec3 bg = transmitted * 0.45;
    vec3 customGlass = mix(bg, pigment, 0.68) + bg * pigment * 0.28;
    customGlass += (0.014 + 0.014 * y) * mix(vec3(1.0), pigment, 0.5);
    vec3 glass = mix(defaultGlass, customGlass, custom);

    if (bevel > 0.001) {
        // Dark inner edge, a narrow opposing pair of glints and softer light
        // reflected back into the pigment. Keep everything below the text.
        float light = abs(dot(n, normalize(vec2(-0.64, 0.77))));
        float glint = pow(min(light, 1.0), 10.0);
        float fresnel = 0.04 + 0.96 * pow(1.0 - normal.z, 5.0);
        float rim = 1.0 - smoothstep(0.0, 1.25, abs(depth - 0.67));
        glass *= 1.0 - 0.32 * exp(-1.3 * abs(depth - 2.1));
        glass += pigment * bevel * (0.08 + 0.18 * glint + fresnel);
        glass += mix(pigment, vec3(1.0), 0.44 + 0.55 * glint)
                 * (rim * (0.30 + 0.58 * glint) + 0.19 * glint * bevel);
    }
    if (d <= -aa && u_side.w >= 0.999) {
        o_color = vec4(glass, 1.0);
    } else {
        vec3 bubble = mix(glass, floorColor, smoothstep(-aa, aa, d));
        o_color = vec4(mix(original, bubble, u_side.w), 1.0);
    }
}
";
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_bubbles_have_a_translucent_fallback_for_every_accent() {
        let rect = Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(120.0, 42.0));
        for accent in crate::theme::GLASS_ACCENTS
            .into_iter()
            .chain([[0; 3], [255; 3]])
        {
            let palette = Palette::liquid_glass(accent);
            for fill in [palette.bubble_in, palette.bubble_out] {
                for tail in [None, Some(Side::Left), Some(Side::Right)] {
                    let Shape::Vec(shapes) = bubble_shape(&palette, rect, fill, tail, 1.5, 1.0)
                    else {
                        panic!("expected a headless bubble");
                    };
                    let Shape::Mesh(mesh) = &shapes[0] else {
                        panic!("missing fill")
                    };
                    assert!(!mesh.indices.is_empty());
                    assert!(mesh.vertices.iter().any(|v| v.color.a() > 0));
                    assert!(mesh.vertices.iter().all(|v| v.color.a() < 255));
                }
            }
        }
    }

    #[test]
    fn custom_per_chat_bubbles_keep_translucent_fallback() {
        let rect = Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(120.0, 42.0));
        let palette =
            Palette::liquid_glass([30, 226, 137]).with_chat_theme(&crate::model::ChatTheme {
                bubble_out: Some([0x88, 0x13, 0x37]),
                bubble_in: Some([0xe0, 0xf2, 0xfe]),
                ..Default::default()
            });
        for fill in [palette.bubble_in, palette.bubble_out] {
            let Shape::Vec(shapes) =
                bubble_shape(&palette, rect, fill, Some(Side::Right), 1.5, 1.0)
            else {
                panic!("expected a headless bubble");
            };
            let Shape::Mesh(mesh) = &shapes[0] else {
                panic!("missing fill")
            };
            assert!(!mesh.indices.is_empty());
            assert!(mesh.vertices.iter().any(|v| v.color.a() > 0));
            assert!(mesh.vertices.iter().all(|v| v.color.a() < 255));
        }
    }
}
