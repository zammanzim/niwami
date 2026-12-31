//! Horizontal push/pop slide transitions when a panel's inner view changes.
//!
//! Moving to a newer or deeper view slides the new content in from the right
//! while the previous view leaves to the left; returning to an earlier or main
//! view reverses the direction (mirrored in RTL layouts).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use egui::epaint::ClippedShape;
use egui::{Id, Rect, Shape, Ui, emath::TSTransform, layers::ShapeIdx, vec2};

const SLIDE_SECONDS: f64 = 0.22;

/// Identifies a view inside a sliding panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    /// Separate contexts (such as another chat's Info panel) reset without sliding.
    pub scope: u64,
    /// Ordered depth/position: higher pushes forward (enters from the right),
    /// lower pops back (enters from the left).
    pub order: u32,
    /// Distinguishes siblings at the same depth (e.g. Archived vs Starred).
    pub variant: u64,
}

impl Key {
    pub(super) const fn new(scope: u64, order: u32, variant: u64) -> Self {
        Self {
            scope,
            order,
            variant,
        }
    }
}

pub(super) fn hash<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone)]
struct Transition {
    started_at: f64,
    /// `+1.0` enters from the right and pushes outgoing content left; `-1.0` reverses.
    direction: f32,
    outgoing: Vec<ClippedShape>,
    origin_width: f32,
}

#[derive(Clone, Default)]
struct State {
    last_key: Option<Key>,
    last_width: f32,
    snapshot: Vec<ClippedShape>,
    transition: Option<Transition>,
}

/// Drops stored state for `id` so reopening a panel starts cleanly without a stale slide.
pub(super) fn reset(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|data| data.remove::<State>(id));
}

/// Draws `add_contents` inside the current panel area, sliding horizontally whenever
/// `key` changes inside the same `scope`.
pub(super) fn show<R>(
    ui: &mut Ui,
    id: Id,
    key: Key,
    enabled: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let rect = ui.available_rect_before_wrap();
    let panel_clip = ui.clip_rect().intersect(rect);
    let now = ui.input(|input| input.time);
    let ctx = ui.ctx().clone();
    let rtl = super::mirror::rtl(&ctx);

    let active_layout = enabled && !cfg!(test) && now > 0.0 && panel_clip.is_positive();
    if !active_layout {
        // Keep the last key aligned while animations are suppressed (e.g. search
        // overlay or sidebar collapse) so returning later does not trigger a stale slide.
        ctx.data_mut(|data| {
            let state = data.get_temp_mut_or_default::<State>(id);
            state.last_key = Some(key);
            state.last_width = rect.width();
            state.transition = None;
            state.snapshot.clear();
        });
        return add_contents(ui);
    }

    let (transition, mut snapshot_buf) = ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_default::<State>(id);
        let mut prev_snapshot = std::mem::take(&mut state.snapshot);
        match state.last_key {
            Some(prev) if prev.scope != key.scope => {
                state.transition = None;
            }
            Some(prev) if prev != key => {
                let forward = key.order > prev.order
                    || (key.order == prev.order && key.variant != prev.variant);
                let direction = match (forward, rtl) {
                    (true, false) | (false, true) => 1.0,
                    (false, false) | (true, true) => -1.0,
                };
                if !prev_snapshot.is_empty() && state.last_width > 1.0 {
                    state.transition = Some(Transition {
                        started_at: now,
                        direction,
                        outgoing: std::mem::take(&mut prev_snapshot),
                        origin_width: state.last_width,
                    });
                } else {
                    state.transition = None;
                }
            }
            _ => {}
        }
        state.last_key = Some(key);
        state.last_width = rect.width();
        let tr = state.transition.take();
        (tr, prev_snapshot)
    });

    let active_transition = transition.and_then(|tr| {
        let elapsed = now - tr.started_at;
        let width_changed = (tr.origin_width - rect.width()).abs() > 2.0;
        if elapsed < 0.0 || elapsed >= SLIDE_SECONDS || width_changed {
            None
        } else {
            Some((tr, elapsed))
        }
    });

    let layer = ui.layer_id();
    let start_idx = ctx.graphics(|gx| gx.get(layer).map_or(ShapeIdx(0), |list| list.next_idx()));
    let inner = add_contents(ui);
    let end_idx = ctx.graphics(|gx| gx.get(layer).map_or(ShapeIdx(0), |list| list.next_idx()));

    let mut remaining_transition = None;
    ctx.graphics_mut(|gx| {
        let Some(list) = gx.get_mut(layer) else {
            snapshot_buf.clear();
            return;
        };

        // Capture untransformed incoming shapes before applying any offset so
        // the next switch (even mid-slide) starts from the exact pixels shown.
        let count = end_idx.0.saturating_sub(start_idx.0);
        snapshot_buf.clear();
        snapshot_buf.extend(
            list.all_entries()
                .skip(start_idx.0)
                .take(count)
                .filter(|clipped| !matches!(clipped.shape, Shape::Noop))
                .cloned(),
        );

        if let Some((tr, elapsed)) = active_transition {
            let t = (elapsed / SLIDE_SECONDS).clamp(0.0, 1.0) as f32;
            let ease = 1.0 - (1.0 - t).powi(3);
            let width = rect.width();
            let in_transform = TSTransform::from_translation(vec2((1.0 - ease) * width * tr.direction, 0.0));
            let out_transform = TSTransform::from_translation(vec2(-ease * width * tr.direction, 0.0));

            for i in start_idx.0..end_idx.0 {
                list.mutate_shape(ShapeIdx(i), |clipped| {
                    let clip = in_transform.mul_rect(clipped.clip_rect).intersect(panel_clip);
                    if clip.is_positive() {
                        clipped.clip_rect = clip;
                        clipped.transform_after_tessellation =
                            in_transform * clipped.transform_after_tessellation;
                    } else {
                        clipped.shape = Shape::Noop;
                        clipped.clip_rect = Rect::NOTHING;
                    }
                });
            }

            for orig in &tr.outgoing {
                let clip = out_transform.mul_rect(orig.clip_rect).intersect(panel_clip);
                if !clip.is_positive() {
                    continue;
                }
                let idx = list.add(clip, orig.shape.clone());
                list.mutate_shape(idx, |clipped| {
                    clipped.transform_after_tessellation =
                        out_transform * orig.transform_after_tessellation;
                });
            }

            remaining_transition = Some(tr);
        }
    });

    // Call outside `ctx.graphics_mut` because `request_repaint` locks the same `Context` RwLock.
    if remaining_transition.is_some() {
        ctx.request_repaint();
    }

    ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_default::<State>(id);
        state.snapshot = snapshot_buf;
        state.transition = remaining_transition;
    });

    inner
}
