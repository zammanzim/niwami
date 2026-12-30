//! Inline banners for live WhatsApp `.txt` / `.zip` chat import preview and
//! post-import batch undo inside the active conversation.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Stroke};

use crate::app::App;
use crate::bidi::ResponseExt as _;
use crate::i18n::gettext;
use crate::model::{Action, Chat};
use crate::theme::{self, Icon};

/// Draws the interactive preview control banner below the chat header while
/// parsed import messages are overlaid in-memory inside the conversation.
pub(super) fn preview_banner(app: &mut App, ui: &mut egui::Ui, chat: &Chat) {
    let Some(p) = app
        .chat_import_preview
        .as_ref()
        .filter(|p| p.chat == chat.id)
    else {
        return;
    };

    let file_name = p.file_name.clone();
    let is_zip = p.is_zip;
    let senders = p.senders.clone();
    let my_name = p.my_name.clone();
    let mut include_system = p.include_system;
    let total_messages = p.total_messages;
    let media_messages = p.media_messages;
    let zip_media_matched = p.zip_media_matched;
    let estimated_duplicates = p.estimated_duplicates;
    let truncated_preview = p.truncated_preview;
    let path = p.path.clone();

    let palette = app.palette;
    let locale = app.locale;
    let busy = app.chat_import_busy;

    let frame = Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.outline))
        .inner_margin(Margin::symmetric(14, 10));

    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;

        // Top row: badge + file info + Cancel / Confirm Import buttons.
        ui.horizontal(|ui| {
            let badge_fill = palette.accent.gamma_multiply(0.18);
            Frame::new()
                .fill(badge_fill)
                .stroke(Stroke::new(1.0, palette.accent.gamma_multiply(0.55)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    theme::text(
                        ui,
                        gettext(locale, "PREVIEW — NOT SAVED").as_ref(),
                        theme::semibold(10.5),
                        palette.accent,
                    );
                });

            ui.add_space(4.0);
            let kind_tag = if is_zip { "ZIP" } else { "TXT" };
            theme::text(
                ui,
                &format!("{file_name} ({kind_tag})"),
                theme::semibold(13.0),
                palette.text,
            );

            let mut stats = format!(
                "{total_messages} messages · {media_messages} media · {estimated_duplicates} duplicates skipped"
            );
            if zip_media_matched > 0 {
                stats.push_str(&format!(" · {zip_media_matched} files ready"));
            }
            if truncated_preview {
                stats.push_str(" · (showing latest 500)");
            }
            theme::text(ui, &stats, theme::regular(11.5), palette.secondary);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let confirm_label = if busy {
                    gettext(locale, "Importing…")
                } else {
                    gettext(locale, "Confirm Import")
                };
                let confirm = ui
                    .add_enabled_ui(!busy && total_messages > 0, |ui| {
                        theme::pill_button(ui, &palette, confirm_label.as_ref(), true)
                    })
                    .inner;
                if confirm.clicked() {
                    app.actions.push(Action::ImportChat {
                        chat: chat.id.clone(),
                        path: path.clone(),
                        my_name: my_name.clone(),
                        include_system,
                    });
                }

                if busy {
                    theme::spinner(ui, 15.0, palette.accent);
                }

                let cancel = ui
                    .add_enabled_ui(!busy, |ui| {
                        theme::pill_button(ui, &palette, gettext(locale, "Cancel").as_ref(), false)
                    })
                    .inner;
                if cancel.clicked() {
                    app.actions.push(Action::CancelChatImportPreview);
                }
            });
        });

        // Second row: sender role pills (right = You, left = Peer) + Swap + System notices.
        ui.horizontal_wrapped(|ui| {
            theme::text(
                ui,
                gettext(locale, "Your side (right):").as_ref(),
                theme::regular(12.0),
                palette.secondary,
            );

            for (sender, count) in senders.iter().take(6) {
                let is_me = !my_name.trim().is_empty()
                    && my_name.trim().eq_ignore_ascii_case(sender.trim());
                let label = if is_me {
                    format!("{sender} ({count}) → You")
                } else {
                    format!("← {sender} ({count})")
                };
                let btn = ui
                    .add_enabled_ui(!busy, |ui| {
                        theme::pill_button(ui, &palette, &label, is_me)
                    })
                    .inner;
                if btn.clicked() {
                    app.actions.push(Action::UpdateChatImportOptions {
                        chat: chat.id.clone(),
                        my_name: sender.clone(),
                        include_system,
                    });
                }
            }

            if senders.len() >= 2 {
                let swap = ui
                    .add_enabled_ui(!busy, |ui| {
                        theme::pill_button(
                            ui,
                            &palette,
                            &format!("⇄ {}", gettext(locale, "Swap")),
                            false,
                        )
                    })
                    .inner;
                if swap.clicked() {
                    app.actions.push(Action::SwapChatImportSender {
                        chat: chat.id.clone(),
                    });
                }
            }

            let inc_label = gettext(locale, "System notices");
            let changed = super::mirror::in_place(ui, |ui| {
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(&mut include_system, crate::bidi::atom(&*inc_label)),
                )
            })
            .bidi_name(&inc_label)
            .changed();
            if changed {
                app.actions.push(Action::UpdateChatImportOptions {
                    chat: chat.id.clone(),
                    my_name: my_name.clone(),
                    include_system,
                });
            }
        });
    });
}

/// Draws a compact confirmation banner immediately after a chat import commits,
/// offering a one-click per-batch Undo without touching real WhatsApp messages.
pub(super) fn undo_banner(app: &mut App, ui: &mut egui::Ui, chat: &Chat) {
    if app
        .chat_import_preview
        .as_ref()
        .is_some_and(|p| p.chat == chat.id)
    {
        return;
    }
    let Some(batch) = app
        .import_undo_banner
        .as_ref()
        .filter(|b| b.chat == chat.id)
        .cloned()
    else {
        return;
    };

    let palette = app.palette;
    let locale = app.locale;
    let busy = app.chat_import_busy;

    let frame = Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.outline))
        .inner_margin(Margin::symmetric(14, 7));

    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::icon(ui, Icon::CircleCheck, 15.0, palette.accent);
            let label = if batch.file_name.is_empty() {
                gettext(locale, "Imported {count} messages into this chat.")
                    .replace("{count}", &batch.message_count.to_string())
            } else {
                gettext(locale, "Imported {count} messages from {file}.")
                    .replace("{count}", &batch.message_count.to_string())
                    .replace("{file}", &batch.file_name)
            };
            theme::text(ui, &label, theme::regular(12.5), palette.text);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(
                    ui,
                    Icon::X,
                    15.0,
                    palette.secondary,
                    palette.text,
                    gettext(locale, "Dismiss").as_ref(),
                )
                .clicked()
                {
                    app.actions.push(Action::DismissImportUndoBanner);
                }

                let undo_btn = ui
                    .add_enabled_ui(!busy, |ui| {
                        theme::pill_button(
                            ui,
                            &palette,
                            gettext(locale, "Undo Import").as_ref(),
                            false,
                        )
                    })
                    .inner;
                if undo_btn.clicked() {
                    app.actions.push(Action::UndoChatImport {
                        chat: chat.id.clone(),
                        batch_id: batch.id.clone(),
                    });
                }
            });
        });
    });
}
