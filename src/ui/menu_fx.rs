//! Theme-aware glass backdrop and fade/scale transitions for popup and context menus.

use egui::epaint::{ClippedShape, shape_transform};
use egui::{Id, LayerId, Order, Rect, Shape, emath::TSTransform, layers::ShapeIdx, pos2, vec2};

const OPEN_DURATION: f64 = 0.14;
const CLOSE_DURATION: f64 = 0.13;
const MENU_GLASS_RADIUS: f32 = 16.0;

#[derive(Clone, Default)]
struct Noted {
    pass: u64,
    layers: Vec<LayerId>,
}

#[derive(Clone)]
struct ActiveMenu {
    layer: LayerId,
    opened_at: f64,
    rect: Rect,
    shapes: Vec<ClippedShape>,
}

#[derive(Clone)]
struct ClosingMenu {
    id: Id,
    closed_at: f64,
    rect: Rect,
    shapes: Vec<ClippedShape>,
}

#[derive(Clone, Default)]
struct State {
    open: Vec<ActiveMenu>,
    closing: Vec<ClosingMenu>,
}

fn noted_id() -> Id {
    Id::unique("menu-fx-noted")
}

fn state_id() -> Id {
    Id::unique("menu-fx-state")
}

/// Registers the current foreground popup layer so it receives Liquid Glass
/// refraction and fade/scale transitions at the end of the pass.
pub(super) fn note(ui: &egui::Ui) {
    let layer = ui.layer_id();
    if layer.order != Order::Foreground {
        return;
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|data| {
        let noted = data.get_temp_mut_or_default::<Noted>(noted_id());
        if noted.pass != pass {
            noted.pass = pass;
            noted.layers.clear();
        }
        if !noted.layers.contains(&layer) {
            noted.layers.push(layer);
        }
    });
}

fn scale_transform(rect: Rect, scale: f32, dy: f32) -> TSTransform {
    let pivot = pos2(
        rect.center().x,
        rect.top() + (rect.height() * 0.22).min(36.0),
    );
    TSTransform::from_translation(pivot.to_vec2() + vec2(0.0, dy))
        * TSTransform::from_scaling(scale)
        * TSTransform::from_translation(-pivot.to_vec2())
}

fn layer_rect(ctx: &egui::Context, layer: LayerId) -> Option<Rect> {
    if let Some(rect) = ctx.memory(|memory| memory.area_rect(layer.id))
        && rect.is_positive()
    {
        return Some(rect);
    }
    ctx.graphics(|graphics| {
        let list = graphics.get(layer)?;
        let mut union = Rect::NOTHING;
        for clipped in list.all_entries() {
            let bounds = clipped.shape.visual_bounding_rect();
            if bounds.is_positive() {
                union = union.union(bounds);
            }
        }
        union.is_positive().then_some(union)
    })
}

/// Applies open/close fade + scale animations and Liquid Glass lens backdrops
/// to all noted and open foreground popup/menu layers.
pub(super) fn finish(ctx: &egui::Context, palette: &crate::theme::Palette) {
    let pass = ctx.cumulative_pass_nr();
    let mut active_layers = ctx
        .data(|data| data.get_temp::<Noted>(noted_id()))
        .filter(|noted| noted.pass == pass)
        .map(|noted| noted.layers)
        .unwrap_or_default();

    let visible_layers = ctx.memory(|memory| memory.areas().visible_layer_ids());
    for layer in visible_layers {
        if layer.order == Order::Foreground
            && egui::Popup::is_id_open(ctx, layer.id)
            && !active_layers.contains(&layer)
        {
            active_layers.push(layer);
        }
    }

    let now = ctx.input(|input| input.time);
    let animate = now > 0.0;
    let content_rect = ctx.content_rect();
    let pointer_pos = ctx.pointer_hover_pos();
    let mut state = ctx
        .data(|data| data.get_temp::<State>(state_id()))
        .unwrap_or_default();

    // Move menus that just closed into the fade-and-shrink ghost list.
    let mut still_open = Vec::with_capacity(state.open.len());
    for entry in state.open.drain(..) {
        if active_layers.contains(&entry.layer) {
            still_open.push(entry);
        } else if animate && entry.rect.is_positive() && !entry.shapes.is_empty() {
            state.closing.retain(|item| item.id != entry.layer.id);
            state.closing.push(ClosingMenu {
                id: entry.layer.id,
                closed_at: now,
                rect: entry.rect,
                shapes: entry.shapes,
            });
        }
    }
    state.open = still_open;

    for (index, layer) in active_layers.iter().copied().enumerate() {
        state.closing.retain(|item| item.id != layer.id);
        let Some(rect) = layer_rect(ctx, layer) else {
            continue;
        };
        if rect.width() < 16.0 || rect.height() < 16.0 {
            continue;
        }
        let snapshot = ctx.graphics(|graphics| {
            graphics.get(layer).map(|list| {
                list.all_entries()
                    .filter(|clipped| !matches!(clipped.shape, Shape::Callback(_)))
                    .cloned()
                    .collect::<Vec<_>>()
            })
        });
        let Some(snapshot) = snapshot else {
            continue;
        };
        if snapshot.is_empty() {
            continue;
        }

        let pos = state.open.iter().position(|entry| entry.layer == layer);
        let entry = if let Some(idx) = pos {
            &mut state.open[idx]
        } else {
            state.open.push(ActiveMenu {
                layer,
                opened_at: now,
                rect,
                shapes: Vec::new(),
            });
            state.open.last_mut().expect("just pushed")
        };
        entry.rect = rect;
        entry.shapes = snapshot;

        let ease = if animate {
            let raw = ((now - entry.opened_at) / OPEN_DURATION).clamp(0.0, 1.0) as f32;
            if raw < 1.0 {
                ctx.request_repaint();
            }
            1.0 - (1.0 - raw).powi(3)
        } else {
            1.0
        };
        let scale = 0.92 + 0.08 * ease;
        let alpha = (0.15 + 0.85 * ease).min(1.0);
        let mut dy = -4.0 * (1.0 - ease);
        if ease < 0.999 {
            let candidate = scale_transform(rect, scale, dy).mul_rect(rect);
            if candidate.top() < content_rect.top() {
                dy = (dy + content_rect.top() - candidate.top()).min(0.0);
            }
        }
        let transform = if ease < 0.999 {
            scale_transform(rect, scale, dy)
        } else {
            TSTransform::IDENTITY
        };
        let visual_rect = transform.mul_rect(rect);

        let lens = if palette.is_liquid_glass()
            && content_rect.expand(1.0).contains_rect(visual_rect)
        {
            let surface = if index == 0 {
                super::glass::Surface::Menu
            } else {
                super::glass::Surface::Submenu
            };
            // `ShapeIdx(0)` already carries `transform_after_tessellation`, so
            // pass the un-transformed `rect`; the tessellator maps it once to
            // `visual_rect`.
            let lens = super::glass::menu_lens(
                content_rect,
                pointer_pos,
                rect,
                surface,
                MENU_GLASS_RADIUS * scale,
                alpha,
            );
            (!matches!(lens, Shape::Noop)).then_some(lens)
        } else {
            None
        };

        ctx.graphics_mut(|graphics| {
            let Some(list) = graphics.get_mut(layer) else {
                return;
            };
            let count = list.all_entries().len();
            if alpha < 0.999 {
                for i in 0..count {
                    list.mutate_shape(ShapeIdx(i), |clipped| {
                        shape_transform::adjust_colors(&mut clipped.shape, move |color| {
                            *color = color.gamma_multiply(alpha);
                        });
                    });
                }
            }
            if transform != TSTransform::IDENTITY {
                list.transform_after_rounding(transform);
            }
            if let Some(lens) = lens
                && count > 0
            {
                list.mutate_shape(ShapeIdx(0), |clipped| {
                    let existing = std::mem::replace(&mut clipped.shape, Shape::Noop);
                    clipped.shape = Shape::Vec(vec![lens, existing]);
                });
            }
        });
    }

    state
        .closing
        .retain(|item| animate && (now - item.closed_at) < CLOSE_DURATION);
    for item in &state.closing {
        let raw = ((now - item.closed_at) / CLOSE_DURATION).clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (raw * raw * (3.0 - 2.0 * raw));
        let scale = 0.90 + 0.10 * ease;
        let mut dy = -4.0 * (1.0 - ease);
        let candidate = scale_transform(item.rect, scale, dy).mul_rect(item.rect);
        if candidate.top() < content_rect.top() {
            dy = (dy + content_rect.top() - candidate.top()).min(0.0);
        }
        let transform = scale_transform(item.rect, scale, dy);
        let visual_rect = transform.mul_rect(item.rect);
        let close_layer = LayerId::new(Order::Foreground, Id::unique(("menu-fx-close", item.id)));

        let lens = if palette.is_liquid_glass() {
            let lens = super::glass::menu_lens(
                content_rect,
                pointer_pos,
                visual_rect,
                super::glass::Surface::MenuClose,
                MENU_GLASS_RADIUS * scale,
                ease,
            );
            (!matches!(lens, Shape::Noop)).then_some(lens)
        } else {
            None
        };

        ctx.graphics_mut(|graphics| {
            let list = graphics.entry(close_layer);
            if let Some(lens) = lens {
                list.add(content_rect, lens);
            }
            let start = list.next_idx();
            for clipped in &item.shapes {
                let mut shape = clipped.shape.clone();
                shape_transform::adjust_colors(&mut shape, move |color| {
                    *color = color.gamma_multiply(ease);
                });
                list.add(clipped.clip_rect, shape);
            }
            let end = list.next_idx();
            list.transform_after_rounding_range(start, end, transform);
        });
        ctx.request_repaint();
    }

    ctx.data_mut(|data| data.insert_temp(state_id(), state));
}
