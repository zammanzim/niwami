//! Native always-on-top Mini Floating Chat window.
//!
//! Reuses the real [`conversation::show`](super::conversation::show) view,
//! wallpaper painter, Liquid Glass surfaces, and emoji/GIF/sticker picker so
//! the mini chat matches the main window 1:1 in both Default (WhatsApp) and
//! Liquid Glass themes with full interactivity.

use egui::{
    Color32, CornerRadius, Frame, Key, Rect, ResizeDirection, Sense, Stroke, Vec2,
    ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, WindowLevel, pos2, vec2,
};

use crate::app::App;
use crate::model::Action;
use crate::theme;

const DEFAULT_SIZE: [f32; 2] = [380.0, 560.0];
const MIN_SIZE: [f32; 2] = [320.0, 380.0];
const EDGE_GRIP: f32 = 5.0;
const CORNER_GRIP: f32 = 12.0;

pub(super) fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("niwami-floating-chat")
}

fn morph_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("niwami-floating-morph")
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    if !app.is_linked() || app.app_lock.is_locked() {
        app.floating_chat = None;
        app.floating_morph = None;
        return;
    }
    let Some((account, chat_id, pinned)) = app
        .floating_chat
        .as_ref()
        .map(|fc| (fc.account.clone(), fc.chat.clone(), fc.pinned))
    else {
        show_morph(app, ctx);
        return;
    };
    if account != app.account().id {
        app.floating_chat = None;
        app.floating_morph = None;
        return;
    }
    let Some(chat) = app.chat(&chat_id).cloned() else {
        app.floating_chat = None;
        return;
    };
    if chat.locked && !app.locked_folder_open() {
        app.floating_chat = None;
        return;
    }
    let title = app.chat_title(&chat);

    let builder = ViewportBuilder::default()
        .with_title(format!("{title} · Niwami"))
        .with_inner_size(DEFAULT_SIZE)
        .with_min_inner_size(MIN_SIZE)
        .with_decorations(false)
        .with_resizable(true)
        .with_window_level(if pinned {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        });

    let mut close_now = false;
    let mut focused_now = false;
    let mut last_rect_now: Option<Rect> = None;
    let mut last_monitor_now: Option<Vec2> = None;

    ctx.show_viewport_immediate(viewport_id(), builder, |ui, class| {
        if class == ViewportClass::EmbeddedWindow {
            focused_now = ui.ctx().input(|i| i.focused);
            egui::Window::new(&title)
                .id(egui::Id::unique("floating-chat-embedded"))
                .default_size(DEFAULT_SIZE)
                .min_size(MIN_SIZE)
                .collapsible(false)
                .title_bar(false)
                .frame(Frame::NONE)
                .show(ui.ctx(), |ui| {
                    app.with_floating_chat(|app| {
                        render_chat(app, ui, true);
                    });
                });
            return;
        }

        let vp_ctx = ui.ctx().clone();
        last_rect_now = vp_ctx.input(|i| i.viewport().inner_rect);
        last_monitor_now = vp_ctx.input(|i| i.viewport().monitor_size);
        if vp_ctx.input(|i| i.viewport().close_requested()) {
            close_now = true;
            return;
        }
        focused_now = vp_ctx.input(|i| i.viewport().focused == Some(true));

        // Keep native window level synchronized with the Pin toggle.
        let level_id = egui::Id::unique("floating-chat-pinned-level");
        let last_pinned = vp_ctx.data(|d| d.get_temp::<bool>(level_id));
        if last_pinned != Some(pinned) {
            vp_ctx.data_mut(|d| d.insert_temp(level_id, pinned));
            vp_ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if pinned {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            }));
        }

        // Only close on Escape when no picker, selection, or popup is open.
        let escape = vp_ctx.input(|i| i.key_pressed(Key::Escape) && i.modifiers.is_none());
        if escape {
            let modal_open = egui::Popup::is_any_open(&vp_ctx)
                || app
                    .with_floating_chat(|app| {
                        app.picker.is_some()
                            || app.reaction_target.is_some()
                            || app.selection.is_some()
                            || app.composer_tools_open
                    })
                    .unwrap_or(false);
            if !modal_open {
                close_now = true;
                return;
            }
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| {
                app.with_floating_chat(|app| {
                    render_chat(app, ui, false);
                });
            });
    });

    if let Some(mon) = last_monitor_now {
        ctx.data_mut(|d| d.insert_temp(super::chat_heads::last_monitor_id(), mon));
    }
    if let Some(fc) = &mut app.floating_chat {
        if last_rect_now.is_some() {
            fc.last_rect = last_rect_now;
        }
        if close_now {
            fc.pending_actions.push(Action::CloseFloatingChat);
        } else {
            fc.focused = focused_now;
        }
    }
    show_morph(app, ctx);
}

/// Animates the closed floating chat window shrinking into a circular chat-head
/// bubble and gliding smoothly along a soft arc into its resting stack slot.
fn show_morph(app: &mut App, ctx: &egui::Context) {
    let Some(morph) = app.floating_morph.as_ref() else {
        return;
    };
    let still_valid = app.is_linked()
        && !app.app_lock.is_locked()
        && (!app.window_focused || app.window_hidden)
        && morph.account == app.account().id
        && app
            .chat(&morph.chat)
            .is_some_and(|c| !c.locked && !c.archived && c.looks_unread());
    if !still_valid {
        app.floating_morph = None;
        return;
    }

    let raw = (morph.started_at.elapsed().as_secs_f64() / morph.duration).clamp(0.0, 1.0) as f32;
    if raw >= 1.0 {
        app.floating_morph = None;
        ctx.request_repaint();
        return;
    }

    let head = super::chat_heads::HEAD_SIZE;
    let union = morph
        .from_rect
        .union(Rect::from_center_size(morph.target_center, Vec2::splat(head)))
        .expand(36.0);
    let palette = app.chat_palette(&morph.chat);
    let liquid = palette.is_liquid_glass();
    let title = morph.title.clone();
    let chat_id = morph.chat.clone();
    let picture = morph.picture.clone();
    let unread = morph.unread;
    let from_rect = morph.from_rect;
    let target_center = morph.target_center;

    let builder = ViewportBuilder::default()
        .with_title("Niwami")
        .with_position(union.min)
        .with_inner_size(union.size())
        .with_decorations(false)
        .with_transparent(true)
        .with_mouse_passthrough(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top();

    let mut embedded = false;
    ctx.show_viewport_immediate(morph_viewport_id(), builder, |ui, class| {
        if class == ViewportClass::EmbeddedWindow {
            embedded = true;
            return;
        }
        let vp_ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| {
                // Phase 1 (0.0..=0.52): shrink window rectangle into a 52x52 circle.
                let shrink_t = smoothstep(raw / 0.52);
                // Phase 2 (0.42..=1.0): glide the circle along a gentle arc to its slot.
                let move_t = smoothstep((raw - 0.42) / 0.58);

                let start_center = from_rect.center();
                let start_size = from_rect.size();
                let cur_size = vec2(
                    start_size.x + (head - start_size.x) * shrink_t,
                    start_size.y + (head - start_size.y) * shrink_t,
                );
                let mid = pos2(
                    (start_center.x + target_center.x) * 0.5,
                    start_center.y.min(target_center.y) - 32.0,
                );
                let u = 1.0 - move_t;
                let world_center = pos2(
                    u * u * start_center.x + 2.0 * u * move_t * mid.x + move_t * move_t * target_center.x,
                    u * u * start_center.y + 2.0 * u * move_t * mid.y + move_t * move_t * target_center.y,
                );
                let local_center = world_center - union.min.to_vec2();
                let cur_rect = Rect::from_center_size(local_center, cur_size);
                let radius = (18.0 + (head * 0.5 - 18.0) * shrink_t).min(cur_size.x.min(cur_size.y) * 0.5);
                let corners = CornerRadius::same(radius.round().min(255.0) as u8);

                let card_fill = if liquid {
                    theme::blend(
                        palette.panel,
                        Color32::WHITE,
                        if palette.dark { 0.12 } else { 0.65 },
                    )
                    .gamma_multiply(0.88)
                } else {
                    palette.panel
                };

                // Soft shadow behind the morphing plate/bubble.
                let shadow = egui::epaint::Shadow {
                    offset: [0, 2],
                    blur: (12.0 + (6.0 - 12.0) * shrink_t).round() as u8,
                    spread: 0,
                    color: Color32::from_black_alpha(78),
                };
                ui.painter().add(shadow.as_shape(cur_rect, corners));
                ui.painter().rect_filled(cur_rect, corners, card_fill);

                // Keep the avatar decoded at its resting 52x52 size and crossfade
                // the shrinking card veil away once it gets close to circular.
                let av_rect = Rect::from_center_size(local_center, Vec2::splat(head));
                if shrink_t >= 0.35 {
                    super::widgets::paint_avatar(
                        ui,
                        &palette,
                        av_rect,
                        &title,
                        &chat_id,
                        picture.as_deref(),
                    );
                    let veil_alpha = 1.0 - ((shrink_t - 0.35) / 0.50).clamp(0.0, 1.0);
                    if veil_alpha > 0.01 {
                        ui.painter().rect_filled(
                            cur_rect,
                            corners,
                            card_fill.gamma_multiply(veil_alpha),
                        );
                    }
                }

                // Transition rim stroke cleanly into the chat-head ring.
                let rim_from = if liquid {
                    super::glass::plate_stroke(super::glass::unavailable()).color
                } else {
                    palette.outline
                };
                let rim_color = blend_color(rim_from, Color32::from_white_alpha(205), shrink_t);
                let rim_width = 1.0 + (1.8 - 1.0) * shrink_t;
                ui.painter().rect_stroke(
                    cur_rect,
                    corners,
                    Stroke::new(rim_width, rim_color),
                    egui::StrokeKind::Inside,
                );

                // Show the Liquid Glass unread badge once it settles near the slot.
                if move_t > 0.55 {
                    let badge_center = pos2(av_rect.right() - 6.0, av_rect.top() + 8.0);
                    if unread > 0 {
                        super::widgets::badge(ui, &palette, badge_center, unread, false);
                    } else if liquid {
                        let dot_rect = Rect::from_center_size(badge_center, vec2(12.0, 12.0));
                        super::widgets::paint_liquid_badge_pill(ui, &palette, dot_rect, false);
                    } else {
                        ui.painter().circle_filled(badge_center, 5.5, palette.accent);
                    }
                }
            });
        vp_ctx.request_repaint();
    });

    if embedded {
        app.floating_morph = None;
    } else {
        ctx.request_repaint();
    }
}

fn render_chat(app: &mut App, ui: &mut egui::Ui, embedded: bool) {
    let rect = ui.available_rect_before_wrap();
    let palette = app
        .open_chat
        .as_deref()
        .map(|id| app.chat_palette(id))
        .unwrap_or(app.palette);
    let liquid = palette.is_liquid_glass();

    // Paint full-window wallpaper behind Liquid Glass floating islands so the
    // header, composer, and bubbles refract the real wallpaper 1:1.
    if liquid {
        crate::wallpaper::paint_animated(
            ui,
            &app.wallpaper(),
            super::conversation::floating_wallpaper_id(),
        );
    }

    ui.push_id("floating-chat-viewport", |ui| {
        super::conversation::show(app, ui);
    });

    // Render the real emoji/GIF/sticker/reaction picker inside this viewport.
    let vp_ctx = ui.ctx().clone();
    super::picker::show(app, &vp_ctx);

    // Crisp outer border matching the active theme's plate rim.
    let corners = CornerRadius::same(if embedded { 14 } else { 0 });
    let stroke = if liquid {
        super::glass::plate_stroke(super::glass::unavailable())
    } else {
        Stroke::new(1.0, palette.outline)
    };
    ui.painter()
        .rect_stroke(rect, corners, stroke, egui::StrokeKind::Inside);

    if !embedded {
        resize_handles(ui, rect, stroke.color);
    }
}

fn resize_handles(ui: &mut egui::Ui, rect: Rect, grip_color: egui::Color32) {
    let zones = [
        (
            "nw",
            Rect::from_min_max(rect.left_top(), pos2(rect.left() + CORNER_GRIP, rect.top() + CORNER_GRIP)),
            ResizeDirection::NorthWest,
            egui::CursorIcon::ResizeNwSe,
        ),
        (
            "ne",
            Rect::from_min_max(pos2(rect.right() - CORNER_GRIP, rect.top()), pos2(rect.right(), rect.top() + CORNER_GRIP)),
            ResizeDirection::NorthEast,
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            "sw",
            Rect::from_min_max(pos2(rect.left(), rect.bottom() - CORNER_GRIP), pos2(rect.left() + CORNER_GRIP, rect.bottom())),
            ResizeDirection::SouthWest,
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            "se",
            Rect::from_min_max(pos2(rect.right() - CORNER_GRIP, rect.bottom() - CORNER_GRIP), rect.right_bottom()),
            ResizeDirection::SouthEast,
            egui::CursorIcon::ResizeNwSe,
        ),
        (
            "n",
            Rect::from_min_max(pos2(rect.left() + CORNER_GRIP, rect.top()), pos2(rect.right() - CORNER_GRIP, rect.top() + EDGE_GRIP)),
            ResizeDirection::North,
            egui::CursorIcon::ResizeVertical,
        ),
        (
            "s",
            Rect::from_min_max(pos2(rect.left() + CORNER_GRIP, rect.bottom() - EDGE_GRIP), pos2(rect.right() - CORNER_GRIP, rect.bottom())),
            ResizeDirection::South,
            egui::CursorIcon::ResizeVertical,
        ),
        (
            "w",
            Rect::from_min_max(pos2(rect.left(), rect.top() + CORNER_GRIP), pos2(rect.left() + EDGE_GRIP, rect.bottom() - CORNER_GRIP)),
            ResizeDirection::West,
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            "e",
            Rect::from_min_max(pos2(rect.right() - EDGE_GRIP, rect.top() + CORNER_GRIP), pos2(rect.right(), rect.bottom() - CORNER_GRIP)),
            ResizeDirection::East,
            egui::CursorIcon::ResizeHorizontal,
        ),
    ];

    for (tag, zone, dir, cursor) in zones {
        let resp = ui
            .interact(
                zone,
                ui.scope_id().with(("floating-resize", tag)),
                Sense::drag(),
            )
            .on_hover_cursor(cursor);
        if resp.drag_started() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }

    // Subtle bottom-right diagonal grip marks.
    let br = rect.right_bottom();
    ui.painter().line_segment(
        [pos2(br.x - 10.0, br.y - 3.0), pos2(br.x - 3.0, br.y - 10.0)],
        Stroke::new(1.0, grip_color),
    );
    ui.painter().line_segment(
        [pos2(br.x - 6.0, br.y - 3.0), pos2(br.x - 3.0, br.y - 6.0)],
        Stroke::new(1.0, grip_color),
    );
}
