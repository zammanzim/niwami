//! Right-hand island panel for per-chat preset themes, dimming, accent, and bubble colours.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, Rect, Sense, Shape, Stroke,
    TextureHandle, TextureOptions, epaint::PathShape, pos2, vec2,
};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, ChatTheme, InfoView};
use crate::theme::{self, Icon, Palette};
use crate::wallpaper;

pub(crate) struct ThemePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub accent: [u8; 3],
    pub bubble_out: [u8; 3],
    pub bubble_in: [u8; 3],
    pub dim: f32,
    pub full_jpeg: &'static [u8],
    pub thumb_jpeg: &'static [u8],
}

pub(crate) const PRESETS: &[ThemePreset] = &[
    ThemePreset {
        id: "blush_lily",
        name: "Blush Lily",
        accent: [0xd9, 0x6b, 0x8c],
        bubble_out: [0x5f, 0x23, 0x38],
        bubble_in: [0x28, 0x22, 0x26],
        dim: 0.28,
        full_jpeg: include_bytes!("../../assets/wallpapers/blush_lily.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/blush_lily.jpg"),
    },
    ThemePreset {
        id: "prism_pastel",
        name: "Prism Pastel",
        accent: [0xa7, 0x8b, 0xfa],
        bubble_out: [0x48, 0x32, 0x87],
        bubble_in: [0x23, 0x21, 0x2c],
        dim: 0.36,
        full_jpeg: include_bytes!("../../assets/wallpapers/prism_pastel.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/prism_pastel.jpg"),
    },
    ThemePreset {
        id: "pink_water",
        name: "Pink Water",
        accent: [0xe8, 0x79, 0xa8],
        bubble_out: [0x7d, 0x29, 0x5c],
        bubble_in: [0x2a, 0x21, 0x26],
        dim: 0.38,
        full_jpeg: include_bytes!("../../assets/wallpapers/pink_water.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/pink_water.jpg"),
    },
    ThemePreset {
        id: "sky_feather",
        name: "Sky Feather",
        accent: [0x60, 0xb6, 0xf5],
        bubble_out: [0x16, 0x4b, 0x75],
        bubble_in: [0x1e, 0x26, 0x2d],
        dim: 0.40,
        full_jpeg: include_bytes!("../../assets/wallpapers/sky_feather.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/sky_feather.jpg"),
    },
    ThemePreset {
        id: "blue_court",
        name: "Blue Court",
        accent: [0x3b, 0x9e, 0xff],
        bubble_out: [0x0c, 0x47, 0x8a],
        bubble_in: [0x1d, 0x26, 0x30],
        dim: 0.26,
        full_jpeg: include_bytes!("../../assets/wallpapers/blue_court.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/blue_court.jpg"),
    },
    ThemePreset {
        id: "salt_flats",
        name: "Salt Flats",
        accent: [0x4d, 0xc9, 0xc0],
        bubble_out: [0x17, 0x59, 0x5e],
        bubble_in: [0x25, 0x23, 0x28],
        dim: 0.38,
        full_jpeg: include_bytes!("../../assets/wallpapers/salt_flats.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/salt_flats.jpg"),
    },
    ThemePreset {
        id: "pond_reflection",
        name: "Pond Reflection",
        accent: [0x6e, 0xc4, 0x6b],
        bubble_out: [0x25, 0x52, 0x29],
        bubble_in: [0x20, 0x26, 0x21],
        dim: 0.32,
        full_jpeg: include_bytes!("../../assets/wallpapers/pond_reflection.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/pond_reflection.jpg"),
    },
    ThemePreset {
        id: "monstera_rose",
        name: "Monstera Rose",
        accent: [0xd4, 0x7a, 0x82],
        bubble_out: [0x36, 0x47, 0x38],
        bubble_in: [0x28, 0x22, 0x23],
        dim: 0.16,
        full_jpeg: include_bytes!("../../assets/wallpapers/monstera_rose.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/monstera_rose.jpg"),
    },
    ThemePreset {
        id: "dark_dunes",
        name: "Dark Dunes",
        accent: [0xca, 0xd2, 0xde],
        bubble_out: [0x38, 0x3d, 0x42],
        bubble_in: [0x22, 0x25, 0x28],
        dim: 0.10,
        full_jpeg: include_bytes!("../../assets/wallpapers/dark_dunes.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/dark_dunes.jpg"),
    },
    ThemePreset {
        id: "dark_canyon",
        name: "Dark Canyon",
        accent: [0xb8, 0xc2, 0xcc],
        bubble_out: [0x30, 0x35, 0x3b],
        bubble_in: [0x20, 0x22, 0x25],
        dim: 0.05,
        full_jpeg: include_bytes!("../../assets/wallpapers/dark_canyon.jpg"),
        thumb_jpeg: include_bytes!("../../assets/wallpapers/thumbs/dark_canyon.jpg"),
    },
];

pub(crate) fn preset_by_id(id: &str) -> Option<&'static ThemePreset> {
    PRESETS.iter().find(|preset| preset.id == id)
}

pub(super) const ACCENT_SWATCHES: &[[u8; 3]] = &[
    [0x1e, 0xe2, 0x89],
    [0x4b, 0x9f, 0xff],
    [0xb6, 0x88, 0xff],
    [0xff, 0x68, 0x97],
    [0xff, 0xa9, 0x44],
    [0x4d, 0xd5, 0xf3],
    [0xf9, 0x73, 0x16],
    [0xca, 0xd2, 0xde],
];

pub(super) const OUT_SWATCHES: &[[u8; 3]] = &[
    [0x14, 0x4d, 0x37],
    [0x5f, 0x23, 0x38],
    [0x0c, 0x4a, 0x6e],
    [0x48, 0x32, 0x87],
    [0x7d, 0x29, 0x5c],
    [0x17, 0x59, 0x5e],
    [0x25, 0x52, 0x29],
    [0x38, 0x3d, 0x42],
];

pub(super) const IN_SWATCHES: &[[u8; 3]] = &[
    [0x24, 0x26, 0x26],
    [0x28, 0x22, 0x26],
    [0x1d, 0x26, 0x30],
    [0x23, 0x21, 0x2c],
    [0x20, 0x26, 0x21],
    [0x2b, 0x24, 0x1d],
];

const CARD_RADIUS: f32 = 12.0;
const CAROUSEL_CARD_W: f32 = 108.0;
const CAROUSEL_CARD_H: f32 = 72.0;
const CARD_GAP: f32 = 8.0;

#[derive(Clone, Default)]
struct ThumbCache(Arc<Mutex<HashMap<&'static str, TextureHandle>>>);

fn preset_thumb(ctx: &egui::Context, preset: &'static ThemePreset) -> Option<TextureHandle> {
    let cache_id = Id::unique("chat-theme-preset-thumbs");
    let cache = ctx.data_mut(|data| data.get_temp_mut_or_default::<ThumbCache>(cache_id).clone());
    if let Some(tex) = cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(preset.id)
        .cloned()
    {
        return Some(tex);
    }
    let decoded = image::load_from_memory_with_format(preset.thumb_jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    let tex = ctx.load_texture(
        format!("chat-theme-thumb-{}", preset.id),
        image,
        TextureOptions::LINEAR,
    );
    cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(preset.id, tex.clone());
    Some(tex)
}

pub(super) enum PresetPick {
    Preset(&'static str),
    Custom,
}

pub(super) fn active_preset_id(path: Option<&std::path::Path>) -> Option<&str> {
    let name = path?.file_name()?.to_str()?;
    let (_, rest) = name.split_once("-preset-")?;
    rest.strip_suffix(".jpg")
}

pub(super) fn color_rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

pub(super) fn swatch_button(
    ui: &mut egui::Ui,
    rgb: [u8; 3],
    selected: bool,
    accent: Color32,
    panel: Color32,
) -> egui::Response {
    let size = 26.0;
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let center = rect.center();
    if selected {
        ui.painter()
            .circle_stroke(center, 12.5, Stroke::new(2.0, accent));
        ui.painter()
            .circle_stroke(center, 10.5, Stroke::new(2.0, panel));
    }
    ui.painter().circle_filled(
        center,
        if selected { 9.0 } else { 10.5 },
        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
    );
    ui.painter().circle_stroke(
        center,
        if selected { 9.0 } else { 10.5 },
        Stroke::new(
            1.0,
            if response.hovered() {
                Color32::from_white_alpha(110)
            } else {
                Color32::from_white_alpha(45)
            },
        ),
    );
    response
}

pub(super) fn section_divider(ui: &mut egui::Ui, palette: &Palette) {
    let color = if palette.is_liquid_glass() {
        Color32::from_white_alpha(28)
    } else {
        palette.outline
    };
    ui.add_space(6.0);
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, color),
    );
    ui.add_space(10.0);
}

fn paint_selection_ring(ui: &egui::Ui, rect: Rect) {
    ui.painter().rect_stroke(
        rect.expand(1.0),
        CornerRadius::same((CARD_RADIUS + 1.0) as u8),
        Stroke::new(2.0, Color32::from_black_alpha(140)),
        egui::StrokeKind::Outside,
    );
    ui.painter().rect_stroke(
        rect.expand(3.0),
        CornerRadius::same((CARD_RADIUS + 3.0) as u8),
        Stroke::new(2.0, Color32::WHITE),
        egui::StrokeKind::Outside,
    );
}

fn paint_check_badge(ui: &egui::Ui, rect: Rect) {
    let center = pos2(rect.center().x, rect.bottom() - 14.0);
    ui.painter().circle_filled(center, 9.0, Color32::WHITE);
    theme::paint_icon(
        ui,
        Icon::Check,
        Rect::from_center_size(center, vec2(12.0, 12.0)),
        12.0,
        Color32::from_rgb(0x11, 0x1b, 0x21),
    );
}

fn paint_mini_bubbles(ui: &egui::Ui, rect: Rect, bubble_in: [u8; 3], bubble_out: [u8; 3]) {
    let w = (rect.width() * 0.34).clamp(28.0, 44.0);
    let h = (rect.height() * 0.22).clamp(13.0, 20.0);
    let r = (h * 0.34).min(5.5);
    let tail = (h * 0.26).clamp(3.0, 5.0);

    // Incoming bubble (top-left, tail on top-left).
    let in_rect = Rect::from_min_size(
        pos2(rect.left() + rect.width() * 0.20, rect.top() + rect.height() * 0.16),
        vec2(w, h),
    );
    let in_color = Color32::from_rgb(bubble_in[0], bubble_in[1], bubble_in[2]);
    ui.painter()
        .rect_filled(in_rect, CornerRadius::same(r as u8), in_color);
    ui.painter().add(Shape::Path(PathShape::convex_polygon(
        vec![
            pos2(in_rect.left() + r * 0.5, in_rect.top()),
            pos2(in_rect.left() - tail, in_rect.top()),
            pos2(in_rect.left() + 1.0, in_rect.top() + tail + 2.0),
        ],
        in_color,
        Stroke::NONE,
    )));

    // Outgoing bubble (middle-right, tail on top-right).
    let out_rect = Rect::from_min_size(
        pos2(rect.right() - rect.width() * 0.16 - w, rect.top() + rect.height() * 0.44),
        vec2(w, h),
    );
    let out_color = Color32::from_rgb(bubble_out[0], bubble_out[1], bubble_out[2]);
    ui.painter()
        .rect_filled(out_rect, CornerRadius::same(r as u8), out_color);
    ui.painter().add(Shape::Path(PathShape::convex_polygon(
        vec![
            pos2(out_rect.right() - r * 0.5, out_rect.top()),
            pos2(out_rect.right() + tail, out_rect.top()),
            pos2(out_rect.right() - 1.0, out_rect.top() + tail + 2.0),
        ],
        out_color,
        Stroke::NONE,
    )));
}

fn preset_card(
    ui: &mut egui::Ui,
    palette: &Palette,
    preset: &'static ThemePreset,
    size: egui::Vec2,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(preset.name);
    let corners = CornerRadius::same(CARD_RADIUS as u8);
    if let Some(tex) = preset_thumb(ui.ctx(), preset) {
        let uv = wallpaper::cover_uv(tex.resolution_vec2(), rect.size());
        egui::Image::from_texture(&tex)
            .uv(uv)
            .fit_to_exact_size(rect.size())
            .corner_radius(corners)
            .paint_at(ui, rect);
        ui.painter().rect_filled(
            rect,
            corners,
            Color32::from_black_alpha((preset.dim * 255.0).round() as u8),
        );
    } else {
        ui.painter().rect_filled(rect, corners, palette.surface);
    }
    paint_mini_bubbles(ui, rect, preset.bubble_in, preset.bubble_out);
    ui.painter().rect_stroke(
        rect,
        corners,
        Stroke::new(
            1.0,
            if response.hovered() {
                Color32::from_white_alpha(120)
            } else {
                Color32::from_white_alpha(48)
            },
        ),
        egui::StrokeKind::Inside,
    );
    if selected {
        paint_selection_ring(ui, rect);
        paint_check_badge(ui, rect);
    }
    response
}

fn custom_card(
    ui: &mut egui::Ui,
    palette: &Palette,
    label: &str,
    size: egui::Vec2,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let corners = CornerRadius::same(CARD_RADIUS as u8);
    let fill = if palette.is_liquid_glass() {
        Color32::from_white_alpha(if response.hovered() { 34 } else { 20 })
    } else if response.hovered() {
        palette.surface_hover
    } else {
        palette.surface
    };
    ui.painter().rect_filled(rect, corners, fill);
    ui.painter().rect_stroke(
        rect,
        corners,
        Stroke::new(
            1.0,
            if response.hovered() {
                palette.accent.gamma_multiply(0.85)
            } else if palette.is_liquid_glass() {
                Color32::from_white_alpha(72)
            } else {
                palette.outline
            },
        ),
        egui::StrokeKind::Inside,
    );
    let offset_y = if selected { -14.0 } else { -8.0 };
    let icon_rect = Rect::from_center_size(
        pos2(rect.center().x, rect.center().y + offset_y),
        vec2(20.0, 20.0),
    );
    theme::paint_icon(
        ui,
        Icon::Plus,
        icon_rect,
        20.0,
        if response.hovered() || selected {
            palette.accent
        } else {
            palette.text
        },
    );
    ui.painter().text(
        pos2(rect.center().x, icon_rect.bottom() + 9.0),
        Align2::CENTER_CENTER,
        label,
        theme::medium(11.5),
        if response.hovered() || selected {
            palette.text
        } else {
            palette.secondary
        },
    );
    if selected {
        paint_selection_ring(ui, rect);
        paint_check_badge(ui, rect);
    }
    response
}

pub(super) fn preset_carousel(
    ui: &mut egui::Ui,
    palette: &Palette,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    active_preset: Option<&str>,
    custom_active: bool,
    custom_label: &str,
) -> Option<PresetPick> {
    let card_size = vec2(CAROUSEL_CARD_W, CAROUSEL_CARD_H);
    let mut picked = None;
    egui::ScrollArea::horizontal()
        .id_salt(id_salt)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(4, 4)).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = CARD_GAP;
                    // Row 1: first preset, then odd indices.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = CARD_GAP;
                        for (idx, preset) in PRESETS.iter().enumerate() {
                            if idx != 0 && idx % 2 == 0 {
                                continue;
                            }
                            let selected = active_preset == Some(preset.id);
                            if preset_card(ui, palette, preset, card_size, selected).clicked() {
                                picked = Some(PresetPick::Preset(preset.id));
                            }
                        }
                    });
                    // Row 2: + Custom in column 1, then remaining even indices.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = CARD_GAP;
                        if custom_card(ui, palette, custom_label, card_size, custom_active)
                            .clicked()
                        {
                            picked = Some(PresetPick::Custom);
                        }
                        for (idx, preset) in PRESETS.iter().enumerate() {
                            if idx == 0 || idx % 2 != 0 {
                                continue;
                            }
                            let selected = active_preset == Some(preset.id);
                            if preset_card(ui, palette, preset, card_size, selected).clicked() {
                                picked = Some(PresetPick::Preset(preset.id));
                            }
                        }
                    });
                });
            });
        });
    picked
}

pub(super) fn preset_grid(
    ui: &mut egui::Ui,
    palette: &Palette,
    active_preset: Option<&str>,
    custom_active: bool,
    custom_label: &str,
) -> Option<PresetPick> {
    let col_w = ((ui.available_width() - CARD_GAP) / 2.0).max(96.0);
    let card_h = (col_w * 0.66).round();
    let card_size = vec2(col_w, card_h);
    let mut picked = None;

    enum Slot {
        Preset(&'static ThemePreset),
        Custom,
    }
    let mut slots: Vec<Slot> = Vec::with_capacity(PRESETS.len() + 1);
    if let Some(first) = PRESETS.first() {
        slots.push(Slot::Preset(first));
    }
    slots.push(Slot::Custom);
    for preset in PRESETS.iter().skip(1) {
        slots.push(Slot::Preset(preset));
    }

    for pair in slots.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CARD_GAP;
            for slot in pair {
                match slot {
                    Slot::Preset(preset) => {
                        let selected = active_preset == Some(preset.id);
                        if preset_card(ui, palette, preset, card_size, selected).clicked() {
                            picked = Some(PresetPick::Preset(preset.id));
                        }
                    }
                    Slot::Custom => {
                        if custom_card(ui, palette, custom_label, card_size, custom_active)
                            .clicked()
                        {
                            picked = Some(PresetPick::Custom);
                        }
                    }
                }
            }
        });
    }
    picked
}

fn transform_shapes(
    ctx: &egui::Context,
    layer: egui::LayerId,
    from: egui::layers::ShapeIdx,
    to: egui::layers::ShapeIdx,
    dx: f32,
    alpha: f32,
    clip_bounds: Rect,
) {
    if from.0 >= to.0 {
        return;
    }
    let tr = egui::emath::TSTransform::from_translation(vec2(dx, 0.0));
    let alpha = alpha.clamp(0.0, 1.0);
    ctx.graphics_mut(|gx| {
        let Some(list) = gx.get_mut(layer) else {
            return;
        };
        for i in from.0..to.0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |clipped| {
                let clip = tr.mul_rect(clipped.clip_rect).intersect(clip_bounds);
                if clip.is_positive() {
                    clipped.clip_rect = clip;
                    clipped.transform_after_tessellation =
                        tr * clipped.transform_after_tessellation;
                    egui::epaint::shape_transform::adjust_colors(
                        &mut clipped.shape,
                        move |color| {
                            *color = color.gamma_multiply(alpha);
                        },
                    );
                } else {
                    clipped.shape = Shape::Noop;
                    clipped.clip_rect = Rect::NOTHING;
                }
            });
        }
    });
}

/// Switches between the preset carousel and the 2-column `See all` grid with a
/// smooth horizontal slide, crossfade, and height transition.
pub(super) fn preset_switch_animated(
    ui: &mut egui::Ui,
    palette: &Palette,
    id_salt: &'static str,
    see_all: bool,
    active_preset: Option<&str>,
    custom_active: bool,
    custom_label: &str,
) -> Option<PresetPick> {
    let ctx = ui.ctx().clone();
    let base_id = Id::unique(id_salt);
    let anim_id = base_id.with("see-all-anim");
    let carousel_h_id = base_id.with("carousel-h");
    let t = ctx.animate_bool_with_time(anim_id, see_all, 0.24);

    let width = ui.available_width().max(120.0);
    let default_carousel_h = CAROUSEL_CARD_H * 2.0 + CARD_GAP + 8.0;
    let rows = (PRESETS.len() + 1).div_ceil(2);
    let col_w = ((width - CARD_GAP) / 2.0).max(96.0);
    let card_h = (col_w * 0.66).round();
    let grid_h =
        rows as f32 * card_h + rows.saturating_sub(1) as f32 * ui.spacing().item_spacing.y;

    if t <= 0.001 {
        let start_y = ui.cursor().top();
        let pick = preset_carousel(
            ui,
            palette,
            id_salt,
            active_preset,
            custom_active,
            custom_label,
        );
        let measured = (ui.cursor().top() - start_y).max(default_carousel_h);
        ctx.data_mut(|data| data.insert_temp(carousel_h_id, measured));
        return pick;
    }

    if t >= 0.999 {
        return preset_grid(ui, palette, active_preset, custom_active, custom_label);
    }

    ctx.request_repaint();
    let ease = t * t * (3.0 - 2.0 * t);
    let carousel_h = ctx
        .data(|data| data.get_temp::<f32>(carousel_h_id))
        .unwrap_or(default_carousel_h);
    let height = (carousel_h + (grid_h - carousel_h) * ease).max(0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let clip_bounds = ui.clip_rect().intersect(rect);
    if !clip_bounds.is_positive() {
        return None;
    }

    let dir = if super::mirror::rtl(&ctx) { -1.0 } else { 1.0 };
    let slide_px = 28.0;
    let layer = ui.layer_id();

    let start = ctx.graphics(|gx| gx.get(layer).map_or(egui::layers::ShapeIdx(0), |l| l.next_idx()));
    let mut carousel_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    carousel_ui.shrink_clip_rect(clip_bounds);
    let _ = preset_carousel(
        &mut carousel_ui,
        palette,
        id_salt,
        active_preset,
        custom_active,
        custom_label,
    );
    let mid = ctx.graphics(|gx| gx.get(layer).map_or(egui::layers::ShapeIdx(0), |l| l.next_idx()));

    let mut grid_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    grid_ui.shrink_clip_rect(clip_bounds);
    let _ = preset_grid(
        &mut grid_ui,
        palette,
        active_preset,
        custom_active,
        custom_label,
    );
    let end = ctx.graphics(|gx| gx.get(layer).map_or(egui::layers::ShapeIdx(0), |l| l.next_idx()));

    transform_shapes(
        &ctx,
        layer,
        start,
        mid,
        -ease * slide_px * dir,
        1.0 - ease,
        clip_bounds,
    );
    transform_shapes(
        &ctx,
        layer,
        mid,
        end,
        (1.0 - ease) * slide_px * dir,
        ease,
        clip_bounds,
    );
    None
}

/// Compact rounded preview of the active global wallpaper and sample bubbles.
pub(super) fn live_preview(
    ui: &mut egui::Ui,
    palette: &Palette,
    look: &wallpaper::Look,
    locale: crate::i18n::Locale,
) {
    let width = ui.available_width().max(120.0);
    let height = 136.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let radius = CornerRadius::same(16);
    {
        let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        clipped.shrink_clip_rect(rect);
        wallpaper::paint_rect_rounded(&clipped, rect, radius, look);
        // Sample incoming bubble (left).
        let in_text = gettext(locale, "Hey! How does this look?");
        let in_galley = clipped.painter().layout_no_wrap(
            in_text.into_owned(),
            theme::regular(13.0),
            palette.text,
        );
        let in_time = clipped.painter().layout_no_wrap(
            "10:41".to_owned(),
            theme::regular(10.0),
            palette.secondary,
        );
        let in_w = (in_galley.size().x + in_time.size().x + 30.0).min(width - 48.0);
        let in_rect = Rect::from_min_size(pos2(rect.left() + 18.0, rect.top() + 20.0), vec2(in_w, 36.0));
        clipped
            .painter()
            .rect_filled(in_rect, CornerRadius::same(12), palette.bubble_in);
        clipped.painter().add(Shape::Path(PathShape::convex_polygon(
            vec![
                pos2(in_rect.left() + 4.0, in_rect.top()),
                pos2(in_rect.left() - 6.0, in_rect.top()),
                pos2(in_rect.left() + 1.0, in_rect.top() + 9.0),
            ],
            palette.bubble_in,
            Stroke::NONE,
        )));
        clipped.painter().galley(
            pos2(in_rect.left() + 12.0, in_rect.center().y - in_galley.size().y * 0.5),
            in_galley,
            palette.text,
        );
        clipped.painter().galley(
            pos2(in_rect.right() - 10.0 - in_time.size().x, in_rect.bottom() - 7.0 - in_time.size().y),
            in_time,
            palette.secondary,
        );

        // Sample outgoing bubble (right).
        let out_text = gettext(locale, "Looks super clean!");
        let out_galley = clipped.painter().layout_no_wrap(
            out_text.into_owned(),
            theme::regular(13.0),
            palette.text,
        );
        let out_time = clipped.painter().layout_no_wrap(
            "10:42".to_owned(),
            theme::regular(10.0),
            palette.secondary,
        );
        let out_w = (out_galley.size().x + out_time.size().x + 48.0).min(width - 48.0);
        let out_rect = Rect::from_min_size(
            pos2(rect.right() - 18.0 - out_w, rect.bottom() - 20.0 - 36.0),
            vec2(out_w, 36.0),
        );
        clipped
            .painter()
            .rect_filled(out_rect, CornerRadius::same(12), palette.bubble_out);
        clipped.painter().add(Shape::Path(PathShape::convex_polygon(
            vec![
                pos2(out_rect.right() - 4.0, out_rect.top()),
                pos2(out_rect.right() + 6.0, out_rect.top()),
                pos2(out_rect.right() - 1.0, out_rect.top() + 9.0),
            ],
            palette.bubble_out,
            Stroke::NONE,
        )));
        clipped.painter().galley(
            pos2(out_rect.left() + 12.0, out_rect.center().y - out_galley.size().y * 0.5),
            out_galley,
            palette.text,
        );
        let tick_rect = Rect::from_center_size(
            pos2(out_rect.right() - 14.0, out_rect.bottom() - 12.0),
            vec2(13.0, 13.0),
        );
        theme::paint_icon(&clipped, Icon::CheckCheck, tick_rect, 13.0, palette.read);
        clipped.painter().galley(
            pos2(tick_rect.left() - 3.0 - out_time.size().x, out_rect.bottom() - 7.0 - out_time.size().y),
            out_time,
            palette.secondary,
        );
    }
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(
            1.0,
            if palette.is_liquid_glass() {
                Color32::from_white_alpha(super::glass::PLATE_EDGE)
            } else {
                palette.outline
            },
        ),
        egui::StrokeKind::Inside,
    );
}

/// Pool selector and shuffle controls for random per-chat themes.
pub(super) fn random_theme_controls(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let locale = app.locale;
    let enabled = app.settings.random_chat_theme;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            theme::text(
                ui,
                gettext(locale, "Random chat theme").as_ref(),
                theme::medium(13.5),
                palette.text,
            );
            theme::text(
                ui,
                gettext(locale, "Chats with their own theme stay untouched.").as_ref(),
                theme::regular(11.5),
                palette.dim,
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut value = enabled;
            if super::widgets::switch(ui, &mut value).changed() {
                app.actions.push(Action::SetRandomChatTheme(value));
            }
        });
    });

    if !enabled {
        return;
    }

    ui.add_space(6.0);
    let pool = app.settings.random_theme_pool.clone();
    let count = if pool.is_empty() {
        PRESETS.len()
    } else {
        PRESETS
            .iter()
            .filter(|preset| pool.iter().any(|id| id == preset.id))
            .count()
    };
    ui.horizontal(|ui| {
        let status = if pool.is_empty() {
            gettext(locale, "All {count} themes")
                .replace("{count}", &PRESETS.len().to_string())
        } else {
            gettext(locale, "{count} selected").replace("{count}", &count.to_string())
        };
        theme::text(ui, &status, theme::regular(12.0), palette.secondary);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::soft_button(
                ui,
                palette,
                Some(Icon::Refresh),
                gettext(locale, "Shuffle").as_ref(),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::ShuffleRandomThemes);
            }
            if !pool.is_empty()
                && ui
                    .add(
                        egui::Label::new(
                            egui::RichText::new(gettext(locale, "All").as_ref())
                                .font(theme::regular(12.0))
                                .color(palette.accent),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                app.actions.push(Action::SetRandomThemePool(Vec::new()));
            }
        });
    });

    ui.add_space(6.0);
    let thumb_size = vec2(68.0, 46.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for preset in PRESETS {
            let included = pool.is_empty() || pool.iter().any(|id| id == preset.id);
            let (rect, response) = ui.allocate_exact_size(thumb_size, Sense::click());
            let response = response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(preset.name);
            let corners = CornerRadius::same(9);
            if let Some(tex) = preset_thumb(ui.ctx(), preset) {
                let uv = wallpaper::cover_uv(tex.resolution_vec2(), rect.size());
                egui::Image::from_texture(&tex)
                    .uv(uv)
                    .fit_to_exact_size(rect.size())
                    .corner_radius(corners)
                    .tint(if included {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(80)
                    })
                    .paint_at(ui, rect);
                let dim = if included {
                    preset.dim
                } else {
                    0.55
                };
                ui.painter()
                    .rect_filled(rect, corners, Color32::from_black_alpha((dim * 255.0).round() as u8));
            } else {
                ui.painter().rect_filled(rect, corners, palette.surface);
            }
            if included {
                paint_mini_bubbles(ui, rect, preset.bubble_in, preset.bubble_out);
                ui.painter().rect_stroke(
                    rect,
                    corners,
                    Stroke::new(1.5, Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
                let check_center = pos2(rect.right() - 10.0, rect.bottom() - 10.0);
                ui.painter().circle_filled(check_center, 7.0, palette.accent);
                theme::paint_icon(
                    ui,
                    Icon::Check,
                    Rect::from_center_size(check_center, vec2(9.0, 9.0)),
                    9.0,
                    palette.on_accent,
                );
            } else {
                ui.painter().rect_stroke(
                    rect,
                    corners,
                    Stroke::new(1.0, Color32::from_white_alpha(40)),
                    egui::StrokeKind::Inside,
                );
            }
            if response.clicked() {
                app.actions.push(Action::ToggleRandomThemePreset(preset.id));
            }
        }
    });
}

fn see_all_grid(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    chat_id: &str,
    theme: &ChatTheme,
) {
    let active_preset = active_preset_id(theme.wallpaper_image.as_deref());
    let custom_active = theme.wallpaper_image.is_some() && active_preset.is_none();
    let custom_label = gettext(app.locale, "Custom");
    if let Some(pick) = preset_grid(ui, palette, active_preset, custom_active, custom_label.as_ref())
    {
        match pick {
            PresetPick::Preset(preset_id) => {
                app.actions.push(Action::ApplyChatPreset {
                    chat: chat_id.to_owned(),
                    preset_id,
                });
            }
            PresetPick::Custom => {
                app.actions
                    .push(Action::PickChatWallpaperImage(chat_id.to_owned()));
            }
        }
    }
}

fn see_all_id(chat_id: &str) -> Id {
    Id::unique(("chat-theme-see-all", chat_id))
}

pub(super) fn see_all_open(ctx: &egui::Context, chat_id: &str) -> bool {
    ctx.data(|data| data.get_temp::<bool>(see_all_id(chat_id)))
        .unwrap_or(false)
}

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, chat_id: &str) {
    let global_palette = app.base_palette;
    let palette = app.chat_palette(chat_id);
    let locale = app.locale;
    let mut theme = app.chat_themes.get(chat_id).cloned().unwrap_or_default();
    let has_override = !theme.is_empty();
    let mut changed = false;

    let see_all_id = see_all_id(chat_id);
    let see_all = see_all_open(ui.ctx(), chat_id);
    let mut next_see_all = see_all;

    Frame::new()
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            let room = super::pane::caption_header(ui, vec2(14.0, 8.0));
            let rtl = super::mirror::rtl(ui.ctx());
            super::mirror::horizontal(ui, rtl, |ui| {
                ui.set_min_height(super::conversation::HEADER_ROW);
                ui.add_space(if rtl { room.right } else { room.left });
                let back_label = gettext(locale, "Back");
                if theme::icon_button(
                    ui,
                    Icon::ArrowLeft,
                    18.0,
                    palette.secondary,
                    palette.text,
                    back_label.as_ref(),
                )
                .clicked()
                {
                    if see_all {
                        next_see_all = false;
                    } else {
                        app.actions.push(Action::ShowInfo(InfoView::Overview));
                    }
                }
                ui.add_space(6.0);
                let heading = if see_all {
                    gettext(locale, "Preset theme")
                } else {
                    gettext(locale, "Chat theme")
                };
                theme::text(ui, heading.as_ref(), theme::semibold(16.0), palette.text);
                ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
                    let reset = ui
                        .add_enabled_ui(has_override, |ui| {
                            theme::pill_button(
                                ui,
                                &palette,
                                gettext(locale, "Reset").as_ref(),
                                false,
                            )
                        })
                        .inner;
                    if reset.clicked() {
                        app.actions.push(Action::ResetChatTheme(chat_id.to_owned()));
                    }
                });
            });
        });

    let divider = if palette.is_liquid_glass() {
        Color32::from_white_alpha(28)
    } else {
        palette.outline
    };
    ui.painter()
        .hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, divider));

    egui::ScrollArea::vertical()
        .id_salt(("chat-theme-scroll", chat_id, see_all))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.0;

                    if see_all {
                        see_all_grid(app, ui, &palette, chat_id, &theme);
                        return;
                    }

                    if let Some(chat) = app.chat(chat_id) {
                        let subtitle = format!("For: {}", app.chat_title(chat));
                        theme::text(ui, &subtitle, theme::regular(12.0), palette.secondary);
                    }

                    // 1. Preset theme (2-row horizontal carousel with + Custom at row 2 col 1).
                    let active_preset = active_preset_id(theme.wallpaper_image.as_deref());
                    let custom_active = theme.wallpaper_image.is_some() && active_preset.is_none();
                    let custom_label = gettext(locale, "Custom");
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Preset theme").as_ref(),
                            theme::semibold(13.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(gettext(locale, "See all").as_ref())
                                            .font(theme::medium(12.0))
                                            .color(palette.accent),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(
                                        1.0,
                                        if palette.is_liquid_glass() {
                                            Color32::from_white_alpha(48)
                                        } else {
                                            palette.outline
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(14)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                next_see_all = true;
                            }
                        });
                    });

                    if let Some(pick) = preset_carousel(
                        ui,
                        &palette,
                        ("chat-theme-carousel", chat_id),
                        active_preset,
                        custom_active,
                        custom_label.as_ref(),
                    ) {
                        match pick {
                            PresetPick::Preset(preset_id) => {
                                app.actions.push(Action::ApplyChatPreset {
                                    chat: chat_id.to_owned(),
                                    preset_id,
                                });
                            }
                            PresetPick::Custom => {
                                app.actions
                                    .push(Action::PickChatWallpaperImage(chat_id.to_owned()));
                            }
                        }
                    }

                    section_divider(ui, &palette);

                    // 2. Dimming.
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Dimming").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        if theme.wallpaper_image.is_some() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                gettext(locale, "Remove").as_ref(),
                                            )
                                            .font(theme::regular(11.5))
                                            .color(palette.accent),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    app.actions.push(Action::RemoveChatWallpaperImage(
                                        chat_id.to_owned(),
                                    ));
                                }
                            });
                        }
                    });
                    let mut dim_pct =
                        (theme.dim.unwrap_or(0.0).clamp(0.0, 0.8) * 100.0).round() as i32;
                    if ui
                        .add(
                            egui::Slider::new(&mut dim_pct, 0..=80)
                                .suffix("%")
                                .show_value(true),
                        )
                        .changed()
                    {
                        theme.dim = Some(dim_pct as f32 / 100.0);
                        changed = true;
                    }

                    section_divider(ui, &palette);

                    // 3. Accent colour (overrides global accent inside this chat).
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Accent colour").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut acc_rgb = theme
                                .accent
                                .unwrap_or_else(|| color_rgb(global_palette.accent));
                            if ui.color_edit_button_srgb(&mut acc_rgb).changed() {
                                theme.accent = Some(acc_rgb);
                                changed = true;
                            }
                            if theme.accent.is_some() {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(gettext(locale, "Global").as_ref())
                                                .font(theme::regular(11.5))
                                                .color(palette.accent),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    theme.accent = None;
                                    changed = true;
                                }
                            } else {
                                theme::text(
                                    ui,
                                    gettext(locale, "Global").as_ref(),
                                    theme::regular(11.5),
                                    palette.secondary,
                                );
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for &rgb in ACCENT_SWATCHES {
                            let selected = theme.accent == Some(rgb);
                            if swatch_button(ui, rgb, selected, palette.accent, palette.panel)
                                .clicked()
                            {
                                theme.accent = Some(rgb);
                                changed = true;
                            }
                        }
                    });

                    section_divider(ui, &palette);

                    // 4. Outgoing bubble colour (You / Right).
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Your bubble (right)").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut out_rgb = theme
                                .bubble_out
                                .unwrap_or_else(|| color_rgb(palette.bubble_out));
                            if ui.color_edit_button_srgb(&mut out_rgb).changed() {
                                theme.bubble_out = Some(out_rgb);
                                changed = true;
                            }
                            if theme.bubble_out.is_some()
                                && ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                gettext(locale, "Default").as_ref(),
                                            )
                                            .font(theme::regular(11.5))
                                            .color(palette.accent),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                theme.bubble_out = None;
                                changed = true;
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for &rgb in OUT_SWATCHES {
                            let selected = theme.bubble_out == Some(rgb);
                            if swatch_button(ui, rgb, selected, palette.accent, palette.panel)
                                .clicked()
                            {
                                theme.bubble_out = Some(rgb);
                                changed = true;
                            }
                        }
                    });

                    section_divider(ui, &palette);

                    // 5. Incoming bubble colour (Peer / Left).
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Peer bubble (left)").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut in_rgb = theme
                                .bubble_in
                                .unwrap_or_else(|| color_rgb(palette.bubble_in));
                            if ui.color_edit_button_srgb(&mut in_rgb).changed() {
                                theme.bubble_in = Some(in_rgb);
                                changed = true;
                            }
                            if theme.bubble_in.is_some()
                                && ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                gettext(locale, "Default").as_ref(),
                                            )
                                            .font(theme::regular(11.5))
                                            .color(palette.accent),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                theme.bubble_in = None;
                                changed = true;
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for &rgb in IN_SWATCHES {
                            let selected = theme.bubble_in == Some(rgb);
                            if swatch_button(ui, rgb, selected, palette.accent, palette.panel)
                                .clicked()
                            {
                                theme.bubble_in = Some(rgb);
                                changed = true;
                            }
                        }
                    });
                });
        });

    if next_see_all != see_all {
        ui.ctx()
            .data_mut(|data| data.insert_temp(see_all_id, next_see_all));
        ui.ctx().request_repaint();
    }

    if changed {
        app.actions.push(Action::SetChatTheme {
            chat: chat_id.to_owned(),
            theme,
        });
    }
}
