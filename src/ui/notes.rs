//! Local private Notes view: chat-list-style sidebar and clean editor pane.
//!
//! All notes are stored locally in the account's encrypted `archive.db`.

use egui::{
    Align, Color32, CornerRadius, Frame, Id, Layout, Margin, Rect, Sense, Stroke, Ui, pos2, vec2,
};

use super::{glass, widgets};
use crate::app::App;
use crate::i18n::{Locale, gettext};
use crate::model::{Action, Note, NoteColor, NoteFilter, NoteSave, NoteTodo};
use crate::theme::{self, Icon, Palette};

mod format;

pub(super) fn color_rgb(color: NoteColor) -> Color32 {
    match color {
        NoteColor::Green => Color32::from_rgb(0x22, 0xc5, 0x5e),
        NoteColor::Blue => Color32::from_rgb(0x3b, 0x82, 0xf6),
        NoteColor::Amber => Color32::from_rgb(0xf5, 0x9e, 0x0b),
        NoteColor::Purple => Color32::from_rgb(0xa8, 0x55, 0xf7),
        NoteColor::Rose => Color32::from_rgb(0xf4, 0x3f, 0x5e),
    }
}

pub(super) fn note_preview(locale: Locale, note: &Note) -> String {
    let snippet = note
        .body
        .lines()
        .find(|s| !s.trim().is_empty())
        .or_else(|| note.todos.first().map(|t| t.text.as_str()))
        .unwrap_or_default();
    let snippet = snippet.trim().trim_start_matches("# ");
    if snippet.is_empty() {
        gettext(locale, "Empty…").into_owned()
    } else {
        snippet.to_owned()
    }
}

fn filtered_notes(app: &App) -> Vec<&Note> {
    let query = app.notes_search.trim().to_ascii_lowercase();
    let mut list: Vec<&Note> = app
        .notes
        .iter()
        .filter(|note| {
            match app.notes_filter {
                NoteFilter::All => {}
                NoteFilter::Pinned if !note.pinned => return false,
                NoteFilter::Checklist if note.todos.is_empty() => return false,
                NoteFilter::Idea if !note.tags.iter().any(|t| t == "idea") => return false,
                NoteFilter::Personal if !note.tags.iter().any(|t| t == "personal") => return false,
                _ => {}
            }
            if !query.is_empty() {
                let in_title = note.title.to_ascii_lowercase().contains(&query);
                let in_body = note.body.to_ascii_lowercase().contains(&query);
                let in_todos = note
                    .todos
                    .iter()
                    .any(|t| t.text.to_ascii_lowercase().contains(&query));
                if !(in_title || in_body || in_todos) {
                    return false;
                }
            }
            true
        })
        .collect();
    list.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    list
}

/// Keep filters compact even when the list is resized.
pub fn list(app: &mut App, ui: &mut egui::Ui) {
    let p = app.palette;
    let locale = app.locale;
    let scope = Id::unique(("notes-list", &app.account().id));
    Frame::NONE
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                for (filter, label) in [
                    (NoteFilter::All, "All"),
                    (NoteFilter::Pinned, "Pinned"),
                    (NoteFilter::Checklist, "Checklist"),
                ] {
                    if widgets::filter_chip(
                        ui,
                        &p,
                        &gettext(locale, label),
                        0,
                        app.notes_filter == filter,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::SetNoteFilter(filter));
                    }
                }
                let active = matches!(app.notes_filter, NoteFilter::Idea | NoteFilter::Personal);
                let tag = theme::icon_button(
                    ui,
                    Icon::Tag,
                    17.0,
                    if active { p.accent } else { p.secondary },
                    p.text,
                    &gettext(locale, "Filter by tag"),
                );
                egui::Popup::menu(&tag)
                    .frame(widgets::menu_frame(&p))
                    .show(|ui| {
                        for (filter, name) in [
                            (NoteFilter::Idea, "Idea"),
                            (NoteFilter::Personal, "Personal"),
                        ] {
                            let on = app.notes_filter == filter;
                            if widgets::menu_item(
                                ui,
                                &p,
                                Some(if on { Icon::Check } else { Icon::Tag }),
                                &gettext(locale, name),
                            ) {
                                app.actions.push(Action::SetNoteFilter(if on {
                                    NoteFilter::All
                                } else {
                                    filter
                                }));
                            }
                        }
                    });
                let sync_folder = app.account().settings.notes_sync_folder.clone();
                let sync_active = sync_folder.is_some();
                let sync_btn = theme::icon_button(
                    ui,
                    Icon::Refresh,
                    16.0,
                    if sync_active { p.accent } else { p.secondary },
                    p.text,
                    &gettext(locale, "Folder sync (.md / Notepad)"),
                );
                egui::Popup::menu(&sync_btn)
                    .frame(widgets::menu_frame(&p))
                    .width(236.0)
                    .show(|ui| match &sync_folder {
                        None => {
                            theme::paragraph(
                                ui,
                                gettext(
                                    locale,
                                    "Sync notes two-way with a folder of .md / .txt files for Notepad.",
                                ),
                                theme::regular(12.0),
                                p.secondary,
                            );
                            widgets::menu_separator(ui, &p);
                            if widgets::menu_item(
                                ui,
                                &p,
                                Some(Icon::ExternalLink),
                                &gettext(locale, "Choose sync folder…"),
                            ) {
                                app.actions.push(Action::PickNotesSyncFolder);
                            }
                        }
                        Some(folder) => {
                            let label = folder
                                .file_name()
                                .and_then(|name| name.to_str())
                                .filter(|name| !name.is_empty())
                                .map(|name| name.to_owned())
                                .unwrap_or_else(|| folder.display().to_string());
                            theme::text(
                                ui,
                                gettext(locale, "Folder: {name}").replace("{name}", &label),
                                theme::medium(12.0),
                                p.secondary,
                            );
                            widgets::menu_separator(ui, &p);
                            if widgets::menu_item(
                                ui,
                                &p,
                                Some(Icon::Refresh),
                                &gettext(locale, "Sync now"),
                            ) {
                                app.actions.push(Action::SyncNotes);
                            }
                            if widgets::menu_item(
                                ui,
                                &p,
                                Some(Icon::ExternalLink),
                                &gettext(locale, "Open sync folder"),
                            ) {
                                app.actions.push(Action::OpenNotesSyncFolder);
                            }
                            if widgets::menu_item(
                                ui,
                                &p,
                                Some(Icon::FileText),
                                &gettext(locale, "Change folder…"),
                            ) {
                                app.actions.push(Action::PickNotesSyncFolder);
                            }
                            widgets::menu_separator(ui, &p);
                            if widgets::menu_item(
                                ui,
                                &p,
                                Some(Icon::X),
                                &gettext(locale, "Turn off folder sync"),
                            ) {
                                app.actions.push(Action::SetNotesSyncFolder(None));
                            }
                        }
                    });
            });
        });
    let mut pick = None;
    let mut actions = Vec::new();
    let rows = filtered_notes(app);
    egui::ScrollArea::vertical()
        .id_salt(scope)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if rows.is_empty() {
                ui.add_space(36.0);
                ui.vertical_centered(|ui| {
                    theme::icon(ui, Icon::FileText, 28.0, p.dim);
                    ui.add_space(8.0);
                    let label = if app.notes.is_empty() {
                        gettext(locale, "No notes yet. Click + to create one.")
                    } else {
                        gettext(locale, "No matching notes.")
                    };
                    theme::text(ui, label.as_ref(), theme::regular(13.0), p.secondary);
                });
            }
            let mut section = None;
            Frame::NONE
                .inner_margin(Margin::symmetric(9, 4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for note in rows {
                        if section != Some(note.pinned) {
                            section = Some(note.pinned);
                            let label = if note.pinned {
                                gettext(locale, "Pinned")
                            } else {
                                gettext(locale, "Recent")
                            };
                            Frame::NONE
                                .inner_margin(Margin::symmetric(10, 9))
                                .show(ui, |ui| {
                                    theme::text(
                                        ui,
                                        label.as_ref(),
                                        theme::semibold(13.0),
                                        p.secondary,
                                    );
                                });
                        }
                        let selected = app.selected_note.as_ref() == Some(&note.id);
                        if ui
                            .push_id(scope.with(&note.id), |ui| {
                                note_row(ui, &p, locale, note, selected, &mut actions)
                            })
                            .inner
                        {
                            pick = Some(note.id.clone());
                        }
                    }
                });
        });
    if let Some(id) = pick {
        app.actions.push(Action::SelectNote(Some(id)));
    }
    app.actions.extend(actions);
}

fn progress(ui: &Ui, p: &Palette, id: Id, rect: Rect, done: usize, total: usize) {
    let t = ui
        .ctx()
        .animate_value_with_time(id, done as f32 / total.max(1) as f32, 0.2);
    ui.painter()
        .rect_filled(rect, 3.0, p.secondary.gamma_multiply(0.24));
    if t > 0.0 {
        ui.painter().rect_filled(
            rect.with_max_x(rect.left() + rect.width() * t),
            3.0,
            p.accent,
        );
    }
}

fn note_row(
    ui: &mut Ui,
    p: &Palette,
    locale: Locale,
    note: &Note,
    selected: bool,
    actions: &mut Vec<Action>,
) -> bool {
    let tasks = !note.todos.is_empty();
    let (r, resp) = ui.allocate_exact_size(
        vec2(ui.available_width(), if tasks { 88.0 } else { 66.0 }),
        Sense::click(),
    );
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let title = if note.title.trim().is_empty() {
        gettext(locale, "Untitled note")
    } else {
        note.title.as_str().into()
    };
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, title.as_ref())
    });
    if ui.is_rect_visible(r) {
        if selected {
            ui.painter()
                .rect_filled(r, 14.0, p.accent.gamma_multiply(0.17));
            ui.painter().rect_stroke(
                r,
                14.0,
                Stroke::new(1.0, p.accent.gamma_multiply(0.60)),
                egui::StrokeKind::Inside,
            );
        } else if resp.hovered() || resp.has_focus() {
            ui.painter()
                .rect_filled(r, 14.0, p.surface_hover.gamma_multiply(0.68));
        }
        let dot = r.min + vec2(18.0, 21.0);
        if note.pinned {
            theme::paint_icon(
                ui,
                Icon::Pin,
                Rect::from_center_size(dot, vec2(16.0, 16.0)),
                15.0,
                p.accent,
            );
        } else {
            ui.painter().circle_filled(dot, 5.0, color_rgb(note.color));
        }
        let x = r.left() + 34.0;
        let width = (r.right() - x - 13.0).max(10.0);
        let stamp = crate::util::chat_stamp(locale, note.updated_at);
        let stamp = widgets::line(
            ui,
            &stamp,
            theme::regular(12.0),
            p.secondary,
            width * 0.4,
            1,
        );
        stamp.paint(
            ui,
            pos2(x + width - stamp.size().x, r.top() + 13.0),
            p.secondary,
        );
        let badge_room = if note.show_in_chat_list { 18.0 } else { 0.0 };
        let heading = widgets::line(
            ui,
            &title,
            theme::semibold(15.0),
            p.text,
            (width - stamp.size().x - badge_room - 8.0).max(1.0),
            1,
        );
        heading.paint(ui, pos2(x, r.top() + 10.0), p.text);
        if note.show_in_chat_list {
            let badge_rect = Rect::from_center_size(
                pos2(x + width - stamp.size().x - 11.0, r.top() + 20.0),
                vec2(14.0, 14.0),
            );
            theme::paint_icon(ui, Icon::MessageCircle, badge_rect, 13.0, p.accent);
        }
        let preview_text = note_preview(locale, note);
        let preview = widgets::line(
            ui,
            &preview_text,
            theme::regular(13.0),
            p.secondary,
            width,
            1,
        );
        preview.paint(ui, pos2(x, r.top() + 35.0), p.secondary);
        if tasks {
            let done = note.todos.iter().filter(|t| t.done).count();
            let bar = Rect::from_min_size(
                pos2(x, r.top() + 66.0),
                vec2((width * 0.45).min(120.0), 5.0),
            );
            progress(ui, p, resp.id.with("progress"), bar, done, note.todos.len());
            let count = format!("{done}/{}", note.todos.len());
            let line = widgets::line(
                ui,
                &count,
                theme::medium(12.0),
                p.secondary,
                width * 0.45,
                1,
            );
            line.paint(
                ui,
                pos2(bar.right() + 10.0, bar.center().y - line.size().y / 2.0),
                p.secondary,
            );
        }
    }
    fastframe_ui::Menu::new()
        .id(resp.id.with("popup"))
        .min_width(210.0)
        .show_context(&resp, |menu| {
            let chat_list_label = if note.show_in_chat_list {
                gettext(locale, "Remove from chat list")
            } else {
                gettext(locale, "Show in chat list")
            };
            if super::menu::item(
                menu,
                Some(if note.show_in_chat_list {
                    Icon::X
                } else {
                    Icon::MessageCircle
                }),
                chat_list_label.as_ref(),
            ) {
                actions.push(Action::ToggleNoteInChatList(note.id.clone()));
            }
            let pin_label = if note.pinned {
                gettext(locale, "Unpin")
            } else {
                gettext(locale, "Pin")
            };
            if super::menu::item(menu, Some(Icon::Pin), pin_label.as_ref()) {
                let mut updated = note.clone();
                updated.pinned = !updated.pinned;
                actions.push(Action::UpdateNote {
                    note: updated,
                    immediate: true,
                });
            }
            menu.separator();
            if super::menu::item(menu, Some(Icon::Trash), &gettext(locale, "Delete note")) {
                actions.push(Action::DeleteNote(note.id.clone()));
            }
        });
    resp.clicked()
}

// A pane can touch either corner in a mirrored layout, in focus mode, or
// when the window is narrow. Use the actual caption footprint at this zoom.
pub(super) fn caption_room(
    ctx: &egui::Context,
    p: &Palette,
    rect: Rect,
    required: f32,
) -> super::CaptionRoom {
    let glass = super::liquid_caption_reserve(ctx, p, rect);
    if glass == (0.0, 0.0) {
        return super::caption_room(ctx, rect, required);
    }
    reserve_pill(rect, required, glass, ctx.content_rect().top())
}

fn reserve_pill(
    rect: Rect,
    required: f32,
    (left, right): (f32, f32),
    top: f32,
) -> super::CaptionRoom {
    if rect.width() - left - right >= required {
        super::CaptionRoom {
            left,
            right,
            top: 0.0,
        }
    } else {
        let bottom = top + super::LIQUID_CAPTION_TOP + super::LIQUID_CAPTION_HEIGHT;
        super::CaptionRoom {
            top: (bottom + super::LIQUID_CAPTION_GAP - rect.top()).max(0.0),
            ..Default::default()
        }
    }
}

fn header_rect(ctx: &egui::Context, p: &Palette, pane: Rect) -> Rect {
    let mut row = pane.shrink2(vec2(16.0, 0.0));
    row.min.y += 10.0;
    let room = caption_room(ctx, p, row, 255.0);
    row.min.y += room.top;
    row.min.x += room.left;
    row.max.x -= room.right;
    if theme::macos_chrome(ctx) && row.top() < ctx.content_rect().top() + theme::titlebar_inset(ctx)
    {
        row.min.x = row
            .left()
            .max(ctx.content_rect().left() + theme::traffic_light_inset(ctx));
    }
    row.with_max_y(row.top() + 36.0)
}

fn header(ui: &mut Ui, app: &mut App, note: &mut Note, rect: Rect) -> bool {
    let p = app.palette;
    let locale = app.locale;
    let mut save = false;
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.shrink_clip_rect(rect);
            ui.spacing_mut().item_spacing.x = 5.0;
            let more = theme::icon_button(
                ui,
                Icon::Ellipsis,
                20.0,
                p.text,
                p.accent,
                &gettext(locale, "More options"),
            );
            let sync_enabled = app.account().settings.notes_sync_folder.is_some();
            egui::Popup::menu(&more)
                .frame(widgets::menu_frame(&p))
                .width(184.0)
                .show(|ui| {
                    let count = note.title.split_whitespace().count()
                        + note.body.split_whitespace().count();
                    theme::text(
                        ui,
                        gettext(locale, "{count} words").replace("{count}", &count.to_string()),
                        theme::regular(12.0),
                        p.secondary,
                    );
                    widgets::menu_separator(ui, &p);
                    if widgets::menu_item(ui, &p, Some(Icon::Plus), &gettext(locale, "New note")) {
                        app.actions.push(Action::CreateNote);
                    }
                    let chat_list_label = if note.show_in_chat_list {
                        gettext(locale, "Remove from chat list")
                    } else {
                        gettext(locale, "Show in chat list")
                    };
                    if widgets::menu_item(
                        ui,
                        &p,
                        Some(if note.show_in_chat_list {
                            Icon::X
                        } else {
                            Icon::MessageCircle
                        }),
                        &chat_list_label,
                    ) {
                        app.actions.push(Action::ToggleNoteInChatList(note.id.clone()));
                    }
                    if sync_enabled
                        && widgets::menu_item(
                            ui,
                            &p,
                            Some(Icon::ExternalLink),
                            &gettext(locale, "Open in editor"),
                        )
                    {
                        app.actions.push(Action::OpenNoteFile(note.id.clone()));
                    }
                    if widgets::menu_item(
                        ui,
                        &p,
                        Some(Icon::Trash),
                        &gettext(locale, "Delete note"),
                    ) {
                        app.actions.push(Action::DeleteNote(note.id.clone()));
                    }
                });
            let color = theme::icon_button(
                ui,
                Icon::Palette,
                18.0,
                color_rgb(note.color),
                p.text,
                &gettext(locale, "Note color"),
            );
            egui::Popup::menu(&color)
                .frame(widgets::menu_frame(&p))
                .show(|ui| {
                    ui.horizontal(|ui| {
                        for c in NoteColor::ALL {
                            let ink = color_rgb(c);
                            let (r, resp) =
                                ui.allocate_exact_size(vec2(29.0, 29.0), Sense::click());
                            ui.painter().circle_filled(
                                r.center(),
                                if resp.hovered() { 14.0 } else { 12.0 },
                                ink,
                            );
                            if c == note.color {
                                theme::paint_icon(ui, Icon::Check, r, 16.0, Color32::WHITE);
                            }
                            if resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                note.color = c;
                                save = true;
                                ui.close();
                            }
                        }
                    });
                });
            let label = if note.pinned {
                gettext(locale, "Unpin")
            } else {
                gettext(locale, "Pin")
            };
            if theme::icon_button(
                ui,
                Icon::Pin,
                18.0,
                if note.pinned { p.accent } else { p.secondary },
                p.text,
                &label,
            )
            .clicked()
            {
                note.pinned = !note.pinned;
                save = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let back_label = if app.page == crate::model::Page::Chats {
                    gettext(locale, "Back to chats")
                } else {
                    gettext(locale, "Back to notes")
                };
                if super::narrow(ui.ctx())
                    && !app.note_focus
                    && theme::icon_button(
                        ui,
                        Icon::ArrowLeft,
                        18.0,
                        p.text,
                        p.accent,
                        &back_label,
                    )
                    .clicked()
                {
                    if app.page == crate::model::Page::Chats {
                        app.actions.push(Action::CloseChat);
                    } else {
                        app.actions.push(Action::SelectNote(None));
                    }
                }
                let dirty = app
                    .dirty_note
                    .as_ref()
                    .is_some_and(|(id, _)| id == &note.id);
                let state = app.note_saves.get(&note.id);
                if !dirty && state == Some(&NoteSave::Failed) {
                    if theme::icon_button(
                        ui,
                        Icon::CircleAlert,
                        16.0,
                        p.danger,
                        p.text,
                        &gettext(locale, "Save failed. Retry"),
                    )
                    .clicked()
                    {
                        save = true;
                    }
                    theme::text(
                        ui,
                        gettext(locale, "Save failed").as_ref(),
                        theme::medium(12.0),
                        p.danger,
                    );
                } else {
                    let pending = dirty || state.is_some();
                    let label = if pending {
                        gettext(locale, "Saving…")
                    } else {
                        gettext(locale, "Saved locally")
                    };
                    theme::icon(
                        ui,
                        if pending { Icon::Ellipsis } else { Icon::Check },
                        15.0,
                        p.secondary,
                    );
                    if ui.available_width() > 68.0 {
                        theme::text(ui, label.as_ref(), theme::regular(13.0), p.secondary);
                    }
                }
            });
        },
    );
    save
}

fn add_item(ui: &Ui, key: Id, note: &mut Note) {
    let index = note.todos.len();
    note.todos.push(NoteTodo {
        text: String::new(),
        done: false,
    });
    ui.memory_mut(|m| m.request_focus(key.with(("todo", index))));
    ui.ctx().request_repaint();
}

fn checklist(ui: &mut Ui, key: Id, note: &mut Note, p: &Palette, locale: Locale, save: &mut bool) {
    if note.todos.is_empty() {
        return;
    }
    ui.add_space(24.0);
    let done = note.todos.iter().filter(|item| item.done).count();
    ui.horizontal(|ui| {
        theme::text(
            ui,
            gettext(locale, "Checklist").as_ref(),
            theme::bold(19.0),
            p.text,
        );
        theme::text(
            ui,
            format!("{done}/{}", note.todos.len()),
            theme::medium(15.0),
            p.secondary,
        );
    });
    ui.add_space(10.0);
    let (track, _) =
        ui.allocate_exact_size(vec2(ui.available_width().min(280.0), 6.0), Sense::hover());
    progress(ui, p, key.with("bar"), track, done, note.todos.len());
    ui.add_space(14.0);
    let mut remove = None;
    let mut append = false;
    let len = note.todos.len();
    for (idx, todo) in note.todos.iter_mut().enumerate() {
        let id = key.with(("todo", idx));
        ui.push_id(id, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(37.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                let (circle, resp) = ui.allocate_exact_size(vec2(24.0, 26.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    todo.done = !todo.done;
                    *save = true;
                }
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, true, todo.done, &todo.text)
                });
                let t = ui
                    .ctx()
                    .animate_bool_with_time(id.with("check"), todo.done, 0.16);
                let radius = 9.5 + (t * std::f32::consts::PI).sin() * 1.4;
                ui.painter().circle_stroke(
                    circle.center(),
                    radius,
                    Stroke::new(
                        1.5,
                        if todo.done || resp.hovered() {
                            p.accent
                        } else {
                            p.secondary
                        },
                    ),
                );
                if t > 0.0 {
                    ui.painter()
                        .circle_filled(circle.center(), radius * t, p.accent);
                    theme::paint_icon(ui, Icon::Check, circle, 14.0, p.on_accent.gamma_multiply(t));
                }
                let field = egui::TextEdit::singleline(&mut todo.text)
                    .id(id)
                    .font(theme::regular(16.0))
                    .frame(Frame::NONE)
                    .hint_text(gettext(locale, "New item").as_ref())
                    .text_color(if todo.done { p.secondary } else { p.text })
                    .desired_width((ui.available_width() - 46.0).max(20.0))
                    .show(ui);
                if t > 0.0 {
                    let left = field.galley_pos.x.max(field.response.rect.left());
                    let right = (field.galley_pos.x + field.galley.size().x)
                        .min(field.response.rect.right());
                    ui.painter().hline(
                        left..=left + (right - left).max(0.0) * t,
                        field.response.rect.center().y,
                        Stroke::new(1.1, p.secondary),
                    );
                }
                if field.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if idx + 1 < len {
                        ui.memory_mut(|m| m.request_focus(key.with(("todo", idx + 1))));
                    } else if !todo.text.trim().is_empty() {
                        append = true;
                    }
                }
                let over =
                    ui.rect_contains_pointer(ui.max_rect().with_max_y(circle.bottom() + 6.0));
                if theme::icon_button(
                    ui,
                    Icon::X,
                    14.0,
                    if over || field.response.has_focus() {
                        p.secondary
                    } else {
                        Color32::TRANSPARENT
                    },
                    p.danger,
                    &gettext(locale, "Remove item"),
                )
                .clicked()
                {
                    remove = Some(idx);
                }
            });
        });
    }
    if let Some(idx) = remove {
        note.todos.remove(idx);
        *save = true;
    }
    let add = ui.horizontal(|ui| {
        ui.set_min_height(35.0);
        theme::icon(ui, Icon::Plus, 19.0, p.secondary);
        theme::text(
            ui,
            gettext(locale, "Add item").as_ref(),
            theme::regular(15.0),
            p.secondary,
        );
    });
    if ui
        .interact(add.response.rect, key.with("add"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
        || append
    {
        add_item(ui, key, note);
        *save = true;
    }
}

fn toolbar(ui: &mut Ui, app: &mut App, note: &mut Note, key: Id, rect: Rect) -> bool {
    let p = app.palette;
    let locale = app.locale;
    let mut save = false;
    let hover = ui.ctx().animate_bool_with_time(
        key.with("tools-hover"),
        ui.rect_contains_pointer(rect),
        0.14,
    );
    let rect = rect.expand2(vec2(4.0, 1.5) * hover);
    let plate = p
        .is_liquid_glass()
        .then(|| glass::Plate::begin(ui, glass::Surface::Composer));
    if let Some(plate) = plate {
        plate.finish(ui, &p, rect);
    } else {
        ui.painter()
            .add(p.bubble_shadow().as_shape(rect, CornerRadius::same(26)));
        ui.painter().rect_filled(rect, 26.0, p.overlay);
        ui.painter().rect_stroke(
            rect,
            26.0,
            Stroke::new(1.0, p.outline),
            egui::StrokeKind::Inside,
        );
    }
    let buttons = rect.shrink2(vec2(10.0, 6.0));
    let step = buttons.width() / 4.0;
    for i in 0..4 {
        let slot = Rect::from_min_size(
            buttons.min + vec2(i as f32 * step, 0.0),
            vec2(step, buttons.height()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(slot)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
            |ui| match i {
                0 => {
                    if theme::icon_button(
                        ui,
                        Icon::ListChecks,
                        20.0,
                        p.text,
                        p.accent,
                        &gettext(locale, "Add checklist item"),
                    )
                    .clicked()
                    {
                        add_item(ui, key, note);
                        save = true;
                    }
                }
                1 => {
                    let response = theme::icon_button(
                        ui,
                        Icon::Tag,
                        18.0,
                        if note.tags.is_empty() {
                            p.text
                        } else {
                            p.accent
                        },
                        p.accent,
                        &gettext(locale, "Tags"),
                    );
                    egui::Popup::menu(&response)
                        .frame(widgets::menu_frame(&p))
                        .show(|ui| {
                            for (tag, label) in [("idea", "Idea"), ("personal", "Personal")] {
                                let on = note.tags.iter().any(|t| t == tag);
                                if widgets::menu_item(
                                    ui,
                                    &p,
                                    Some(if on { Icon::Check } else { Icon::Tag }),
                                    &gettext(locale, label),
                                ) {
                                    if on {
                                        note.tags.retain(|t| t != tag);
                                    } else {
                                        note.tags.push(tag.into());
                                    }
                                    save = true;
                                }
                            }
                        });
                }
                2 => {
                    let response = ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Aa")
                                    .font(theme::semibold(17.0))
                                    .color(p.text),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(gettext(locale, "Text formatting"));
                    egui::Popup::menu(&response)
                        .frame(widgets::menu_frame(&p))
                        .width(160.0)
                        .show(|ui| {
                            use format::Style;
                            for (style, label) in [
                                (Style::Bold, "Bold"),
                                (Style::Italic, "Italic"),
                                (Style::Heading, "Heading"),
                                (Style::Bullet, "Bulleted list"),
                                (Style::Code, "Inline code"),
                            ] {
                                if widgets::menu_item(ui, &p, None, &gettext(locale, label)) {
                                    format::apply(ui, key.with("body"), &mut note.body, style);
                                    save = true;
                                }
                            }
                        });
                }
                _ => {
                    let (icon, label) = if app.note_focus {
                        (Icon::Minimize, gettext(locale, "Exit focus mode"))
                    } else {
                        (Icon::Maximize, gettext(locale, "Focus mode"))
                    };
                    if theme::icon_button(ui, icon, 18.0, p.text, p.accent, &label).clicked() {
                        app.actions.push(Action::ToggleNoteFocus);
                    }
                }
            },
        );
    }
    ui.painter().vline(
        buttons.left() + 3.0 * step,
        rect.center().y - 10.0..=rect.center().y + 10.0,
        Stroke::new(1.0, p.secondary.gamma_multiply(0.4)),
    );
    save
}

fn page(ui: &mut Ui, note: &mut Note, key: Id, p: &Palette, locale: Locale, save: &mut bool) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let title_size = if ui.available_width() < 420.0 {
        27.0
    } else {
        34.0
    };
    let title = ui.add(
        egui::TextEdit::singleline(&mut note.title)
            .id(key.with("title"))
            .frame(Frame::NONE)
            .font(theme::bold(title_size))
            .text_color(p.text)
            .hint_text(gettext(locale, "Note title…").as_ref())
            .desired_width(f32::INFINITY),
    );
    if title.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        ui.memory_mut(|m| m.request_focus(key.with("body")));
    }
    ui.add_space(7.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        theme::text(
            ui,
            crate::util::moment_stamp(locale, note.updated_at),
            theme::regular(13.0),
            p.secondary,
        );
        for tag in &note.tags {
            let label = match tag.as_str() {
                "idea" => gettext(locale, "Idea"),
                "personal" => gettext(locale, "Personal"),
                _ => tag.as_str().into(),
            };
            theme::text(ui, format!("#{label}"), theme::medium(13.0), p.accent);
        }
    });
    ui.add_space(17.0);
    format::body(ui, key.with("body"), note, p, locale);
    checklist(ui, key, note, p, locale, save);
    ui.add_space(30.0);
}

#[derive(Default, Clone)]
struct Transition {
    pass: u64,
    current: String,
    previous: Option<String>,
    start: f64,
}

fn document(ui: &mut Ui, app: &App, note: &mut Note, key: Id, area: Rect, save: &mut bool) {
    let pass = ui.ctx().cumulative_pass_nr();
    let time = ui.input(|i| i.time);
    let motion = Id::unique(("note-switch", &app.account().id));
    let (previous, t) = ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Transition>(motion);
        let continuous = pass == state.pass + 1;
        if state.current != note.id {
            let old = std::mem::replace(&mut state.current, note.id.clone());
            state.previous = (continuous && !old.is_empty()).then_some(old);
            state.start = time;
        }
        state.pass = pass;
        let t = ((time - state.start) / 0.18).clamp(0.0, 1.0) as f32;
        if !continuous || t >= 1.0 {
            state.previous = None;
        }
        (state.previous.clone(), t)
    });
    let mut draw =
        |data: &mut Note, id: Id, shift: f32, opacity: f32, outgoing: bool, save: &mut bool| {
            let mut builder = egui::UiBuilder::new()
                .max_rect(area.translate(vec2(shift, 0.0)))
                .id_salt(id);
            if outgoing {
                builder = builder.disabled();
            }
            ui.scope_builder(builder, |ui| {
                ui.shrink_clip_rect(area);
                ui.multiply_opacity(opacity);
                egui::ScrollArea::vertical()
                    .id_salt(id.with("scroll"))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let width = ui.available_width();
                        let side = ((width - 740.0) * 0.5)
                            .max((width * 0.052).clamp(14.0, 46.0))
                            .min(width * 0.25);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(side);
                            ui.vertical(|ui| {
                                ui.set_width(width - 2.0 * side);
                                ui.add_space(15.0);
                                page(ui, data, id, &app.palette, app.locale, save);
                            });
                        });
                    });
            });
        };
    if let Some(old) = previous.and_then(|id| app.notes.iter().find(|n| n.id == id)) {
        let ease = 1.0 - (1.0 - t).powi(3);
        draw(
            &mut old.clone(),
            key.with("leaving"),
            -12.0 * ease,
            1.0 - ease,
            true,
            &mut false,
        );
        draw(note, key, 12.0 * (1.0 - ease), ease, false, save);
        ui.ctx().request_repaint();
    } else {
        draw(note, key, 0.0, 1.0, false, save);
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    let locale = app.locale;
    let target_id = if app.page == crate::model::Page::Chats {
        app.open_chat_note.as_ref()
    } else {
        app.selected_note.as_ref()
    };
    let Some(mut note) = app
        .notes
        .iter()
        .find(|n| Some(&n.id) == target_id)
        .cloned()
    else {
        let card = super::welcome::Card {
            icon: Some(Icon::FileText),
            title: &gettext(locale, "Private Notes"),
            description: &gettext(
                locale,
                "Jot down thoughts, links, or checklists. Everything stays encrypted locally on this device.",
            ),
            footer: "",
            actions: &[(
                Id::unique("notes-create"),
                Icon::Plus,
                gettext(locale, "New note"),
            )],
        };
        if card.show(ui, &p).is_some() {
            app.actions.push(Action::CreateNote);
        }
        return;
    };
    let key = Id::unique(("notes-editor", &app.account().id, &note.id));
    let mut pane = ui.available_rect_before_wrap();
    if p.is_liquid_glass() {
        let gap = f32::from(glass::FLOAT_GAP);
        pane = pane.shrink2(vec2(
            if app.note_focus || super::narrow(ui.ctx()) {
                gap
            } else {
                10.0
            },
            gap,
        ));
        glass::Plate::begin(ui, glass::Surface::Welcome).finish(ui, &p, pane);
    } else {
        ui.painter().rect_filled(pane, 0.0, p.panel);
    }
    let top = header_rect(ui.ctx(), &p, pane);
    let bar = Rect::from_center_size(
        pos2(pane.center().x, pane.bottom() - 44.0),
        vec2(226.0_f32.min(pane.width() - 16.0), 50.0),
    );
    let area = pane
        .with_min_y(top.bottom() + 2.0)
        .with_max_y(bar.top() - 8.0);
    let mut save = false;
    ui.push_id(key, |ui| {
        ui.shrink_clip_rect(pane);
        save |= header(ui, app, &mut note, top);
        if area.is_positive() {
            document(ui, app, &mut note, key, area, &mut save);
        }
        save |= toolbar(ui, app, &mut note, key, bar);
    });
    if save || app.notes.iter().find(|n| n.id == note.id) != Some(&note) {
        note.updated_at = crate::util::now();
        app.actions.push(Action::UpdateNote {
            note,
            immediate: save,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn floating_buttons_have_a_gap_even_at_narrow_widths() {
        for width in [284.0, 360.0, 428.0, 980.0] {
            let row = Rect::from_min_size(pos2(0.0, 26.0), vec2(width, 36.0));
            for (left, right) in [(0.0, 150.0), (150.0, 0.0)] {
                let room = reserve_pill(row, 255.0, (left, right), 0.0);
                if width < 405.0 {
                    assert!(
                        row.top() + room.top
                            >= super::super::LIQUID_CAPTION_TOP
                                + super::super::LIQUID_CAPTION_HEIGHT
                                + super::super::LIQUID_CAPTION_GAP
                    );
                } else {
                    assert_eq!((room.left, room.right), (left, right));
                }
            }
        }
    }

    #[test]
    fn editor_never_uses_the_caption_buttons() {
        for (width, left, right) in [
            (1180.0, 0.0, 145.0),
            (355.0, 0.0, 145.0),
            (360.0, 104.0, 0.0),
            (720.0, 90.0, 122.0),
        ] {
            let ctx = egui::Context::default();
            crate::theme::preview_titlebar(
                &ctx,
                fastframe_titlebar::Footprint {
                    left,
                    right,
                    height: 46.0,
                },
            );
            let window = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 660.0));
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(window),
                    ..Default::default()
                },
                |ui| {
                    for inset in [0.0, 16.0] {
                        let row = header_rect(ui.ctx(), &Palette::dark(), window.shrink(inset));
                        assert!(
                            row.top() >= 46.0
                                || (row.left() >= left && row.right() <= width - right)
                        );
                    }
                },
            );
            output.textures_delta.clear();
        }
    }
}
