//! The call surface: the screen of a live call, the prompt of one that
//! rings, and the strip a call the reader stepped away from keeps at the
//! bottom of the window.
//!
//! Nothing here decides what a call is doing. The phase, the point the
//! duration counts from, the mute state and the devices all come from
//! [`crate::calls::CallUpdate`], which the worker fills from the protocol's
//! own events. This module draws them and pushes [`Action`]s.

use std::time::Instant;

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, TextureOptions, Vec2, vec2};

use crate::app::{App, CallPerson};
use crate::bidi::{PainterExt as _, ResponseExt as _};
use crate::calls::{CallOutcome, CallPhase, CallUpdate, DeviceKind, PeerAudio, SilenceReason};
use crate::i18n::{Locale, gettext};
use crate::model::Action;
use crate::theme::{self, Icon, Palette};
use crate::ui::widgets;

/// The area's id, so the surface keeps its place in the layer order.
const SURFACE: &str = "niwami-call-surface";
/// Padding between the window edge and everything the surface draws.
const PADDING: f32 = 24.0;
/// The round controls along the bottom.
const CONTROL: f32 = 56.0;
/// The gap between them.
const CONTROL_GAP: f32 = 16.0;
/// Padding around the rounded call card inside the chat pane.
const CARD_GAP: f32 = 14.0;
/// Corner radius of the rounded call card inside the chat pane.
const CARD_RADIUS: f32 = 22.0;
/// How much of the surface the corner preview of our own camera may take.
const PREVIEW_SHARE: f32 = 0.24;
/// The plate under words drawn over a video picture: dark in either theme,
/// because the picture is not themed.
const VIDEO_SCRIM: Color32 = Color32::from_black_alpha(150);

/// Whether the active call should be drawn inside the chat pane as a rounded
/// card (instead of taking over the whole window).
pub(super) fn inline_active(app: &App) -> bool {
    app.call.is_some() && !app.call_surface_hidden && !app.call_fullscreen
}

/// Draws the call surface inside the chat pane as a large rounded card, so
/// the navigation rail and chat list stay visible and usable beside it.
pub(super) fn show_in_chat(app: &mut App, ui: &mut egui::Ui) {
    let Some(call) = app.call.clone() else {
        return;
    };
    if app.call_surface_hidden || app.call_fullscreen {
        return;
    }
    let bounds = ui.max_rect();
    paint_call_surface(ui, app, &call, bounds, false);
}

/// Draws the call surface over the window when in fullscreen mode (or when a
/// narrow window shows only the chat list and an incoming call needs space).
/// A call the reader stepped away from is drawn by [`strip`] instead.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(call) = app.call.clone() else {
        return;
    };
    if app.call_surface_hidden {
        return;
    }
    let list_only_narrow = super::narrow(ctx) && super::list_pane_only(app);
    if !app.call_fullscreen && !list_only_narrow {
        return;
    }
    // The whole window, with everything on it below macOS's traffic lights.
    let window = ctx.content_rect();
    let screen = window.with_min_y(window.top() + theme::titlebar_inset(ctx));
    let fullscreen = app.call_fullscreen;
    let response = egui::Area::new(egui::Id::unique(SURFACE))
        .order(egui::Order::Foreground)
        .fixed_pos(window.min)
        .show(ctx, |ui| {
            ui.set_min_size(window.size());
            // Clicks and scrolling stop here rather than reaching the chat
            // drawn underneath.
            ui.interact(
                window,
                egui::Id::unique(SURFACE).with("backdrop"),
                egui::Sense::click_and_drag(),
            );
            // Beside the traffic lights, it drags the window as a header does.
            let lights = window.with_max_y(screen.top());
            if lights.is_positive() {
                super::titlebar_drag(ui, lights);
            }
            // Where Niwami draws the title bar, the screen's top drags the
            // window, beneath the corner's buttons.
            super::caption_drag(
                ui,
                Rect::from_min_size(screen.min, vec2(screen.width(), theme::TOP_BAR_HEIGHT)),
            );
            if !fullscreen && app.palette.is_liquid_glass() {
                crate::wallpaper::paint_rect_animated(
                    ui,
                    window,
                    &app.wallpaper(),
                    crate::wallpaper::window_transition_id(),
                );
            }
            paint_call_surface(ui, app, &call, screen, fullscreen);
        });
    if app.call_surface_raise {
        app.call_surface_raise = false;
        ctx.move_to_top(response.response.layer_id);
    }
}

/// Renders the call or VC surface inside `bounds`: rounded floating card in
/// chat-pane mode, edge-to-edge in fullscreen mode.
fn paint_call_surface(
    ui: &mut egui::Ui,
    app: &mut App,
    call: &CallUpdate,
    bounds: Rect,
    fullscreen: bool,
) {
    let palette = app.palette;
    let liquid = palette.is_liquid_glass();
    let peer = app.call_name();
    let picture = app.call_avatar();
    let people = app.call_people();
    let me = app.call_self();
    let caller = app.call_caller_name();

    let gap = if fullscreen {
        0.0
    } else if liquid {
        f32::from(super::glass::FLOAT_GAP)
    } else {
        CARD_GAP
    };
    let card = bounds.shrink(gap);
    if !card.is_positive() {
        return;
    }
    let radius = if fullscreen { 0.0 } else { CARD_RADIUS };
    let corners = CornerRadius::same(radius.round() as u8);
    let has_remote_video = call.video && call.remote_video && app.call_remote_frame.is_some();

    // Soft floating drop shadow for the rounded inline card.
    if !fullscreen {
        let shadow = egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: palette.shadow.gamma_multiply(if liquid { 0.55 } else { 0.65 }),
        };
        ui.painter().add(shadow.as_shape(card, corners));
    }

    // Card background: Liquid Glass frosted lens over the live wallpaper,
    // dark rounded backdrop behind remote video, or solid themed panel.
    if has_remote_video {
        ui.painter().rect_filled(
            card,
            corners,
            if liquid {
                Color32::from_rgb(8, 10, 12)
            } else {
                Color32::BLACK
            },
        );
    } else if liquid {
        if fullscreen {
            crate::wallpaper::paint_rect_animated(
                ui,
                card,
                &app.wallpaper(),
                crate::wallpaper::window_transition_id(),
            );
            ui.painter()
                .rect_filled(card, corners, palette.panel.gamma_multiply(0.32));
        } else {
            let plate = super::glass::Plate::begin(ui, super::glass::Surface::Welcome);
            plate.finish(ui, &palette, card);
        }
    } else {
        let fill = if fullscreen {
            palette.window
        } else {
            palette.panel
        };
        ui.painter().rect_filled(card, corners, fill);
        if !fullscreen {
            ui.painter().rect_stroke(
                card,
                corners,
                egui::Stroke::new(1.0, palette.outline),
                egui::StrokeKind::Inside,
            );
        }
    }

    // Gentle accent radial glow inside the card behind voice/waiting calls on Liquid Glass.
    if liquid && !has_remote_video {
        let glow_center = egui::pos2(card.center().x, card.top() + card.height() * 0.36);
        let glow_radius = (card.width().min(card.height()) * 0.42).clamp(90.0, 260.0);
        ui.painter().circle_filled(
            glow_center,
            glow_radius,
            palette.accent.gamma_multiply(0.055),
        );
        ui.painter().circle_filled(
            glow_center,
            glow_radius * 0.62,
            palette.accent.gamma_multiply(0.06),
        );
    }

    let pad = if card.width() < 420.0 { 14.0 } else { PADDING };
    let inner = card.shrink(pad);
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(card),
        |ui| {
            ui.shrink_clip_rect(card);
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                let picture = picture.as_deref();
                let who = Who {
                    peer: &peer,
                    picture,
                    caller: caller.as_deref(),
                    people: &people,
                    me: me.as_ref(),
                };
                if call.phase == CallPhase::Incoming {
                    ringing(ui, app, call, &who, &palette, inner);
                } else if call.group.is_some() && !people.is_empty() {
                    group_live(ui, app, call, &who, &palette, inner);
                } else {
                    live(ui, app, call, &peer, picture, &palette, inner, card, corners);
                }
            });
        },
    );

    // Outer luminous glass rim drawn cleanly on top of video frames too.
    if !fullscreen && has_remote_video {
        ui.painter().rect_stroke(
            card,
            corners,
            egui::Stroke::new(
                1.0,
                if liquid {
                    Color32::from_white_alpha(64)
                } else {
                    palette.outline
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
}

/// The strip a call keeps at the bottom of the window while the reader is
/// elsewhere: who is on it, how long it has been up, and the way back.
pub fn strip(app: &mut App, ui: &mut egui::Ui) {
    let Some(call) = app.call.clone() else {
        return;
    };
    if !app.call_surface_hidden {
        return;
    }
    let palette = app.palette;
    let liquid = palette.is_liquid_glass();
    let peer = app.call_name();
    let status = status(app.locale, &call);
    let locale = app.locale;
    egui::Panel::bottom("call-strip")
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(if liquid {
                    palette.accent.gamma_multiply(0.86)
                } else {
                    palette.accent
                })
                .stroke(if liquid {
                    egui::Stroke::new(
                        1.0,
                        theme::blend(palette.accent, Color32::WHITE, 0.45).gamma_multiply(0.65),
                    )
                } else {
                    egui::Stroke::NONE
                })
                .inner_margin(Margin::symmetric(14, 8)),
        )
        .show(ui, |ui| {
            let (strip_rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 26.0), egui::Sense::hover());
            let mut hangup_clicked = false;
            // The strip itself is a way back too. It is registered before its
            // buttons, so they keep their own hover and clicks, and takes no
            // keyboard focus, which the button beside it offers.
            let mut return_clicked = call.phase.is_live()
                && ui
                    .interact(
                        strip_rect,
                        ui.scope_id().with("call-strip-banner"),
                        egui::Sense::CLICK,
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
            // The buttons sit at the end of the reading direction, and the
            // name and status take what is left from its start.
            let rtl = super::mirror::rtl(ui.ctx());
            let mut lead = strip_rect;
            if call.phase.is_live() {
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(strip_rect)
                        .layout(super::mirror::end_to_start(rtl, Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let hang_up = gettext(locale, "Hang up").into_owned();
                        let hangup_response = theme::icon_button(
                            ui,
                            Icon::PhoneOff,
                            16.0,
                            palette.on_accent,
                            palette.on_accent,
                            &hang_up,
                        );
                        if hangup_response.clicked() {
                            hangup_clicked = true;
                        }
                        let back = gettext(locale, "Return to the call").into_owned();
                        let pill_id = ui.scope_id().with("return-to-call-pill");
                        let hovered = ui
                            .ctx()
                            .data(|data| data.get_temp::<bool>(pill_id))
                            .unwrap_or(false);
                        let pill_fill = if hovered {
                            palette.on_accent.gamma_multiply(0.24)
                        } else {
                            palette.on_accent.gamma_multiply(0.16)
                        };
                        let response = ui.add(
                            egui::Button::new(crate::bidi::atom(
                                egui::RichText::new(&back)
                                    .font(theme::semibold(13.0))
                                    .color(palette.on_accent),
                            ))
                            .fill(pill_fill)
                            .stroke(egui::Stroke::NONE)
                            .corner_radius(CornerRadius::same(12))
                            .min_size(vec2(0.0, 24.0)),
                        );
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(pill_id, response.hovered()));
                        if rtl {
                            lead.min.x = (response.rect.right() + 12.0).min(strip_rect.right());
                        } else {
                            lead.max.x = (response.rect.left() - 12.0).max(strip_rect.left());
                        }
                        if response
                            .bidi_name(&back)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            return_clicked = true;
                        }
                    },
                );
            }
            if lead.width() > 20.0 {
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(lead)
                        .layout(super::mirror::start_to_end(rtl, Align::Center)),
                    |ui| {
                        ui.set_clip_rect(lead);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let icon = if call.video { Icon::Video } else { Icon::Phone };
                        theme::icon(ui, icon, 15.0, palette.on_accent);
                        let status_galley = ui.painter().bidi_layout_no_wrap(
                            status.clone(),
                            theme::medium(13.0),
                            palette.on_accent,
                        );
                        let status_w = status_galley.size().x + 8.0;
                        let peer_max = (ui.available_width() - status_w).max(0.0);
                        if peer_max > 12.0 {
                            ui.allocate_ui(vec2(peer_max, lead.height()), |ui| {
                                ui.with_layout(
                                    super::mirror::start_to_end(rtl, Align::Center),
                                    |ui| {
                                        theme::text(
                                            ui,
                                            peer,
                                            theme::semibold(13.0),
                                            palette.on_accent,
                                        );
                                    },
                                );
                            });
                        }
                        theme::text(ui, status, theme::medium(13.0), palette.on_accent);
                    },
                );
            }
            if hangup_clicked {
                app.actions.push(Action::HangupCall);
            } else if return_clicked {
                app.actions.push(Action::ReturnToCall);
            }
        });
}

/// Draws a soft concentric breathing halo behind an avatar during ringing/connecting.
fn paint_avatar_halo(
    ui: &egui::Ui,
    palette: &Palette,
    center: egui::Pos2,
    size: f32,
    animate: bool,
) {
    let pulse = if animate {
        let t = ui.ctx().input(|input| input.time);
        if t > 0.0 {
            ui.ctx().request_repaint();
            ((t * 2.1).sin() * 0.5 + 0.5) as f32
        } else {
            0.5
        }
    } else {
        0.25
    };
    let r1 = size / 2.0 + 10.0 + pulse * 6.0;
    let r2 = size / 2.0 + 22.0 + pulse * 14.0;
    ui.painter()
        .circle_filled(center, r2, palette.accent.gamma_multiply(0.06 + 0.05 * (1.0 - pulse)));
    ui.painter()
        .circle_filled(center, r1, palette.accent.gamma_multiply(0.11 + 0.06 * pulse));
    ui.painter().circle_stroke(
        center,
        size / 2.0 + 2.0,
        egui::Stroke::new(1.5, Color32::from_white_alpha(86)),
    );
}

/// Draws a frosted pill status badge (`0:42`, `Calling…`, `Ringing…`).
fn status_pill(ui: &mut egui::Ui, palette: &Palette, call: &CallUpdate, text: String) {
    let color = status_color(call, palette);
    if !palette.is_liquid_glass() {
        theme::text(ui, text, theme::medium(15.0), color);
        return;
    }
    let fill = match call.phase {
        CallPhase::Failed => palette.danger.gamma_multiply(0.20),
        CallPhase::Ended => Color32::from_white_alpha(24),
        _ => palette.accent.gamma_multiply(0.18),
    };
    let edge = match call.phase {
        CallPhase::Failed => palette.danger.gamma_multiply(0.55),
        CallPhase::Ended => Color32::from_white_alpha(52),
        _ => palette.accent.gamma_multiply(0.50),
    };
    Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, edge))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            theme::text(ui, text, theme::semibold(13.5), color);
        });
}

/// A call that is up, coming up, or just over.
#[allow(clippy::too_many_arguments)]
fn live(
    ui: &mut egui::Ui,
    app: &mut App,
    call: &CallUpdate,
    peer: &str,
    picture: Option<&std::path::Path>,
    palette: &Palette,
    area: Rect,
    card: Rect,
    card_corners: CornerRadius,
) {
    let locale = app.locale;
    let liquid = palette.is_liquid_glass();
    // The peer's picture fits cleanly inside the rounded card when there is one,
    // and everything else floats over it.
    let remote = (call.video && call.remote_video)
        .then(|| app.call_remote_frame.clone())
        .flatten();
    if let Some(image) = &remote {
        let at = fit_inside(card, image_size(image));
        let texture = call_texture(
            ui,
            &mut app.call_remote_texture,
            "niwami-call-remote",
            image,
        );
        let fills_card =
            (at.width() - card.width()).abs() < 4.0 && (at.height() - card.height()).abs() < 4.0;
        let video_corners = if fills_card {
            card_corners
        } else {
            CornerRadius::same(if card_corners.nw > 0 { 16 } else { 0 })
        };
        egui::Image::new((texture, at.size()))
            .corner_radius(video_corners)
            .paint_at(ui, at);
    }
    // Our own camera sits in the top corner at its own shape.
    own_preview(ui, app, call, palette, area);
    if remote.is_none() {
        let dock_space = if liquid { CONTROL + 42.0 } else { CONTROL + 28.0 };
        let body_h = (area.height() - dock_space).max(80.0);
        let pulse = matches!(
            call.phase,
            CallPhase::Placing | CallPhase::Dialing | CallPhase::Ringing | CallPhase::Connecting | CallPhase::Accepted
        );
        ui.vertical_centered(|ui| {
            let size = (body_h * 0.34).clamp(84.0, 156.0);
            ui.add_space(((body_h - size - 96.0) * 0.42).max(40.0));
            if call.group.as_ref().is_some_and(|group| group.link) {
                // A call link has no chat and no face: its own sign instead.
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
                if liquid {
                    paint_avatar_halo(ui, palette, rect.center(), size, pulse);
                }
                paint_link_avatar(ui, palette, rect);
            } else {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
                if liquid {
                    paint_avatar_halo(ui, palette, rect.center(), size, pulse);
                }
                widgets::paint_avatar(ui, palette, rect, peer, &call.chat, picture);
            }
            ui.add_space(if liquid { 22.0 } else { 18.0 });
            theme::text(ui, peer, theme::bold(24.0), palette.text);
            ui.add_space(8.0);
            status_pill(ui, palette, call, status(locale, call));
            if call.video_requested {
                // The camera button below answers it.
                ui.add_space(6.0);
                theme::text(
                    ui,
                    gettext(
                        locale,
                        "Wants to switch to video: turn on your camera to answer",
                    ),
                    theme::medium(12.5),
                    palette.accent,
                );
            }
            if call.video && call.phase == CallPhase::Active && !call.remote_video {
                ui.add_space(6.0);
                theme::text(
                    ui,
                    gettext(locale, "Their camera is off"),
                    theme::medium(12.5),
                    palette.secondary,
                );
            }
            notes(ui, locale, call, palette);
        });
    } else {
        // Over a picture, the name and the length sit on a frosted glass pill,
        // as wide as they are.
        let name = ui.painter().bidi_layout_no_wrap(
            peer.to_owned(),
            theme::semibold(15.0),
            Color32::WHITE,
        );
        let line = ui.painter().bidi_layout_no_wrap(
            status(locale, call),
            theme::medium(13.0),
            Color32::from_white_alpha(230),
        );
        let inner = vec2(
            name.size().x.max(line.size().x),
            name.size().y + line.size().y,
        );
        let plate = Rect::from_center_size(
            egui::pos2(area.center().x, area.top() + 4.0 + inner.y / 2.0 + 6.0),
            inner + vec2(32.0, 14.0),
        );
        let plate_corners = CornerRadius::same(16);
        if liquid {
            let shadow = egui::epaint::Shadow {
                offset: [0, 4],
                blur: 14,
                spread: 0,
                color: Color32::from_black_alpha(105),
            };
            ui.painter().add(shadow.as_shape(plate, plate_corners));
        }
        ui.painter().rect_filled(
            plate,
            plate_corners,
            if liquid {
                Color32::from_black_alpha(128)
            } else {
                VIDEO_SCRIM
            },
        );
        if liquid {
            ui.painter().rect_stroke(
                plate,
                plate_corners,
                egui::Stroke::new(1.0, Color32::from_white_alpha(58)),
                egui::StrokeKind::Inside,
            );
        }
        let top = plate.top() + 7.0;
        ui.painter().galley(
            egui::pos2(plate.center().x - name.size().x / 2.0, top),
            name.clone(),
            Color32::WHITE,
        );
        ui.painter().galley(
            egui::pos2(plate.center().x - line.size().x / 2.0, top + name.size().y),
            line,
            Color32::from_white_alpha(230),
        );
        let below = Rect::from_min_max(
            egui::pos2(area.left(), plate.bottom() + 6.0),
            egui::pos2(area.right(), plate.bottom() + 60.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(below), |ui| {
            ui.vertical_centered(|ui| notes(ui, locale, call, palette));
        });
    }

    corner_buttons(ui, app, call, area, remote.is_some());

    let dock_h = if liquid { CONTROL + 16.0 } else { CONTROL };
    bottom_row(ui, area, dock_h, |ui| controls(ui, app, call, palette));
}

/// Small circular frosted glass icon button used on Liquid Glass call chrome.
fn corner_icon_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    size: f32,
    tint: Color32,
    hover: Color32,
    tooltip: &str,
    over_picture: bool,
) -> egui::Response {
    if !palette.is_liquid_glass() {
        return theme::icon_button(ui, icon, size, tint, hover, tooltip);
    }
    let btn_size = 34.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(btn_size), egui::Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .bidi_hover_text(tooltip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip));
    theme::reveal_focus(&resp);
    let fill = if resp.hovered() {
        Color32::from_white_alpha(if over_picture { 62 } else { 44 })
    } else {
        Color32::from_white_alpha(if over_picture { 40 } else { 26 })
    };
    ui.painter()
        .circle_filled(rect.center(), btn_size / 2.0, fill);
    ui.painter().circle_stroke(
        rect.center(),
        btn_size / 2.0,
        egui::Stroke::new(1.0, Color32::from_white_alpha(66)),
    );
    theme::paint_icon(
        ui,
        icon,
        rect,
        size,
        if resp.hovered() { hover } else { tint },
    );
    resp
}

/// Stepping back to the chat and full screen, along the top: neither ends
/// the call. Over a picture they are white, as the plate's words are.
fn corner_buttons(
    ui: &mut egui::Ui,
    app: &mut App,
    call: &CallUpdate,
    area: Rect,
    over_picture: bool,
) {
    let locale = app.locale;
    let palette = app.palette;
    let (corner_tint, corner_hover) = if over_picture || palette.is_liquid_glass() {
        (Color32::from_white_alpha(220), Color32::WHITE)
    } else {
        (palette.secondary, palette.text)
    };
    let corner = Rect::from_min_size(area.min, vec2(area.width(), 40.0));
    // Clear of the caption buttons Niwami draws over the window's corners.
    let room = super::caption_room(ui.ctx(), corner, 120.0);
    let corner = Rect::from_min_max(
        egui::pos2(corner.left() + room.left, corner.top() + room.top),
        egui::pos2(corner.right() - room.right, corner.bottom() + room.top),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| {
        super::mirror::horizontal(ui, super::mirror::rtl(ui.ctx()), |ui| {
            if call.phase.is_live() {
                let back = gettext(locale, "Hide the call screen").into_owned();
                if corner_icon_button(
                    ui,
                    &palette,
                    super::mirror::icon(Icon::ArrowLeft, super::mirror::rtl(ui.ctx())),
                    18.0,
                    corner_tint,
                    corner_hover,
                    &back,
                    over_picture,
                )
                .clicked()
                {
                    app.actions.push(Action::LeaveCallSurface);
                }
            }
            ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
                let (icon, tip) = if app.call_fullscreen {
                    (Icon::Minimize, gettext(locale, "Exit full screen"))
                } else {
                    (Icon::Maximize, gettext(locale, "Full screen"))
                };
                if corner_icon_button(
                    ui,
                    &palette,
                    icon,
                    16.0,
                    corner_tint,
                    corner_hover,
                    &tip,
                    over_picture,
                )
                .clicked()
                {
                    app.actions.push(Action::ToggleCallFullscreen);
                }
            });
        });
    });
}

/// Our own camera, in the top corner at its own shape and mirrored.
fn own_preview(ui: &mut egui::Ui, app: &mut App, call: &CallUpdate, palette: &Palette, area: Rect) {
    if call.video
        && call.camera_on
        && let Some(image) = app.call_local_frame.clone()
    {
        let liquid = palette.is_liquid_glass();
        let bounds = vec2(area.width(), area.height()) * PREVIEW_SHARE;
        let size = fit_inside(Rect::from_min_size(area.min, bounds), image_size(&image)).size();
        let at = Rect::from_min_size(egui::pos2(area.right() - size.x, area.top() + 48.0), size);
        let corners = CornerRadius::same(if liquid { 16 } else { 12 });
        if liquid {
            let shadow = egui::epaint::Shadow {
                offset: [0, 6],
                blur: 16,
                spread: 0,
                color: Color32::from_black_alpha(110),
            };
            ui.painter().add(shadow.as_shape(at, corners));
        }
        let texture = call_texture(ui, &mut app.call_local_texture, "niwami-call-local", &image);
        egui::Image::new((texture, size))
            .uv(mirrored(WHOLE_PICTURE))
            .corner_radius(corners)
            .paint_at(ui, at);
        ui.painter().rect_stroke(
            at,
            corners,
            egui::Stroke::new(
                1.0,
                if liquid {
                    Color32::from_white_alpha(92)
                } else {
                    palette.outline
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
}

/// Lays `add` out as a row of `height` along the bottom of `area` and
/// returns where it went. Placed by rectangle rather than by layout, so the
/// controls keep their place whatever the column above them holds.
fn bottom_row(ui: &mut egui::Ui, area: Rect, height: f32, add: impl FnOnce(&mut egui::Ui)) -> Rect {
    let rect = Rect::from_min_max(egui::pos2(area.left(), area.bottom() - height), area.max);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
        add,
    );
    rect
}

/// The line under the peer's name, from the backend's phase and nothing else.
pub(crate) fn status(locale: Locale, call: &CallUpdate) -> String {
    match call.phase {
        // The button was pressed and the offer is still on its way out.
        CallPhase::Placing => gettext(locale, "Connecting…").into_owned(),
        // The offer is out; no device of the peer's has said it rings yet.
        CallPhase::Dialing => gettext(locale, "Calling…").into_owned(),
        // The peer's phone rings: its preaccept arrived.
        CallPhase::Ringing => gettext(locale, "Ringing…").into_owned(),
        // Answered, and the media is still coming up.
        CallPhase::Connecting | CallPhase::Accepted => gettext(locale, "Connecting…").into_owned(),
        // The length runs from when the media came up, not from the button.
        CallPhase::Active => call
            .started
            .map(elapsed)
            .unwrap_or_else(|| gettext(locale, "Connecting…").into_owned()),
        CallPhase::Ended | CallPhase::Failed => call
            .outcome
            .map(|outcome| outcome_text(locale, outcome, call.phase))
            .unwrap_or_else(|| gettext(locale, "Call ended").into_owned()),
        CallPhase::Incoming => incoming_text(locale, call, None),
    }
}

/// How a call that is over reads.
fn outcome_text(locale: Locale, outcome: CallOutcome, phase: CallPhase) -> String {
    match outcome {
        CallOutcome::Answered => gettext(locale, "Call ended").into_owned(),
        CallOutcome::Missed => gettext(locale, "Missed call").into_owned(),
        CallOutcome::Declined => gettext(locale, "Declined").into_owned(),
        CallOutcome::Busy => gettext(locale, "Busy").into_owned(),
        CallOutcome::Failed => gettext(locale, "Could not connect").into_owned(),
        CallOutcome::NoAnswer => gettext(locale, "No answer").into_owned(),
        CallOutcome::ConnectionLost if phase == CallPhase::Ended => {
            gettext(locale, "Connection lost").into_owned()
        }
        CallOutcome::ConnectionLost => gettext(locale, "Could not connect").into_owned(),
        CallOutcome::AnsweredElsewhere => {
            gettext(locale, "Answered on another device").into_owned()
        }
        CallOutcome::DeclinedElsewhere => {
            gettext(locale, "Declined on another device").into_owned()
        }
    }
}

fn status_color(call: &CallUpdate, palette: &Palette) -> Color32 {
    match call.phase {
        CallPhase::Failed => palette.danger,
        CallPhase::Ended => palette.secondary,
        _ => palette.accent,
    }
}

/// What moved under the call: a device that went away, or the peer's audio
/// not arriving, said rather than swallowed.
fn notes(ui: &mut egui::Ui, locale: Locale, call: &CallUpdate, palette: &Palette) {
    for lost in &call.lost_devices {
        ui.add_space(4.0);
        let template = match lost.kind {
            crate::calls::DeviceKind::Microphone => gettext(
                locale,
                "Microphone “{name}” is not available; using the system default",
            ),
            crate::calls::DeviceKind::Speaker => gettext(
                locale,
                "Speaker “{name}” is not available; using the system default",
            ),
            crate::calls::DeviceKind::Camera => gettext(locale, "Camera “{name}” is not available"),
        };
        theme::text(
            ui,
            template.replace("{name}", &lost.name),
            theme::medium(12.5),
            palette.warning,
        );
    }
    if let Some(audio) = call.peer_audio {
        ui.add_space(4.0);
        theme::text(
            ui,
            peer_audio_text(locale, audio),
            theme::medium(12.5),
            palette.warning,
        );
    }
}

/// What the engine says about the peer's audio, in the reader's language.
fn peer_audio_text(locale: Locale, audio: PeerAudio) -> String {
    match audio {
        PeerAudio::Stalled => gettext(locale, "No audio is arriving from this call").into_owned(),
        PeerAudio::Silent(SilenceReason::NoDecoder) => {
            gettext(locale, "This call's audio cannot be decoded").into_owned()
        }
        PeerAudio::Silent(
            SilenceReason::AuthenticationFailing
            | SilenceReason::UnexpectedPayloadType
            | SilenceReason::CodecRejectingFrames
            | SilenceReason::CodecFlapping
            | SilenceReason::Unknown,
        ) => gettext(locale, "The other side's audio is not getting through").into_owned(),
    }
}

/// `m:ss`, or `h:mm:ss` past an hour.
fn elapsed(started: Instant) -> String {
    crate::util::call_duration(started.elapsed().as_secs())
}

/// One round control; a control that does not apply yet still reads as one.
fn control(
    ui: &mut egui::Ui,
    icon: Icon,
    fill: Color32,
    tint: Color32,
    tooltip: &str,
    enabled: bool,
) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let hover = theme::blend(fill, tint, 0.12);
        let fill = if enabled {
            fill
        } else {
            fill.gamma_multiply(0.6)
        };
        theme::circle_button(ui, icon, CONTROL, fill, hover, tint, tooltip)
    })
    .inner
}

/// One round control; renders as a luminous translucent glass disc on Liquid
/// Glass and keeps the standard `theme::circle_button` elsewhere.
fn control_glass(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    fill: Color32,
    rim: Color32,
    tint: Color32,
    tooltip: &str,
    enabled: bool,
) -> egui::Response {
    if !palette.is_liquid_glass() {
        return control(ui, icon, fill, tint, tooltip, enabled);
    }
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(CONTROL), sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
    .bidi_hover_text(tooltip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    theme::reveal_focus(&resp);
    let alpha = if enabled { 1.0 } else { 0.45 };
    let is_hovered = enabled && resp.hovered();
    let is_down = enabled && resp.is_pointer_button_down_on();
    let scale = if is_down { 0.94 } else { 1.0 };
    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
    let radius = draw_rect.width() / 2.0;
    let corners = CornerRadius::same(radius.round() as u8);
    let shadow = egui::epaint::Shadow {
        offset: [0, 2],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(if enabled { 85 } else { 40 }),
    };
    ui.painter().add(shadow.as_shape(draw_rect, corners));
    let shown_fill = if is_hovered {
        theme::blend(fill, Color32::WHITE, 0.14)
    } else {
        fill
    }
    .gamma_multiply(alpha);
    ui.painter()
        .circle_filled(draw_rect.center(), radius, shown_fill);
    let sheen_rect = Rect::from_min_max(
        egui::pos2(draw_rect.left() + radius * 0.44, draw_rect.top() + 2.5),
        egui::pos2(
            draw_rect.right() - radius * 0.44,
            draw_rect.top() + draw_rect.height() * 0.34,
        ),
    );
    ui.painter().rect_filled(
        sheen_rect,
        sheen_rect.height() / 2.0,
        Color32::from_white_alpha((32.0 * alpha).round() as u8),
    );
    ui.painter().circle_stroke(
        draw_rect.center(),
        radius,
        egui::Stroke::new(1.0, rim.gamma_multiply(alpha)),
    );
    theme::paint_icon(ui, icon, draw_rect, 22.0, tint.gamma_multiply(alpha));
    resp
}

/// Mute, the camera and the speaker, each with its device menu, and hang up.
fn controls(ui: &mut egui::Ui, app: &mut App, call: &CallUpdate, palette: &Palette) {
    let locale = app.locale;
    let liquid = palette.is_liquid_glass();
    app.call_device_menu_open = false;
    let live = call.phase.is_live();
    // A group call takes video only when it began as a video call: the
    // library refuses to turn a group's voice call into one, so no button
    // offers it.
    let camera = call.group.is_none() || call.video;
    let buttons = if camera { 4.0 } else { 3.0 };
    let width = buttons * CONTROL + (buttons - 1.0) * CONTROL_GAP;
    let has_video = call.video && call.remote_video && app.call_remote_frame.is_some();

    // Floating translucent Liquid Glass capsule dock behind the controls.
    if liquid {
        let dock_rect = Rect::from_center_size(
            ui.max_rect().center(),
            vec2(width + 26.0, CONTROL + 16.0),
        );
        let dock_corners = CornerRadius::same((dock_rect.height() / 2.0).round() as u8);
        let shadow = egui::epaint::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(if has_video { 110 } else { 75 }),
        };
        ui.painter().add(shadow.as_shape(dock_rect, dock_corners));
        ui.painter().rect_filled(
            dock_rect,
            dock_corners,
            if has_video {
                Color32::from_black_alpha(120)
            } else {
                Color32::from_white_alpha(20)
            },
        );
        ui.painter().rect_stroke(
            dock_rect,
            dock_corners,
            egui::Stroke::new(1.0, Color32::from_white_alpha(64)),
            egui::StrokeKind::Inside,
        );
    }

    let idle_fill = if liquid {
        Color32::from_white_alpha(38)
    } else {
        palette.surface_active
    };
    let idle_rim = Color32::from_white_alpha(80);
    let active_fill = if liquid {
        Color32::from_white_alpha(232)
    } else {
        palette.text
    };
    let active_tint = if liquid {
        Color32::from_rgb(12, 16, 20)
    } else {
        palette.window
    };
    let active_rim = Color32::from_white_alpha(200);

    {
        ui.spacing_mut().item_spacing.x = CONTROL_GAP;
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));

        // The engine's own mute, which also tells the peer.
        let (icon, tip, fill, rim, tint) = if call.muted {
            (
                Icon::MicOff,
                gettext(locale, "Unmute"),
                active_fill,
                active_rim,
                active_tint,
            )
        } else {
            (
                Icon::Mic,
                gettext(locale, "Mute"),
                idle_fill,
                idle_rim,
                if liquid { Color32::WHITE } else { palette.text },
            )
        };
        let mute = control_glass(
            ui,
            palette,
            icon,
            fill,
            rim,
            tint,
            &tip,
            call.phase.is_connected(),
        );
        if mute.clicked() {
            app.actions.push(Action::SetCallMuted(!call.muted));
        }
        device_menu(ui, app, &mute, DeviceKind::Microphone, call, palette);

        // The camera: starts video on a voice call, and stops or starts
        // sending our picture on a video call.
        let (icon, tip, fill, rim, tint) = if !call.video {
            (
                Icon::Video,
                gettext(locale, "Start video"),
                idle_fill,
                idle_rim,
                if liquid { Color32::WHITE } else { palette.text },
            )
        } else if call.camera_on {
            (
                Icon::Video,
                gettext(locale, "Turn the camera off"),
                idle_fill,
                idle_rim,
                if liquid { Color32::WHITE } else { palette.text },
            )
        } else {
            (
                Icon::VideoOff,
                gettext(locale, "Turn the camera on"),
                active_fill,
                active_rim,
                active_tint,
            )
        };
        if camera {
            let toggle = control_glass(
                ui,
                palette,
                icon,
                fill,
                rim,
                tint,
                &tip,
                call.phase.is_connected(),
            );
            if toggle.clicked() {
                app.actions.push(Action::SetCallCamera(!call.camera_on));
            }
            device_menu(ui, app, &toggle, DeviceKind::Camera, call, palette);
        }

        // The speaker: silences what this computer plays of the call, or
        // lets it play again, without telling the peer. Its arrow picks the
        // device.
        let (icon, tip, fill, rim, tint) = if call.speaker_muted {
            (
                Icon::VolumeX,
                gettext(locale, "Turn the speaker on"),
                active_fill,
                active_rim,
                active_tint,
            )
        } else {
            (
                Icon::Volume2,
                gettext(locale, "Turn the speaker off"),
                idle_fill,
                idle_rim,
                if liquid { Color32::WHITE } else { palette.text },
            )
        };
        let speaker = control_glass(
            ui,
            palette,
            icon,
            fill,
            rim,
            tint,
            &tip,
            call.phase.is_connected(),
        );
        if speaker.clicked() {
            app.actions
                .push(Action::SetCallSpeakerMuted(!call.speaker_muted));
        }
        device_menu(ui, app, &speaker, DeviceKind::Speaker, call, palette);

        let tip = gettext(locale, "Hang up");
        let danger_rim = theme::blend(palette.danger, Color32::WHITE, 0.45).gamma_multiply(0.85);
        if control_glass(
            ui,
            palette,
            Icon::PhoneOff,
            if liquid {
                palette.danger.gamma_multiply(0.90)
            } else {
                palette.danger
            },
            danger_rim,
            Color32::WHITE,
            &tip,
            live,
        )
        .clicked()
        {
            app.actions.push(Action::HangupCall);
        }
    }
}

/// The diameter of the arrow on a control's corner that opens its device menu.
const MENU_ARROW: f32 = 22.0;

/// The arrow on the microphone's, the speaker's or the camera's control, and
/// the menu it opens: the devices of that kind, with the one the call uses
/// checked. It is the call screen's one way to pick a device. Picking one moves
/// the running call to it, without changing Settings; in a voice call the
/// camera picked is the one turning video on opens.
fn device_menu(
    ui: &mut egui::Ui,
    app: &mut App,
    control: &egui::Response,
    kind: DeviceKind,
    call: &CallUpdate,
    palette: &Palette,
) {
    let locale = app.locale;
    let pairs = |found: Vec<(&String, &String)>| -> Vec<(String, String)> {
        found
            .into_iter()
            .map(|(id, label)| (id.clone(), label.clone()))
            .collect()
    };
    let list = &app.call_devices;
    let (title, default_label, current, devices) = match kind {
        DeviceKind::Microphone => (
            gettext(locale, "Microphone"),
            gettext(locale, "System default"),
            call.microphone.as_deref(),
            pairs(list.microphones.iter().map(|d| (&d.id, &d.label)).collect()),
        ),
        DeviceKind::Camera => (
            gettext(locale, "Camera"),
            gettext(locale, "First camera"),
            // A voice call has no camera yet: turning video on opens the one
            // picked in Settings unless another is picked here.
            call.camera
                .as_deref()
                .or(app.settings.devices.camera.as_deref()),
            pairs(list.cameras.iter().map(|d| (&d.id, &d.label)).collect()),
        ),
        DeviceKind::Speaker => (
            gettext(locale, "Speaker"),
            gettext(locale, "System default"),
            call.speaker.as_deref(),
            pairs(list.speakers.iter().map(|d| (&d.id, &d.label)).collect()),
        ),
    };
    let current = current.map(str::to_owned);
    let center = control.rect.right_top() + vec2(-MENU_ARROW / 4.0, MENU_ARROW / 4.0);
    let rect = Rect::from_center_size(center, Vec2::splat(MENU_ARROW));
    let tip = match kind {
        DeviceKind::Microphone => gettext(locale, "Choose a microphone"),
        DeviceKind::Speaker => gettext(locale, "Choose a speaker"),
        DeviceKind::Camera => gettext(locale, "Choose a camera"),
    };
    let enabled = call.phase.is_live();
    // A child of its own, placed over the control's corner without taking
    // room in the row: allocated in the row, the arrow reaching above it made
    // the row taller and moved each control after it up.
    let mut corner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    if !enabled {
        corner.disable();
    }
    let arrow = theme::circle_button(
        &mut corner,
        Icon::ChevronUp,
        MENU_ARROW,
        if palette.is_liquid_glass() {
            Color32::from_white_alpha(52)
        } else {
            palette.surface
        },
        if palette.is_liquid_glass() {
            Color32::from_white_alpha(78)
        } else {
            theme::blend(palette.surface, palette.text, 0.12)
        },
        if palette.is_liquid_glass() {
            Color32::WHITE
        } else {
            palette.text
        },
        &tip,
    );
    if palette.is_liquid_glass() {
        corner.painter().circle_stroke(
            arrow.rect.center(),
            MENU_ARROW / 2.0,
            egui::Stroke::new(1.0, Color32::from_white_alpha(96)),
        );
    }
    let menu = arrow.id.with("popup");
    // Demo/test: hold this menu open for a screenshot.
    #[cfg(any(test, feature = "demo"))]
    if app.open_call_device_menu == Some(kind) {
        egui::Popup::open_id(ui.ctx(), menu);
    }
    let mut actions = Vec::new();
    egui::Popup::menu(&arrow)
        .width(260.0)
        .frame(widgets::menu_frame(palette))
        .show(|ui| {
            // Over the names, on the side they start from.
            super::mirror::column(ui, |ui| {
                theme::text(ui, title.as_ref(), theme::medium(12.0), palette.secondary)
            });
            let check = |selected: bool| selected.then_some(Icon::Check);
            if widgets::menu_item(ui, palette, check(current.is_none()), &default_label) {
                actions.push(None);
            }
            for (id, name) in &devices {
                let selected = current.as_deref() == Some(id.as_str());
                if widgets::menu_item(ui, palette, check(selected), name) {
                    actions.push(Some(id.clone()));
                }
            }
        });
    app.call_device_menu_open |= egui::Popup::is_id_open(ui.ctx(), menu);
    for device in actions {
        app.actions.push(match kind {
            DeviceKind::Microphone => Action::SetCallMicrophone(device),
            DeviceKind::Speaker => Action::SetCallSpeaker(device),
            DeviceKind::Camera => Action::SetCallCameraDevice(device),
        });
    }
}

/// Who a call is with, as the surface names them: the chat (a group's own
/// name for a group call), and for a group call who rang and who is on it.
struct Who<'a> {
    peer: &'a str,
    picture: Option<&'a std::path::Path>,
    caller: Option<&'a str>,
    people: &'a [CallPerson],
    /// Ourselves, as our own tile on a group call shows us.
    me: Option<&'a CallPerson>,
}

/// What a ringing call says it is: a one-to-one call its kind, a group call
/// also who is calling, as WhatsApp's own prompt does. The desktop
/// notification says the same.
pub(crate) fn incoming_text(locale: Locale, call: &CallUpdate, caller: Option<&str>) -> String {
    match (call.group.is_some(), caller, call.video) {
        (false, _, false) => gettext(locale, "Incoming voice call").into_owned(),
        (false, _, true) => gettext(locale, "Incoming video call").into_owned(),
        (true, Some(name), false) => {
            gettext(locale, "Group voice call from {name}").replace("{name}", name)
        }
        (true, Some(name), true) => {
            gettext(locale, "Group video call from {name}").replace("{name}", name)
        }
        (true, None, false) => gettext(locale, "Incoming group voice call").into_owned(),
        (true, None, true) => gettext(locale, "Incoming group video call").into_owned(),
    }
}

/// A call that rings: who it is, and the two answers.
fn ringing(
    ui: &mut egui::Ui,
    app: &mut App,
    call: &CallUpdate,
    who: &Who<'_>,
    palette: &Palette,
    area: Rect,
) {
    let locale = app.locale;
    if let Some(proxy) = app.call_proxy_confirmation() {
        confirm_answer_without_proxy(ui, app, call.generation, proxy, palette, area);
        return;
    }
    let proxy_note = app
        .call_proxy_to_confirm()
        .map(|_| super::dialogs::proxy_skipped_by_calls(locale));
    // Everything above the answers stays above them: in a short window it
    // scrolls rather than running into Accept and Decline.
    let above = Rect::from_min_max(
        area.min,
        egui::pos2(area.right(), area.bottom() - CONTROL - 26.0 - CONTROL_GAP),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(above), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("ringing")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    // In a short window the picture and the space above it
                    // give way first, so the name and the note stay in view.
                    let note = proxy_note.as_ref().map_or(0.0, |note| {
                        let width = ui.available_width();
                        10.0 + ui.fonts_mut(|fonts| {
                            fonts
                                .layout(
                                    note.clone(),
                                    theme::regular(13.5),
                                    palette.secondary,
                                    width,
                                )
                                .size()
                                .y
                        })
                    });
                    let pictures = if who.people.iter().any(|person| person.joined) {
                        16.0 + FACE
                    } else {
                        0.0
                    };
                    // The name, the call line, and the gaps egui keeps between them.
                    let words = 120.0 + note + pictures;
                    let room = (above.height() - words).max(0.0);
                    let size = (area.height() * 0.24).clamp(96.0, 160.0).min(room);
                    ui.add_space((area.height() * 0.18).min(room - size));
                    // Too short even for a small picture: the words matter more.
                    if size >= 40.0 {
                        if palette.is_liquid_glass() {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
                            paint_avatar_halo(ui, palette, rect.center(), size, true);
                            widgets::paint_avatar(ui, palette, rect, who.peer, &call.chat, who.picture);
                        } else {
                            widgets::avatar(ui, palette, who.peer, &call.chat, size, who.picture);
                        }
                        ui.add_space(18.0);
                    }
                    theme::text(ui, who.peer, theme::bold(26.0), palette.text);
                    ui.add_space(8.0);
                    status_pill(ui, palette, call, incoming_text(locale, call, who.caller));
                    // Answering would go around the proxy, so the prompt
                    // says so first.
                    if let Some(note) = proxy_note {
                        ui.add_space(10.0);
                        theme::paragraph(ui, note, theme::regular(13.5), palette.secondary);
                    }
                    // Who is on the group call already, by their pictures.
                    let joined: Vec<&CallPerson> =
                        who.people.iter().filter(|person| person.joined).collect();
                    if !joined.is_empty() {
                        ui.add_space(16.0);
                        faces(ui, palette, &joined);
                    }
                });
            });
    });
    bottom_row(ui, area, CONTROL + 26.0, |ui| {
        let gap = 72.0;
        ui.spacing_mut().item_spacing.x = gap;
        let width = 2.0 * CONTROL + gap;
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
        let decline = gettext(locale, "Decline");
        if answer(
            ui,
            Icon::PhoneOff,
            palette.danger,
            Color32::WHITE,
            &decline,
            palette,
            true,
        )
        .clicked()
        {
            app.actions.push(Action::DeclineCall);
        }
        let accept = gettext(locale, "Accept");
        if answer(
            ui,
            Icon::Phone,
            palette.accent,
            palette.on_accent,
            &accept,
            palette,
            // Keep Accept disabled while the answer is pending.
            !app.call_being_answered(),
        )
        .clicked()
        {
            app.actions.push(Action::AnswerCall);
        }
    });
}

/// The warning comes before the explicit answer in the same scroll area.
fn confirm_answer_without_proxy(
    ui: &mut egui::Ui,
    app: &mut App,
    generation: u64,
    proxy: crate::proxy::CallProxyKey,
    palette: &Palette,
    area: Rect,
) {
    let locale = app.locale;
    let width = area.width().min(380.0);
    let content = Rect::from_center_size(area.center(), vec2(width, area.height()));
    ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
        egui::ScrollArea::vertical()
            .id_salt(("answer-without-proxy", generation))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                theme::paragraph(
                    ui,
                    gettext(locale, "Answer without the proxy?"),
                    theme::semibold(16.0),
                    palette.text,
                );
                ui.add_space(6.0);
                theme::paragraph(
                    ui,
                    super::dialogs::proxy_skipped_by_calls(locale),
                    theme::regular(13.5),
                    palette.text,
                );
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    let size = fastframe_ui::Size::Medium;
                    let decline = gettext(locale, "Decline");
                    if theme::pill_button_with_size(ui, palette, &decline, false, size).clicked() {
                        app.actions.push(Action::DeclineCall);
                    }
                    let answer = gettext(locale, "Answer anyway");
                    let enabled = !app.call_being_answered();
                    let response = ui
                        .add_enabled_ui(enabled, |ui| {
                            theme::pill_button_with_size(ui, palette, &answer, true, size)
                        })
                        .inner;
                    if response.clicked() {
                        app.actions
                            .push(Action::AnswerCallWithoutProxy(generation, proxy));
                    }
                });
            });
    });
}

/// How many faces the ringing prompt shows before it counts the rest.
const FACES: usize = 5;
/// The size of one of them.
const FACE: f32 = 36.0;

/// A row of the pictures of the people on a group call, overlapping as
/// WhatsApp draws them, and "+N" for those past the first few.
fn faces(ui: &mut egui::Ui, palette: &Palette, people: &[&CallPerson]) {
    let shown = people.len().min(FACES);
    let extra = people.len() - shown;
    let step = FACE * 0.72;
    let count = shown + usize::from(extra > 0);
    let width = FACE + step * (count.saturating_sub(1)) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(width, FACE), egui::Sense::hover());
    for (index, person) in people.iter().take(shown).enumerate() {
        let at = Rect::from_min_size(
            egui::pos2(rect.left() + step * index as f32, rect.top()),
            Vec2::splat(FACE),
        );
        // A ring of the window's colour keeps overlapping faces apart.
        ui.painter()
            .circle_filled(at.center(), FACE / 2.0 + 2.0, palette.window);
        widgets::paint_avatar(
            ui,
            palette,
            at,
            &person.name,
            &person.id,
            person.picture.as_deref(),
        );
    }
    if extra > 0 {
        let at = Rect::from_min_size(
            egui::pos2(rect.left() + step * shown as f32, rect.top()),
            Vec2::splat(FACE),
        );
        ui.painter()
            .circle_filled(at.center(), FACE / 2.0 + 2.0, palette.window);
        ui.painter()
            .circle_filled(at.center(), FACE / 2.0, palette.surface_active);
        ui.painter().bidi_text(
            at.center(),
            egui::Align2::CENTER_CENTER,
            format!("+{extra}"),
            theme::semibold(13.0),
            palette.text,
        );
    }
}

/// The most tiles a group call lays out; the rest are counted on the last.
const MAX_TILES: usize = 12;
/// The gap between tiles.
const TILE_GAP: f32 = 10.0;
/// The narrowest and the widest a tile may be. A tile fills its cell between
/// the two, and each picture covers its tile from its middle: a phone's
/// upright picture and a computer's wide one both fit, and the grid no longer
/// leaves most of the room empty around 4:3 tiles, as a three-person call did.
const TILE_ASPECT_MIN: f32 = 3.0 / 4.0;
const TILE_ASPECT_MAX: f32 = 16.0 / 9.0;

/// Lays out `count` tiles in `area`, as large as they fit: each fills its
/// cell within [`TILE_ASPECT_MIN`] and [`TILE_ASPECT_MAX`], the column count
/// that leaves the biggest tile wins, the grid sits in the middle, and a short
/// last row is centred under the others.
pub(crate) fn tile_grid(count: usize, area: Rect, gap: f32) -> Vec<Rect> {
    if count == 0 || area.width() <= 0.0 || area.height() <= 0.0 {
        return Vec::new();
    }
    let mut best: Option<(usize, Vec2)> = None;
    for columns in 1..=count {
        let rows = count.div_ceil(columns);
        let cell = vec2(
            (area.width() - gap * (columns - 1) as f32) / columns as f32,
            (area.height() - gap * (rows - 1) as f32) / rows as f32,
        );
        if cell.x <= 0.0 || cell.y <= 0.0 {
            continue;
        }
        let aspect = cell.x / cell.y;
        let tile = if aspect > TILE_ASPECT_MAX {
            vec2(cell.y * TILE_ASPECT_MAX, cell.y)
        } else if aspect < TILE_ASPECT_MIN {
            vec2(cell.x, cell.x / TILE_ASPECT_MIN)
        } else {
            cell
        };
        if best.is_none_or(|(_, size)| tile.x * tile.y > size.x * size.y) {
            best = Some((columns, tile));
        }
    }
    let Some((columns, tile)) = best else {
        return Vec::new();
    };
    let rows = count.div_ceil(columns);
    let height = rows as f32 * tile.y + gap * (rows - 1) as f32;
    let top = area.center().y - height / 2.0;
    (0..count)
        .map(|index| {
            let (row, column) = (index / columns, index % columns);
            let in_row = if row == rows - 1 {
                count - row * columns
            } else {
                columns
            };
            let width = in_row as f32 * tile.x + gap * (in_row - 1) as f32;
            let left = area.center().x - width / 2.0;
            Rect::from_min_size(
                egui::pos2(
                    left + column as f32 * (tile.x + gap),
                    top + row as f32 * (tile.y + gap),
                ),
                tile,
            )
        })
        .collect()
}

/// A group call that is up, coming up, or just over: the group's name and
/// the call's length on top, a tile for each person on it, and the controls.
fn group_live(
    ui: &mut egui::Ui,
    app: &mut App,
    call: &CallUpdate,
    who: &Who<'_>,
    palette: &Palette,
    area: Rect,
) {
    let locale = app.locale;
    // The group's name and how the call is going, over the tiles.
    // Inset past the corner buttons on either side.
    let header = Rect::from_min_size(area.min, vec2(area.width(), 58.0)).shrink2(vec2(56.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(header), |ui| {
        ui.vertical_centered(|ui| {
            theme::text(ui, who.peer, theme::bold(19.0), palette.text);
            ui.add_space(4.0);
            status_pill(ui, palette, call, status(locale, call));
        });
    });
    corner_buttons(ui, app, call, area, false);

    let dock_h = if palette.is_liquid_glass() {
        CONTROL + 16.0
    } else {
        CONTROL
    };
    let controls_row = bottom_row(ui, area, dock_h, |ui| controls(ui, app, call, palette));
    let mut bottom = controls_row.top() - 20.0;
    // What moved under the call, between the tiles and the controls.
    let notes_height = notes_height(call);
    if notes_height > 0.0 {
        let room = Rect::from_min_max(
            egui::pos2(area.left(), bottom - notes_height),
            egui::pos2(area.right(), bottom),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
            ui.vertical_centered(|ui| notes(ui, locale, call, palette));
        });
        bottom -= notes_height + 8.0;
    }

    // Those in the call first, then our own camera while it runs, then those
    // only asked to it; past the most a grid holds, the last tile counts the
    // rest.
    let camera = (call.video && call.camera_on)
        .then(|| app.call_local_frame.clone())
        .flatten();
    let mut tiles: Vec<Tile<'_>> = who
        .people
        .iter()
        .filter(|person| person.joined)
        .map(Tile::Person)
        .collect();
    // Our own tile, in a voice call as in a video one: our camera while it
    // runs, else our photo.
    match (camera, who.me) {
        (Some(image), _) => tiles.push(Tile::Me(image)),
        (None, Some(me)) => tiles.push(Tile::MyPhoto(me)),
        (None, None) => {}
    }
    tiles.extend(
        who.people
            .iter()
            .filter(|person| !person.joined)
            .map(Tile::Person),
    );
    if tiles.len() > MAX_TILES {
        let rest = tiles.len() - (MAX_TILES - 1);
        tiles.truncate(MAX_TILES - 1);
        tiles.push(Tile::More(rest));
    }
    let grid = Rect::from_min_max(
        egui::pos2(area.left(), header.bottom() + 12.0),
        egui::pos2(area.right(), bottom.max(header.bottom() + 60.0)),
    );
    let rects = tile_grid(tiles.len(), grid, TILE_GAP);
    let you = gettext(locale, "You").into_owned();
    for (tile, rect) in tiles.into_iter().zip(rects) {
        match tile {
            // A member whose camera is on fills their tile with it; anyone
            // else keeps their photo, so nobody leaves the grid by turning it
            // off.
            Tile::Person(person) => match person
                .video
                .then(|| app.call_member_frames.get(&person.id).cloned())
                .flatten()
            {
                Some(image) => {
                    let mut kept = app.call_member_textures.remove(&person.id);
                    let texture = call_texture(ui, &mut kept, "niwami-call-member", &image);
                    if let Some(kept) = kept {
                        app.call_member_textures.insert(person.id.clone(), kept);
                    }
                    let uv = cover_uv(image_size(&image), rect.size());
                    video_tile_styled(
                        ui,
                        &person.name,
                        texture,
                        uv,
                        rect,
                        palette.is_liquid_glass(),
                    );
                }
                None => person_tile(ui, locale, palette, person, rect),
            },
            // Our own camera takes a tile of its own beside the others rather
            // than floating over one of them.
            Tile::Me(image) => {
                let texture =
                    call_texture(ui, &mut app.call_local_texture, "niwami-call-local", &image);
                let uv = mirrored(cover_uv(image_size(&image), rect.size()));
                video_tile_styled(ui, &you, texture, uv, rect, palette.is_liquid_glass());
                if call.muted {
                    muted_badge(ui, palette, rect);
                }
            }
            Tile::MyPhoto(me) => {
                person_tile(ui, locale, palette, me, rect);
                if call.muted {
                    muted_badge(ui, palette, rect);
                }
            }
            Tile::More(rest) => {
                let corners = CornerRadius::same(if palette.is_liquid_glass() { 18 } else { 14 });
                ui.painter()
                    .rect_filled(rect, corners, tile_fill(palette));
                if palette.is_liquid_glass() {
                    ui.painter().rect_stroke(
                        rect,
                        corners,
                        egui::Stroke::new(1.0, Color32::from_white_alpha(52)),
                        egui::StrokeKind::Inside,
                    );
                }
                ui.painter().bidi_text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("+{rest}"),
                    theme::bold(24.0),
                    palette.secondary,
                );
            }
        }
    }
}

/// One tile of a group call's grid.
enum Tile<'a> {
    Person(&'a CallPerson),
    /// Our own camera's picture.
    Me(std::sync::Arc<egui::ColorImage>),
    /// Ourselves while our camera is off, or on a voice call.
    MyPhoto(&'a CallPerson),
    /// How many more are on the call than the grid holds.
    More(usize),
}

/// The sign a muted microphone wears in the corner of our own tile: only
/// ours, since the library says nothing of anyone else's.
fn muted_badge(ui: &egui::Ui, palette: &Palette, tile: Rect) {
    let size = 30.0;
    let at = Rect::from_min_size(
        egui::pos2(tile.right() - size - 10.0, tile.top() + 10.0),
        Vec2::splat(size),
    );
    ui.painter()
        .circle_filled(at.center(), size / 2.0, palette.danger);
    theme::paint_icon(ui, Icon::MicOff, at, 16.0, Color32::WHITE);
}

/// A call link's picture: a link on a plain disc, where a chat would have
/// its photo.
pub(crate) fn paint_link_avatar(ui: &egui::Ui, palette: &Palette, rect: Rect) {
    ui.painter()
        .circle_filled(rect.center(), rect.width() / 2.0, palette.surface_active);
    theme::paint_icon(ui, Icon::Link, rect, rect.width() * 0.45, palette.text);
}

/// A tile's ground: frosted translucent glass on Liquid Glass, or a shade
/// off the window elsewhere.
fn tile_fill(palette: &Palette) -> Color32 {
    if palette.is_liquid_glass() {
        Color32::from_white_alpha(20)
    } else {
        theme::blend(
            palette.window,
            palette.text,
            if palette.dark { 0.08 } else { 0.06 },
        )
    }
}

/// The room the notes under a call take, so a group call's tiles leave it.
fn notes_height(call: &CallUpdate) -> f32 {
    let lines = call.lost_devices.len() + usize::from(call.peer_audio.is_some());
    lines as f32 * 22.0
}

/// A member's tile while their camera is on: the part of the picture `uv`
/// names fills it, cropped to its shape as WhatsApp's grid does, with their
/// name on a plate in the corner.
fn video_tile(ui: &mut egui::Ui, name: &str, texture: egui::TextureId, uv: Rect, rect: Rect) {
    video_tile_styled(ui, name, texture, uv, rect, false);
}

fn video_tile_styled(
    ui: &mut egui::Ui,
    name: &str,
    texture: egui::TextureId,
    uv: Rect,
    rect: Rect,
    liquid: bool,
) {
    let corners = CornerRadius::same(if liquid { 18 } else { 14 });
    egui::Image::new((texture, rect.size()))
        .uv(uv)
        .corner_radius(corners)
        .paint_at(ui, rect);
    if liquid {
        ui.painter().rect_stroke(
            rect,
            corners,
            egui::Stroke::new(1.0, Color32::from_white_alpha(52)),
            egui::StrokeKind::Inside,
        );
    }
    // Cut to the plate's width by its end, so a long name keeps its start.
    let width = rect.width() - 36.0;
    let label = super::widgets::line(
        ui,
        name,
        theme::semibold(13.0),
        Color32::WHITE,
        width.max(0.0),
        1,
    );
    // A tile too narrow for even the ellipsis shows no plate, rather than
    // one that runs off its edge.
    if label.size().x > width + 0.5 {
        return;
    }
    let plate = Rect::from_min_size(
        egui::pos2(
            rect.left() + 10.0,
            rect.bottom() - 10.0 - label.size().y - 8.0,
        ),
        label.size() + vec2(16.0, 8.0),
    );
    let plate_corners = CornerRadius::same(if liquid { 10 } else { 8 });
    ui.painter().rect_filled(
        plate,
        plate_corners,
        if liquid {
            Color32::from_black_alpha(126)
        } else {
            VIDEO_SCRIM
        },
    );
    if liquid {
        ui.painter().rect_stroke(
            plate,
            plate_corners,
            egui::Stroke::new(1.0, Color32::from_white_alpha(48)),
            egui::StrokeKind::Inside,
        );
    }
    label.paint(
        ui,
        egui::pos2(plate.left() + 8.0, plate.top() + 4.0),
        Color32::WHITE,
    );
}

/// The texture coordinates of a picture shown whole.
const WHOLE_PICTURE: Rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

/// `uv` with its left and right swapped: our own camera shows us as a mirror
/// does, so moving to one side moves the picture to that side. Only what we
/// see turns; the video sent to the others is never mirrored.
fn mirrored(uv: Rect) -> Rect {
    Rect::from_min_max(
        egui::pos2(uv.right(), uv.top()),
        egui::pos2(uv.left(), uv.bottom()),
    )
}

/// The part of a picture of `image` size that covers a tile of `tile` size:
/// the middle of it, cut down on whichever side is too long.
fn cover_uv(image: Vec2, tile: Vec2) -> Rect {
    if image.x <= 0.0 || image.y <= 0.0 || tile.x <= 0.0 || tile.y <= 0.0 {
        return WHOLE_PICTURE;
    }
    let (picture, frame) = (image.x / image.y, tile.x / tile.y);
    if picture > frame {
        let keep = frame / picture;
        Rect::from_min_max(
            egui::pos2((1.0 - keep) / 2.0, 0.0),
            egui::pos2((1.0 + keep) / 2.0, 1.0),
        )
    } else {
        let keep = picture / frame;
        Rect::from_min_max(
            egui::pos2(0.0, (1.0 - keep) / 2.0),
            egui::pos2(1.0, (1.0 + keep) / 2.0),
        )
    }
}

/// One person's tile on a group call: their picture and name, dimmed while
/// they are only asked to the call rather than in it.
fn person_tile(
    ui: &mut egui::Ui,
    locale: Locale,
    palette: &Palette,
    person: &CallPerson,
    rect: Rect,
) {
    let liquid = palette.is_liquid_glass();
    let corners = CornerRadius::same(if liquid { 18 } else { 14 });
    ui.painter()
        .rect_filled(rect, corners, tile_fill(palette));
    if liquid {
        ui.painter().rect_stroke(
            rect,
            corners,
            egui::Stroke::new(1.0, Color32::from_white_alpha(52)),
            egui::StrokeKind::Inside,
        );
    }
    let label_height = if person.joined { 22.0 } else { 40.0 };
    let size = (rect.height() - label_height - 24.0)
        .min(rect.width() * 0.5)
        .clamp(28.0, 120.0);
    let block = size + 8.0 + label_height;
    let top = rect.center().y - block / 2.0;
    let face = Rect::from_center_size(
        egui::pos2(rect.center().x, top + size / 2.0),
        Vec2::splat(size),
    );
    widgets::paint_avatar(
        ui,
        palette,
        face,
        &person.name,
        &person.id,
        person.picture.as_deref(),
    );
    if !person.joined {
        // Asked, not in yet: the face waits behind a veil.
        ui.painter().circle_filled(
            face.center(),
            size / 2.0,
            tile_fill(palette).gamma_multiply(0.55),
        );
    }
    let label = Rect::from_min_size(
        egui::pos2(rect.left() + 10.0, face.bottom() + 8.0),
        vec2(rect.width() - 20.0, label_height),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(label), |ui| {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let color = if person.joined {
                palette.text
            } else {
                palette.secondary
            };
            theme::text(ui, &person.name, theme::semibold(14.0), color);
            if !person.joined {
                theme::text(
                    ui,
                    gettext(locale, "Invited"),
                    theme::medium(12.0),
                    palette.dim,
                );
            }
        });
    });
}

/// One of a ringing call's two answers, its word under it.
fn answer(
    ui: &mut egui::Ui,
    icon: Icon,
    fill: Color32,
    tint: Color32,
    label: &str,
    palette: &Palette,
    enabled: bool,
) -> egui::Response {
    let liquid = palette.is_liquid_glass();
    let rim = theme::blend(fill, Color32::WHITE, 0.48).gamma_multiply(0.85);
    ui.allocate_ui_with_layout(
        vec2(CONTROL, CONTROL + 26.0),
        Layout::top_down(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let response = control_glass(
                ui,
                palette,
                icon,
                if liquid {
                    fill.gamma_multiply(0.90)
                } else {
                    fill
                },
                rim,
                tint,
                label,
                enabled,
            );
            theme::text(ui, label, theme::medium(13.0), palette.secondary);
            response
        },
    )
    .inner
}

/// A picture's size as a vector.
fn image_size(image: &egui::ColorImage) -> Vec2 {
    vec2(image.width() as f32, image.height() as f32)
}

/// The largest rect with `size`'s shape that fits inside `area`, centred.
pub(crate) fn fit_inside(area: Rect, size: Vec2) -> Rect {
    if size.x <= 0.0 || size.y <= 0.0 {
        return area;
    }
    let scale = (area.width() / size.x).min(area.height() / size.y);
    Rect::from_center_size(area.center(), size * scale)
}

/// Draws `image` through the kept texture, uploaded only when a new frame
/// arrived and then in place: the surface also repaints for its timer, and a
/// texture per repaint would churn GPU memory.
pub(crate) fn call_texture(
    ui: &egui::Ui,
    kept: &mut Option<crate::app::CallTexture>,
    name: &str,
    image: &std::sync::Arc<egui::ColorImage>,
) -> egui::TextureId {
    match kept {
        Some(kept) if std::sync::Arc::ptr_eq(&kept.frame, image) => kept.texture.id(),
        Some(kept) => {
            kept.texture
                .set(std::sync::Arc::clone(image), TextureOptions::LINEAR);
            kept.frame = std::sync::Arc::clone(image);
            kept.texture.id()
        }
        None => {
            let texture =
                ui.ctx()
                    .load_texture(name, std::sync::Arc::clone(image), TextureOptions::LINEAR);
            let id = texture.id();
            *kept = Some(crate::app::CallTexture {
                texture,
                frame: std::sync::Arc::clone(image),
            });
            id
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_room_without_overlapping() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(1200.0, 600.0));
        for count in 1..=MAX_TILES {
            let tiles = tile_grid(count, area, TILE_GAP);
            assert_eq!(tiles.len(), count);
            for (index, tile) in tiles.iter().enumerate() {
                assert!(
                    area.expand(0.5).contains_rect(*tile),
                    "{count} tiles: {tile:?} leaves the room"
                );
                let aspect = tile.width() / tile.height();
                assert!((TILE_ASPECT_MIN - 0.01..=TILE_ASPECT_MAX + 0.01).contains(&aspect));
                for other in &tiles[index + 1..] {
                    assert!(
                        !tile.shrink(0.5).intersects(other.shrink(0.5)),
                        "{count} tiles overlap"
                    );
                }
            }
        }
        // Two people on a wide window sit side by side, as large as fits.
        let two = tile_grid(2, area, TILE_GAP);
        assert!((two[0].center().y - two[1].center().y).abs() < 0.5);
        // Five are three over two, the short row centred.
        let five = tile_grid(5, area, TILE_GAP);
        let middle = (five[3].left() + five[4].right()) / 2.0;
        assert!((middle - area.center().x).abs() < 0.5);
        assert!(tile_grid(0, area, TILE_GAP).is_empty());
    }

    /// Three people in a call screen beside the chat list: the tiles take the
    /// room's height instead of shrinking to 4:3 strips across its middle.
    #[test]
    fn three_tiles_use_most_of_the_room() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(800.0, 700.0));
        let tiles = tile_grid(3, area, TILE_GAP);
        let used: f32 = tiles.iter().map(|tile| tile.area()).sum();
        assert!(used > area.area() * 0.7, "{used} of {}", area.area());
    }

    #[test]
    fn a_members_picture_covers_their_tile_from_its_middle() {
        // A wide picture in a 4:3 tile loses its sides.
        let wide = cover_uv(vec2(1600.0, 900.0), vec2(400.0, 300.0));
        assert!((wide.top() - 0.0).abs() < 1e-6 && (wide.bottom() - 1.0).abs() < 1e-6);
        assert!((wide.center().x - 0.5).abs() < 1e-6);
        assert!((wide.width() - (4.0 / 3.0) / (16.0 / 9.0)).abs() < 1e-4);
        // A portrait one loses its top and bottom.
        let tall = cover_uv(vec2(720.0, 1280.0), vec2(400.0, 300.0));
        assert!((tall.width() - 1.0).abs() < 1e-6);
        assert!((tall.center().y - 0.5).abs() < 1e-6);
        assert!(tall.height() < 1.0);
    }

    /// A name plate stays on its tile: a tile too narrow for even the
    /// ellipsis of an Arabic name shows none, and a wide one shows it.
    #[test]
    fn a_name_plate_never_leaves_its_tile() {
        for (width, plate) in [(30.0, false), (300.0, true)] {
            let ctx = egui::Context::default();
            let tile = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(width, 200.0));
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                video_tile(
                    ui,
                    "سارة عبد الله",
                    egui::TextureId::default(),
                    WHOLE_PICTURE,
                    tile,
                );
            });
            output.textures_delta.clear();
            let shapes: Vec<_> = output
                .shapes
                .iter()
                .map(|clipped| clipped.shape.visual_bounding_rect())
                .filter(|bounds| bounds.is_positive())
                .collect();
            assert_eq!(shapes.len() > 1, plate, "{width}: {shapes:?}");
            for bounds in shapes {
                assert!(
                    tile.expand(0.5).contains_rect(bounds),
                    "{width}: {bounds:?}"
                );
            }
        }
    }
}
