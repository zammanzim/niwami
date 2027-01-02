//! Unified Media rail page combining locally cached Chat and Status (SW) media.
//!
//! Uses a chat-list-style left sidebar (`All media` pinned above per-person and
//! per-group rows) and a date-grouped right-hand gallery with source/sort menus,
//! multi-select cache cleanup, and an inline preview lightbox.

use std::collections::{BTreeMap, HashMap};

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, Rect, Sense, Stroke, Vec2,
    pos2, vec2,
};

use super::{glass, widgets};
use crate::app::App;
use crate::bidi::PainterExt as _;
use crate::i18n::{Locale, gettext};
use crate::model::{
    Action, ChatId, LibraryMediaItem, MediaFilter, MediaKind, MediaSort, MediaSource,
    MediaSourceFilter,
};
use crate::theme::{self, Icon, Palette};

const GAP: f32 = 10.0;
const CARD_RADIUS: u8 = 14;

struct OwnerRow {
    id: ChatId,
    name: String,
    picture: Option<std::path::PathBuf>,
    count: usize,
    total_bytes: u64,
    has_chat: bool,
    has_status: bool,
    latest: i64,
}

fn matches_filters(
    item: &LibraryMediaItem,
    owner_name: &str,
    query: &str,
    filter: MediaFilter,
    source_filter: MediaSourceFilter,
    owner: Option<&str>,
) -> bool {
    if let Some(only) = owner
        && item.owner != only
    {
        return false;
    }
    match filter {
        MediaFilter::All => {}
        MediaFilter::Photos if item.kind != MediaKind::Photo => return false,
        MediaFilter::Videos if item.kind != MediaKind::Video => return false,
        MediaFilter::Docs if item.kind != MediaKind::Document => return false,
        MediaFilter::Status if item.source != MediaSource::Status => return false,
        _ => {}
    }
    match source_filter {
        MediaSourceFilter::All => {}
        MediaSourceFilter::Chat => {
            if item.source != MediaSource::Chat {
                return false;
            }
        }
        MediaSourceFilter::Status => {
            if item.source != MediaSource::Status {
                return false;
            }
        }
    }
    if !query.is_empty() {
        let name_hit = owner_name.to_ascii_lowercase().contains(query);
        let file_hit = item.file_name.to_ascii_lowercase().contains(query);
        let cap_hit = item
            .caption
            .as_deref()
            .is_some_and(|c| c.to_ascii_lowercase().contains(query));
        if !(name_hit || file_hit || cap_hit) {
            return false;
        }
    }
    true
}

fn owner_display_name(app: &App, item: &LibraryMediaItem) -> String {
    if let Some(chat) = app.chat(&item.owner) {
        return app.chat_title(chat);
    }
    app.display_name_or(&item.owner, item.sender_name.as_deref())
}

fn card_accent(item: &LibraryMediaItem) -> (Color32, Color32) {
    let mut hash: u32 = 2166136261;
    for b in item.key.bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    let palette = [
        (Color32::from_rgb(0x0e, 0xa5, 0xe9), Color32::from_rgb(0x1e, 0x3a, 0x8a)),
        (Color32::from_rgb(0x63, 0x66, 0xf1), Color32::from_rgb(0x31, 0x2e, 0x81)),
        (Color32::from_rgb(0x10, 0xb9, 0x81), Color32::from_rgb(0x06, 0x4e, 0x3b)),
        (Color32::from_rgb(0xec, 0x48, 0x99), Color32::from_rgb(0x83, 0x18, 0x43)),
        (Color32::from_rgb(0xf5, 0x9e, 0x0b), Color32::from_rgb(0x92, 0x40, 0x0e)),
        (Color32::from_rgb(0x8b, 0x5c, 0xf6), Color32::from_rgb(0x4c, 0x1d, 0x95)),
    ];
    palette[(hash as usize) % palette.len()]
}

fn file_extension(name: &str) -> String {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_uppercase())
        .filter(|e| !e.is_empty() && e.len() <= 5)
        .unwrap_or_else(|| "FILE".to_owned())
}

fn source_summary(locale: Locale, has_chat: bool, has_status: bool) -> String {
    match (has_chat, has_status) {
        (true, true) => gettext(locale, "Chat & SW").into_owned(),
        (false, true) => gettext(locale, "SW only").into_owned(),
        _ => gettext(locale, "Chat").into_owned(),
    }
}

fn paint_source_pill(ui: &egui::Ui, top_right: egui::Pos2, source: MediaSource) {
    let (label, fill, border, fg) = match source {
        MediaSource::Status => (
            "SW",
            Color32::from_rgba_unmultiplied(16, 185, 129, 110),
            Color32::from_rgba_unmultiplied(110, 231, 183, 150),
            Color32::from_rgb(0xd1, 0xfa, 0xe5),
        ),
        MediaSource::Chat => (
            "Chat",
            Color32::from_rgba_unmultiplied(15, 23, 42, 148),
            Color32::from_rgba_unmultiplied(255, 255, 255, 65),
            Color32::from_rgb(0xe2, 0xe8, 0xf0),
        ),
    };
    let galley = ui
        .painter()
        .bidi_layout_no_wrap(label.to_owned(), theme::semibold(10.5), fg);
    let pad = vec2(6.0, 2.5);
    let size = galley.size() + pad * 2.0;
    let rect = Rect::from_min_size(pos2(top_right.x - size.x, top_right.y), size);
    let corners = CornerRadius::same((size.y * 0.5).round() as u8);
    ui.painter().rect_filled(rect, corners, fill);
    ui.painter()
        .rect_stroke(rect, corners, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    ui.painter().galley(rect.min + pad, galley, fg);
}

fn paint_bottom_scrim(ui: &egui::Ui, card: Rect, left_text: &str, right_text: &str) {
    let strip = Rect::from_min_max(
        pos2(card.left() + 6.0, card.bottom() - 27.0),
        pos2(card.right() - 6.0, card.bottom() - 6.0),
    );
    let corners = CornerRadius::same(9);
    ui.painter()
        .rect_filled(strip, corners, Color32::from_black_alpha(150));

    let text_rect = strip.shrink2(vec2(7.0, 2.0));
    let right_galley = ui.painter().bidi_layout_no_wrap(
        right_text.to_owned(),
        theme::medium(10.5),
        Color32::from_white_alpha(210),
    );
    let right_pos = pos2(
        text_rect.right() - right_galley.size().x,
        text_rect.center().y - right_galley.size().y * 0.5,
    );
    let max_left = (right_pos.x - text_rect.left() - 6.0).max(0.0);
    if max_left > 16.0 {
        let mut job = egui::text::LayoutJob::simple_singleline(
            left_text.to_owned(),
            theme::medium(11.0),
            Color32::WHITE,
        );
        job.wrap.max_width = max_left;
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let left_galley = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(
                text_rect.left(),
                text_rect.center().y - left_galley.size().y * 0.5,
            ),
            left_galley,
            Color32::WHITE,
        );
    }
    ui.painter()
        .galley(right_pos, right_galley, Color32::from_white_alpha(210));
}

fn pill_fill(p: &Palette, active: bool) -> (Color32, Color32) {
    if p.is_liquid_glass() {
        if active {
            (
                p.accent.gamma_multiply(0.24),
                p.accent.gamma_multiply(0.75),
            )
        } else {
            (
                Color32::from_white_alpha(if p.dark { 22 } else { 150 }),
                glass::plate_stroke(glass::unavailable()).color,
            )
        }
    } else if active {
        (p.accent.gamma_multiply(0.18), p.accent)
    } else {
        (p.surface, p.outline)
    }
}

/// Chat-list-style left sidebar for the Media rail page.
pub fn list(app: &mut App, ui: &mut egui::Ui) {
    let p = app.palette;
    let locale = app.locale;
    let query = app.media_search.trim().to_ascii_lowercase();
    let filter = app.media_filter;
    let source_filter = app.media_source_filter;
    let selected_owner = app.media_owner.clone();

    // Filter chips (mirrors Chats list rhythm).
    Frame::NONE
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                for (chip, label) in [
                    (MediaFilter::All, "All"),
                    (MediaFilter::Photos, "Photos"),
                    (MediaFilter::Videos, "Videos"),
                    (MediaFilter::Docs, "Docs"),
                    (MediaFilter::Status, "SW"),
                ] {
                    if widgets::filter_chip(
                        ui,
                        &p,
                        &gettext(locale, label),
                        0,
                        filter == chip,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::SetMediaFilter(chip));
                    }
                }
            });
        });

    ui.add_space(4.0);

    // Aggregate per-owner rows and total cache usage.
    let mut all_count = 0usize;
    let mut all_bytes = 0u64;
    let mut all_latest = 0i64;
    let mut chat_total_bytes = 0u64;
    let mut status_total_bytes = 0u64;
    let mut total_cache_bytes = 0u64;

    let mut owner_names: HashMap<ChatId, String> = HashMap::new();
    let mut grouped: HashMap<ChatId, (usize, u64, bool, bool, i64)> = HashMap::new();

    for item in &app.media_items {
        total_cache_bytes = total_cache_bytes.saturating_add(item.size_bytes);
        match item.source {
            MediaSource::Chat => {
                chat_total_bytes = chat_total_bytes.saturating_add(item.size_bytes);
            }
            MediaSource::Status => {
                status_total_bytes = status_total_bytes.saturating_add(item.size_bytes);
            }
        }
        let name = owner_names
            .entry(item.owner.clone())
            .or_insert_with(|| owner_display_name(app, item))
            .clone();
        if !matches_filters(item, &name, &query, filter, source_filter, None) {
            continue;
        }
        all_count += 1;
        all_bytes = all_bytes.saturating_add(item.size_bytes);
        all_latest = all_latest.max(item.timestamp);
        let entry = grouped
            .entry(item.owner.clone())
            .or_insert((0, 0, false, false, 0));
        entry.0 += 1;
        entry.1 = entry.1.saturating_add(item.size_bytes);
        if item.source == MediaSource::Chat {
            entry.2 = true;
        } else {
            entry.3 = true;
        }
        entry.4 = entry.4.max(item.timestamp);
    }

    let mut owners: Vec<OwnerRow> = grouped
        .into_iter()
        .map(|(id, (count, total_bytes, has_chat, has_status, latest))| {
            let name = owner_names.remove(&id).unwrap_or_else(|| id.clone());
            let picture = app.avatar(&id);
            OwnerRow {
                id,
                name,
                picture,
                count,
                total_bytes,
                has_chat,
                has_status,
                latest,
            }
        })
        .collect();
    owners.sort_by(|a, b| b.latest.cmp(&a.latest).then_with(|| a.name.cmp(&b.name)));

    let footer_height = 68.0;
    let list_height = (ui.available_height() - footer_height).max(80.0);

    egui::ScrollArea::vertical()
        .id_salt(Id::unique(("media-people-list", &app.account().id)))
        .auto_shrink([false, false])
        .max_height(list_height)
        .show(ui, |ui| {
            Frame::NONE
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    // Pinned "All media" row.
                    let all_active = selected_owner.is_none();
                    if draw_all_row(ui, &p, locale, all_count, all_bytes, all_latest, all_active)
                        .clicked()
                    {
                        app.actions.push(Action::SelectMediaOwner(None));
                    }

                    // Thin separator.
                    let sep_w = (ui.available_width() - 16.0).max(0.0);
                    let (sep_rect, _) =
                        ui.allocate_exact_size(vec2(sep_w, 9.0), Sense::hover());
                    ui.painter().line_segment(
                        [
                            pos2(sep_rect.left() + 8.0, sep_rect.center().y),
                            pos2(sep_rect.right() - 8.0, sep_rect.center().y),
                        ],
                        Stroke::new(1.0, p.outline.gamma_multiply(0.6)),
                    );

                    if owners.is_empty() && !app.media_loaded {
                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(gettext(locale, "Scanning media…"))
                                    .font(theme::regular(13.0))
                                    .color(p.secondary),
                            );
                        });
                    } else if owners.is_empty() {
                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(gettext(locale, "No cached media"))
                                    .font(theme::regular(13.0))
                                    .color(p.secondary),
                            );
                        });
                    } else {
                        for row in &owners {
                            let active = selected_owner.as_deref() == Some(row.id.as_str());
                            if draw_owner_row(ui, &p, locale, row, active).clicked() {
                                app.actions
                                    .push(Action::SelectMediaOwner(Some(row.id.clone())));
                            }
                            ui.add_space(2.0);
                        }
                    }
                });
        });

    // Footer storage summary bar.
    let remaining = ui.available_height();
    if remaining > footer_height {
        ui.add_space(remaining - footer_height);
    }
    Frame::NONE
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            let line_y = ui.min_rect().top() - 10.0;
            ui.painter().line_segment(
                [
                    pos2(ui.max_rect().left() - 14.0, line_y),
                    pos2(ui.max_rect().right() + 14.0, line_y),
                ],
                Stroke::new(1.0, p.outline.gamma_multiply(0.65)),
            );
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(gettext(locale, "Local cache"))
                        .font(theme::regular(11.5))
                        .color(p.secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(crate::util::bytes(total_cache_bytes))
                            .font(theme::semibold(11.5))
                            .color(p.text),
                    );
                });
            });
            ui.add_space(5.0);
            let bar_w = ui.available_width();
            let (bar, _) = ui.allocate_exact_size(vec2(bar_w, 6.0), Sense::hover());
            let track = if p.dark {
                Color32::from_white_alpha(26)
            } else {
                Color32::from_black_alpha(24)
            };
            ui.painter().rect_filled(bar, 3.0, track);
            if total_cache_bytes > 0 {
                let chat_frac = (chat_total_bytes as f32 / total_cache_bytes as f32).clamp(0.0, 1.0);
                let sw_frac = (status_total_bytes as f32 / total_cache_bytes as f32).clamp(0.0, 1.0);
                let chat_w = bar.width() * chat_frac;
                if chat_w > 1.0 {
                    ui.painter().rect_filled(
                        Rect::from_min_size(bar.min, vec2(chat_w, bar.height())),
                        3.0,
                        p.accent,
                    );
                }
                let sw_w = bar.width() * sw_frac;
                if sw_w > 1.0 {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            pos2(bar.left() + chat_w, bar.top()),
                            vec2(sw_w.min(bar.width() - chat_w), bar.height()),
                        ),
                        3.0,
                        Color32::from_rgb(0x10, 0xb9, 0x81),
                    );
                }
            }
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let dot = |ui: &mut egui::Ui, c: Color32, text: &str| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, c);
                    ui.label(
                        egui::RichText::new(text)
                            .font(theme::regular(11.0))
                            .color(p.secondary),
                    );
                };
                dot(ui, p.accent, "Chat");
                ui.add_space(6.0);
                dot(ui, Color32::from_rgb(0x10, 0xb9, 0x81), "SW");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let btn = ui
                        .add(
                            egui::Label::new(
                                egui::RichText::new(gettext(locale, "Open folder"))
                                    .font(theme::medium(11.0))
                                    .color(p.accent),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if btn.clicked() {
                        app.actions.push(Action::OpenMediaFolder);
                    }
                });
            });
        });
}

fn draw_all_row(
    ui: &mut egui::Ui,
    p: &Palette,
    locale: Locale,
    count: usize,
    total_bytes: u64,
    latest: i64,
    active: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 62.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    paint_row_bg(ui, p, rect, active, resp.hovered());

    let av_rect = Rect::from_center_size(pos2(rect.left() + 31.0, rect.center().y), Vec2::splat(42.0));
    ui.painter()
        .circle_filled(av_rect.center(), 21.0, p.accent.gamma_multiply(0.20));
    theme::paint_icon(ui, Icon::Grid, av_rect, 19.0, p.accent);

    let text_left = av_rect.right() + 12.0;
    let text_right = rect.right() - 10.0;
    let stamp = if latest > 0 {
        crate::util::chat_stamp(locale, latest)
    } else {
        String::new()
    };
    let size_text = crate::util::bytes(total_bytes);
    let sub = format!("{count} · {}", gettext(locale, "Chat & SW"));
    paint_row_texts(
        ui,
        p,
        text_left,
        text_right,
        rect.center().y,
        &gettext(locale, "All media"),
        &stamp,
        &sub,
        &size_text,
    );
    resp
}

fn draw_owner_row(
    ui: &mut egui::Ui,
    p: &Palette,
    locale: Locale,
    row: &OwnerRow,
    active: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 62.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    paint_row_bg(ui, p, rect, active, resp.hovered());

    let av_rect = Rect::from_center_size(pos2(rect.left() + 31.0, rect.center().y), Vec2::splat(42.0));
    widgets::paint_avatar(ui, p, av_rect, &row.name, &row.id, row.picture.as_deref());

    let text_left = av_rect.right() + 12.0;
    let text_right = rect.right() - 10.0;
    let stamp = if row.latest > 0 {
        crate::util::chat_stamp(locale, row.latest)
    } else {
        String::new()
    };
    let size_text = crate::util::bytes(row.total_bytes);
    let sub = format!(
        "{} · {}",
        row.count,
        source_summary(locale, row.has_chat, row.has_status)
    );
    paint_row_texts(
        ui,
        p,
        text_left,
        text_right,
        rect.center().y,
        &row.name,
        &stamp,
        &sub,
        &size_text,
    );
    resp
}

fn paint_row_bg(ui: &egui::Ui, p: &Palette, rect: Rect, active: bool, hovered: bool) {
    let corners = CornerRadius::same(12);
    if active {
        let fill = if p.is_liquid_glass() {
            Color32::from_white_alpha(if p.dark { 34 } else { 150 })
        } else {
            p.surface_active
        };
        ui.painter().rect_filled(rect, corners, fill);
        if p.is_liquid_glass() {
            ui.painter().rect_stroke(
                rect,
                corners,
                glass::plate_stroke(glass::unavailable()),
                egui::StrokeKind::Inside,
            );
        }
    } else if hovered {
        let fill = if p.is_liquid_glass() {
            Color32::from_white_alpha(if p.dark { 18 } else { 90 })
        } else {
            p.surface_hover
        };
        ui.painter().rect_filled(rect, corners, fill);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_row_texts(
    ui: &egui::Ui,
    p: &Palette,
    left: f32,
    right: f32,
    cy: f32,
    title: &str,
    stamp: &str,
    subtitle: &str,
    size_text: &str,
) {
    let stamp_g = ui
        .painter()
        .bidi_layout_no_wrap(stamp.to_owned(), theme::regular(11.0), p.secondary);
    let size_g = ui
        .painter()
        .bidi_layout_no_wrap(size_text.to_owned(), theme::regular(11.0), p.secondary);
    let max_title = (right - left - stamp_g.size().x - 8.0).max(20.0);
    let max_sub = (right - left - size_g.size().x - 8.0).max(20.0);

    let mut title_job = egui::text::LayoutJob::simple_singleline(
        title.to_owned(),
        theme::semibold(13.5),
        p.text,
    );
    title_job.wrap.max_width = max_title;
    title_job.wrap.max_rows = 1;
    title_job.wrap.overflow_character = Some('…');
    let title_g = ui.painter().layout_job(title_job);

    let mut sub_job = egui::text::LayoutJob::simple_singleline(
        subtitle.to_owned(),
        theme::regular(12.0),
        p.secondary,
    );
    sub_job.wrap.max_width = max_sub;
    sub_job.wrap.max_rows = 1;
    sub_job.wrap.overflow_character = Some('…');
    let sub_g = ui.painter().layout_job(sub_job);

    let top_y = cy - 17.0;
    let bot_y = cy + 2.0;
    ui.painter().galley(pos2(left, top_y), title_g, p.text);
    ui.painter()
        .galley(pos2(right - stamp_g.size().x, top_y + 1.5), stamp_g, p.secondary);
    ui.painter().galley(pos2(left, bot_y), sub_g, p.secondary);
    ui.painter()
        .galley(pos2(right - size_g.size().x, bot_y + 1.0), size_g, p.secondary);
}

/// Right-hand gallery pane for the Media rail page.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let p = app.palette;
    let locale = app.locale;
    let query = app.media_search.trim().to_ascii_lowercase();
    let filter = app.media_filter;
    let source_filter = app.media_source_filter;
    let sort = app.media_sort;
    let selected_owner = app.media_owner.clone();

    let mut visible: Vec<(usize, String)> = Vec::new();
    let mut chat_count = 0usize;
    let mut status_count = 0usize;
    let mut total_bytes = 0u64;

    for (idx, item) in app.media_items.iter().enumerate() {
        let name = owner_display_name(app, item);
        if matches_filters(
            item,
            &name,
            &query,
            filter,
            source_filter,
            selected_owner.as_deref(),
        ) {
            if item.source == MediaSource::Chat {
                chat_count += 1;
            } else {
                status_count += 1;
            }
            total_bytes = total_bytes.saturating_add(item.size_bytes);
            visible.push((idx, name));
        }
    }

    if sort == MediaSort::Largest {
        visible.sort_by(|a, b| {
            app.media_items[b.0]
                .size_bytes
                .cmp(&app.media_items[a.0].size_bytes)
                .then_with(|| app.media_items[b.0].timestamp.cmp(&app.media_items[a.0].timestamp))
        });
    }

    let owner_title = match &selected_owner {
        Some(id) => visible
            .first()
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| app.display_name(id)),
        None => gettext(locale, "All media").into_owned(),
    };
    let owner_pic = selected_owner.as_deref().and_then(|id| app.avatar(id));

    let pane_rect = ui.max_rect();

    // Right header bar.
    let header_frame = Frame::NONE
        .fill(if p.is_liquid_glass() {
            Color32::from_rgba_unmultiplied(p.panel.r(), p.panel.g(), p.panel.b(), 110)
        } else {
            p.panel
        })
        .inner_margin(Margin::symmetric(18, 10));
    header_frame.show(ui, |ui| {
        ui.set_min_height(42.0);
        ui.horizontal(|ui| {
            if super::narrow(ui.ctx()) && selected_owner.is_some() {
                if theme::icon_button(
                    ui,
                    Icon::ArrowLeft,
                    18.0,
                    p.secondary,
                    p.text,
                    &gettext(locale, "Back"),
                )
                .clicked()
                {
                    app.actions.push(Action::SelectMediaOwner(None));
                }
                ui.add_space(4.0);
            }
            let (av_rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            if let Some(id) = selected_owner.as_deref() {
                widgets::paint_avatar(ui, &p, av_rect, &owner_title, id, owner_pic.as_deref());
            } else {
                ui.painter()
                    .circle_filled(av_rect.center(), 18.0, p.accent.gamma_multiply(0.20));
                theme::paint_icon(ui, Icon::Grid, av_rect, 17.0, p.accent);
            }
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    egui::RichText::new(&owner_title)
                        .font(theme::semibold(15.0))
                        .color(p.text),
                );
                let sub = format!(
                    "{} ({} chat · {} SW) · {}",
                    visible.len(),
                    chat_count,
                    status_count,
                    crate::util::bytes(total_bytes)
                );
                ui.label(
                    egui::RichText::new(sub)
                        .font(theme::regular(11.5))
                        .color(p.secondary),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Select mode toggle.
                let select_label = if app.media_select_mode {
                    gettext(locale, "Done")
                } else {
                    gettext(locale, "Select")
                };
                if header_pill(ui, &p, &select_label, app.media_select_mode).clicked() {
                    app.media_select_mode = !app.media_select_mode;
                    if !app.media_select_mode {
                        app.media_selected.clear();
                    }
                }
                ui.add_space(6.0);

                // Sort menu pill.
                let sort_label = match sort {
                    MediaSort::Newest => gettext(locale, "Newest"),
                    MediaSort::Largest => gettext(locale, "Largest"),
                };
                let sort_resp = header_pill(ui, &p, &sort_label, false);
                egui::Popup::menu(&sort_resp)
                    .frame(widgets::menu_frame(&p))
                    .show(|ui| {
                        for (opt, name) in [
                            (MediaSort::Newest, "Newest"),
                            (MediaSort::Largest, "Largest"),
                        ] {
                            let icon = (sort == opt).then_some(Icon::Check);
                            if widgets::menu_item(ui, &p, icon, &gettext(locale, name)) {
                                app.actions.push(Action::SetMediaSort(opt));
                            }
                        }
                    });
                ui.add_space(6.0);

                // Source filter menu pill.
                let src_label = match source_filter {
                    MediaSourceFilter::All => gettext(locale, "All sources"),
                    MediaSourceFilter::Chat => gettext(locale, "Chat only"),
                    MediaSourceFilter::Status => gettext(locale, "SW only"),
                };
                let src_resp =
                    header_pill(ui, &p, &src_label, source_filter != MediaSourceFilter::All);
                egui::Popup::menu(&src_resp)
                    .frame(widgets::menu_frame(&p))
                    .show(|ui| {
                        for (opt, name) in [
                            (MediaSourceFilter::All, "All sources"),
                            (MediaSourceFilter::Chat, "Chat only"),
                            (MediaSourceFilter::Status, "SW only"),
                        ] {
                            let icon = (source_filter == opt).then_some(Icon::Check);
                            if widgets::menu_item(ui, &p, icon, &gettext(locale, name)) {
                                app.actions.push(Action::SetMediaSourceFilter(opt));
                            }
                        }
                    });
            });
        });
    });

    ui.painter().line_segment(
        [
            pos2(pane_rect.left(), ui.cursor().top()),
            pos2(pane_rect.right(), ui.cursor().top()),
        ],
        Stroke::new(1.0, p.outline.gamma_multiply(0.65)),
    );

    // Bulk selection bar.
    if app.media_select_mode {
        Frame::NONE
            .fill(p.accent.gamma_multiply(0.16))
            .inner_margin(Margin::symmetric(18, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} {}",
                            app.media_selected.len(),
                            gettext(locale, "selected")
                        ))
                        .font(theme::semibold(12.5))
                        .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if header_pill(ui, &p, &gettext(locale, "Cancel"), false).clicked() {
                            app.media_select_mode = false;
                            app.media_selected.clear();
                        }
                        if !app.media_selected.is_empty() {
                            ui.add_space(6.0);
                            if header_pill_colored(
                                ui,
                                &gettext(locale, "Delete cache"),
                                Color32::from_rgba_unmultiplied(244, 63, 94, 52),
                                p.danger,
                            )
                            .clicked()
                            {
                                let keys: Vec<String> =
                                    app.media_selected.iter().cloned().collect();
                                app.actions.push(Action::DeleteCachedMedia(keys));
                                app.media_select_mode = false;
                                app.media_selected.clear();
                            }
                            if app.media_selected.len() == 1
                                && let Some(key) = app.media_selected.iter().next()
                                && let Some(item) = app.media_items.iter().find(|i| &i.key == key)
                            {
                                ui.add_space(6.0);
                                if header_pill(ui, &p, &gettext(locale, "Save as…"), false)
                                    .clicked()
                                {
                                    app.actions.push(Action::SaveMediaCopy(item.path.clone()));
                                }
                            }
                        }
                    });
                });
            });
    }

    // Main gallery body.
    if visible.is_empty() {
        let title = if !app.media_loaded {
            gettext(locale, "Loading media…")
        } else {
            gettext(locale, "No matching media")
        };
        let desc = if !app.media_loaded {
            gettext(locale, "Reading locally cached photos, videos, documents and SW.")
        } else {
            gettext(
                locale,
                "Downloaded photos, videos, documents and Status (SW) files appear here.",
            )
        };
        widgets::empty_state(ui, &p, Icon::Image, &title, &desc);
    } else {
        let show_owner = selected_owner.is_none();
        let groups: Vec<(String, Vec<(usize, String)>)> = if sort == MediaSort::Largest {
            vec![(gettext(locale, "Sorted by largest").into_owned(), visible)]
        } else {
            let mut order: Vec<String> = Vec::new();
            let mut map: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
            for pair in visible {
                let label = crate::util::day_label(locale, app.media_items[pair.0].timestamp);
                if !map.contains_key(&label) {
                    order.push(label.clone());
                }
                map.entry(label).or_default().push(pair);
            }
            order
                .into_iter()
                .filter_map(|k| map.remove(&k).map(|v| (k, v)))
                .collect()
        };

        let mut clicked_key: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt(Id::unique(("media-grid", &app.account().id)))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin::symmetric(18, 14))
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        let cols = ((avail + GAP) / 168.0).floor().clamp(2.0, 6.0) as usize;
                        let cell = ((avail - GAP * (cols.saturating_sub(1) as f32)) / cols as f32)
                            .max(96.0);

                        for (g_idx, (heading, entries)) in groups.iter().enumerate() {
                            if g_idx > 0 {
                                ui.add_space(18.0);
                            }
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(heading)
                                        .font(theme::semibold(12.5))
                                        .color(p.secondary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        egui::RichText::new(entries.len().to_string())
                                            .font(theme::regular(11.5))
                                            .color(p.secondary),
                                    );
                                });
                            });
                            ui.add_space(8.0);

                            for row in entries.chunks(cols) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = GAP;
                                    for (item_idx, owner_name) in row {
                                        let item = &app.media_items[*item_idx];
                                        let is_selected = app.media_selected.contains(&item.key);
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::splat(cell),
                                            Sense::click(),
                                        );
                                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if ui.is_rect_visible(rect) {
                                            paint_media_card(
                                                ui,
                                                &p,
                                                locale,
                                                rect,
                                                item,
                                                owner_name,
                                                show_owner,
                                                app.media_select_mode,
                                                is_selected,
                                                resp.hovered(),
                                            );
                                        }
                                        if resp.clicked() {
                                            clicked_key = Some(item.key.clone());
                                        }
                                    }
                                });
                                ui.add_space(GAP);
                            }
                        }
                    });
            });

        if let Some(key) = clicked_key {
            if app.media_select_mode {
                if !app.media_selected.remove(&key) {
                    app.media_selected.insert(key);
                }
            } else {
                app.media_preview = Some(key);
            }
        }
    }

    // Inline Lightbox preview overlay.
    if let Some(preview_key) = app.media_preview.clone()
        && let Some(item) = app.media_items.iter().find(|i| i.key == preview_key).cloned()
    {
        let owner_name = owner_display_name(app, &item);
        show_lightbox(app, ui, pane_rect, &item, &owner_name);
    } else if app.media_preview.is_some() {
        app.media_preview = None;
    }
}

fn header_pill(ui: &mut egui::Ui, p: &Palette, label: &str, active: bool) -> egui::Response {
    let (fill, stroke) = pill_fill(p, active);
    let galley = ui
        .painter()
        .bidi_layout_no_wrap(label.to_owned(), theme::medium(12.0), p.text);
    let size = vec2(galley.size().x + 22.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let corners = CornerRadius::same(14);
    ui.painter().rect_filled(
        rect,
        corners,
        if resp.hovered() {
            theme::blend(fill, Color32::WHITE, 0.08)
        } else {
            fill
        },
    );
    ui.painter()
        .rect_stroke(rect, corners, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, p.text);
    resp
}

fn header_pill_colored(
    ui: &mut egui::Ui,
    label: &str,
    fill: Color32,
    fg: Color32,
) -> egui::Response {
    let galley = ui
        .painter()
        .bidi_layout_no_wrap(label.to_owned(), theme::semibold(12.0), fg);
    let size = vec2(galley.size().x + 22.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let corners = CornerRadius::same(14);
    ui.painter().rect_filled(
        rect,
        corners,
        if resp.hovered() {
            theme::blend(fill, Color32::WHITE, 0.1)
        } else {
            fill
        },
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp
}

#[allow(clippy::too_many_arguments)]
fn paint_media_card(
    ui: &egui::Ui,
    p: &Palette,
    locale: Locale,
    rect: Rect,
    item: &LibraryMediaItem,
    owner_name: &str,
    show_owner: bool,
    select_mode: bool,
    selected: bool,
    hovered: bool,
) {
    let corners = CornerRadius::same(CARD_RADIUS);
    let (c1, c2) = card_accent(item);
    ui.painter().rect_filled(rect, corners, theme::blend(c1, c2, 0.45));

    let mut painted_image = false;
    if item.kind == MediaKind::Photo {
        let image = widgets::file_image(ui, &item.path);
        if let Ok(egui::load::TexturePoll::Ready { texture }) =
            image.load_for_size(ui.ctx(), rect.size())
        {
            let (w, h) = (texture.size.x.max(1.0), texture.size.y.max(1.0));
            let uv = if w > h {
                let cut = (1.0 - h / w) * 0.5;
                Rect::from_min_max(pos2(cut, 0.0), pos2(1.0 - cut, 1.0))
            } else {
                let cut = (1.0 - w / h) * 0.5;
                Rect::from_min_max(pos2(0.0, cut), pos2(1.0, 1.0 - cut))
            };
            image.uv(uv).corner_radius(corners).paint_at(ui, rect);
            painted_image = true;
        }
    } else if item.kind == MediaKind::Video
        && let Some(bytes) = item.thumbnail.as_deref()
    {
        let uri = format!("bytes://media-lib-thumb/{}", item.key);
        crate::image_cache::include(ui.ctx(), &uri, bytes);
        let image = egui::Image::new(uri);
        if let Ok(egui::load::TexturePoll::Ready { texture }) =
            image.load_for_size(ui.ctx(), rect.size())
        {
            let (w, h) = (texture.size.x.max(1.0), texture.size.y.max(1.0));
            let uv = if w > h {
                let cut = (1.0 - h / w) * 0.5;
                Rect::from_min_max(pos2(cut, 0.0), pos2(1.0 - cut, 1.0))
            } else {
                let cut = (1.0 - w / h) * 0.5;
                Rect::from_min_max(pos2(0.0, cut), pos2(1.0, 1.0 - cut))
            };
            image.uv(uv).corner_radius(corners).paint_at(ui, rect);
            painted_image = true;
        }
    }

    match item.kind {
        MediaKind::Video => {
            let disc = Rect::from_center_size(rect.center(), Vec2::splat(38.0));
            ui.painter()
                .circle_filled(disc.center(), 19.0, Color32::from_black_alpha(132));
            ui.painter().circle_stroke(
                disc.center(),
                19.0,
                Stroke::new(1.0, Color32::from_white_alpha(110)),
            );
            theme::paint_icon(ui, Icon::Play, disc, 16.0, Color32::WHITE);
            if let Some(secs) = item.seconds {
                let g = ui.painter().bidi_layout_no_wrap(
                    crate::util::duration(secs),
                    theme::medium(10.5),
                    Color32::WHITE,
                );
                let pad = vec2(5.0, 2.0);
                let pill = Rect::from_min_size(
                    pos2(rect.left() + 8.0, rect.bottom() - 32.0 - g.size().y - pad.y),
                    g.size() + pad * 2.0,
                );
                ui.painter()
                    .rect_filled(pill, 6.0, Color32::from_black_alpha(160));
                ui.painter().galley(pill.min + pad, g, Color32::WHITE);
            }
        }
        MediaKind::Document => {
            let box_rect = Rect::from_center_size(rect.center() - vec2(0.0, 12.0), Vec2::splat(44.0));
            ui.painter().rect_filled(
                box_rect,
                CornerRadius::same(12),
                Color32::from_white_alpha(40),
            );
            theme::paint_icon(ui, Icon::FileText, box_rect, 22.0, Color32::WHITE);
            let ext = file_extension(&item.file_name);
            ui.painter().bidi_text(
                rect.center() + vec2(0.0, 20.0),
                Align2::CENTER_CENTER,
                ext,
                theme::semibold(11.0),
                Color32::from_white_alpha(230),
            );
        }
        MediaKind::Photo if !painted_image => {
            theme::paint_icon(ui, Icon::Image, rect, 24.0, Color32::from_white_alpha(190));
        }
        MediaKind::Photo => {}
    }

    paint_source_pill(ui, pos2(rect.right() - 8.0, rect.top() + 8.0), item.source);

    let left_label = if show_owner {
        owner_name.to_owned()
    } else {
        crate::util::chat_stamp(locale, item.timestamp)
    };
    let size_label = crate::util::bytes(item.size_bytes);
    paint_bottom_scrim(ui, rect, &left_label, &size_label);

    if select_mode {
        let check_center = pos2(rect.left() + 18.0, rect.top() + 18.0);
        ui.painter().circle_filled(
            check_center,
            10.0,
            if selected {
                p.accent
            } else {
                Color32::from_black_alpha(120)
            },
        );
        ui.painter().circle_stroke(
            check_center,
            10.0,
            Stroke::new(
                1.4,
                if selected {
                    p.accent
                } else {
                    Color32::from_white_alpha(190)
                },
            ),
        );
        if selected {
            theme::paint_icon(
                ui,
                Icon::Check,
                Rect::from_center_size(check_center, Vec2::splat(13.0)),
                12.0,
                p.on_accent,
            );
        }
    }

    if hovered {
        ui.painter()
            .rect_filled(rect, corners, Color32::from_white_alpha(18));
    }
    let border = if selected {
        Stroke::new(2.0, p.accent)
    } else if p.is_liquid_glass() {
        glass::plate_stroke(glass::unavailable())
    } else {
        Stroke::new(1.0, p.outline)
    };
    ui.painter()
        .rect_stroke(rect, corners, border, egui::StrokeKind::Inside);
}

fn show_lightbox(
    app: &mut App,
    ui: &mut egui::Ui,
    pane_rect: Rect,
    item: &LibraryMediaItem,
    owner_name: &str,
) {
    let p = app.palette;
    let locale = app.locale;
    let mut close = false;
    let backdrop_id = Id::unique("media-lightbox-backdrop");
    egui::Area::new(backdrop_id)
        .order(egui::Order::Foreground)
        .fixed_pos(pane_rect.min)
        .show(ui.ctx(), |ui| {
            let (bg_rect, bg_resp) =
                ui.allocate_exact_size(pane_rect.size(), Sense::click());
            ui.painter()
                .rect_filled(bg_rect, 0.0, Color32::from_black_alpha(188));
            if bg_resp.clicked() {
                close = true;
            }

            let card_w = (pane_rect.width() - 48.0).clamp(320.0, 620.0);
            let card_h = (pane_rect.height() - 48.0).clamp(320.0, 520.0);
            let card_rect = Rect::from_center_size(pane_rect.center(), vec2(card_w, card_h));
            let card_fill = if p.is_liquid_glass() {
                Color32::from_rgba_unmultiplied(18, 24, 34, 240)
            } else {
                p.panel
            };
            let card_corners = CornerRadius::same(18);
            ui.painter().rect_filled(card_rect, card_corners, card_fill);
            ui.painter().rect_stroke(
                card_rect,
                card_corners,
                Stroke::new(1.0, Color32::from_white_alpha(48)),
                egui::StrokeKind::Inside,
            );

            ui.scope_builder(egui::UiBuilder::new().max_rect(card_rect), |ui| {
                // Clicks inside the card should not dismiss via backdrop.
                let _ = ui.interact(card_rect, Id::unique("media-lightbox-card"), Sense::click());
                let preview_h = (card_h - 134.0).max(160.0);
                let (pv_rect, _) =
                    ui.allocate_exact_size(vec2(card_w, preview_h), Sense::hover());
                let (c1, c2) = card_accent(item);
                let pv_corners = CornerRadius {
                    nw: 18,
                    ne: 18,
                    sw: 0,
                    se: 0,
                };
                ui.painter()
                    .rect_filled(pv_rect, pv_corners, theme::blend(c1, c2, 0.55));
                if item.kind == MediaKind::Photo {
                    let img = widgets::file_image(ui, &item.path);
                    if let Ok(egui::load::TexturePoll::Ready { texture }) =
                        img.load_for_size(ui.ctx(), pv_rect.size())
                    {
                        let aspect = texture.size.x.max(1.0) / texture.size.y.max(1.0);
                        let mut fit_w = pv_rect.width() - 24.0;
                        let mut fit_h = fit_w / aspect;
                        if fit_h > pv_rect.height() - 24.0 {
                            fit_h = pv_rect.height() - 24.0;
                            fit_w = fit_h * aspect;
                        }
                        let dst = Rect::from_center_size(pv_rect.center(), vec2(fit_w, fit_h));
                        img.corner_radius(8.0).paint_at(ui, dst);
                    }
                } else {
                    let icon = if item.kind == MediaKind::Video {
                        Icon::Video
                    } else {
                        Icon::FileText
                    };
                    theme::paint_icon(ui, icon, pv_rect, 44.0, Color32::from_white_alpha(220));
                    let open_rect =
                        Rect::from_center_size(pv_rect.center() + vec2(0.0, 48.0), vec2(128.0, 32.0));
                    let open_resp = ui
                        .interact(open_rect, Id::unique("media-lb-open"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        open_rect,
                        CornerRadius::same(16),
                        if open_resp.hovered() {
                            Color32::from_white_alpha(64)
                        } else {
                            Color32::from_white_alpha(40)
                        },
                    );
                    ui.painter().bidi_text(
                        open_rect.center(),
                        Align2::CENTER_CENTER,
                        gettext(locale, "Open file"),
                        theme::semibold(12.5),
                        Color32::WHITE,
                    );
                    if open_resp.clicked() {
                        app.actions.push(Action::OpenDownloadFile(item.path.clone()));
                    }
                }

                Frame::NONE
                    .inner_margin(Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(
                                    egui::RichText::new(&item.file_name)
                                        .font(theme::semibold(14.0))
                                        .color(p.text),
                                );
                                let meta = format!(
                                    "{owner_name} · {} · {}",
                                    crate::util::chat_stamp(locale, item.timestamp),
                                    crate::util::bytes(item.size_bytes)
                                );
                                ui.label(
                                    egui::RichText::new(meta)
                                        .font(theme::regular(12.0))
                                        .color(p.secondary),
                                );
                                if let Some(cap) = item.caption.as_deref().filter(|c| !c.trim().is_empty()) {
                                    ui.label(
                                        egui::RichText::new(cap)
                                            .font(theme::regular(11.5))
                                            .color(p.secondary),
                                    );
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                paint_source_pill(
                                    ui,
                                    pos2(ui.max_rect().right(), ui.cursor().top() + 2.0),
                                    item.source,
                                );
                            });
                        });
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                            let jump_label = match item.source {
                                MediaSource::Chat => gettext(locale, "Show in chat"),
                                MediaSource::Status => gettext(locale, "Show in Status"),
                            };
                            if header_pill(ui, &p, &jump_label, true).clicked() {
                                match (&item.source, &item.chat) {
                                    (MediaSource::Chat, Some(chat)) => {
                                        app.actions.push(Action::OpenMessage {
                                            chat: chat.clone(),
                                            message: item.message_id.clone(),
                                        });
                                    }
                                    (MediaSource::Status, _) => {
                                        app.actions.push(Action::Open(crate::model::Page::Updates));
                                        app.actions
                                            .push(Action::OpenStatusSender(item.sender.clone()));
                                    }
                                    _ => {}
                                }
                                close = true;
                            }
                            if header_pill(ui, &p, &gettext(locale, "Show in folder"), false)
                                .clicked()
                            {
                                app.actions
                                    .push(Action::RevealDownloadFile(item.path.clone()));
                            }
                            if header_pill(ui, &p, &gettext(locale, "Save as…"), false).clicked() {
                                app.actions.push(Action::SaveMediaCopy(item.path.clone()));
                            }
                            if header_pill_colored(
                                ui,
                                &gettext(locale, "Delete cache"),
                                Color32::from_rgba_unmultiplied(244, 63, 94, 48),
                                p.danger,
                            )
                            .clicked()
                            {
                                app.actions
                                    .push(Action::DeleteCachedMedia(vec![item.key.clone()]));
                                close = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if header_pill(ui, &p, &gettext(locale, "Close"), false).clicked() {
                                    close = true;
                                }
                            });
                        });
                    });
            });
        });

    if close {
        app.media_preview = None;
    }
}
