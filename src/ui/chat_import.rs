//! Dialog for importing a WhatsApp `.txt` export and merging it into a chat.

use crate::app::App;
use crate::bidi::{ResponseExt as _, TextEditExt as _};
use crate::i18n::gettext;
use crate::model::{Action, Dialog};
use crate::theme;

pub(super) fn show(
    app: &mut App,
    ui: &mut egui::Ui,
    chat: &str,
    mut my_name: String,
    mut include_system: bool,
) {
    let locale = app.locale;
    let palette = app.palette;
    let busy = app.chat_import_busy;

    theme::text(
        ui,
        gettext(locale, "Import chat (.txt)").as_ref(),
        theme::medium(20.0),
        palette.text,
    );
    if let Some(target) = app.chat(chat) {
        crate::bidi::label(ui, app.chat_title(target));
    }
    crate::bidi::label(
        ui,
        gettext(
            locale,
            "Merge messages from a WhatsApp .txt export into this chat locally. Duplicate messages are skipped and nothing is sent to WhatsApp.",
        ),
    );
    ui.add_space(6.0);

    if ui
        .add_enabled_ui(!busy, |ui| {
            theme::pill_button(ui, &palette, &gettext(locale, "Choose .txt file…"), false)
        })
        .inner
        .clicked()
    {
        app.actions.push(Action::PickImportChatFile {
            chat: chat.to_owned(),
        });
    }

    let preview = app
        .chat_import_preview
        .as_ref()
        .filter(|p| p.chat == chat)
        .cloned();

    let mut state_changed = false;
    if let Some(ref p) = preview {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(palette.surface)
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                theme::text(ui, &p.file_name, theme::medium(13.5), palette.text);
                let summary = format!(
                    "{} messages · {} media · {} system · {} unrecognized",
                    p.total_messages, p.media_messages, p.system_messages, p.unrecognized_lines
                );
                theme::text(ui, &summary, theme::regular(12.0), palette.secondary);
            });

        ui.add_space(6.0);
        theme::text(
            ui,
            gettext(locale, "Your name in this export (right side)").as_ref(),
            theme::medium(13.0),
            palette.text,
        );
        if !p.senders.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (sender, count) in p.senders.iter().take(8) {
                    let selected = !my_name.trim().is_empty()
                        && my_name.trim().eq_ignore_ascii_case(sender.trim());
                    let label = format!("{sender} ({count})");
                    if theme::pill_button(ui, &palette, &label, selected).clicked() && !busy {
                        my_name = sender.clone();
                        state_changed = true;
                    }
                }
            });
        }
        let field = ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut my_name)
                .bidi_hint_text(
                    ui,
                    gettext(locale, "Sender name shown on the right…").as_ref(),
                    theme::regular(13.5),
                )
                .desired_width(f32::INFINITY),
        );
        if field.changed() {
            state_changed = true;
        }

        ui.add_space(4.0);
        let inc_label = gettext(locale, "Include system notices");
        if super::mirror::in_place(ui, |ui| {
            ui.add_enabled(
                !busy,
                egui::Checkbox::new(&mut include_system, crate::bidi::atom(&*inc_label)),
            )
        })
        .bidi_name(&inc_label)
        .changed()
        {
            state_changed = true;
        }
    }

    if state_changed {
        app.actions.push(Action::ShowDialog(Dialog::ImportChat {
            chat: chat.to_owned(),
            my_name: my_name.clone(),
            include_system,
        }));
    }

    if busy {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            theme::spinner(ui, 16.0, palette.accent);
            crate::bidi::label(ui, gettext(locale, "Importing…"));
        });
    }

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if theme::pill_button(ui, &palette, &gettext(locale, "Cancel"), false).clicked() {
            app.actions.push(Action::CloseDialog);
        }
        let can_import = preview.as_ref().is_some_and(|p| p.total_messages > 0) && !busy;
        if ui
            .add_enabled_ui(can_import, |ui| {
                theme::pill_button(ui, &palette, &gettext(locale, "Import & Merge"), true)
            })
            .inner
            .clicked()
            && let Some(p) = preview
        {
            app.actions.push(Action::ImportChat {
                chat: chat.to_owned(),
                path: p.path,
                my_name,
                include_system,
            });
        }
    });
}
