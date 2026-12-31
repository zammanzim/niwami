//! Interactive Spotify-Wrapped-style local chat recap card deck.
//!
//! All statistics come directly from `archive.db` via `Command::LoadChatWrapped`
//! and render with the app's Liquid Glass plate styling.

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Key, Layout, Margin, Modifiers, Rect, Sense,
    Stroke, pos2, vec2,
};
use jiff::civil::Date;

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, ChatKind, ChatWrapped, WrappedDay};
use crate::theme::{self, Icon};

const SLIDE_COUNT: usize = 6;
const CARD_W: f32 = 420.0;
const CARD_H: f32 = 590.0;
const CARD_RADIUS: u8 = 28;
const MAX_YEAR_PILLS: usize = 5;

pub(super) fn handle_keys(app: &mut App, ctx: &egui::Context) {
    let Some(slide) = app.chat_wrapped.as_ref().map(|v| v.slide) else {
        return;
    };
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            app.actions.push(Action::CloseChatWrapped);
        } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
            app.actions
                .push(Action::SetChatWrappedSlide(slide.saturating_sub(1)));
        } else if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
            app.actions
                .push(Action::SetChatWrappedSlide((slide + 1).min(SLIDE_COUNT - 1)));
        }
    });
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    if !app.is_linked() || app.app_lock.is_locked() {
        app.chat_wrapped = None;
        return;
    }
    let Some(state) = app.chat_wrapped.clone() else {
        return;
    };

    let avatar_path = app.avatar(&state.chat);
    let palette = app.chat_palette(&state.chat);
    let locale = app.locale;
    let liquid = palette.is_liquid_glass();
    let window = ctx.content_rect();
    let card_w = CARD_W.min((window.width() - 32.0).max(300.0));
    let card_h = CARD_H.min((window.height() - 32.0).max(430.0));

    let chat_title = app.chat_title_of(&state.chat);
    let chat_kind = app
        .chat(&state.chat)
        .map(|chat| chat.kind)
        .unwrap_or(ChatKind::Direct);
    let sender_labels: Vec<(String, bool, u32)> = state
        .loaded
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .map(|w| {
            w.top_senders
                .iter()
                .map(|s| {
                    let display = if s.from_me {
                        gettext(locale, "You").into_owned()
                    } else {
                        app.display_name_or(&s.sender, s.name.as_deref())
                    };
                    (display, s.from_me, s.count)
                })
                .collect()
        })
        .unwrap_or_default();

    let card_pos = pos2(
        window.center().x - card_w / 2.0,
        window.center().y - card_h / 2.0,
    );
    let expected_card_rect = Rect::from_min_size(card_pos, vec2(card_w, card_h));

    // Dimmed backdrop covering the window; clicking outside closes the recap.
    let backdrop = egui::Area::new(egui::Id::unique("chat-wrapped-backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(window.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(window.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(152));
            if resp.clicked()
                && resp
                    .interact_pointer_pos()
                    .is_some_and(|pos| !expected_card_rect.contains(pos))
            {
                app.actions.push(Action::CloseChatWrapped);
            }
        });
    let _ = backdrop;

    let area = egui::Area::new(egui::Id::unique("chat-wrapped-card"))
        .order(egui::Order::Foreground)
        .fixed_pos(card_pos)
        .constrain(true)
        .show(ctx, |ui| {
            super::menu_fx::note(ui);
            let corners = CornerRadius::same(CARD_RADIUS);
            let border = if liquid {
                Color32::from_white_alpha(48)
            } else {
                palette.outline
            };
            let card_bg = if liquid {
                Color32::TRANSPARENT
            } else {
                palette.overlay
            };
            let plate = liquid.then(|| super::glass::Plate::begin(ui, super::glass::Surface::Welcome));
            let frame_resp = Frame::new()
                .fill(card_bg)
                .stroke(if liquid {
                    Stroke::NONE
                } else {
                    Stroke::new(1.0, border)
                })
                .corner_radius(corners)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(card_w - 36.0);
                    ui.set_height(card_h - 36.0);

                    // Subtle accent glow band along the top of the card.
                    let inner_rect = ui.max_rect();
                    let top_band = Rect::from_min_size(
                        inner_rect.min - vec2(18.0, 18.0),
                        vec2(card_w, 160.0),
                    );
                    ui.painter().rect_filled(
                        top_band,
                        CornerRadius {
                            nw: CARD_RADIUS,
                            ne: CARD_RADIUS,
                            sw: 0,
                            se: 0,
                        },
                        palette.accent.gamma_multiply(if liquid { 0.16 } else { 0.12 }),
                    );

                    // Progress bar segments.
                    paint_progress_segments(
                        ui,
                        state.slide,
                        palette.accent,
                        if liquid {
                            Color32::from_white_alpha(38)
                        } else {
                            palette.surface_active
                        },
                        &mut app.actions,
                    );
                    ui.add_space(12.0);

                    // Header row: WRAPPED badge, year filter pills, and Close button.
                    ui.horizontal(|ui| {
                        Frame::new()
                            .fill(palette.accent.gamma_multiply(0.22))
                            .stroke(Stroke::new(1.0, palette.accent.gamma_multiply(0.45)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                theme::icon(ui, Icon::StarFill, 11.0, palette.accent);
                                ui.add_space(3.0);
                                theme::text(
                                    ui,
                                    "WRAPPED",
                                    theme::bold(10.0),
                                    palette.accent,
                                );
                            });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::icon_button(
                                ui,
                                Icon::X,
                                15.0,
                                palette.secondary,
                                palette.text,
                                gettext(locale, "Close").as_ref(),
                            )
                            .clicked()
                            {
                                app.actions.push(Action::CloseChatWrapped);
                            }
                        });
                    });

                    // Year filter selector strip.
                    if let Some(Ok(ref wrapped)) = state.loaded
                        && !wrapped.available_years.is_empty()
                    {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            if pill_chip(
                                ui,
                                gettext(locale, "All time").as_ref(),
                                state.year.is_none(),
                                &palette,
                            )
                            .clicked()
                            {
                                app.actions.push(Action::SetChatWrappedYear(None));
                            }
                            for &y in wrapped.available_years.iter().take(MAX_YEAR_PILLS) {
                                let label = y.to_string();
                                if pill_chip(ui, &label, state.year == Some(y), &palette).clicked()
                                {
                                    app.actions.push(Action::SetChatWrappedYear(Some(y)));
                                }
                            }
                        });
                    }

                    ui.add_space(12.0);

                    // Main slide body filling space between header and bottom nav.
                    let body_h = (ui.available_height() - 52.0).max(120.0);
                    let has_data = matches!(
                        &state.loaded,
                        Some(Ok(w)) if w.total_messages > 0 || w.media_calls > 0
                    );
                    ui.allocate_ui(vec2(ui.available_width(), body_h), |ui| {
                        match &state.loaded {
                            None => {
                                ui.vertical_centered(|ui| {
                                    ui.add_space((body_h * 0.34).max(20.0));
                                    theme::spinner(ui, 26.0, palette.accent);
                                    ui.add_space(10.0);
                                    theme::text(
                                        ui,
                                        gettext(locale, "Building your chat recap…").as_ref(),
                                        theme::medium(13.0),
                                        palette.secondary,
                                    );
                                });
                            }
                            Some(Err(err)) => {
                                ui.vertical_centered(|ui| {
                                    ui.add_space((body_h * 0.3).max(20.0));
                                    theme::icon(ui, Icon::CircleAlert, 28.0, palette.danger);
                                    ui.add_space(8.0);
                                    theme::text(
                                        ui,
                                        gettext(locale, "Could not load Chat Wrapped").as_ref(),
                                        theme::semibold(14.0),
                                        palette.text,
                                    );
                                    ui.add_space(4.0);
                                    theme::text(
                                        ui,
                                        err,
                                        theme::regular(12.0),
                                        palette.secondary,
                                    );
                                });
                            }
                            Some(Ok(wrapped)) if !has_data => {
                                ui.vertical_centered(|ui| {
                                    ui.add_space((body_h * 0.3).max(20.0));
                                    theme::icon(ui, Icon::MessageCircle, 30.0, palette.dim);
                                    ui.add_space(10.0);
                                    theme::text(
                                        ui,
                                        gettext(locale, "No messages in this period yet.").as_ref(),
                                        theme::medium(13.5),
                                        palette.secondary,
                                    );
                                });
                            }
                            Some(Ok(wrapped)) => {
                                egui::ScrollArea::vertical()
                                    .id_salt(("chat-wrapped-slide", state.slide, state.year))
                                    .max_height(body_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| match state.slide.min(SLIDE_COUNT - 1) {
                                        0 => slide_cover(
                                            ui,
                                            &palette,
                                            locale,
                                            &state.chat,
                                            &chat_title,
                                            avatar_path.as_deref(),
                                            wrapped,
                                        ),
                                        1 => slide_balance(
                                            ui,
                                            &palette,
                                            locale,
                                            chat_kind,
                                            wrapped,
                                            &sender_labels,
                                        ),
                                        2 => slide_streaks(ui, &palette, locale, wrapped),
                                        3 => slide_rhythm(ui, &palette, locale, wrapped),
                                        4 => slide_media_and_emojis(ui, &palette, locale, wrapped),
                                        _ => slide_summary(
                                            ui,
                                            &palette,
                                            locale,
                                            &chat_title,
                                            wrapped,
                                            &mut app.actions,
                                        ),
                                    });
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // Bottom Prev / Counter / Next controls.
                    let can_prev = state.slide > 0;
                    let can_next = state.slide + 1 < SLIDE_COUNT;
                    let is_last = !can_next;
                    let row_w = ui.available_width();
                    let mid_w = (row_w - 88.0 * 2.0).max(28.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if nav_button(
                            ui,
                            Some(Icon::ChevronLeft),
                            gettext(locale, "Prev").as_ref(),
                            false,
                            can_prev,
                            &palette,
                        )
                        .clicked()
                        {
                            app.actions
                                .push(Action::SetChatWrappedSlide(state.slide.saturating_sub(1)));
                        }

                        let (mid_rect, _) = ui.allocate_exact_size(vec2(mid_w, 34.0), Sense::hover());
                        let counter = format!("{} / {SLIDE_COUNT}", state.slide + 1);
                        ui.painter().text(
                            mid_rect.center(),
                            Align2::CENTER_CENTER,
                            counter,
                            theme::medium(12.0),
                            palette.secondary,
                        );

                        if nav_button(
                            ui,
                            if is_last { None } else { Some(Icon::ChevronRight) },
                            (if is_last {
                                gettext(locale, "Done")
                            } else {
                                gettext(locale, "Next")
                            })
                            .as_ref(),
                            true,
                            true,
                            &palette,
                        )
                        .clicked()
                        {
                            if is_last {
                                app.actions.push(Action::CloseChatWrapped);
                            } else {
                                app.actions
                                    .push(Action::SetChatWrappedSlide(state.slide + 1));
                            }
                        }
                    });
                });

            if let Some(plate) = plate {
                plate.finish(ui, &palette, frame_resp.response.rect);
            }
        });
    let _ = area;
}

fn paint_progress_segments(
    ui: &mut egui::Ui,
    current: usize,
    active: Color32,
    track: Color32,
    actions: &mut Vec<Action>,
) {
    let gap = 5.0;
    let total_w = ui.available_width();
    let seg_w = ((total_w - gap * (SLIDE_COUNT as f32 - 1.0)) / SLIDE_COUNT as f32).max(8.0);
    let (row_rect, _) = ui.allocate_exact_size(vec2(total_w, 8.0), Sense::hover());
    for i in 0..SLIDE_COUNT {
        let x = row_rect.left() + i as f32 * (seg_w + gap);
        let hit_rect = Rect::from_min_size(pos2(x, row_rect.top()), vec2(seg_w, 8.0));
        let resp = ui
            .interact(
                hit_rect,
                ui.scope_id().with(("wrapped-seg", i)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let bar_rect = Rect::from_center_size(hit_rect.center(), vec2(seg_w, 3.5));
        let color = if i <= current {
            active
        } else if resp.hovered() {
            active.gamma_multiply(0.45)
        } else {
            track
        };
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(2), color);
        if resp.clicked() {
            actions.push(Action::SetChatWrappedSlide(i));
        }
    }
}

fn slide_cover(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    locale: crate::i18n::Locale,
    chat_id: &str,
    chat_title: &str,
    avatar: Option<&std::path::Path>,
    wrapped: &ChatWrapped,
) {
    let period = period_label(locale, wrapped.year);
    let (vibe_icon, vibe_label) = chat_vibe(locale, wrapped);

    ui.vertical_centered(|ui| {
        ui.add_space(18.0);
        // Avatar framed with a double accent ring.
        let (ring_rect, _) = ui.allocate_exact_size(vec2(92.0, 92.0), Sense::hover());
        ui.painter().circle_stroke(
            ring_rect.center(),
            45.0,
            Stroke::new(2.0, palette.accent.gamma_multiply(0.65)),
        );
        ui.painter()
            .circle_filled(ring_rect.center(), 42.0, palette.accent.gamma_multiply(0.14));
        let av_rect = Rect::from_center_size(ring_rect.center(), vec2(78.0, 78.0));
        super::widgets::paint_avatar(ui, palette, av_rect, chat_title, chat_id, avatar);

        ui.add_space(14.0);
        theme::text(ui, chat_title, theme::bold(19.0), palette.text);
        ui.add_space(3.0);
        theme::text(
            ui,
            &format!("{} · {period}", gettext(locale, "Chat Wrapped")),
            theme::medium(12.5),
            palette.secondary,
        );

        ui.add_space(28.0);
        theme::text(
            ui,
            &format_number(wrapped.total_messages),
            theme::bold(46.0),
            palette.text,
        );
        ui.add_space(2.0);
        theme::text(
            ui,
            gettext(locale, "messages exchanged").as_ref(),
            theme::medium(13.5),
            palette.secondary,
        );

        ui.add_space(22.0);
        centered_stat_pill(ui, palette, vibe_icon, &vibe_label, true);

        if let Some(first_ts) = wrapped.first_ts
            && let Some(date) = local_date(first_ts)
        {
            ui.add_space(10.0);
            let since = gettext(locale, "Since {date}")
                .replace("{date}", &crate::util::month_heading(locale, date));
            theme::text(ui, &since, theme::regular(11.5), palette.dim);
        }
    });
}

fn slide_balance(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    locale: crate::i18n::Locale,
    kind: ChatKind,
    wrapped: &ChatWrapped,
    senders: &[(String, bool, u32)],
) {
    let is_group = kind == ChatKind::Group || senders.len() > 2;
    let total = wrapped.total_messages.max(1) as f32;
    let my_pct = ((wrapped.sent_by_me as f32 / total) * 100.0).round() as u32;
    let other_pct = 100u32.saturating_sub(my_pct);

    ui.vertical(|ui| {
        ui.add_space(6.0);
        theme::text(
            ui,
            (if is_group {
                gettext(locale, "Top Voices")
            } else {
                gettext(locale, "Who Talks More?")
            })
            .as_ref(),
            theme::bold(20.0),
            palette.text,
        );
        ui.add_space(4.0);
        let subtitle = if is_group {
            gettext(locale, "Most active senders in this chat")
        } else if my_pct >= 60 {
            gettext(locale, "You definitely carried this conversation.")
        } else if other_pct >= 60 {
            gettext(locale, "They kept the chat alive!")
        } else {
            gettext(locale, "A nicely balanced back-and-forth.")
        };
        theme::text(ui, subtitle.as_ref(), theme::regular(12.5), palette.secondary);

        ui.add_space(18.0);
        if is_group {
            glass_card(ui, palette, Margin::same(14), |ui| {
                let top_count = senders.first().map(|s| s.2).unwrap_or(1).max(1) as f32;
                for (rank, (label, from_me, count)) in senders.iter().enumerate() {
                    let frac = (*count as f32 / top_count).clamp(0.06, 1.0);
                    let pct = ((*count as f32 / total) * 100.0).round() as u32;
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            &format!("#{}", rank + 1),
                            theme::bold(12.0),
                            if rank == 0 {
                                palette.accent
                            } else {
                                palette.secondary
                            },
                        );
                        ui.add_space(4.0);
                        theme::text(ui, label, theme::semibold(13.0), palette.text);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            theme::text(
                                ui,
                                &format!("{} ({pct}%)", format_number(*count)),
                                theme::medium(11.5),
                                palette.secondary,
                            );
                        });
                    });
                    ui.add_space(4.0);
                    progress_bar(
                        ui,
                        frac,
                        if *from_me || rank == 0 {
                            palette.accent
                        } else {
                            palette.accent.gamma_multiply(0.55)
                        },
                        palette,
                    );
                    if rank + 1 < senders.len() {
                        ui.add_space(10.0);
                    }
                }
            });
        } else {
            glass_card(ui, palette, Margin::same(16), |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        theme::text(ui, gettext(locale, "You").as_ref(), theme::medium(12.0), palette.secondary);
                        theme::text(ui, &format!("{my_pct}%"), theme::bold(32.0), palette.accent);
                        theme::text(
                            ui,
                            &format!("{} msgs", format_number(wrapped.sent_by_me)),
                            theme::regular(11.5),
                            palette.dim,
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                        ui.with_layout(Layout::top_down(Align::Max), |ui| {
                            theme::text(ui, gettext(locale, "Them").as_ref(), theme::medium(12.0), palette.secondary);
                            theme::text(ui, &format!("{other_pct}%"), theme::bold(32.0), palette.text);
                            theme::text(
                                ui,
                                &format!("{} msgs", format_number(wrapped.received)),
                                theme::regular(11.5),
                                palette.dim,
                            );
                        });
                    });
                });
                ui.add_space(14.0);
                split_bar(ui, my_pct as f32 / 100.0, palette);
            });
        }

        ui.add_space(12.0);
        let avg_words = if wrapped.total_messages > 0 {
            format!("{:.1}", wrapped.total_words as f32 / total)
        } else {
            "0".into()
        };
        two_metric_row(
            ui,
            palette,
            gettext(locale, "Total words").as_ref(),
            &format_number(wrapped.total_words),
            gettext(locale, "Avg words / msg").as_ref(),
            &avg_words,
        );
    });
}

fn slide_streaks(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    locale: crate::i18n::Locale,
    wrapped: &ChatWrapped,
) {
    let streak_range = match (wrapped.streak_start, wrapped.streak_end) {
        (Some(start), Some(end)) => {
            let s = format_ymd(locale, start);
            let e = format_ymd(locale, end);
            if start == end { s } else { format!("{s} – {e}") }
        }
        _ => String::new(),
    };
    let avg_per_day = if wrapped.active_days > 0 {
        format!(
            "{:.1}",
            wrapped.total_messages as f32 / wrapped.active_days as f32
        )
    } else {
        "0".into()
    };

    ui.vertical(|ui| {
        ui.add_space(6.0);
        theme::text(
            ui,
            gettext(locale, "Streaks & Peaks").as_ref(),
            theme::bold(20.0),
            palette.text,
        );
        ui.add_space(4.0);
        theme::text(
            ui,
            gettext(locale, "Your most unstoppable run together").as_ref(),
            theme::regular(12.5),
            palette.secondary,
        );

        ui.add_space(18.0);
        glass_card(ui, palette, Margin::symmetric(16, 22), |ui| {
            ui.vertical_centered(|ui| {
                theme::text(
                    ui,
                    gettext(locale, "LONGEST STREAK").as_ref(),
                    theme::bold(10.5),
                    palette.accent,
                );
                ui.add_space(4.0);
                theme::text(
                    ui,
                    &format_number(wrapped.longest_streak),
                    theme::bold(48.0),
                    palette.text,
                );
                theme::text(
                    ui,
                    (if wrapped.longest_streak == 1 {
                        gettext(locale, "day in a row")
                    } else {
                        gettext(locale, "days in a row")
                    })
                    .as_ref(),
                    theme::medium(13.0),
                    palette.secondary,
                );
                if !streak_range.is_empty() {
                    ui.add_space(10.0);
                    centered_stat_pill(ui, palette, Icon::Calendar, &streak_range, false);
                }
            });
        });

        ui.add_space(12.0);
        two_metric_row(
            ui,
            palette,
            gettext(locale, "Active days").as_ref(),
            &format_number(wrapped.active_days),
            gettext(locale, "Avg / active day").as_ref(),
            &avg_per_day,
        );

        if let Some(day) = wrapped.busiest_day {
            ui.add_space(12.0);
            glass_card(ui, palette, Margin::same(14), |ui| {
                ui.horizontal(|ui| {
                    theme::icon(ui, Icon::StarFill, 18.0, palette.accent);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Busiest day").as_ref(),
                            theme::medium(11.5),
                            palette.secondary,
                        );
                        theme::text(
                            ui,
                            &format_wrapped_day(locale, day),
                            theme::semibold(14.0),
                            palette.text,
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        theme::text(
                            ui,
                            &format!("{} msgs", format_number(day.count)),
                            theme::bold(14.0),
                            palette.accent,
                        );
                    });
                });
            });
        }
    });
}

fn slide_rhythm(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    locale: crate::i18n::Locale,
    wrapped: &ChatWrapped,
) {
    let (peak_hour, peak_hour_count) = peak_index(&wrapped.hourly_counts);
    let (peak_day_idx, _) = peak_index(&wrapped.weekday_counts);
    let weekdays = crate::util::weekday_headings(locale);
    let night_pct = if wrapped.total_messages > 0 {
        ((wrapped.night_owl_messages as f32 / wrapped.total_messages as f32) * 100.0).round() as u32
    } else {
        0
    };

    ui.vertical(|ui| {
        ui.add_space(6.0);
        theme::text(
            ui,
            gettext(locale, "Peak Hours & Rhythm").as_ref(),
            theme::bold(20.0),
            palette.text,
        );
        ui.add_space(4.0);
        theme::text(
            ui,
            &format!(
                "{} {:02}:00 · {} msgs",
                gettext(locale, "Peak hour:").as_ref(),
                peak_hour,
                format_number(peak_hour_count)
            ),
            theme::regular(12.5),
            palette.secondary,
        );

        ui.add_space(16.0);
        glass_card(ui, palette, Margin::same(14), |ui| {
            theme::text(
                ui,
                gettext(locale, "Messages by hour (00–23)").as_ref(),
                theme::medium(11.5),
                palette.secondary,
            );
            ui.add_space(10.0);
            paint_bar_chart(
                ui,
                &wrapped.hourly_counts,
                peak_hour,
                92.0,
                palette,
                None,
            );
            ui.add_space(4.0);
            let (tick_rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
            ui.painter().text(
                pos2(tick_rect.left(), tick_rect.center().y),
                Align2::LEFT_CENTER,
                "00",
                theme::regular(10.0),
                palette.dim,
            );
            ui.painter().text(
                tick_rect.center(),
                Align2::CENTER_CENTER,
                "12",
                theme::regular(10.0),
                palette.dim,
            );
            ui.painter().text(
                pos2(tick_rect.right(), tick_rect.center().y),
                Align2::RIGHT_CENTER,
                "23",
                theme::regular(10.0),
                palette.dim,
            );
        });

        ui.add_space(12.0);
        glass_card(ui, palette, Margin::same(14), |ui| {
            theme::text(
                ui,
                gettext(locale, "By day of week").as_ref(),
                theme::medium(11.5),
                palette.secondary,
            );
            ui.add_space(10.0);
            let labels: Vec<&str> = weekdays.iter().map(String::as_str).collect();
            paint_bar_chart(
                ui,
                &wrapped.weekday_counts,
                peak_day_idx,
                64.0,
                palette,
                Some(&labels),
            );
        });

        ui.add_space(12.0);
        let night_label = format!(
            "{} {night_pct}%",
            gettext(locale, "Late night (22:00–05:00):").as_ref()
        );
        stat_pill(ui, palette, Icon::Moon, &night_label, night_pct >= 25);
    });
}

fn slide_media_and_emojis(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    locale: crate::i18n::Locale,
    wrapped: &ChatWrapped,
) {
    let tiles = [
        (Icon::Image, gettext(locale, "Photos"), wrapped.media_photos),
        (Icon::Video, gettext(locale, "Videos"), wrapped.media_videos),
        (
            Icon::Sticker,
            gettext(locale, "Stickers"),
            wrapped.media_stickers,
        ),
        (Icon::Music, gettext(locale, "Audio / VN"), wrapped.media_audio),
        (Icon::FileText, gettext(locale, "Docs"), wrapped.media_docs),
        (Icon::Phone, gettext(locale, "Calls"), wrapped.media_calls),
    ];

    ui.vertical(|ui| {
        ui.add_space(6.0);
        theme::text(
            ui,
            gettext(locale, "Media & Emojis").as_ref(),
            theme::bold(20.0),
            palette.text,
        );
        ui.add_space(4.0);
        theme::text(
            ui,
            gettext(locale, "Everything shared beyond plain text").as_ref(),
            theme::regular(12.5),
            palette.secondary,
        );

        ui.add_space(14.0);
        let gap = 8.0;
        let tile_w = ((ui.available_width() - gap * 2.0) / 3.0).max(70.0);
        for row in tiles.chunks(3) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (icon, label, count) in row {
                    Frame::new()
                        .fill(tile_fill(palette))
                        .stroke(Stroke::new(1.0, tile_stroke(palette)))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::symmetric(8, 12))
                        .show(ui, |ui| {
                            ui.set_width(tile_w - 16.0);
                            ui.vertical_centered(|ui| {
                                theme::icon(ui, *icon, 18.0, palette.accent);
                                ui.add_space(5.0);
                                theme::text(
                                    ui,
                                    &format_number(*count),
                                    theme::bold(17.0),
                                    palette.text,
                                );
                                theme::text(
                                    ui,
                                    label.as_ref(),
                                    theme::regular(10.5),
                                    palette.secondary,
                                );
                            });
                        });
                }
            });
            ui.add_space(gap);
        }

        ui.add_space(8.0);
        glass_card(ui, palette, Margin::same(14), |ui| {
            ui.horizontal(|ui| {
                theme::text(
                    ui,
                    gettext(locale, "Top emojis").as_ref(),
                    theme::medium(12.0),
                    palette.secondary,
                );
                if wrapped.total_reactions > 0 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        theme::text(
                            ui,
                            &format!(
                                "{} {}",
                                format_number(wrapped.total_reactions),
                                gettext(locale, "reactions").as_ref()
                            ),
                            theme::regular(11.0),
                            palette.dim,
                        );
                    });
                }
            });
            ui.add_space(8.0);
            if wrapped.top_emojis.is_empty() {
                theme::text(
                    ui,
                    gettext(locale, "No emojis detected yet.").as_ref(),
                    theme::regular(12.0),
                    palette.dim,
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (emoji, count) in &wrapped.top_emojis {
                        Frame::new()
                            .fill(palette.accent.gamma_multiply(0.14))
                            .stroke(Stroke::new(1.0, palette.accent.gamma_multiply(0.28)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(emoji).size(16.0).color(palette.text),
                                    );
                                    theme::text(
                                        ui,
                                        &format_number(*count),
                                        theme::semibold(12.0),
                                        palette.secondary,
                                    );
                                });
                            });
                    }
                });
            }
        });
    });
}

fn slide_summary(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    locale: crate::i18n::Locale,
    chat_title: &str,
    wrapped: &ChatWrapped,
    actions: &mut Vec<Action>,
) {
    let period = period_label(locale, wrapped.year);
    let (peak_hour, _) = peak_index(&wrapped.hourly_counts);
    let (_, vibe_label) = chat_vibe(locale, wrapped);

    ui.vertical(|ui| {
        ui.add_space(6.0);
        theme::text(
            ui,
            gettext(locale, "Summary").as_ref(),
            theme::bold(20.0),
            palette.text,
        );
        ui.add_space(4.0);
        theme::text(
            ui,
            &format!("{chat_title} · {period}"),
            theme::regular(12.5),
            palette.secondary,
        );

        ui.add_space(14.0);
        glass_card(ui, palette, Margin::same(16), |ui| {
            summary_row(
                ui,
                palette,
                gettext(locale, "Total messages").as_ref(),
                &format_number(wrapped.total_messages),
            );
            summary_row(
                ui,
                palette,
                gettext(locale, "Words written").as_ref(),
                &format_number(wrapped.total_words),
            );
            summary_row(
                ui,
                palette,
                gettext(locale, "Longest streak").as_ref(),
                &format!("{} days", format_number(wrapped.longest_streak)),
            );
            summary_row(
                ui,
                palette,
                gettext(locale, "Active days").as_ref(),
                &format_number(wrapped.active_days),
            );
            summary_row(
                ui,
                palette,
                gettext(locale, "Peak hour").as_ref(),
                &format!("{peak_hour:02}:00"),
            );
            summary_row(ui, palette, gettext(locale, "Vibe").as_ref(), &vibe_label);
            if let Some((top_emoji, count)) = wrapped.top_emojis.first() {
                summary_row(
                    ui,
                    palette,
                    gettext(locale, "Top emoji").as_ref(),
                    &format!("{top_emoji} ({})", format_number(*count)),
                );
            }
            summary_row(
                ui,
                palette,
                gettext(locale, "Media & calls").as_ref(),
                &format!(
                    "{} photos · {} calls",
                    format_number(wrapped.media_photos),
                    format_number(wrapped.media_calls)
                ),
            );
        });

        ui.add_space(16.0);
        let summary_text = build_summary_text(locale, chat_title, wrapped);
        let btn_w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(btn_w, 40.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if resp.hovered() {
            palette.accent_hover
        } else {
            palette.accent
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(14), fill);
        let icon_pos = pos2(rect.center().x - 52.0, rect.center().y);
        theme::paint_icon(
            ui,
            Icon::Copy,
            Rect::from_center_size(icon_pos, vec2(15.0, 15.0)),
            15.0,
            palette.on_accent,
        );
        ui.painter().text(
            pos2(rect.center().x + 8.0, rect.center().y),
            Align2::CENTER_CENTER,
            gettext(locale, "Copy summary"),
            theme::semibold(13.5),
            palette.on_accent,
        );
        if resp.clicked() {
            actions.push(Action::CopyText(summary_text));
        }

        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            theme::text(
                ui,
                gettext(locale, "Computed 100% locally on your device.").as_ref(),
                theme::regular(11.0),
                palette.dim,
            );
        });
    });
}

fn summary_row(ui: &mut egui::Ui, palette: &crate::theme::Palette, label: &str, value: &str) {
    ui.horizontal(|ui| {
        theme::text(ui, label, theme::regular(12.5), palette.secondary);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme::text(ui, value, theme::semibold(13.0), palette.text);
        });
    });
    ui.add_space(6.0);
}

fn glass_card(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    margin: Margin,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    Frame::new()
        .fill(tile_fill(palette))
        .stroke(Stroke::new(1.0, tile_stroke(palette)))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn two_metric_row(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    left_label: &str,
    left_value: &str,
    right_label: &str,
    right_value: &str,
) {
    let gap = 10.0;
    let half = ((ui.available_width() - gap) / 2.0).max(90.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (label, value) in [(left_label, left_value), (right_label, right_value)] {
            Frame::new()
                .fill(tile_fill(palette))
                .stroke(Stroke::new(1.0, tile_stroke(palette)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(half - 28.0);
                    ui.vertical(|ui| {
                        theme::text(ui, label, theme::regular(11.5), palette.secondary);
                        ui.add_space(3.0);
                        theme::text(ui, value, theme::bold(21.0), palette.text);
                    });
                });
        }
    });
}

fn progress_bar(ui: &mut egui::Ui, frac: f32, color: Color32, palette: &crate::theme::Palette) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 7.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), tile_stroke(palette));
    let fill_rect = Rect::from_min_size(rect.min, vec2(w * frac.clamp(0.0, 1.0), 7.0));
    ui.painter()
        .rect_filled(fill_rect, CornerRadius::same(4), color);
}

fn split_bar(ui: &mut egui::Ui, my_frac: f32, palette: &crate::theme::Palette) {
    let w = ui.available_width();
    let h = 14.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let track = if palette.is_liquid_glass() {
        Color32::from_white_alpha(40)
    } else {
        palette.surface_active
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), track);
    let me_w = (w * my_frac.clamp(0.04, 0.96)).max(12.0);
    let me_rect = Rect::from_min_size(rect.min, vec2(me_w, h));
    ui.painter()
        .rect_filled(me_rect, CornerRadius::same(7), palette.accent);
}

fn paint_bar_chart(
    ui: &mut egui::Ui,
    values: &[u32],
    peak_idx: usize,
    height: f32,
    palette: &crate::theme::Palette,
    labels: Option<&[&str]>,
) {
    let count = values.len().max(1);
    let max_val = values.iter().copied().max().unwrap_or(1).max(1) as f32;
    let total_w = ui.available_width();
    let gap = if count > 12 { 3.0 } else { 8.0 };
    let bar_w = ((total_w - gap * (count as f32 - 1.0)) / count as f32).max(2.0);
    let extra = if labels.is_some() { 18.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, height + extra), Sense::hover());
    for (i, &val) in values.iter().enumerate() {
        let frac = (val as f32 / max_val).clamp(0.0, 1.0);
        let bh = (height * frac).max(if val > 0 { 4.0 } else { 2.0 });
        let x = rect.left() + i as f32 * (bar_w + gap);
        let bar_rect = Rect::from_min_size(pos2(x, rect.top() + height - bh), vec2(bar_w, bh));
        let color = if i == peak_idx && val > 0 {
            palette.accent
        } else if val > 0 {
            palette.accent.gamma_multiply(0.38)
        } else {
            tile_stroke(palette)
        };
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(3), color);
        if let Some(lbls) = labels
            && let Some(lbl) = lbls.get(i)
        {
            ui.painter().text(
                pos2(bar_rect.center().x, rect.top() + height + 10.0),
                Align2::CENTER_CENTER,
                *lbl,
                theme::regular(10.0),
                if i == peak_idx {
                    palette.accent
                } else {
                    palette.secondary
                },
            );
        }
    }
}

fn pill_chip(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    palette: &crate::theme::Palette,
) -> egui::Response {
    let fill = if selected {
        palette.accent.gamma_multiply(0.26)
    } else {
        tile_fill(palette)
    };
    let stroke = if selected {
        palette.accent.gamma_multiply(0.75)
    } else {
        tile_stroke(palette)
    };
    let text_color = if selected {
        palette.accent
    } else {
        palette.secondary
    };
    let frame = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            theme::text(ui, label, theme::medium(11.5), text_color);
        });
    ui.interact(
        frame.response.rect,
        ui.scope_id().with(("wrapped-pill", label)),
        Sense::click(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn centered_stat_pill(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    icon: Icon,
    label: &str,
    accented: bool,
) {
    let fill = if accented {
        palette.accent.gamma_multiply(0.18)
    } else {
        tile_fill(palette)
    };
    let stroke = if accented {
        palette.accent.gamma_multiply(0.45)
    } else {
        tile_stroke(palette)
    };
    let color = if accented {
        palette.accent
    } else {
        palette.secondary
    };
    let galley = crate::bidi::layout_job(
        ui,
        egui::text::LayoutJob::simple_singleline(label.to_owned(), theme::semibold(12.0), color),
    );
    let icon_sz = 13.0;
    let gap = 6.0;
    let pad_x = 12.0;
    let h = 26.0;
    let w = (pad_x * 2.0 + icon_sz + gap + galley.size().x).min(ui.available_width());
    let (row_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let pill_rect = Rect::from_center_size(row_rect.center(), vec2(w, h));
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(14), fill);
    ui.painter().rect_stroke(
        pill_rect,
        CornerRadius::same(14),
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        pos2(pill_rect.left() + pad_x + icon_sz / 2.0, pill_rect.center().y),
        vec2(icon_sz, icon_sz),
    );
    theme::paint_icon(ui, icon, icon_rect, icon_sz, color);
    ui.painter().galley(
        pos2(icon_rect.right() + gap, pill_rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
}

fn stat_pill(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    icon: Icon,
    label: &str,
    accented: bool,
) {
    let fill = if accented {
        palette.accent.gamma_multiply(0.18)
    } else {
        tile_fill(palette)
    };
    let stroke = if accented {
        palette.accent.gamma_multiply(0.45)
    } else {
        tile_stroke(palette)
    };
    let color = if accented {
        palette.accent
    } else {
        palette.secondary
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::icon(ui, icon, 13.0, color);
                ui.add_space(4.0);
                theme::text(ui, label, theme::semibold(12.0), color);
            });
        });
}

fn nav_button(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    label: &str,
    primary: bool,
    enabled: bool,
    palette: &crate::theme::Palette,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(88.0, 34.0), sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let fill = if !enabled {
        Color32::TRANSPARENT
    } else if primary {
        if resp.hovered() {
            palette.accent_hover
        } else {
            palette.accent
        }
    } else if resp.hovered() {
        Color32::from_white_alpha(26)
    } else {
        tile_fill(palette)
    };
    let fg = if !enabled {
        palette.dim
    } else if primary {
        palette.on_accent
    } else {
        palette.text
    };
    ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
    if !primary && enabled {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.0, tile_stroke(palette)),
            egui::StrokeKind::Inside,
        );
    }
    let text_x = match icon {
        Some(Icon::ChevronLeft) => rect.center().x + 6.0,
        Some(Icon::ChevronRight) => rect.center().x - 6.0,
        _ => rect.center().x,
    };
    ui.painter().text(
        pos2(text_x, rect.center().y),
        Align2::CENTER_CENTER,
        label,
        theme::semibold(12.5),
        fg,
    );
    if let Some(ic) = icon {
        let ix = match ic {
            Icon::ChevronLeft => rect.left() + 18.0,
            _ => rect.right() - 18.0,
        };
        theme::paint_icon(
            ui,
            ic,
            Rect::from_center_size(pos2(ix, rect.center().y), vec2(14.0, 14.0)),
            14.0,
            fg,
        );
    }
    resp
}

fn tile_fill(palette: &crate::theme::Palette) -> Color32 {
    if palette.is_liquid_glass() {
        Color32::from_white_alpha(18)
    } else {
        palette.surface_hover
    }
}

fn tile_stroke(palette: &crate::theme::Palette) -> Color32 {
    if palette.is_liquid_glass() {
        Color32::from_white_alpha(30)
    } else {
        palette.outline
    }
}

fn peak_index(values: &[u32]) -> (usize, u32) {
    let mut best_idx = 0usize;
    let mut best_val = 0u32;
    for (idx, &val) in values.iter().enumerate() {
        if val > best_val {
            best_idx = idx;
            best_val = val;
        }
    }
    (best_idx, best_val)
}

fn chat_vibe(locale: crate::i18n::Locale, wrapped: &ChatWrapped) -> (Icon, String) {
    let total = wrapped.total_messages.max(1) as f32;
    let night: u32 = wrapped.night_owl_messages;
    let morning: u32 = wrapped.hourly_counts[5..11].iter().sum();
    let afternoon: u32 = wrapped.hourly_counts[11..17].iter().sum();
    let evening: u32 = wrapped.hourly_counts[17..22].iter().sum();

    if night as f32 / total >= 0.30 {
        (Icon::Moon, gettext(locale, "Night Owl Chat").into_owned())
    } else if morning as f32 / total >= 0.35 {
        (Icon::Sun, gettext(locale, "Early Bird Chat").into_owned())
    } else if evening as f32 / total >= 0.35 {
        (
            Icon::Clock,
            gettext(locale, "Evening Regulars").into_owned(),
        )
    } else if afternoon as f32 / total >= 0.35 {
        (
            Icon::Sun,
            gettext(locale, "Afternoon Chatter").into_owned(),
        )
    } else {
        (
            Icon::MessageCircle,
            gettext(locale, "All-Day Squad").into_owned(),
        )
    }
}

fn period_label(locale: crate::i18n::Locale, year: Option<i32>) -> String {
    match year {
        Some(y) => y.to_string(),
        None => gettext(locale, "All time").into_owned(),
    }
}

fn format_number(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, ch) in s.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn local_date(ts: i64) -> Option<Date> {
    jiff::Timestamp::from_second(ts)
        .ok()
        .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).date())
}

fn format_ymd(locale: crate::i18n::Locale, ymd: (i32, i8, i8)) -> String {
    let Ok(y) = i16::try_from(ymd.0) else {
        return format!("{:04}-{:02}-{:02}", ymd.0, ymd.1, ymd.2);
    };
    match Date::new(y, ymd.1, ymd.2) {
        Ok(date) => crate::util::short_date(locale, date),
        Err(_) => format!("{:04}-{:02}-{:02}", ymd.0, ymd.1, ymd.2),
    }
}

fn format_wrapped_day(locale: crate::i18n::Locale, day: WrappedDay) -> String {
    format_ymd(locale, (day.year, day.month, day.day))
}

fn build_summary_text(
    locale: crate::i18n::Locale,
    chat_title: &str,
    wrapped: &ChatWrapped,
) -> String {
    let period = period_label(locale, wrapped.year);
    let (peak_hour, _) = peak_index(&wrapped.hourly_counts);
    let (_, vibe) = chat_vibe(locale, wrapped);
    let mut lines = vec![
        format!("Niwami Chat Wrapped · {chat_title} ({period})"),
        format!("Messages: {}", format_number(wrapped.total_messages)),
        format!("Words: {}", format_number(wrapped.total_words)),
        format!("Active days: {}", format_number(wrapped.active_days)),
        format!(
            "Longest streak: {} days",
            format_number(wrapped.longest_streak)
        ),
        format!("Peak hour: {peak_hour:02}:00 ({vibe})"),
        format!(
            "Media: {} photos, {} videos, {} stickers, {} audio, {} docs, {} calls",
            format_number(wrapped.media_photos),
            format_number(wrapped.media_videos),
            format_number(wrapped.media_stickers),
            format_number(wrapped.media_audio),
            format_number(wrapped.media_docs),
            format_number(wrapped.media_calls),
        ),
    ];
    if !wrapped.top_emojis.is_empty() {
        let emoji_str = wrapped
            .top_emojis
            .iter()
            .map(|(e, c)| format!("{e} {c}"))
            .collect::<Vec<_>>()
            .join("  ");
        lines.push(format!("Top emojis: {emoji_str}"));
    }
    lines.join("\n")
}
