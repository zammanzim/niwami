//! Lightweight always-on-top Mini Floating Chat window.
//!
//! Uses a native immediate viewport (`ctx.show_viewport_immediate`) on desktop
//! platforms so the mini chat stays above other apps across Windows, Linux, and
//! macOS, with an automatic embedded `egui::Window` fallback when viewports are
//! embedded. Intentionally uses pure egui vector painting (no extra GL blur
//! passes) so it adds negligible GPU load and avoids cross-context glitches.

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Key, Layout, Margin, Rect, ResizeDirection,
    Sense, Stroke, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, WindowLevel, pos2,
    vec2,
};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, ChatId, Content, Delivery, Message};
use crate::theme::{self, Icon, Palette};

const DEFAULT_SIZE: [f32; 2] = [340.0, 480.0];
const MIN_SIZE: [f32; 2] = [260.0, 300.0];
const MAX_MESSAGES: usize = 60;
const HEADER_H: f32 = 50.0;
const COMPOSER_H: f32 = 50.0;
const RESIZE_GRIP: f32 = 14.0;

#[derive(Clone, Debug)]
struct MsgRow {
    from_me: bool,
    sender_label: Option<String>,
    body: String,
    time: String,
    day_label: Option<String>,
    status: Delivery,
}

pub(super) fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("niwami-floating-chat")
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    if !app.is_linked() || app.app_lock.is_locked() {
        app.floating_chat = None;
        return;
    }
    let Some(state) = app.floating_chat.clone() else {
        return;
    };
    if state.account != app.account().id {
        app.floating_chat = None;
        return;
    }
    let Some(chat) = app.chat(&state.chat).cloned() else {
        app.floating_chat = None;
        return;
    };
    if chat.locked && !app.locked_folder_open() {
        app.floating_chat = None;
        return;
    }

    let locale = app.locale;
    let palette = app.chat_palette(&chat.id);
    let title = app.chat_title(&chat);
    let avatar_path = app.avatar(&chat.id);
    let can_send = chat.can_send();
    let is_group = chat.is_group();
    let typing_now = !app.typing_in(&chat.id).is_empty();
    let pinned = state.pinned;
    let mut draft = state.draft;

    // Build a compact read-only snapshot of the latest messages so the viewport
    // callback never holds a mutable borrow over `app`.
    let rows = snapshot_rows(app, &chat.id, is_group);
    let loading = app
        .conversations
        .get(&chat.id)
        .is_some_and(|c| !c.complete && c.messages.is_empty());

    let mut actions: Vec<Action> = Vec::new();
    let mut draft_changed = false;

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

    let chat_id = chat.id.clone();
    let draw_body = |ui: &mut egui::Ui,
                     embedded: bool,
                     draft: &mut String,
                     draft_changed: &mut bool,
                     actions: &mut Vec<Action>| {
        let content_rect = ui.available_rect_before_wrap();
        let corners = CornerRadius::same(if embedded { 14 } else { 0 });
        let bg = if palette.is_liquid_glass() {
            Color32::from_rgb(
                palette.chat.r().saturating_add(4),
                palette.chat.g().saturating_add(6),
                palette.chat.b().saturating_add(8),
            )
        } else {
            palette.chat
        };
        let border_color = if palette.is_liquid_glass() {
            Color32::from_white_alpha(44)
        } else {
            palette.outline
        };

        Frame::new()
            .fill(bg)
            .stroke(Stroke::new(1.0, border_color))
            .corner_radius(corners)
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.set_min_size(content_rect.size());
                ui.set_max_size(content_rect.size());
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                // ── Top draggable header ──
                let (header_rect, header_resp) = ui.allocate_exact_size(
                    vec2(ui.available_width(), HEADER_H),
                    if embedded {
                        Sense::hover()
                    } else {
                        Sense::drag()
                    },
                );
                if !embedded && header_resp.drag_started() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                }
                let header_bg = if palette.is_liquid_glass() {
                    Color32::from_rgba_unmultiplied(
                        palette.panel.r(),
                        palette.panel.g(),
                        palette.panel.b(),
                        215,
                    )
                } else {
                    palette.panel
                };
                ui.painter().rect_filled(
                    header_rect,
                    CornerRadius {
                        nw: if embedded { 14 } else { 0 },
                        ne: if embedded { 14 } else { 0 },
                        sw: 0,
                        se: 0,
                    },
                    header_bg,
                );
                ui.painter().line_segment(
                    [header_rect.left_bottom(), header_rect.right_bottom()],
                    Stroke::new(1.0, border_color),
                );
                // Subtle accent hairline across the top when pinned on top.
                if pinned {
                    ui.painter().line_segment(
                        [
                            pos2(header_rect.left() + 12.0, header_rect.top() + 1.0),
                            pos2(header_rect.right() - 12.0, header_rect.top() + 1.0),
                        ],
                        Stroke::new(2.0, palette.accent.gamma_multiply(0.85)),
                    );
                }

                // Header controls laid out inside `header_rect`.
                ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(10.0);
                        let av_rect = Rect::from_center_size(
                            pos2(header_rect.left() + 26.0, header_rect.center().y),
                            egui::Vec2::splat(30.0),
                        );
                        super::widgets::paint_avatar(
                            ui,
                            &palette,
                            av_rect,
                            &title,
                            &chat_id,
                            avatar_path.as_deref(),
                        );
                        ui.add_space(36.0);

                        let title_w = (header_rect.width() - 154.0).max(40.0);
                        ui.allocate_ui(vec2(title_w, 36.0), |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let mut job = egui::text::LayoutJob::simple_singleline(
                                    title.clone(),
                                    theme::semibold(13.0),
                                    palette.text,
                                );
                                job.wrap = egui::text::TextWrapping {
                                    max_width: title_w,
                                    max_rows: 1,
                                    break_anywhere: true,
                                    overflow_character: Some('\u{2026}'),
                                };
                                let galley = crate::bidi::layout_job(ui, job);
                                let (t_rect, _) = ui.allocate_exact_size(
                                    vec2(title_w, galley.size().y),
                                    Sense::hover(),
                                );
                                ui.painter().galley(t_rect.min, galley, palette.text);

                                let (sub, sub_color) = if typing_now {
                                    (gettext(locale, "typing…"), palette.accent)
                                } else if pinned {
                                    (gettext(locale, "Always on top"), palette.dim)
                                } else {
                                    (gettext(locale, "Mini chat"), palette.dim)
                                };
                                theme::text(ui, sub.as_ref(), theme::regular(10.5), sub_color);
                            });
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(6.0);
                            if theme::icon_button(
                                ui,
                                Icon::X,
                                14.0,
                                palette.secondary,
                                palette.text,
                                gettext(locale, "Close mini chat").as_ref(),
                            )
                            .clicked()
                            {
                                actions.push(Action::CloseFloatingChat);
                            }
                            ui.add_space(2.0);
                            if theme::icon_button(
                                ui,
                                Icon::Maximize,
                                13.0,
                                palette.secondary,
                                palette.text,
                                gettext(locale, "Open in main window").as_ref(),
                            )
                            .clicked()
                            {
                                actions.push(Action::OpenChat(chat_id.clone()));
                                actions.push(Action::ShowWindow);
                                actions.push(Action::CloseFloatingChat);
                            }
                            ui.add_space(2.0);
                            let pin_color = if pinned {
                                palette.accent
                            } else {
                                palette.secondary
                            };
                            let pin_label = if pinned {
                                gettext(locale, "Unpin from top")
                            } else {
                                gettext(locale, "Pin on top")
                            };
                            if theme::icon_button(
                                ui,
                                if pinned { Icon::Pin } else { Icon::PinOff },
                                13.5,
                                pin_color,
                                palette.text,
                                pin_label.as_ref(),
                            )
                            .clicked()
                            {
                                actions.push(Action::ToggleFloatingChatPin);
                            }
                        });
                    });
                });

                // ── Message transcript ──
                let body_h = (ui.available_height() - COMPOSER_H).max(80.0);
                let body_w = ui.available_width();
                ui.allocate_ui(vec2(body_w, body_h), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("floating-chat-scroll", &chat_id))
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            Frame::new()
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_width((body_w - 20.0).max(80.0));
                                    if rows.is_empty() {
                                        ui.add_space((body_h * 0.35).max(16.0));
                                        ui.vertical_centered(|ui| {
                                            let empty_label = if loading {
                                                gettext(locale, "Loading messages…")
                                            } else {
                                                gettext(locale, "No messages yet.")
                                            };
                                            theme::text(
                                                ui,
                                                empty_label.as_ref(),
                                                theme::regular(12.5),
                                                palette.dim,
                                            );
                                        });
                                    } else {
                                        let max_bubble_w =
                                            ((body_w - 20.0) * 0.80).clamp(110.0, 290.0);
                                        for row in &rows {
                                            if let Some(day) = &row.day_label {
                                                ui.add_space(4.0);
                                                ui.vertical_centered(|ui| {
                                                    Frame::new()
                                                        .fill(if palette.is_liquid_glass() {
                                                            Color32::from_white_alpha(20)
                                                        } else {
                                                            palette.panel
                                                        })
                                                        .corner_radius(CornerRadius::same(10))
                                                        .inner_margin(Margin::symmetric(8, 2))
                                                        .show(ui, |ui| {
                                                            theme::text(
                                                                ui,
                                                                day,
                                                                theme::medium(10.5),
                                                                palette.secondary,
                                                            );
                                                        });
                                                });
                                                ui.add_space(4.0);
                                            }
                                            paint_message_bubble(ui, &palette, row, max_bubble_w);
                                            ui.add_space(5.0);
                                        }
                                    }
                                });
                        });
                });

                // ── Bottom compact composer ──
                let (composer_rect, _) = ui.allocate_exact_size(
                    vec2(ui.available_width(), COMPOSER_H),
                    Sense::hover(),
                );
                ui.painter().rect_filled(
                    composer_rect,
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: if embedded { 14 } else { 0 },
                        se: if embedded { 14 } else { 0 },
                    },
                    header_bg,
                );
                ui.painter().line_segment(
                    [composer_rect.left_top(), composer_rect.right_top()],
                    Stroke::new(1.0, border_color),
                );

                ui.scope_builder(egui::UiBuilder::new().max_rect(composer_rect), |ui| {
                    if !can_send {
                        ui.centered_and_justified(|ui| {
                            theme::text(
                                ui,
                                gettext(locale, "Read-only").as_ref(),
                                theme::regular(12.0),
                                palette.dim,
                            );
                        });
                        return;
                    }
                    ui.horizontal_centered(|ui| {
                        ui.add_space(10.0);
                        let input_w = (composer_rect.width() - 60.0).max(80.0);
                        let pill_frame = Frame::new()
                            .fill(if palette.is_liquid_glass() {
                                Color32::from_white_alpha(18)
                            } else {
                                palette.surface
                            })
                            .stroke(Stroke::new(1.0, border_color))
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(Margin::symmetric(10, 5));
                        let mut submit = false;
                        pill_frame.show(ui, |ui| {
                            ui.set_width((input_w - 20.0).max(60.0));
                            let edit = egui::TextEdit::singleline(draft)
                                .id(egui::Id::unique(("floating-chat-input", &chat_id)))
                                .frame(Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .font(theme::regular(13.0))
                                .text_color(palette.text)
                                .hint_text(gettext(locale, "Message…").as_ref());
                            let resp = ui.add(edit);
                            if resp.changed() {
                                *draft_changed = true;
                            }
                            if resp.lost_focus()
                                && ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.is_none())
                            {
                                submit = true;
                                resp.request_focus();
                            }
                        });

                        ui.add_space(6.0);
                        let ready = !draft.trim().is_empty();
                        let (send_rect, send_resp) =
                            ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                        let send_resp = if ready {
                            send_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                        } else {
                            send_resp
                        };
                        let send_fill = if ready {
                            if send_resp.hovered() {
                                palette.accent_hover
                            } else {
                                palette.accent
                            }
                        } else if palette.is_liquid_glass() {
                            Color32::from_white_alpha(20)
                        } else {
                            palette.surface_hover
                        };
                        ui.painter().circle_filled(send_rect.center(), 16.0, send_fill);
                        theme::paint_icon(
                            ui,
                            Icon::Send,
                            send_rect,
                            15.0,
                            if ready {
                                palette.on_accent
                            } else {
                                palette.dim
                            },
                        );
                        if (send_resp.clicked() || submit) && ready {
                            let text = std::mem::take(draft);
                            *draft_changed = true;
                            actions.push(Action::SendFloatingText {
                                chat: chat_id.clone(),
                                text,
                            });
                        }
                    });
                });

                // ── Subtle bottom-right resize grip for frameless native window ──
                if !embedded {
                    let grip_rect = Rect::from_min_max(
                        pos2(
                            content_rect.right() - RESIZE_GRIP,
                            content_rect.bottom() - RESIZE_GRIP,
                        ),
                        content_rect.right_bottom(),
                    );
                    let grip_resp = ui
                        .interact(
                            grip_rect,
                            ui.scope_id().with("floating-chat-resize"),
                            Sense::drag(),
                        )
                        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
                    if grip_resp.drag_started() {
                        ui.ctx()
                            .send_viewport_cmd(ViewportCommand::BeginResize(ResizeDirection::SouthEast));
                    }
                    let c = border_color;
                    let br = content_rect.right_bottom();
                    ui.painter().line_segment(
                        [pos2(br.x - 10.0, br.y - 3.0), pos2(br.x - 3.0, br.y - 10.0)],
                        Stroke::new(1.0, c),
                    );
                    ui.painter().line_segment(
                        [pos2(br.x - 6.0, br.y - 3.0), pos2(br.x - 3.0, br.y - 6.0)],
                        Stroke::new(1.0, c),
                    );
                }
            });
    };

    ctx.show_viewport_immediate(viewport_id(), builder, |ui, class| {
        if class == ViewportClass::EmbeddedWindow {
            egui::Window::new(&title)
                .id(egui::Id::unique("floating-chat-embedded"))
                .default_size(DEFAULT_SIZE)
                .min_size(MIN_SIZE)
                .collapsible(false)
                .title_bar(false)
                .frame(Frame::NONE)
                .show(ui.ctx(), |ui| {
                    draw_body(ui, true, &mut draft, &mut draft_changed, &mut actions);
                });
            return;
        }

        let vp_ctx = ui.ctx().clone();
        if vp_ctx.input(|i| i.viewport().close_requested()) {
            actions.push(Action::CloseFloatingChat);
            return;
        }
        // Keep window level synced when Pin toggle changes.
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
        if vp_ctx.input(|i| i.key_pressed(Key::Escape) && i.modifiers.is_none()) {
            actions.push(Action::CloseFloatingChat);
            return;
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| {
                draw_body(ui, false, &mut draft, &mut draft_changed, &mut actions);
            });
    });

    if draft_changed
        && let Some(floating) = &mut app.floating_chat
        && floating.chat == chat.id
    {
        floating.draft = draft;
    }

    let opened_main = actions.iter().any(|a| matches!(a, Action::OpenChat(_)));
    if opened_main {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
    }
    app.actions.extend(actions);
}

fn snapshot_rows(app: &App, chat_id: &ChatId, is_group: bool) -> Vec<MsgRow> {
    let locale = app.locale;
    let Some(conv) = app.conversations.get(chat_id) else {
        return Vec::new();
    };
    let start = conv.messages.len().saturating_sub(MAX_MESSAGES);
    let mut prev_day = None;
    let mut rows = Vec::with_capacity(conv.messages.len() - start);
    for msg in &conv.messages[start..] {
        if matches!(msg.content, Content::DisappearingTimer { .. }) {
            continue;
        }
        let day = crate::util::day_key(msg.timestamp);
        let day_label = (day != prev_day).then(|| crate::util::day_label(locale, msg.timestamp));
        prev_day = day;
        let sender_label = (is_group && !msg.from_me)
            .then(|| app.display_name_or(&msg.sender, msg.sender_name.as_deref()));
        let body = format_body(msg, locale);
        rows.push(MsgRow {
            from_me: msg.from_me,
            sender_label,
            body,
            time: crate::util::clock(msg.timestamp),
            day_label,
            status: msg.status,
        });
    }
    rows
}

fn format_body(msg: &Message, locale: crate::i18n::Locale) -> String {
    match &msg.content {
        Content::Text { text, .. } => text.clone(),
        _ => msg.content.full_summary_in(locale),
    }
}

fn paint_message_bubble(ui: &mut egui::Ui, palette: &Palette, row: &MsgRow, max_w: f32) {
    let fill = if row.from_me {
        palette.bubble_out
    } else {
        palette.bubble_in
    };
    let stroke = if palette.is_liquid_glass() {
        Stroke::new(1.0, Color32::from_white_alpha(28))
    } else {
        Stroke::NONE
    };
    let align = if row.from_me {
        Align::Max
    } else {
        Align::Min
    };
    let corners = CornerRadius {
        nw: 14,
        ne: 14,
        sw: if row.from_me { 14 } else { 4 },
        se: if row.from_me { 4 } else { 14 },
    };

    ui.with_layout(Layout::top_down(align), |ui| {
        Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(corners)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_max_width(max_w);
                if let Some(sender) = &row.sender_label {
                    theme::text(ui, sender, theme::semibold(11.0), palette.accent);
                }
                let mut job = egui::text::LayoutJob::simple(
                    row.body.clone(),
                    theme::regular(12.5),
                    palette.text,
                    (max_w - 20.0).max(60.0),
                );
                job.wrap.break_anywhere = false;
                let galley = crate::bidi::layout_job(ui, job);
                let g_size = galley.size();
                let (t_rect, _) = ui.allocate_exact_size(g_size, Sense::hover());
                ui.painter().galley(t_rect.min, galley, palette.text);

                // Compact timestamp + outgoing delivery tick on bottom-right.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let (tick_icon, tick_color) = if row.from_me {
                        match row.status {
                            Delivery::Sent => (Some(Icon::Check), palette.dim),
                            Delivery::Delivered => (Some(Icon::CheckCheck), palette.dim),
                            Delivery::Read | Delivery::Played => {
                                (Some(Icon::CheckCheck), palette.read)
                            }
                            _ => (None, palette.dim),
                        }
                    } else {
                        (None, palette.dim)
                    };
                    let time_w = ui
                        .painter()
                        .layout_no_wrap(row.time.clone(), theme::regular(9.5), palette.dim)
                        .size()
                        .x;
                    let extra = if tick_icon.is_some() { 14.0 } else { 0.0 };
                    let (meta_rect, _) =
                        ui.allocate_exact_size(vec2(time_w + extra, 12.0), Sense::hover());
                    ui.painter().text(
                        pos2(meta_rect.left(), meta_rect.center().y),
                        Align2::LEFT_CENTER,
                        &row.time,
                        theme::regular(9.5),
                        palette.dim,
                    );
                    if let Some(icon) = tick_icon {
                        let icon_rect = Rect::from_center_size(
                            pos2(meta_rect.right() - 6.0, meta_rect.center().y),
                            vec2(12.0, 12.0),
                        );
                        theme::paint_icon(ui, icon, icon_rect, 11.0, tick_color);
                    }
                });
            });
    });
}
