//! Mouse gestures belong to the open transcript. Only ids and geometry
//! survive a frame. The lifted picture is repainted from this pass's shapes.
use super::*;
use egui::{Id, Pos2, emath::TSTransform, layers::ShapeIdx};

const HOLD: f64 = 0.38;
const REPLY: f32 = 50.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Press,
    Reply,
    Lift,
    Forward,
}

fn phase(current: Phase, delta: Vec2, age: f64, owns_drag: bool) -> Option<Phase> {
    match current {
        Phase::Press if delta.length() > 6.0 => {
            (owns_drag && delta.x.abs() > delta.y.abs() * 1.4).then_some(Phase::Reply)
        }
        Phase::Press if age >= HOLD => Some(Phase::Lift),
        Phase::Lift if delta.length() > 10.0 => Some(Phase::Forward),
        other => Some(other),
    }
}

#[derive(Clone)]
struct Press {
    row: Id,
    message: String,
    origin: Pos2,
    since: f64,
    pass: u64,
    phase: Phase,
}

fn lift_id() -> Id {
    Id::unique("lifted-message-pass")
}

pub(super) fn lifted(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| {
        d.get_temp::<u64>(lift_id())
            .is_some_and(|last| pass <= last + 1)
    })
}

#[derive(Clone)]
struct Target {
    pass: u64,
    chat: ChatId,
    rect: Rect,
}

fn target_id(app: &App) -> Id {
    Id::unique(("bubble-drop-target", &app.account().id))
}

/// Record only a currently visible target, never a cached row from before a scroll.
pub(in crate::ui) fn destination(ui: &egui::Ui, app: &App, chat: &Chat, rect: Rect) {
    if ui.rect_contains_pointer(rect) && lifted(ui.ctx()) {
        let target = Target {
            pass: ui.ctx().cumulative_pass_nr(),
            chat: chat.id.clone(),
            rect: rect.intersect(ui.clip_rect()),
        };
        ui.ctx().data_mut(|d| d.insert_temp(target_id(app), target));
    }
}

pub(super) struct Gesture {
    key: Id,
    now: f64,
    pointer: Option<Pos2>,
    pressed: bool,
    active: Option<Press>,
    picture: Option<(Rect, egui::LayerId, std::ops::Range<usize>)>,
}

impl Gesture {
    pub(super) fn begin(ui: &egui::Ui, view: Id, app: &App, now: f64) -> Self {
        let key = view.with("bubble-gesture");
        let pass = ui.ctx().cumulative_pass_nr();
        let (pressed, pointer) = ui.input(|i| {
            let enabled = i.focused
                && !i.any_touches()
                && i.modifiers.is_none()
                && !i.key_down(Key::Escape)
                && !i.pointer.secondary_down()
                && (i.pointer.primary_down() || i.pointer.primary_released())
                && app.selection.is_none()
                && app.dialog.is_none()
                && app.image_preview.is_none();
            (
                i.pointer.primary_pressed(),
                i.pointer.interact_pos().filter(|_| enabled),
            )
        });
        let active = ui
            .ctx()
            .data_mut(|d| {
                let p = d.get_temp::<Press>(key);
                d.remove::<Press>(key);
                p
            })
            .filter(|p| !pressed && pointer.is_some() && p.pass + 1 == pass);
        Self {
            key,
            now,
            pointer,
            pressed,
            active,
            picture: None,
        }
    }

    pub(super) fn before(
        &mut self,
        ui: &egui::Ui,
        message: &Message,
        album: Option<&[Message]>,
        actions: usize,
    ) -> Option<(Rect, ShapeIdx, usize)> {
        let pos = self.pointer?;
        if !self.pressed && self.active.is_none() {
            return None;
        }
        let row = bubble_id(&message.chat, &message.id);
        if !self.pressed && self.active.as_ref()?.row != row {
            return None;
        }
        let rect = ui.ctx().data(|d| d.get_temp::<Rect>(row.with("rect")))?;
        if self.pressed
            && ui.rect_contains_pointer(rect)
            && !message
                .id
                .starts_with(crate::archive::chat_import::IMPORT_PREVIEW_ID_PREFIX)
        {
            let tile = album
                .and_then(|_| {
                    ui.ctx()
                        .data(|d| d.get_temp::<Vec<(Rect, String)>>(album_tiles_id(row)))
                })
                .and_then(|tiles| tiles.into_iter().find(|(tile, _)| tile.contains(pos)));
            self.active = Some(Press {
                row,
                message: tile.map_or_else(|| message.id.clone(), |(_, id)| id),
                origin: pos,
                since: self.now,
                pass: ui.ctx().cumulative_pass_nr(),
                phase: Phase::Press,
            });
            self.pressed = false;
        }
        let press = self.active.as_mut()?;
        if press.row != row {
            return None;
        }
        let ctx = ui.ctx();
        let drag = ctx.dragged_id().or_else(|| ctx.drag_stopped_id());
        let next = phase(
            press.phase,
            pos - press.origin,
            self.now - press.since,
            drag == Some(row),
        );
        let Some(next) = next else {
            self.active = None;
            return None;
        };
        press.phase = next;
        press.pass = ctx.cumulative_pass_nr();
        if matches!(next, Phase::Lift | Phase::Forward) && ui.input(|i| i.pointer.primary_down()) {
            ctx.set_dragged_id(row);
            ctx.data_mut(|d| d.insert_temp(lift_id(), press.pass));
        }
        (next != Phase::Press).then(|| (rect, ui.painter().add(egui::Shape::Noop), actions))
    }

    pub(super) fn after(
        &mut self,
        ui: &egui::Ui,
        capture: Option<(Rect, ShapeIdx, usize)>,
        actions: &mut Vec<Action>,
    ) {
        let Some((rect, first, start)) = capture else {
            return;
        };
        // A long press on an attachment or link must not open it on release.
        if ui.input(|i| i.pointer.primary_released()) {
            actions.truncate(start);
        }
        let layer = ui.layer_id();
        if let Some(end) = ui.ctx().graphics(|g| g.get(layer).map(|p| p.next_idx())) {
            self.picture = Some((rect, layer, first.0 + 1..end.0));
        }
    }

    pub(super) fn finish(self, ui: &mut egui::Ui, app: &mut App, chat: &Chat, viewport: Rect) {
        let (Some(p), Some(pos)) = (self.active, self.pointer) else {
            return;
        };
        let ctx = ui.ctx().clone();
        if p.pass != ctx.cumulative_pass_nr() || app.open_chat.as_ref() != Some(&chat.id) {
            return;
        }
        let Some(message) = app
            .conversations
            .get(&chat.id)
            .and_then(|c| c.message(&p.message))
        else {
            return;
        };
        let release = ui.input(|i| i.pointer.primary_released());
        let delta = pos - p.origin;
        let age = self.now - p.since;
        if p.phase == Phase::Press {
            // Glass headers and the composer sit over scrolled messages.
            if !viewport.contains(p.origin) {
                return;
            }
            ctx.request_repaint_after(Duration::from_secs_f64((HOLD - age).max(0.0)));
        } else if let Some((rect, layer, range)) = self.picture {
            let palette = app.chat_palette(&chat.id);
            let paint = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, self.key));
            let mut center = rect.center();
            let mut scale = 1.0;
            let mut badge = None;
            match p.phase {
                Phase::Reply => {
                    if !chat.can_send()
                        || !can_reply(&message.content)
                        || matches!(message.content, Content::PhoneOnly { .. })
                    {
                        return;
                    }
                    let ready = delta.x.abs() >= REPLY && delta.y.abs() < REPLY;
                    if release {
                        ctx.request_repaint();
                        if ready && viewport.contains(pos) {
                            app.actions.push(Action::Reply(p.message));
                        }
                        return;
                    }
                    center.x += delta.x.clamp(-68.0, 68.0);
                    let edge = if delta.x > 0.0 {
                        rect.left()
                    } else {
                        rect.right()
                    };
                    let icon = Rect::from_center_size(
                        pos2(edge + (center.x - rect.center().x) * 0.5, rect.center().y),
                        Vec2::splat(30.0),
                    );
                    floating_circle(ui, &palette, icon, ready);
                    theme::paint_icon(
                        ui,
                        Icon::Reply,
                        icon,
                        17.0,
                        if ready {
                            palette.accent
                        } else {
                            palette.secondary
                        },
                    );
                }
                Phase::Lift => {
                    let t = ((age - HOLD) as f32 / 0.22).clamp(0.0, 1.0);
                    if t < 1.0 {
                        ctx.request_repaint();
                    }
                    let screen = ctx.content_rect();
                    paint.add(crate::ui::glass::spotlight(screen, t));
                    paint.rect_filled(screen, 0.0, Color32::from_black_alpha((92.0 * t) as u8));
                    scale += 0.035 * spring(t);
                    center.y -= 4.0 * spring(t);
                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                }
                Phase::Forward => {
                    if !crate::app::can_forward(message) {
                        return;
                    }
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    let target = ctx
                        .data(|d| d.get_temp::<Target>(target_id(app)))
                        .filter(|t| t.pass == p.pass && t.rect.contains(pos))
                        .or_else(|| {
                            (viewport.contains(pos)
                                && delta.length() >= 48.0
                                && ui.rect_contains_pointer(viewport))
                            .then(|| Target {
                                pass: p.pass,
                                chat: chat.id.clone(),
                                rect: viewport,
                            })
                        })
                        .filter(|t| {
                            app.chat(&t.chat)
                                .is_some_and(crate::ui::dialogs::forwardable)
                                && !app.blocklist.contains(&t.chat)
                        });
                    if release {
                        ctx.data_mut(|d| d.remove::<u64>(lift_id()));
                        ctx.request_repaint();
                        if let Some(t) = target {
                            app.actions.push(forward_action(&chat.id, &p.message));
                            app.actions.push(Action::ToggleForwardRecipient(t.chat));
                        }
                        return;
                    }
                    if let Some(t) = target {
                        paint.rect_filled(t.rect, 12.0, palette.accent.gamma_multiply(0.10));
                        paint.rect_stroke(
                            t.rect,
                            12.0,
                            Stroke::new(2.0, palette.accent),
                            egui::StrokeKind::Inside,
                        );
                        badge = Some(format!(
                            "{}  →  {}",
                            crate::i18n::gettext(app.locale, "Forward"),
                            app.chat_title_of(&t.chat)
                        ));
                    }
                    scale = (210.0 / rect.width()).min(112.0 / rect.height()).min(0.88);
                    center = pos - vec2(0.0, 16.0 + rect.height() * scale * 0.5);
                }
                Phase::Press => unreachable!(),
            }
            let transform =
                TSTransform::new(center.to_vec2() - rect.center().to_vec2() * scale, scale);
            let lifted = transform * rect;
            paint.add(
                palette
                    .bubble_shadow()
                    .as_shape(lifted, CornerRadius::same(14)),
            );
            // Move the paint commands for a swipe or spotlight. A forward
            // keeps the source in place and carries a smaller copy.
            let shapes = ctx.graphics_mut(|g| {
                let mut parts = Vec::with_capacity(range.len());
                if let Some(list) = g.get_mut(layer) {
                    for index in range {
                        list.mutate_shape(ShapeIdx(index), |part| {
                            let shape = if p.phase == Phase::Forward {
                                part.shape.clone()
                            } else {
                                std::mem::replace(&mut part.shape, egui::Shape::Noop)
                            };
                            parts.push((part.clip_rect, shape));
                        });
                    }
                }
                parts
            });
            for (clip, mut shape) in shapes {
                shape.transform(transform);
                let mut clip = (transform * clip).intersect(lifted.expand(5.0));
                if p.phase == Phase::Reply {
                    clip = clip.intersect(viewport);
                }
                paint.with_clip_rect(clip).add(shape);
            }
            if let Some(label) = badge {
                let line = widgets::line(ui, &label, theme::regular(13.0), palette.text, 260.0, 1);
                let size = line.size() + vec2(24.0, 12.0);
                let screen = ctx.content_rect().shrink(6.0);
                let mut tag = Rect::from_center_size(pos + vec2(0.0, 25.0), size);
                let min = pos2(
                    tag.left()
                        .clamp(screen.left(), (screen.right() - size.x).max(screen.left())),
                    tag.top()
                        .clamp(screen.top(), (screen.bottom() - size.y).max(screen.top())),
                );
                tag = Rect::from_min_size(min, size);
                paint.rect_filled(tag, tag.height() * 0.5, palette.overlay);
                let mut overlay = ui.new_child(
                    egui::UiBuilder::new()
                        .layer_id(paint.layer_id())
                        .max_rect(tag),
                );
                overlay.set_clip_rect(screen);
                line.paint(&overlay, tag.center() - line.size() / 2.0, palette.text);
            }
        }
        if !release {
            ctx.data_mut(|d| d.insert_temp(self.key, p));
        } else {
            ctx.data_mut(|d| d.remove::<u64>(lift_id()));
            ctx.request_repaint();
        }
    }
}

pub(super) fn spring(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3) * (t * 9.0).cos()
}

#[derive(Clone, Copy)]
struct ReactionState {
    pass: u64,
    signature: Id,
    started: Option<f64>,
}

/// Animate a change on a visible message, never old reactions on first layout.
pub(super) fn reaction_progress(ui: &egui::Ui, me: Option<&str>, message: &Message) -> f32 {
    let ctx = ui.ctx();
    let key = bubble_id(&message.chat, &message.id).with(("reaction-motion", me));
    let pass = ctx.cumulative_pass_nr();
    let signature = message
        .reactions
        .iter()
        .fold(Id::NULL, |id, r| id.with((&r.sender, &r.emoji)));
    let now = ui.input(|i| i.time);
    let started = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or(
            key,
            ReactionState {
                pass,
                signature,
                started: None,
            },
        );
        if pass > state.pass + 1 || message.reactions.is_empty() {
            state.started = None;
        } else if signature != state.signature {
            state.started = Some(now);
        }
        state.pass = pass;
        state.signature = signature;
        state.started
    });
    let t = started.map_or(1.0, |start| ((now - start) as f32 / 0.42).clamp(0.0, 1.0));
    if t < 1.0 {
        ctx.request_repaint();
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_swipe_and_lift_are_exclusive() {
        let swipe = vec2(-60.0, 4.0);
        assert_eq!(phase(Phase::Press, swipe, 0.1, true), Some(Phase::Reply));
        assert_eq!(phase(Phase::Reply, swipe, 1.0, true), Some(Phase::Reply));
        assert_eq!(
            phase(Phase::Press, Vec2::ZERO, HOLD, false),
            Some(Phase::Lift)
        );
        assert_eq!(phase(Phase::Lift, swipe, 0.5, true), Some(Phase::Forward));
        assert_eq!(
            phase(Phase::Forward, Vec2::ZERO, 0.6, true),
            Some(Phase::Forward)
        );
    }

    #[test]
    fn selection_and_vertical_drag_are_left_alone() {
        assert_eq!(phase(Phase::Press, vec2(55.0, 2.0), 0.2, false), None);
        assert_eq!(phase(Phase::Press, vec2(2.0, 55.0), 0.2, true), None);
        assert_eq!(spring(0.0), 0.0);
        assert_eq!(spring(1.0), 1.0);
    }
}
