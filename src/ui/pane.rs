//! The search pane beside the open chat: a query, an optional day, and the
//! chat's matching messages, newest first. It docks at the right when the
//! window has room for it and a readable conversation, and lies over the
//! conversation otherwise.

use std::ops::Range;

use egui::{Align, Align2, Frame, Key, Margin, Modifiers, Rect, Sense, Stroke, Vec2};
use egui::{pos2, vec2};
use jiff::civil::Date;

use crate::app::App;
use crate::bidi::PainterExt as _;
use crate::model::{Action, ChatKind, Message};
use crate::theme::{self, Icon, Palette};
use crate::util;
use crate::{bidi, emoji};

use super::focus::{Stop, TabStop};
use super::widgets;

const CELL: f32 = 30.0;
const MIN_WIDTH: f32 = 300.0;
const MAX_WIDTH: f32 = 520.0;
/// The narrowest conversation a docked pane leaves beside it. Below this the
/// pane lies over the conversation instead of squeezing it.
const CONVERSATION_MIN: f32 = 360.0;
/// The info panel always takes a column of its own outside the narrow
/// window mode, so it may be narrower than the search pane, and the
/// conversation beside it too.
pub(super) const INFO_MIN: f32 = 260.0;
pub(super) const INFO_CONVERSATION_MIN: f32 = 280.0;
const ROW_HEIGHT: f32 = 60.0;
/// Characters of context kept before a match deep in a long line.
const LEAD: usize = 18;

fn field_id() -> egui::Id {
    egui::Id::unique("chat-message-search")
}

const PANE_SLIDE_SECS: f64 = 0.22;

fn pane_slide_id(id: &str) -> egui::Id {
    egui::Id::unique(("right-pane-slide", id))
}

pub(super) fn mark_closed(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|data| data.remove::<f64>(pane_slide_id(id)));
}

fn slide_fraction(elapsed: f64) -> f32 {
    let t = (elapsed / PANE_SLIDE_SECS).clamp(0.0, 1.0) as f32;
    1.0 - (1.0 - t).powi(3)
}

/// Reverse the same curve, including when dismissed halfway through entry.
pub(crate) fn close_at(ctx: &egui::Context, id: &str, now: f64) -> f64 {
    let start = ctx.data(|data| data.get_temp::<f64>(pane_slide_id(id)));
    now + start.map_or(0.0, |start| (now - start).clamp(0.0, PANE_SLIDE_SECS))
}

fn slide_progress(ctx: &egui::Context, id: &str, close_at: Option<f64>) -> f32 {
    if cfg!(test) {
        return 1.0;
    }
    let now = ctx.input(|input| input.time);
    let start = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(pane_slide_id(id), || now));
    let progress = slide_fraction(close_at.map_or(now - start, |end| end - now));
    if progress < 1.0 || close_at.is_some() {
        ctx.request_repaint();
    }
    progress
}

/// Docks the pane when there is room, before the conversation is laid out.
/// Otherwise returns the conversation's rect for [`show_overlay`], drawn
/// after the conversation so it lies on top.
pub fn show(app: &mut App, ui: &mut egui::Ui) -> Option<Rect> {
    if !app.chat_search_visible() {
        mark_closed(ui.ctx(), "chat-search-pane");
        return None;
    }
    if app
        .chat_search_close_at
        .is_some_and(|end| ui.input(|input| input.time) >= end)
    {
        app.actions.push(Action::CloseChatSearch);
        return None;
    }
    let wanted = app.settings.search_pane_width;
    match dock(
        app,
        ui,
        "chat-search-pane",
        wanted,
        app.chat_search_close_at,
        |app, ui| search(app, ui, false),
    ) {
        Docking::Docked { width, wanted } => {
            // Only a drag moves the edge off the width asked for.
            if (width - wanted).abs() > 1.0 {
                app.settings.search_pane_width = width;
                app.actions.push(Action::SettingsChanged);
            }
            None
        }
        Docking::Overlay(region) => Some(region),
    }
}

/// The pane over the right of a conversation too narrow to share.
pub fn show_overlay(app: &mut App, ctx: &egui::Context, region: Rect) {
    let width = app.settings.search_pane_width.clamp(MIN_WIDTH, MAX_WIDTH);
    let close_at = app.chat_search_close_at;
    overlay(
        app,
        ctx,
        "chat-search-overlay",
        width,
        region,
        close_at,
        |app, ui| search(app, ui, true),
    );
}

/// Where [`dock`] put a pane: docked at the right, at the width it took
/// and the width it was asked for, or left for an overlay over `region`.
pub(super) enum Docking {
    Docked { width: f32, wanted: f32 },
    Overlay(Rect),
}

/// Docks a right-hand pane beside the conversation when the window has room
/// for both, drawing `contents` in it. The info panel shares this with the
/// search pane, so the two dock and float the same way.
pub(super) fn dock(
    app: &mut App,
    ui: &mut egui::Ui,
    id: &str,
    wanted: f32,
    close_at: Option<f64>,
    contents: impl FnOnce(&mut App, &mut egui::Ui),
) -> Docking {
    let region = ui.available_rect_before_wrap();
    if region.width() < MIN_WIDTH + CONVERSATION_MIN {
        return Docking::Overlay(region);
    }
    docked(
        app,
        ui,
        id,
        wanted,
        MIN_WIDTH,
        CONVERSATION_MIN,
        close_at,
        contents,
    )
}

/// Docks a right-hand floating island drawer beside the conversation, sliding
/// in smoothly when opened and narrowing the conversation down to
/// `conversation_min` and the pane down to `min`.
#[allow(clippy::too_many_arguments)]
pub(super) fn docked(
    app: &mut App,
    ui: &mut egui::Ui,
    id: &str,
    wanted: f32,
    min: f32,
    conversation_min: f32,
    close_at: Option<f64>,
    contents: impl FnOnce(&mut App, &mut egui::Ui),
) -> Docking {
    let region = ui.available_rect_before_wrap();
    let palette = app.palette;
    let rtl = app.locale.rtl();
    let max = (region.width() - conversation_min).clamp(min, MAX_WIDTH);
    let wanted = wanted.clamp(min, max);
    let ease = slide_progress(ui.ctx(), id, close_at);
    let sliding = ease < 0.999;
    let liquid = palette.is_liquid_glass();
    let outer_margin = if liquid {
        Margin {
            left: if rtl { 12 } else { 4 },
            right: if rtl { 4 } else { 12 },
            top: super::glass::FLOAT_GAP + 6,
            bottom: super::glass::FLOAT_GAP + 6,
        }
    } else {
        Margin {
            left: if rtl { 10 } else { 8 },
            right: if rtl { 8 } else { 10 },
            top: 10,
            bottom: 10,
        }
    };
    let panel_id = if sliding {
        egui::Id::unique((id, "sliding"))
    } else {
        egui::Id::unique(id)
    };
    // egui would remember a width a narrow window squeezed; the saved width
    // is the reader's, so it comes back when the window widens again.
    ui.ctx()
        .data_mut(|data| data.remove::<egui::PanelState>(egui::Id::unique(id)));
    let panel = if rtl {
        egui::Panel::left(panel_id)
    } else {
        egui::Panel::right(panel_id)
    };
    let panel = if sliding {
        panel.resizable(false).exact_size((wanted * ease).max(1.0))
    } else {
        panel
            .resizable(true)
            .default_size(wanted)
            .size_range(min..=max)
    };
    let response = panel
        .show_separator_line(false)
        .frame(Frame::NONE.inner_margin(outer_margin))
        .show(ui, |ui| {
            let visible = ui.max_rect();
            ui.set_min_width(visible.width().max(0.0));
            if liquid {
                let window = ui.ctx().content_rect();
                if rtl {
                    let shift_left = (visible.right() + super::LIQUID_CAPTION_GAP
                        - (window.left() + super::LIQUID_CAPTION_EDGE))
                        .max(0.0);
                    super::set_liquid_caption_shift(
                        ui.ctx(),
                        super::LiquidCaptionShift {
                            left: shift_left,
                            docked_left: true,
                            ..Default::default()
                        },
                    );
                } else {
                    let shift_right = ((window.right() - super::LIQUID_CAPTION_EDGE)
                        - (visible.left() - super::LIQUID_CAPTION_GAP))
                        .max(0.0);
                    super::set_liquid_caption_shift(
                        ui.ctx(),
                        super::LiquidCaptionShift {
                            right: shift_right,
                            docked_right: true,
                            ..Default::default()
                        },
                    );
                }
                if visible.width() >= 24.0 {
                    super::glass::panel(ui, &palette, super::glass::Surface::Inspector);
                }
            } else {
                let radius = egui::CornerRadius::same(18);
                let shadow = egui::epaint::Shadow {
                    offset: [0, 3],
                    blur: 14,
                    spread: 0,
                    color: palette.shadow.gamma_multiply(0.55),
                };
                ui.painter().add(shadow.as_shape(visible, radius));
                ui.painter().rect(
                    visible,
                    radius,
                    palette.panel,
                    Stroke::new(1.0, palette.outline),
                    egui::StrokeKind::Inside,
                );
                ui.shrink_clip_rect(visible.shrink(1.0));
            }
            if close_at.is_some() {
                ui.disable();
            }
            let full_rect = if sliding {
                // The child keeps the final line breaks but cannot expand the animated panel.
                let inner = (wanted - outer_margin.sum().x).max(1.0);
                let full_rect = Rect::from_min_size(
                    pos2(
                        if rtl {
                            visible.right() - inner
                        } else {
                            visible.left()
                        },
                        visible.top(),
                    ),
                    vec2(inner, visible.height()),
                );
                ui.shrink_clip_rect(visible);
                full_rect
            } else {
                visible
            };
            // Keep scroll offsets when switching between animated and resizable frames.
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .scope_id(egui::Id::unique((id, "contents")))
                    .max_rect(full_rect),
            );
            contents(app, &mut child);
        });
    let rect = response.response.rect;
    Docking::Docked {
        width: if sliding { wanted } else { rect.width() },
        wanted,
    }
}

/// A sliding floating island drawer over the right of a conversation too narrow to share.
pub(super) fn overlay(
    app: &mut App,
    ctx: &egui::Context,
    id: &str,
    width: f32,
    region: Rect,
    close_at: Option<f64>,
    contents: impl FnOnce(&mut App, &mut egui::Ui),
) {
    let palette = app.palette;
    let width = width.max(MIN_WIDTH).min(region.width());
    // Over the end of the conversation: its left when the interface is
    // mirrored.
    let rtl = app.locale.rtl();
    let inset = 10.0_f32.min(region.width() * 0.05).min(region.height() * 0.05);
    let inner_width = (width - inset * 2.0).max(1.0);
    let base_rect = if rtl {
        Rect::from_min_max(
            pos2(region.left() + inset, region.top() + inset),
            pos2(region.left() + inset + inner_width, region.bottom() - inset),
        )
    } else {
        Rect::from_min_max(
            pos2(region.right() - inset - inner_width, region.top() + inset),
            pos2(region.right() - inset, region.bottom() - inset),
        )
    };
    let slide_id = match id {
        "chat-info-overlay" => "chat-info-pane",
        "chat-search-overlay" => "chat-search-pane",
        _ => id,
    };
    let ease = slide_progress(ctx, slide_id, close_at);
    let offset_x = (1.0 - ease) * width * if rtl { -1.0 } else { 1.0 };
    let rect = base_rect.translate(vec2(offset_x, 0.0));
    let liquid = palette.is_liquid_glass();
    // Above the conversation's header too, which a vibrant window draws on
    // a layer of its own over the messages, so the header keeps its glass.
    egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_opacity((0.4 + 0.6 * ease).clamp(0.0, 1.0));
            ui.set_clip_rect(region);
            if close_at.is_some() {
                ui.disable();
            }
            if liquid {
                let plate = super::glass::Plate::begin(ui, super::glass::Surface::Inspector);
                let shown = Frame::new()
                    .inner_margin(Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_size(rect.size());
                        ui.set_max_size(rect.size());
                        contents(app, ui);
                    });
                plate.finish(ui, &palette, shown.response.rect);
            } else {
                Frame::new()
                    .fill(palette.panel)
                    .corner_radius(egui::CornerRadius::same(18))
                    .stroke(Stroke::new(1.0, palette.outline))
                    .shadow(egui::epaint::Shadow {
                        offset: [if rtl { 4 } else { -4 }, 4],
                        blur: 18,
                        spread: 0,
                        color: palette.shadow.gamma_multiply(0.75),
                    })
                    .show(ui, |ui| {
                        ui.set_min_size(rect.size());
                        ui.set_max_size(rect.size());
                        contents(app, ui);
                    });
            }
        });
}

/// What a pane's header row needs beside the caption buttons Niwami draws:
/// its close button and title.
const HEADER_MIN_CONTENT: f32 = 240.0;

/// The top of a pane's header, inside its frame of `margin`: at the window's
/// top-right corner it drags the window and keeps clear of the caption
/// buttons Niwami draws, moving the header's row under them when the pane
/// is too narrow to share it. Call it before the row, which leaves the
/// returned room at its left (a narrow window's page over the chat reaches
/// both corners).
pub(super) fn caption_header(ui: &mut egui::Ui, margin: Vec2) -> super::CaptionRoom {
    let rect = ui.max_rect();
    let shift = super::liquid_caption_shift(ui.ctx());
    let rtl = super::mirror::rtl(ui.ctx());
    // When Liquid Glass shifts the floating window controls beside this docked
    // panel, nothing covers this panel's header corner.
    let cleared = if rtl {
        shift.docked_left
    } else {
        shift.docked_right
    };
    let room = if cleared {
        super::CaptionRoom::default()
    } else {
        super::caption_room(ui.ctx(), rect, HEADER_MIN_CONTENT)
    };
    let top = Rect::from_min_max(
        rect.min - margin,
        pos2(
            rect.right() + margin.x,
            rect.top() + room.top + 32.0 + margin.y,
        ),
    );
    super::caption_drag(ui, top);
    ui.add_space(room.top);
    room
}

/// The pane's contents. Over a narrow conversation (`overlay`) a picked
/// result folds the pane away, so the message it jumps to can be seen;
/// the search comes back as it was with the header's Search.
fn search(app: &mut App, ui: &mut egui::Ui, overlay: bool) {
    let palette = app.palette;
    let (scroll_to, mut picked) = keyboard(app, ui);
    let mut calendar_button = Rect::NOTHING;
    Frame::new()
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 8,
            bottom: 10,
        })
        .show(ui, |ui| {
            let room = caption_header(ui, vec2(14.0, 8.0));
            // The title's row is the chat header's, so the two titles line up.
            let rtl = super::mirror::rtl(ui.ctx());
            super::mirror::horizontal(ui, rtl, |ui| {
                ui.set_min_height(super::conversation::HEADER_ROW);
                ui.add_space(if rtl { room.right } else { room.left });
                let close = crate::i18n::gettext(app.locale, "Close search");
                if theme::icon_button(ui, Icon::X, 18.0, palette.secondary, palette.text, &close)
                    .tab_stop(Stop::ChatSearchClose)
                    .clicked()
                {
                    app.actions.push(Action::CloseChatSearch);
                }
                ui.add_space(6.0);
                theme::text(
                    ui,
                    crate::i18n::gettext(app.locale, "Search messages"),
                    theme::semibold(16.0),
                    palette.text,
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.set_min_height(36.0);
                let calendar = theme::icon_button(
                    ui,
                    Icon::Calendar,
                    18.0,
                    if app.chat_search_day.is_some() || app.chat_search_calendar {
                        palette.accent
                    } else {
                        palette.secondary
                    },
                    palette.text,
                    &crate::i18n::gettext(app.locale, "Filter by date"),
                )
                .tab_stop(Stop::ChatSearchDate);
                calendar_button = calendar.rect;
                if calendar.clicked() {
                    app.chat_search_calendar = !app.chat_search_calendar;
                    if app.chat_search_calendar {
                        app.chat_search_month = app.chat_search_day.unwrap_or_else(util::today);
                    }
                }
                ui.add_space(6.0);
                let width = ui.available_width();
                let mut text = app.chat_search.clone();
                let response = widgets::search_field(
                    ui,
                    app.locale,
                    &palette,
                    field_id(),
                    &mut text,
                    &crate::i18n::gettext(app.locale, "Search"),
                    width,
                )
                .tab_stop(Stop::ChatSearchField);
                if text != app.chat_search {
                    app.actions.push(Action::ChatSearch(text));
                }
                if app.focus_chat_search {
                    app.focus_chat_search = false;
                    response.request_focus();
                }
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                let filters = [
                    (crate::model::ChatSearchFilter::All, "All"),
                    (crate::model::ChatSearchFilter::Photos, "Photos"),
                    (crate::model::ChatSearchFilter::Videos, "Videos"),
                    (crate::model::ChatSearchFilter::Links, "Links"),
                    (crate::model::ChatSearchFilter::Docs, "Docs"),
                    (crate::model::ChatSearchFilter::Audio, "Audio"),
                ];
                for (kind, label) in filters {
                    let active = app.chat_search_filter == kind;
                    let fill = if active {
                        palette.accent.gamma_multiply(0.24)
                    } else if palette.is_liquid_glass() {
                        egui::Color32::from_white_alpha(16)
                    } else {
                        palette.surface_hover
                    };
                    let stroke = if active {
                        palette.accent.gamma_multiply(0.75)
                    } else if palette.is_liquid_glass() {
                        egui::Color32::from_white_alpha(30)
                    } else {
                        palette.outline
                    };
                    let color = if active {
                        palette.accent
                    } else {
                        palette.secondary
                    };
                    let chip = Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(1.0, stroke))
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(9, 3))
                        .show(ui, |ui| {
                            theme::text(
                                ui,
                                crate::i18n::gettext(app.locale, label).as_ref(),
                                theme::medium(11.5),
                                color,
                            );
                        });
                    if ui
                        .interact(
                            chip.response.rect,
                            ui.scope_id().with(("chat-search-filter", label)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        app.actions.push(Action::SetChatSearchFilter(kind));
                    }
                }
            });
            if let Some(day) = app.chat_search_day {
                ui.add_space(8.0);
                day_chip(app, ui, &palette, day);
            }
        });
    if app.chat_search_calendar {
        calendar_popup(app, ui, &palette, calendar_button);
    }
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, palette.outline),
    );
    if app.chat_search.trim().is_empty()
        && app.chat_search_day.is_none()
        && app.chat_search_filter == crate::model::ChatSearchFilter::All
    {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            // The whole sentence is translated, with the chat's name filled
            // in: word order differs between languages.
            let title = app
                .current_chat()
                .map(|chat| app.chat_title(chat))
                .unwrap_or_default();
            let hint =
                crate::i18n::gettext(app.locale, "Search messages with {}").replace("{}", &title);
            let line = widgets::line(
                ui,
                &hint,
                theme::regular(13.5),
                palette.dim,
                ui.available_width() - 28.0,
                2,
            );
            let (rect, _) = ui.allocate_exact_size(line.size(), Sense::hover());
            line.paint(ui, rect.min, palette.dim);
        });
        return;
    }
    if app.chat_search_hits.is_empty() {
        if app.chat_search_pending {
            ui.add_space(32.0);
            ui.vertical_centered(|ui| theme::spinner(ui, 22.0, palette.secondary));
        } else {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Search,
                &crate::i18n::gettext(app.locale, "No messages found"),
                &crate::i18n::gettext(app.locale, "Try another word or pick a different day."),
            );
        }
        return;
    }
    // Taken for the frame rather than cloned: the rows only push actions.
    let hits = std::mem::take(&mut app.chat_search_hits);
    let query = app.chat_search.trim().to_owned();
    egui::ScrollArea::vertical()
        .id_salt("chat-search-hits")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (index, hit) in hits.iter().enumerate() {
                let selected = app.chat_search_selected == Some(index);
                if hit_row(app, ui, hit, &query, selected, scroll_to == Some(index)) {
                    app.chat_search_selected = Some(index);
                    picked = true;
                }
            }
            if app.chat_search_truncated {
                // The list is capped, so say so rather than dropping the rest
                // without a word.
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    let notice = crate::i18n::gettext(
                        app.locale,
                        "Only the newest {} matches are listed. Narrow the search or pick a day.",
                    )
                    .replace("{}", &hits.len().to_string());
                    let line = widgets::line(
                        ui,
                        &notice,
                        theme::regular(12.0),
                        palette.dim,
                        ui.available_width() - 14.0,
                        3,
                    );
                    let (rect, _) = ui.allocate_exact_size(line.size(), Sense::hover());
                    line.paint(ui, rect.min, palette.dim);
                });
                ui.add_space(8.0);
                // An id of its own: one counted from the rows above would change
                // as the list grows, and the keyboard would lose the button.
                let fixed = egui::UiBuilder::new().scope_id(egui::Id::unique("chat-search-more"));
                ui.scope_builder(fixed, |ui| {
                    ui.vertical_centered(|ui| {
                        let label = crate::i18n::gettext(app.locale, "Show older matches");
                        if theme::soft_button(ui, &palette, None, &label, false)
                            .tab_stop(Stop::ChatSearchMore)
                            .clicked()
                        {
                            app.actions.push(Action::MoreChatHits);
                        }
                    });
                });
            }
            ui.add_space(8.0);
        });
    app.chat_search_hits = hits;
    if picked && overlay {
        // Folded, not closed: the query, day and results wait for the
        // header's Search or Ctrl+F.
        app.chat_search_open = false;
        app.chat_search_calendar = false;
    }
}

/// Walks the results from the search field: the arrows move through them
/// and Enter opens the one reached, or the newest. Returns the row to bring
/// into view, and whether one was opened.
fn keyboard(app: &mut App, ui: &egui::Ui) -> (Option<usize>, bool) {
    let focused = ui.memory(|memory| memory.has_focus(field_id()));
    if !focused || app.chat_search_calendar {
        return (None, false);
    }
    // Taken before the field sees them: a single-line field would give up
    // its focus on Enter.
    let (down, up, enter) = ui.input_mut(|input| {
        (
            input.consume_key(Modifiers::NONE, Key::ArrowDown),
            input.consume_key(Modifiers::NONE, Key::ArrowUp),
            input.consume_key(Modifiers::NONE, Key::Enter),
        )
    });
    let count = app.chat_search_hits.len();
    if count == 0 {
        return (None, false);
    }
    let before = app.chat_search_selected;
    let mut selected = before;
    if down {
        selected = Some(selected.map_or(0, |index| (index + 1).min(count - 1)));
    }
    if up {
        selected = selected.map(|index| index.saturating_sub(1));
    }
    if enter {
        let index = selected.unwrap_or(0).min(count - 1);
        selected = Some(index);
        let hit = &app.chat_search_hits[index];
        app.actions.push(Action::OpenMessage {
            chat: hit.chat.clone(),
            message: hit.id.clone(),
        });
    }
    app.chat_search_selected = selected;
    (selected.filter(|_| selected != before), enter)
}

/// The picked day: clicking it opens the calendar on it, and the cross
/// beside it clears it.
fn day_chip(app: &mut App, ui: &mut egui::Ui, palette: &Palette, day: Date) {
    ui.horizontal(|ui| {
        let label = util::short_date(app.locale, day);
        let chip = widgets::filter_chip(ui, palette, &label, 0, true);
        let change = crate::i18n::gettext(app.locale, "Filter by date");
        chip.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                format!("{change}: {}", util::long_date(app.locale, day)),
            )
        });
        if chip
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            app.chat_search_month = day;
            app.chat_search_calendar = true;
        }
        let clear = crate::i18n::gettext(app.locale, "Clear the day filter");
        if theme::icon_button(ui, Icon::X, 14.0, palette.secondary, palette.text, &clear)
            .tab_stop(Stop::ChatSearchDay)
            .clicked()
        {
            app.actions.push(Action::SetChatSearchDay(None));
        }
    });
}

/// The day filter floats under its icon and closes on a click elsewhere.
fn calendar_popup(app: &mut App, ui: &egui::Ui, palette: &Palette, button: Rect) {
    let id = egui::Id::unique("chat-search-calendar");
    let width = CELL * 7.0 + 24.0;
    let screen = ui.ctx().content_rect();
    let x = button
        .left()
        .min(screen.right() - width - 8.0)
        .max(screen.left() + 8.0);
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(x, button.bottom() + 4.0))
        .show(ui.ctx(), |ui| {
            super::menu_fx::note(ui);
            let mut frame = widgets::menu_frame(palette).inner_margin(Margin::same(12));
            if !palette.is_liquid_glass() {
                frame = frame.fill(palette.surface);
            }
            frame.show(ui, |ui| {
                    ui.set_width(CELL * 7.0);
                    month_header(app, ui, palette);
                    ui.add_space(6.0);
                    month_grid(app, ui, palette);
                });
        });
    let popup = area.response.rect;
    let clicked_outside = ui.ctx().input(|input| {
        input.pointer.button_clicked(egui::PointerButton::Primary)
            && input
                .pointer
                .interact_pos()
                .or(input.pointer.latest_pos())
                .is_some_and(|pos| !popup.contains(pos) && !button.contains(pos))
    });
    if clicked_outside {
        app.chat_search_calendar = false;
    }
}

fn month_header(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let month = app.chat_search_month;
    let current = util::today();
    let latest = (month.year(), month.month()) >= (current.year(), current.month());
    let rtl = app.locale.rtl();
    super::mirror::horizontal(ui, rtl, |ui| {
        theme::text(
            ui,
            util::month_heading(app.locale, month),
            theme::medium(14.5),
            palette.text,
        );
        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
            // Nothing has been said in a month still to come.
            if !latest
                && theme::icon_button(
                    ui,
                    super::mirror::icon(Icon::ChevronRight, rtl),
                    16.0,
                    palette.secondary,
                    palette.text,
                    &crate::i18n::gettext(app.locale, "Next month"),
                )
                .clicked()
            {
                app.chat_search_month = month_step(month, 1);
            }
            if theme::icon_button(
                ui,
                super::mirror::icon(Icon::ChevronLeft, rtl),
                16.0,
                palette.secondary,
                palette.text,
                &crate::i18n::gettext(app.locale, "Previous month"),
            )
            .clicked()
            {
                app.chat_search_month = month_step(month, -1);
            }
        });
    });
}

fn month_grid(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let month = app.chat_search_month;
    let today = util::today();
    let block = CELL * 7.0;
    let head = 18.0;
    let height = head + 4.0 + CELL * 6.0;
    let (rect, _) = ui.allocate_exact_size(vec2(block, height), Sense::hover());
    let top = rect.top() + head + 4.0;
    // The week runs in the reading direction: Monday on the right, mirrored.
    let rtl = app.locale.rtl();
    let column = |day: usize| {
        let day = if rtl { 6 - day } else { day };
        rect.left() + CELL * day as f32 + CELL / 2.0
    };
    for (offset, name) in util::weekday_headings(app.locale).iter().enumerate() {
        ui.painter().bidi_text(
            pos2(column(offset), rect.top() + head / 2.0),
            Align2::CENTER_CENTER,
            name,
            theme::regular(11.0),
            palette.dim,
        );
    }
    let first = month.first_of_month();
    let lead = usize::try_from(first.weekday().to_monday_zero_offset()).unwrap_or(0);
    for day in 1..=first.days_in_month() {
        let Ok(date) = Date::new(month.year(), month.month(), day) else {
            continue;
        };
        let index = lead + usize::try_from(day - 1).unwrap_or(0);
        let cell = Rect::from_center_size(
            pos2(
                column(index % 7),
                top + CELL * (index / 7) as f32 + CELL / 2.0,
            ),
            Vec2::splat(CELL),
        );
        let future = date > today;
        let response = ui.interact(
            cell,
            egui::Id::unique(("chat-search-day", month.year(), month.month(), day)),
            if future {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        let selected = app.chat_search_day == Some(date);
        // Reachable and announced like every other button: the keyboard walks
        // to each day and a screen reader reads the date it picks.
        theme::reveal_focus(&response);
        theme::focus_outline(ui, response.id, cell.shrink(1.0), CELL / 2.0);
        let label = util::long_date(app.locale, date);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, !future, selected, &label)
        });
        let radius = CELL / 2.0 - 1.0;
        if selected {
            ui.painter()
                .circle_filled(cell.center(), radius, palette.accent);
        } else if response.hovered() && !future {
            ui.painter()
                .circle_filled(cell.center(), radius, palette.surface_hover);
        } else if date == today {
            ui.painter().circle_stroke(
                cell.center(),
                radius,
                Stroke::new(1.0, palette.surface_active),
            );
        }
        let colour = if selected {
            palette.on_accent
        } else if future {
            palette.dim
        } else {
            palette.text
        };
        ui.painter().bidi_text(
            cell.center(),
            Align2::CENTER_CENTER,
            day.to_string(),
            theme::regular(13.0),
            colour,
        );
        if response.clicked() {
            // A second click on the picked day clears it.
            let next = if selected { None } else { Some(date) };
            app.actions.push(Action::SetChatSearchDay(next));
        }
        if !future {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }
}

fn month_step(month: Date, direction: i32) -> Date {
    let (year, number) = if direction < 0 {
        if month.month() == 1 {
            (month.year() - 1, 12)
        } else {
            (month.year(), month.month() - 1)
        }
    } else if month.month() == 12 {
        (month.year() + 1, 1)
    } else {
        (month.year(), month.month() + 1)
    };
    Date::new(year, number, 1).unwrap_or(month)
}

/// Where a search result's row keeps its widget id, by its message, for
/// scripted demos.
#[cfg(any(test, feature = "demo"))]
pub(crate) fn hit_row_id(message: &str) -> egui::Id {
    egui::Id::unique(("chat-search-hit", message))
}

/// One result: when it was said, and the line that matched, with who said
/// it in a group. Returns whether it was clicked.
fn hit_row(
    app: &mut App,
    ui: &mut egui::Ui,
    hit: &Message,
    query: &str,
    selected: bool,
    scroll_to: bool,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    #[cfg(any(test, feature = "demo"))]
    ui.ctx()
        .data_mut(|data| data.insert_temp(hit_row_id(&hit.id), response.id));
    if scroll_to {
        response.scroll_to_me(None);
    }
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect.shrink(2.0), 6.0);
    response.widget_info(|| {
        let stamp = util::chat_stamp(app.locale, hit.timestamp);
        let (line, who) = hit_line(app, hit, query);
        let text = match &who {
            Some(who) => format!("{stamp}, {who}: {line}"),
            None => format!("{stamp}, {line}"),
        };
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, text)
    });
    // The list can hold many pages, so a row out of sight is put into words
    // only when a screen reader asks for them, above.
    if ui.is_rect_visible(rect) {
        paint_hit(app, ui, hit, query, selected, rect, &response);
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        app.actions.push(Action::OpenMessage {
            chat: hit.chat.clone(),
            message: hit.id.clone(),
        });
        return true;
    }
    false
}

/// The line of a result the query matched, and who said it in a group.
fn hit_line(app: &App, hit: &Message, query: &str) -> (String, Option<String>) {
    // The preview comes from the line the query matched: the archive searches
    // the whole text, so a hit on a later line would otherwise preview a first
    // line the query is nowhere in.
    let line = hit
        .text_matching(query)
        .unwrap_or_else(|| hit.summary_in(app.locale));
    let line = app.preview_line(&line, hit);
    let who = if hit.from_me {
        None
    } else if ChatKind::from_id(&hit.chat) == ChatKind::Group {
        let sender = app.display_name_or(&hit.sender, hit.sender_name.as_deref());
        Some(
            sender
                .split_whitespace()
                .next()
                .unwrap_or(&sender)
                .to_owned(),
        )
    } else {
        None
    };
    (line, who)
}

/// Paints one result inside `rect`.
fn paint_hit(
    app: &App,
    ui: &mut egui::Ui,
    hit: &Message,
    query: &str,
    selected: bool,
    rect: Rect,
    response: &egui::Response,
) {
    let palette = app.palette;
    let stamp = util::chat_stamp(app.locale, hit.timestamp);
    let (line, who) = hit_line(app, hit, query);
    let (snippet, found) = snippet(&line, query);
    let rtl = super::mirror::rtl(ui.ctx());
    super::mirror::mirrored(ui, rtl, |ui| {
        // Highlighted like a chat-list row; the cards keep hits apart, so
        // no rule runs between them.
        if selected {
            super::widgets::row_highlight(ui, &palette, rect, palette.surface_active);
        } else if response.hovered() {
            super::widgets::row_highlight(ui, &palette, rect, palette.surface_hover);
        }
        let left = rect.left() + 16.0;
        let right = rect.right() - 16.0;
        ui.painter().bidi_text(
            pos2(left, rect.top() + 10.0),
            Align2::LEFT_TOP,
            &stamp,
            theme::regular(11.5),
            palette.dim,
        );
        let line_y = rect.top() + 30.0;
        let mut x = left;
        if hit.from_me {
            let ticks = Rect::from_center_size(pos2(x + 8.0, line_y + 9.0), Vec2::splat(16.0));
            widgets::ticks(ui, &palette, ticks, hit.status);
            x += 20.0;
        } else if let Some(who) = &who {
            let name = widgets::line(
                ui,
                &super::chats::sender_prefix(app.locale, who),
                theme::regular(13.5),
                palette.dim,
                (right - x) * 0.5,
                1,
            );
            name.paint(ui, pos2(x, line_y), palette.dim);
            x += name.size().x;
        }
        // The snippet's pieces keep their order, as one line.
        super::mirror::unit(ui, || {
            paint_snippet(
                ui,
                pos2(x, line_y),
                (right - x).max(0.0),
                &snippet,
                &found,
                &palette,
            );
        });
    });
}

/// The part of `line` a one-line preview shows, and where the words of
/// `query` sit in it. A match deep in a long line keeps a little context
/// before it behind an ellipsis, so it is not cut off at the end.
fn snippet(line: &str, query: &str) -> (String, Vec<Range<usize>>) {
    let found = find_words(line, query);
    let Some(first) = found.first().map(|range| range.start) else {
        return (line.to_owned(), found);
    };
    let before = line[..first].chars().count();
    if before <= LEAD {
        return (line.to_owned(), found);
    }
    // Start at a word within the lead when there is one.
    let skip = before - LEAD;
    let mut start = line
        .char_indices()
        .nth(skip)
        .map_or(first, |(index, _)| index);
    if let Some(space) = line[start..first].find(char::is_whitespace) {
        start += space;
    }
    let kept = line[start..].trim_start();
    let start = line.len() - kept.len();
    let ellipsis = '…'.len_utf8();
    let found = found
        .into_iter()
        .map(|range| range.start - start + ellipsis..range.end - start + ellipsis)
        .collect();
    (format!("…{kept}"), found)
}

/// Where each word of `query` first appears in `text`, ignoring case and
/// accents as `util::search_key` does, as byte ranges of `text` in order,
/// merged where they overlap. Folding can change a letter's length, so
/// `text` is folded once, letter by letter, remembering where each folded
/// byte came from: ß compares as ss, so "WEISS" finds "Weiß", and "voce"
/// finds "Você". Accents written as separate marks stay inside the range.
fn find_words(text: &str, query: &str) -> Vec<Range<usize>> {
    let mut folded = String::with_capacity(text.len());
    // For each byte of `folded`, where its letter starts in `text`.
    let mut origin = Vec::with_capacity(text.len());
    for (at, letter) in text.char_indices() {
        if letter.is_ascii() {
            folded.push(letter.to_ascii_lowercase());
        } else {
            folded.push_str(&crate::util::search_key(letter.encode_utf8(&mut [0; 4])));
        }
        origin.resize(folded.len(), at);
    }
    let mut ranges: Vec<Range<usize>> = crate::util::search_terms(query)
        .iter()
        .filter_map(|word| {
            // A match can begin or end inside a letter that folds to several,
            // such as the second s of a ß: "se" in "Straße", "weis" in "Weiß".
            let found = folded.find(word.as_str())?;
            let after = found + word.len();
            let last = origin[after - 1];
            let last_end = last + text[last..].chars().next().map_or(0, char::len_utf8);
            // Letters that fold to nothing, such as separate marks, belong to
            // the letter before them, so the range runs to the next letter
            // that does not.
            let end = origin[after..]
                .iter()
                .copied()
                .find(|&next| next >= last_end)
                .unwrap_or(text.len());
            Some(origin[found]..end)
        })
        .collect();
    ranges.sort_by_key(|range| range.start);
    ranges.dedup_by(|next, kept| {
        let overlap = next.start < kept.end;
        if overlap {
            kept.end = kept.end.max(next.end);
        }
        overlap
    });
    ranges
}

/// One line of preview with the matches in bold, colour emoji, and
/// right-to-left runs in reading order.
fn paint_snippet(
    ui: &egui::Ui,
    pos: egui::Pos2,
    width: f32,
    text: &str,
    found: &[Range<usize>],
    palette: &Palette,
) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let plain = egui::TextFormat::simple(theme::regular(13.5), palette.secondary);
    let strong = egui::TextFormat::simple(theme::semibold(13.5), palette.text);
    let mut placements = Vec::new();
    let mut append = |part: &str, format: &egui::TextFormat| {
        if !part.is_empty() {
            emoji::append(ui, &mut job, &mut placements, part, format);
        }
    };
    let mut at = 0;
    for range in found {
        append(&text[at..range.start], &plain);
        append(&text[range.clone()], &strong);
        at = range.end;
    }
    append(&text[at..], &plain);
    let galley = bidi::layout_job(ui, job);
    ui.painter().galley(pos, galley.clone(), palette.secondary);
    emoji::paint(ui, &galley, pos, &placements);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_slide_reverses_from_the_visible_width() {
        let ctx = egui::Context::default();
        let start: f64 = 1.0;
        ctx.data_mut(|data| data.insert_temp(pane_slide_id("chat-info-pane"), start));
        for elapsed in [0.05, 0.15, 0.5] {
            let now = start + elapsed;
            let end = close_at(&ctx, "chat-info-pane", now);
            assert_eq!(slide_fraction(end - now), slide_fraction(elapsed));
            assert!(slide_fraction(end - now - 0.025) < slide_fraction(elapsed));
            assert_eq!(slide_fraction(0.0), 0.0);
        }
        mark_closed(&ctx, "chat-info-pane");
        assert_eq!(close_at(&ctx, "chat-info-pane", 2.0), 2.0);
    }

    #[test]
    fn months_step_across_the_year_boundary() {
        let december = Date::new(2026, 12, 1).expect("a date");
        assert_eq!(month_step(december, 1).month(), 1);
        assert_eq!(month_step(december, 1).year(), 2027);
        let january = Date::new(2026, 1, 1).expect("a date");
        assert_eq!(month_step(january, -1).month(), 12);
        assert_eq!(month_step(january, -1).year(), 2025);
    }

    fn first_match(text: &str, query: &str) -> Option<Range<usize>> {
        find_words(text, query).first().cloned()
    }

    #[test]
    fn every_word_is_found_in_the_order_of_the_line() {
        let found = |text: &str, query: &str| -> Vec<String> {
            let (shown, found) = snippet(text, query);
            found.into_iter().map(|at| shown[at].to_owned()).collect()
        };
        assert_eq!(
            found("O boleto de MARÇO já foi", "marco boleto"),
            ["boleto", "MARÇO"]
        );
        // Words that overlap are one match.
        assert_eq!(found("ana banana", "ban nana"), ["banana"]);
        assert_eq!(found("The engine", "engine ENGINE"), ["engine"]);
        // Behind an ellipsis, each range still covers its word.
        let line = "We talked for a very long time about everything before the engine failed";
        assert_eq!(found(line, "failed engine"), ["engine", "failed"]);
    }

    #[test]
    fn a_match_is_found_whatever_its_case_and_letters() {
        assert_eq!(first_match("The Engine room", "engine"), Some(4..10));
        assert_eq!(first_match("ÜBER alles", "über"), Some(0..5));
        assert_eq!(first_match("Herr Weiß", "WEISS"), Some(5..10));
        assert_eq!(first_match("Weiß", "weis"), Some(0..5));
        assert_eq!(first_match("Straße", "se"), Some(4..7));
        assert_eq!(first_match("STRASSE", "straße"), Some(0..7));
        // "İ" lowercases to two characters; the range still covers the
        // original letter.
        assert_eq!(first_match("İstanbul", "i\u{307}s"), Some(0..3));
        assert_eq!(first_match("مرحبا بالعالم", "بالعالم"), Some(11..25));
        assert_eq!(first_match("nothing here", "engine"), None);
        assert_eq!(first_match("anything", "  "), None);
    }

    #[test]
    fn a_match_is_found_whatever_its_accents() {
        assert_eq!(first_match("Você vem?", "voce"), Some(0..5));
        assert_eq!(first_match("na AÇÃO de hoje", "acao"), Some(3..9));
        assert_eq!(first_match("um cafe", "café"), Some(3..7));
        // An accent written as its own mark stays with its letter.
        assert_eq!(first_match("Cafe\u{301} aberto", "cafe"), Some(0..6));
        assert_eq!(first_match("Ñandú", "nandu"), Some(0..7));
        // A lone accent finds nothing rather than every letter.
        assert_eq!(first_match("Você", "\u{301}"), None);
        // A query that starts with one does not start the match on a space.
        assert_eq!(
            first_match("The Engine room", "\u{301} engine"),
            Some(4..10)
        );
    }

    #[test]
    fn a_query_starting_with_a_lone_accent_previews_like_one_without() {
        let line = "We talked for a very long time about everything before the engine failed";
        assert_eq!(snippet(line, "\u{301} engine"), snippet(line, "engine"));
    }

    #[test]
    fn a_match_deep_in_a_long_line_keeps_a_little_context() {
        let line = "We talked for a very long time about everything before the engine failed";
        let (shown, found) = snippet(line, "engine");
        let found = found.first().cloned().expect("a match");
        assert!(shown.starts_with('…'), "{shown}");
        assert_eq!(&shown[found.clone()], "engine");
        let lead = shown[..found.start].chars().count();
        assert!(lead <= LEAD + 1, "{lead} characters before the match");
        assert_eq!(shown, "…before the engine failed", "from a word");
        // A match near the start shows the line as it is.
        let (shown, found) = snippet("The engine failed", "engine");
        assert_eq!(shown, "The engine failed");
        assert_eq!(found.first(), Some(&(4..10)));
        // Emoji and right-to-left text keep their characters whole.
        let (shown, found) = snippet("🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉 party 🎉", "party");
        assert_eq!(&shown[found[0].clone()], "party");
        let (shown, found) = snippet("שלום לכולם, היום נדבר הרבה מאוד על המנוע החדש", "המנוע");
        assert_eq!(&shown[found[0].clone()], "המנוע");
    }

    /// The search pane with `count` matches for "engine".
    fn list_matches(app: &mut App, count: i64) {
        app.chat_search = "engine".into();
        app.chat_search_hits = (0..count)
            .map(|index| Message {
                id: format!("m{index:03}"),
                chat: "1@s.whatsapp.net".into(),
                sender: "1@s.whatsapp.net".into(),
                sender_name: None,
                from_me: false,
                timestamp: 1_000 - index,
                content: crate::model::Content::text(format!("the engine, note m{index:03}")),
                status: crate::model::Delivery::None,
                delivered_at: None,
                read_at: None,
                quoted: None,
                reactions: Vec::new(),
                history_order: None,
                edited: false,
                mentions: Vec::new(),
                forwarded: false,
                thumbnail: None,
            })
            .collect();
    }

    fn search_frame(app: &mut App, ctx: &egui::Context) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(380.0, 600.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| search(app, ui, false));
            },
        );
        output.textures_delta.clear();
        output
    }

    /// A list of many pages paints only the rows in sight, and a screen
    /// reader still hears the rest (#1665).
    #[test]
    fn results_out_of_sight_are_named_but_not_painted() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let ctx = egui::Context::default();
        app.attach(&ctx);
        list_matches(&mut app, 400);
        ctx.enable_accesskit();
        let output = search_frame(&mut app, &ctx);
        let named = output
            .platform_output
            .accesskit_update
            .expect("an accessibility tree")
            .nodes
            .iter()
            .filter(|(_, node)| node.label().is_some_and(|label| label.contains("note m")))
            .count();
        assert_eq!(named, 400, "every result has a label");
        let painted = output
            .shapes
            .iter()
            .filter(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => text.galley.text().contains("engine"),
                _ => false,
            })
            .count();
        assert!((5..=30).contains(&painted), "{painted} rows were painted");
    }

    /// Listing another page leaves the keyboard on **Show older matches**, so
    /// it can be pressed again (#1665).
    #[test]
    fn show_older_matches_keeps_the_keyboard_when_the_list_grows() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let ctx = egui::Context::default();
        app.attach(&ctx);
        list_matches(&mut app, 80);
        app.chat_search_truncated = true;
        search_frame(&mut app, &ctx);
        let more = super::super::focus::stops(&ctx)
            .into_iter()
            .find_map(|(stop, id)| (stop == Stop::ChatSearchMore).then_some(id))
            .expect("the button");
        ctx.memory_mut(|memory| memory.request_focus(more));
        search_frame(&mut app, &ctx);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(more));
        list_matches(&mut app, 160);
        for _ in 0..3 {
            search_frame(&mut app, &ctx);
        }
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(more));
        assert!(super::super::focus::focused(&ctx, Stop::ChatSearchMore));
    }
}
