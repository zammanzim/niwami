//! Always-on-top Bubble Stack Chat Heads shown when the main window is
//! minimized or unfocused (Alt-Tab).
//!
//! Renders every unread bubble inside one small transparent native viewport
//! using pure egui vector painting (no GL blur passes), so it stays crisp and
//! near-zero GPU cost across Windows, Linux, and macOS.

use std::path::PathBuf;

use egui::{
    Color32, Frame, Rect, Sense, Stroke, ViewportBuilder, ViewportClass, ViewportCommand,
    ViewportId, pos2, vec2,
};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, ChatId};
use crate::theme::{self, Icon};

const MAX_HEADS: usize = 5;
pub(super) const HEAD_SIZE: f32 = 52.0;
pub(super) const HEAD_GAP: f32 = 10.0;
pub(super) const PAD: f32 = 12.0;

struct HeadItem {
    id: ChatId,
    title: String,
    unread: u32,
    picture: Option<PathBuf>,
    focused_person: bool,
}

fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("niwami-chat-heads")
}

fn placed_id() -> egui::Id {
    egui::Id::unique("niwami-chat-heads-placed")
}

fn last_size_id() -> egui::Id {
    egui::Id::unique("niwami-chat-heads-size")
}

fn last_origin_id() -> egui::Id {
    egui::Id::unique("niwami-chat-heads-origin")
}

pub(super) fn last_monitor_id() -> egui::Id {
    egui::Id::unique("niwami-chat-heads-monitor")
}

fn head_allowed_by_mute(app: &App, chat: &crate::model::Chat, now: i64) -> bool {
    match app.account().settings.smart_mutes.get(&chat.id) {
        None => !chat.muted(now),
        Some(crate::model::SmartMute::Every10) => {
            chat.unread >= crate::model::SMART_MUTE_EVERY
                && app
                    .account()
                    .smart_mute_buckets
                    .get(&chat.id)
                    .copied()
                    .unwrap_or(0)
                    > 0
        }
        Some(crate::model::SmartMute::ExceptMembers { members }) => {
            chat.last.as_ref().is_some_and(|last| {
                !last.from_me
                    && members
                        .iter()
                        .any(|m| crate::model::same_sender(m, &last.sender))
            })
        }
        Some(crate::model::SmartMute::LongOnly) => chat.last.as_ref().is_some_and(|last| {
            !last.from_me && crate::model::is_long_message(&last.full_in(app.locale))
        }),
    }
}

/// Computes the screen-space center of the resting bubble slot for `chat_id`.
pub(crate) fn target_bubble_center(app: &App, ctx: &egui::Context, chat_id: &str) -> Option<egui::Pos2> {
    let now = crate::util::now();
    let account_id = &app.account().id;
    let focused_chat = app
        .chat_heads_focus
        .as_ref()
        .filter(|(acc, _)| acc == account_id)
        .map(|(_, chat)| chat.as_str());
    let mut candidates: Vec<(i64, &str)> = app
        .chats
        .iter()
        .filter(|chat| {
            !chat.locked
                && !chat.archived
                && head_allowed_by_mute(app, chat, now)
                && chat.looks_unread()
                && focused_chat.is_none_or(|only| only == chat.id.as_str())
                && app
                    .chat_heads_dismissed
                    .get(&chat.id)
                    .is_none_or(|&seen| chat.unread > seen)
        })
        .map(|chat| (chat.last_activity, chat.id.as_str()))
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.truncate(MAX_HEADS);
    let slot = candidates.iter().position(|(_, id)| *id == chat_id)?;
    let width = HEAD_SIZE + PAD * 2.0;
    let origin = ctx
        .data(|d| d.get_temp::<egui::Pos2>(last_origin_id()))
        .or_else(|| {
            ctx.input(|i| i.viewport().monitor_size)
                .or_else(|| ctx.data(|d| d.get_temp::<egui::Vec2>(last_monitor_id())))
                .map(|mon| pos2((mon.x - width - 18.0).max(16.0), 110.0))
        })?;
    Some(pos2(
        origin.x + width * 0.5,
        origin.y + PAD + slot as f32 * (HEAD_SIZE + HEAD_GAP) + HEAD_SIZE * 0.5,
    ))
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    if !app.is_linked() || app.app_lock.is_locked() {
        ctx.data_mut(|d| {
            d.remove::<bool>(placed_id());
            d.remove::<(u32, u32)>(last_size_id());
        });
        return;
    }

    // Clear dismissed entries once a chat is read so future messages resurface.
    let mut dismissed = std::mem::take(&mut app.chat_heads_dismissed);
    dismissed.retain(|id, _| {
        app.chats
            .iter()
            .any(|chat| &chat.id == id && chat.looks_unread())
    });
    app.chat_heads_dismissed = dismissed;

    // Only float while the main window is minimized, hidden, or unfocused.
    if app.window_focused && !app.window_hidden {
        ctx.data_mut(|d| {
            d.remove::<bool>(placed_id());
            d.remove::<(u32, u32)>(last_size_id());
        });
        return;
    }

    let now = crate::util::now();
    let account_id = app.account().id.clone();
    let focused_chat = app
        .chat_heads_focus
        .as_ref()
        .filter(|(acc, _)| acc == &account_id)
        .map(|(_, chat)| chat.as_str());
    let floating_open = app
        .floating_chat
        .as_ref()
        .filter(|f| f.account == account_id)
        .map(|f| f.chat.as_str());

    let mut candidates: Vec<(i64, ChatId, u32, bool)> = app
        .chats
        .iter()
        .filter(|chat| {
            !chat.locked
                && !chat.archived
                && head_allowed_by_mute(app, chat, now)
                && chat.looks_unread()
                && floating_open != Some(chat.id.as_str())
                && focused_chat.is_none_or(|only| only == chat.id.as_str())
                && app
                    .chat_heads_dismissed
                    .get(&chat.id)
                    .is_none_or(|&seen| chat.unread > seen)
        })
        .map(|chat| {
            (
                chat.last_activity,
                chat.id.clone(),
                chat.unread,
                focused_chat == Some(chat.id.as_str()),
            )
        })
        .collect();

    if candidates.is_empty() {
        ctx.data_mut(|d| {
            d.remove::<bool>(placed_id());
            d.remove::<(u32, u32)>(last_size_id());
        });
        return;
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.truncate(MAX_HEADS);

    let items: Vec<HeadItem> = candidates
        .into_iter()
        .map(|(_, id, unread, focused_person)| {
            let title = app.chat_title_of(&id);
            let picture = app.avatar(&id);
            HeadItem {
                id,
                title,
                unread,
                picture,
                focused_person,
            }
        })
        .collect();

    let count = items.len();
    let width = HEAD_SIZE + PAD * 2.0;
    let height = PAD * 2.0 + count as f32 * HEAD_SIZE + count.saturating_sub(1) as f32 * HEAD_GAP;
    let size_key = (width.round() as u32, height.round() as u32);

    let already_placed = ctx.data(|d| d.get_temp::<bool>(placed_id()).unwrap_or(false));
    let mut builder = ViewportBuilder::default()
        .with_title("Niwami")
        .with_inner_size([width, height])
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top();

    if !already_placed {
        if let Some(mon) = ctx
            .input(|i| i.viewport().monitor_size)
            .or_else(|| ctx.data(|d| d.get_temp::<egui::Vec2>(last_monitor_id())))
        {
            let origin = pos2((mon.x - width - 18.0).max(16.0), 110.0);
            builder = builder.with_position(origin);
            ctx.data_mut(|d| {
                d.insert_temp(last_origin_id(), origin);
                d.insert_temp(last_monitor_id(), mon);
            });
        }
        ctx.data_mut(|d| d.insert_temp(placed_id(), true));
    }

    let palette = app.palette;
    let locale = app.locale;
    let morphing_chat = app
        .floating_morph
        .as_ref()
        .filter(|m| m.account == account_id)
        .map(|m| m.chat.clone());
    let mut actions: Vec<Action> = Vec::new();
    let dismiss_all_payload: Vec<(ChatId, u32)> =
        items.iter().map(|i| (i.id.clone(), i.unread)).collect();

    ctx.show_viewport_immediate(viewport_id(), builder, |ui, class| {
        // Only float as a real OS window over other applications.
        if class == ViewportClass::EmbeddedWindow {
            return;
        }
        let vp_ctx = ui.ctx().clone();
        if vp_ctx.input(|i| i.viewport().close_requested()) {
            actions.push(Action::DismissAllChatHeads(dismiss_all_payload.clone()));
            return;
        }
        if let Some(inner) = vp_ctx.input(|i| i.viewport().inner_rect) {
            ctx.data_mut(|d| d.insert_temp(last_origin_id(), inner.min));
        }
        let last_size = vp_ctx.data(|d| d.get_temp::<(u32, u32)>(last_size_id()));
        if last_size != Some(size_key) {
            vp_ctx.data_mut(|d| d.insert_temp(last_size_id(), size_key));
            vp_ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(width, height)));
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| {
                let mut y = PAD;
                let cx = width * 0.5;
                let radius = HEAD_SIZE * 0.5;

                for item in &items {
                    if morphing_chat.as_deref() == Some(item.id.as_str()) {
                        // Reserve the resting slot while the floating chat shrinks into it.
                        y += HEAD_SIZE + HEAD_GAP;
                        continue;
                    }
                    let center = pos2(cx, y + radius);
                    let av_rect = Rect::from_center_size(center, vec2(HEAD_SIZE, HEAD_SIZE));

                    let resp = ui
                        .interact(
                            av_rect,
                            ui.scope_id().with(("chat-head", &item.id)),
                            Sense::click_and_drag(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let hovered = resp.hovered();

                    // Soft vector drop shadow (zero GL blur cost).
                    ui.painter().circle_filled(
                        center + vec2(0.0, 2.5),
                        radius + 2.0,
                        Color32::from_black_alpha(64),
                    );
                    ui.painter().circle_filled(
                        center + vec2(0.0, 1.5),
                        radius + 0.5,
                        Color32::from_black_alpha(86),
                    );

                    super::widgets::paint_avatar(
                        ui,
                        &palette,
                        av_rect,
                        &item.title,
                        &item.id,
                        item.picture.as_deref(),
                    );

                    let ring_color = if item.focused_person {
                        palette.accent
                    } else if hovered {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(205)
                    };
                    ui.painter().circle_stroke(
                        center,
                        radius,
                        Stroke::new(if item.focused_person { 2.5 } else { 1.8 }, ring_color),
                    );

                    // Unread count badge at top-right, matching the chat list's glass badge.
                    let badge_center = pos2(av_rect.right() - 6.0, av_rect.top() + 8.0);
                    if item.unread > 0 {
                        super::widgets::badge(ui, &palette, badge_center, item.unread, false);
                    } else if palette.is_liquid_glass() {
                        let dot_rect = Rect::from_center_size(badge_center, vec2(12.0, 12.0));
                        super::widgets::paint_liquid_badge_pill(ui, &palette, dot_rect, false);
                    } else {
                        ui.painter().circle_filled(badge_center, 5.5, palette.accent);
                    }

                    // Small per-bubble dismiss button on hover.
                    let close_rect = Rect::from_center_size(
                        pos2(av_rect.left() + 5.0, av_rect.top() + 6.0),
                        vec2(18.0, 18.0),
                    );
                    let close_hovered = ui
                        .input(|i| i.pointer.hover_pos())
                        .is_some_and(|p| close_rect.contains(p));
                    let mut dismissed_one = false;
                    if hovered || close_hovered {
                        let close_resp = ui
                            .interact(
                                close_rect,
                                ui.scope_id().with(("chat-head-x", &item.id)),
                                Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(gettext(locale, "Dismiss").as_ref());
                        ui.painter().circle_filled(
                            close_rect.center(),
                            9.0,
                            if close_resp.hovered() {
                                palette.danger
                            } else {
                                Color32::from_rgba_unmultiplied(24, 28, 32, 225)
                            },
                        );
                        ui.painter().circle_stroke(
                            close_rect.center(),
                            9.0,
                            Stroke::new(1.0, Color32::from_white_alpha(90)),
                        );
                        theme::paint_icon(ui, Icon::X, close_rect, 10.0, Color32::WHITE);
                        if close_resp.clicked() {
                            actions.push(Action::DismissChatHead {
                                chat: item.id.clone(),
                                unread: item.unread,
                            });
                            dismissed_one = true;
                        }
                    }

                    if !dismissed_one {
                        if resp.drag_started() {
                            vp_ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        } else if resp.clicked() {
                            actions.push(Action::OpenFloatingChat(item.id.clone()));
                        }
                    }

                    let tip = if item.focused_person {
                        format!(
                            "{} ({})",
                            item.title,
                            gettext(locale, "Bubble focus active")
                        )
                    } else {
                        item.title.clone()
                    };
                    let _ = resp.on_hover_text(tip);

                    y += HEAD_SIZE + HEAD_GAP;
                }
            });
    });

    app.actions.extend(actions);
}
