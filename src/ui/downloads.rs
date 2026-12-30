//! Quick Recent Downloads floating button (auto-hides 1 hour after the last
//! download) and popover anchored beneath the window controls, with direct
//! in-app drag-and-drop onto any chat row or the open conversation.

use std::time::Duration;

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, pos2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::Action;
use crate::theme::{self, Icon};

/// How long the floating circular download button stays visible after a download.
const BADGE_TTL_SECS: i64 = 3600;
const TRIGGER_SIZE: f32 = 38.0;
const POPOVER_WIDTH: f32 = 348.0;
const EDGE_PAD: f32 = 16.0;

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= 100.0 * MB {
        format!("{:.0} MB", b / MB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn file_category_icon(name: &str) -> (Icon, Color32) {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "svg" => {
            (Icon::Image, Color32::from_rgb(0x38, 0xbd, 0xf8))
        }
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "3gp" => {
            (Icon::Video, Color32::from_rgb(0xc0, 0x84, 0xfc))
        }
        "mp3" | "wav" | "ogg" | "opus" | "m4a" | "flac" | "aac" => {
            (Icon::Music, Color32::from_rgb(0x4a, 0xde, 0x80))
        }
        "pdf" => (Icon::FileText, Color32::from_rgb(0xf8, 0x71, 0x71)),
        _ => (Icon::FileText, Color32::from_rgb(0x60, 0xa5, 0xfa)),
    }
}

/// Crisp vector folder outline matching the "Show in folder" button style.
fn paint_folder_icon(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let w = 15.0;
    let h = 11.5;
    let left = center.x - w / 2.0;
    let top = center.y - h / 2.0;
    let right = center.x + w / 2.0;
    let bottom = center.y + h / 2.0;
    let tab_x = left + 5.8;
    let step_y = top + 2.4;
    let stroke = Stroke::new(1.5, color);
    let points = vec![
        pos2(left, bottom),
        pos2(left, top),
        pos2(tab_x, top),
        pos2(tab_x + 2.0, step_y),
        pos2(right, step_y),
        pos2(right, bottom),
        pos2(left, bottom),
    ];
    painter.add(egui::Shape::line(points, stroke));
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    if !app.is_linked() || app.app_lock.is_locked() {
        app.downloads_open = false;
        app.dragging_download = None;
        return;
    }

    let palette = app.palette;
    let locale = app.locale;
    let now = crate::util::now();

    let mut recent_count = 0usize;
    let mut newest_ts: Option<i64> = None;
    for item in &app.recent_downloads {
        if now.saturating_sub(item.downloaded_at) < BADGE_TTL_SECS {
            recent_count += 1;
            newest_ts = Some(newest_ts.map_or(item.downloaded_at, |t| t.max(item.downloaded_at)));
        }
    }
    let show_circle = recent_count > 0;
    if let Some(newest) = newest_ts {
        let remaining = (BADGE_TTL_SECS - now.saturating_sub(newest)).max(1);
        ctx.request_repaint_after(Duration::from_secs(remaining.min(60) as u64));
    }

    if !show_circle && !app.downloads_open && app.dragging_download.is_none() {
        return;
    }

    let window = ctx.content_rect();
    let rtl = locale.rtl();
    let footprint = theme::caption_footprint(ctx);
    let top_y = window.top() + footprint.height.max(theme::TOP_BAR_HEIGHT) + 10.0;

    // A. Floating circular download trigger button beneath the window controls.
    let mut trigger_rect: Option<Rect> = None;
    if show_circle {
        let btn_pos = if rtl {
            pos2(window.left() + EDGE_PAD, top_y)
        } else {
            pos2(window.right() - EDGE_PAD - TRIGGER_SIZE, top_y)
        };
        let area = egui::Area::new(egui::Id::unique("recent-downloads-trigger"))
            .order(egui::Order::Foreground)
            .fixed_pos(btn_pos)
            .constrain(false)
            .show(ctx, |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(TRIGGER_SIZE, TRIGGER_SIZE), Sense::click());
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(gettext(locale, "Recent downloads (auto-hides after 1h)").as_ref());
                let center = rect.center();
                let shadow = egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 14,
                    spread: 0,
                    color: palette.shadow.gamma_multiply(0.75),
                };
                ui.painter()
                    .add(shadow.as_shape(rect, CornerRadius::same((TRIGGER_SIZE / 2.0) as u8)));
                let fill = if resp.hovered() || app.downloads_open {
                    palette.surface_hover
                } else {
                    palette.panel
                };
                ui.painter()
                    .circle_filled(center, TRIGGER_SIZE / 2.0, fill);
                ui.painter().circle_stroke(
                    center,
                    TRIGGER_SIZE / 2.0,
                    Stroke::new(
                        1.2,
                        if app.downloads_open {
                            palette.accent
                        } else {
                            palette.accent.gamma_multiply(0.55)
                        },
                    ),
                );
                theme::paint_icon(ui, Icon::FileText, rect, 17.0, palette.text);

                // Count badge on top-right corner.
                let badge_text = if recent_count > 9 {
                    "9+".to_owned()
                } else {
                    recent_count.to_string()
                };
                let badge_center = pos2(rect.right() - 5.0, rect.top() + 5.0);
                ui.painter()
                    .circle_filled(badge_center, 8.5, palette.accent);
                ui.painter().text(
                    badge_center,
                    egui::Align2::CENTER_CENTER,
                    badge_text,
                    theme::bold(10.0),
                    palette.on_accent,
                );

                if resp.clicked() {
                    app.actions.push(Action::ToggleDownloadsPopover);
                }
                rect
            });
        trigger_rect = Some(area.inner);
    }

    // B. Downloads popover anchored below the window controls (or below the circular button).
    let mut popover_rect: Option<Rect> = None;
    if app.downloads_open {
        let pop_w = POPOVER_WIDTH.min((window.width() - 32.0).max(220.0));
        let pop_top = if show_circle {
            top_y + TRIGGER_SIZE + 8.0
        } else {
            top_y
        };
        let pop_pos = if rtl {
            pos2(window.left() + EDGE_PAD, pop_top)
        } else {
            pos2(window.right() - EDGE_PAD - pop_w, pop_top)
        };
        let items = app.recent_downloads.clone();
        let area = egui::Area::new(egui::Id::unique("recent-downloads-popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(pop_pos)
            .constrain(true)
            .show(ctx, |ui| {
                let frame = Frame::new()
                    .fill(palette.panel)
                    .stroke(Stroke::new(1.0, palette.outline))
                    .corner_radius(CornerRadius::same(14))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 10],
                        blur: 24,
                        spread: 0,
                        color: palette.shadow.gamma_multiply(0.9),
                    })
                    .inner_margin(Margin::ZERO);
                let shown = frame.show(ui, |ui| {
                    ui.set_width(pop_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    if items.is_empty() {
                        Frame::new()
                            .inner_margin(Margin::symmetric(16, 28))
                            .show(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    theme::icon(ui, Icon::Download, 24.0, palette.dim);
                                    ui.add_space(6.0);
                                    theme::text(
                                        ui,
                                        gettext(locale, "No downloads in this session yet.").as_ref(),
                                        theme::regular(12.5),
                                        palette.secondary,
                                    );
                                });
                            });
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("recent-downloads-list")
                            .max_height(300.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                Frame::new().inner_margin(Margin::same(6)).show(ui, |ui| {
                                    for (idx, item) in items.iter().enumerate() {
                                        let row_w = ui.available_width();
                                        let (row_rect, row_resp) = ui.allocate_exact_size(
                                            vec2(row_w, 52.0),
                                            Sense::click_and_drag(),
                                        );
                                        let folder_rect = Rect::from_center_size(
                                            pos2(row_rect.right() - 20.0, row_rect.center().y),
                                            vec2(30.0, 30.0),
                                        );
                                        let folder_resp = ui
                                            .interact(
                                                folder_rect,
                                                ui.scope_id().with(("dl-folder", idx)),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(
                                                gettext(locale, "Show in folder").as_ref(),
                                            );

                                        if row_resp.hovered() || folder_resp.hovered() {
                                            ui.painter().rect_filled(
                                                row_rect,
                                                CornerRadius::same(10),
                                                palette.surface_hover,
                                            );
                                        }
                                        if folder_resp.hovered() {
                                            ui.painter().rect_filled(
                                                folder_rect,
                                                CornerRadius::same(8),
                                                palette.surface_active,
                                            );
                                        }

                                        // File icon badge.
                                        let (icon, tint) = file_category_icon(&item.name);
                                        let icon_rect = Rect::from_center_size(
                                            pos2(row_rect.left() + 24.0, row_rect.center().y),
                                            vec2(34.0, 34.0),
                                        );
                                        ui.painter().rect_filled(
                                            icon_rect,
                                            CornerRadius::same(8),
                                            tint.gamma_multiply(0.16),
                                        );
                                        theme::paint_icon(ui, icon, icon_rect, 17.0, tint);

                                        // Filename + status subtitle.
                                        let text_left = icon_rect.right() + 10.0;
                                        let text_w = (folder_rect.left() - text_left - 6.0).max(40.0);
                                        let name_galley = super::widgets::line(
                                            ui,
                                            &item.name,
                                            theme::medium(13.0),
                                            palette.text,
                                            text_w,
                                            1,
                                        );
                                        name_galley.paint(
                                            ui,
                                            pos2(text_left, row_rect.top() + 9.0),
                                            palette.text,
                                        );
                                        let status_text = format!(
                                            "{} — {}",
                                            gettext(locale, "Completed"),
                                            format_bytes(item.size)
                                        );
                                        let status_galley = super::widgets::line(
                                            ui,
                                            &status_text,
                                            theme::regular(11.5),
                                            palette.secondary,
                                            text_w,
                                            1,
                                        );
                                        status_galley.paint(
                                            ui,
                                            pos2(text_left, row_rect.top() + 27.5),
                                            palette.secondary,
                                        );

                                        // Folder reveal icon.
                                        paint_folder_icon(
                                            ui.painter(),
                                            folder_rect.center(),
                                            if folder_resp.hovered() {
                                                palette.text
                                            } else {
                                                palette.secondary
                                            },
                                        );

                                        let row_resp = row_resp
                                            .on_hover_cursor(egui::CursorIcon::Grab)
                                            .on_hover_text(
                                                gettext(
                                                    locale,
                                                    "Drag to any app or chat, or click to open",
                                                )
                                                .as_ref(),
                                            );

                                        if folder_resp.clicked() {
                                            app.actions
                                                .push(Action::RevealDownloadFile(item.path.clone()));
                                        } else if row_resp.drag_started() {
                                            if cfg!(windows) {
                                                app.pending_os_drag = Some(item.path.clone());
                                                ctx.request_repaint();
                                            } else {
                                                app.dragging_download = Some(item.clone());
                                            }
                                        } else if row_resp.clicked() {
                                            app.actions
                                                .push(Action::OpenDownloadFile(item.path.clone()));
                                        }

                                        row_resp.context_menu(|ui| {
                                            if let Some(open_chat) = app.open_chat.clone()
                                                && app.chat_view()
                                                && super::widgets::menu_item(
                                                    ui,
                                                    &palette,
                                                    Some(Icon::Paperclip),
                                                    gettext(locale, "Attach to current chat")
                                                        .as_ref(),
                                                )
                                            {
                                                app.actions.push(Action::AttachDownloadToChat {
                                                    chat: open_chat,
                                                    path: item.path.clone(),
                                                });
                                                ui.close();
                                            }
                                            if super::widgets::menu_item(
                                                ui,
                                                &palette,
                                                Some(Icon::ExternalLink),
                                                gettext(locale, "Open file").as_ref(),
                                            ) {
                                                app.actions.push(Action::OpenDownloadFile(
                                                    item.path.clone(),
                                                ));
                                                ui.close();
                                            }
                                            if super::widgets::menu_item(
                                                ui,
                                                &palette,
                                                Some(Icon::Download),
                                                gettext(locale, "Show in folder").as_ref(),
                                            ) {
                                                app.actions.push(Action::RevealDownloadFile(
                                                    item.path.clone(),
                                                ));
                                                ui.close();
                                            }
                                        });
                                    }
                                });
                            });
                    }

                    // Footer bar ("Open downloads folder" / "Clear").
                    ui.painter().hline(
                        ui.available_rect_before_wrap().x_range(),
                        ui.cursor().top(),
                        Stroke::new(1.0, palette.outline),
                    );
                    Frame::new()
                        .inner_margin(Margin::symmetric(14, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let open_resp = ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                gettext(locale, "Open downloads folder").as_ref(),
                                            )
                                            .font(theme::medium(12.0))
                                            .color(palette.text),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if open_resp.clicked() {
                                    app.actions.push(Action::OpenDownloadsFolder);
                                }
                                if !items.is_empty() {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let clear_resp = ui
                                            .add(
                                                egui::Label::new(
                                                    egui::RichText::new(
                                                        gettext(locale, "Clear").as_ref(),
                                                    )
                                                    .font(theme::regular(12.0))
                                                    .color(palette.secondary),
                                                )
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if clear_resp.clicked() {
                                            app.actions.push(Action::ClearRecentDownloads);
                                        }
                                    });
                                }
                            });
                        });
                });
                shown.response.rect
            });
        popover_rect = Some(area.inner);

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            app.actions.push(Action::CloseDownloadsPopover);
        } else if app.dragging_download.is_none()
            && !egui::Popup::is_any_open(ctx)
            && let Some(pos) = ctx.input(|i| {
                i.pointer
                    .primary_pressed()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            })
        {
            let in_pop = popover_rect.is_some_and(|r| r.contains(pos));
            let in_trigger = trigger_rect.is_some_and(|r| r.contains(pos));
            if !in_pop && !in_trigger {
                app.actions.push(Action::CloseDownloadsPopover);
            }
        }
    }

    // C. In-app drag-and-drop overlay & release resolution.
    if let Some(dragged) = app.dragging_download.clone() {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let pointer_pos = ctx.input(|i| i.pointer.latest_pos());
        let primary_down = ctx.input(|i| i.pointer.primary_down());

        // Check if hovering over any visible chat row in the sidebar.
        let hovered_chat = pointer_pos.and_then(|pos| {
            app.chats.iter().find_map(|chat| {
                let rect = ctx.data(|data| data.get_temp::<Rect>(super::chats::chat_row_id(&chat.id)))?;
                rect.contains(pos)
                    .then(|| (chat.id.clone(), app.chat_title(chat), rect))
            })
        });

        let over_popover = pointer_pos
            .is_some_and(|pos| popover_rect.is_some_and(|r| r.contains(pos)));

        if let Some((_, ref name, rect)) = hovered_chat {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("dl-drop-row-highlight"),
            ));
            painter.rect(
                rect.shrink(2.0),
                CornerRadius::same(10),
                palette.accent.gamma_multiply(0.14),
                Stroke::new(2.0, palette.accent),
                egui::StrokeKind::Inside,
            );
            let _ = name;
        } else if !over_popover
            && app.open_chat.is_some()
            && app.chat_view()
            && let Some(chat) = app.current_chat()
        {
            let name = app.chat_title(chat);
            egui::Area::new(egui::Id::unique("dl-drop-open-chat-hint"))
                .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -78.0))
                .order(egui::Order::Foreground)
                .interactable(false)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(palette.panel)
                        .stroke(Stroke::new(1.5, palette.accent))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(16, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                theme::icon(ui, Icon::Paperclip, 15.0, palette.accent);
                                let msg = gettext(locale, "Drop to attach to {name}")
                                    .replace("{name}", &name);
                                theme::text(ui, &msg, theme::medium(12.5), palette.text);
                            });
                        });
                });
        }

        // Ghost pill following cursor.
        if let Some(pos) = pointer_pos {
            egui::Area::new(egui::Id::unique("dl-drag-ghost"))
                .order(egui::Order::Tooltip)
                .interactable(false)
                .fixed_pos(pos + vec2(12.0, 12.0))
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(palette.panel)
                        .stroke(Stroke::new(1.0, palette.accent))
                        .corner_radius(CornerRadius::same(10))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 6],
                            blur: 14,
                            spread: 0,
                            color: palette.shadow.gamma_multiply(0.8),
                        })
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (icon, tint) = file_category_icon(&dragged.name);
                                theme::icon(ui, icon, 14.0, tint);
                                theme::text(ui, &dragged.name, theme::medium(12.0), palette.text);
                            });
                        });
                });
        }

        if !primary_down {
            let item = app.dragging_download.take();
            if let Some(item) = item {
                if let Some((target_chat, _, _)) = hovered_chat {
                    app.actions.push(Action::AttachDownloadToChat {
                        chat: target_chat,
                        path: item.path,
                    });
                } else if !over_popover
                    && app.chat_view()
                    && let Some(open_chat) = app.open_chat.clone()
                {
                    app.actions.push(Action::AttachDownloadToChat {
                        chat: open_chat,
                        path: item.path,
                    });
                }
            }
        }
    }
}
