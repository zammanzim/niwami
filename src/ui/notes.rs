//! Local private Notes view: chat-list-style sidebar and clean editor pane.
//!
//! All notes are stored locally in the account's encrypted `archive.db`.

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, pos2, vec2,
};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Note, NoteColor, NoteFilter, NoteTodo};
use crate::theme::{self, Icon, Palette};

fn color_rgb(color: NoteColor) -> Color32 {
    match color {
        NoteColor::Green => Color32::from_rgb(0x22, 0xc5, 0x5e),
        NoteColor::Blue => Color32::from_rgb(0x3b, 0x82, 0xf6),
        NoteColor::Amber => Color32::from_rgb(0xf5, 0x9e, 0x0b),
        NoteColor::Purple => Color32::from_rgb(0xa8, 0x55, 0xf7),
        NoteColor::Rose => Color32::from_rgb(0xf4, 0x3f, 0x5e),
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

/// Renders the Notes list column inside the shared chat list panel.
pub fn list(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let liquid = palette.is_liquid_glass();

    // Filter chips strip.
    Frame::new()
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                let chips = [
                    (NoteFilter::All, "All"),
                    (NoteFilter::Pinned, "Pinned"),
                    (NoteFilter::Checklist, "Checklist"),
                    (NoteFilter::Idea, "Idea"),
                    (NoteFilter::Personal, "Personal"),
                ];
                for (filter, label) in chips {
                    let active = app.notes_filter == filter;
                    let fill = if active {
                        palette.accent.gamma_multiply(0.22)
                    } else if liquid {
                        Color32::from_white_alpha(16)
                    } else {
                        palette.surface_hover
                    };
                    let stroke = if active {
                        palette.accent.gamma_multiply(0.70)
                    } else if liquid {
                        Color32::from_white_alpha(28)
                    } else {
                        palette.outline
                    };
                    let fg = if active {
                        palette.accent
                    } else {
                        palette.secondary
                    };
                    let chip = Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(1.0, stroke))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(9, 3))
                        .show(ui, |ui| {
                            theme::text(
                                ui,
                                gettext(locale, label).as_ref(),
                                theme::medium(11.5),
                                fg,
                            );
                        });
                    if ui
                        .interact(
                            chip.response.rect,
                            ui.scope_id().with(("notes-filter", label)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        app.actions.push(Action::SetNoteFilter(filter));
                    }
                }
            });
        });

    ui.add_space(4.0);
    let divider = if liquid {
        Color32::from_white_alpha(24)
    } else {
        palette.outline
    };
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, divider),
    );

    let rows: Vec<Note> = filtered_notes(app).into_iter().cloned().collect();
    let count = rows.len();
    let footer_h = 30.0;
    let list_h = (ui.available_height() - footer_h).max(80.0);

    egui::ScrollArea::vertical()
        .id_salt("notes-list-scroll")
        .max_height(list_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if rows.is_empty() {
                ui.add_space(36.0);
                ui.vertical_centered(|ui| {
                    theme::icon(ui, Icon::FileText, 28.0, palette.dim);
                    ui.add_space(8.0);
                    let empty_label = if !app.notes.is_empty() {
                        gettext(locale, "No matching notes.")
                    } else {
                        gettext(locale, "No notes yet. Click + to create one.")
                    };
                    theme::text(
                        ui,
                        empty_label.as_ref(),
                        theme::regular(12.5),
                        palette.secondary,
                    );
                });
                return;
            }
            Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for note in &rows {
                    let selected = app.selected_note.as_deref() == Some(note.id.as_str());
                    note_row(ui, &palette, locale, note, selected, &mut app.actions);
                }
            });
        });

    // Subtle footer row: note count and local-storage hint.
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, divider),
    );
    Frame::new()
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let count_label = if count == 1 {
                    gettext(locale, "1 note").into_owned()
                } else {
                    gettext(locale, "{count} notes").replace("{count}", &count.to_string())
                };
                theme::text(ui, &count_label, theme::regular(11.5), palette.dim);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    theme::text(
                        ui,
                        gettext(locale, "Saved locally").as_ref(),
                        theme::regular(11.5),
                        palette.dim,
                    );
                });
            });
        });
}

fn note_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    note: &Note,
    selected: bool,
    actions: &mut Vec<Action>,
) {
    let liquid = palette.is_liquid_glass();
    let width = ui.available_width();
    let has_meta = note.pinned || !note.todos.is_empty();
    let row_h = if has_meta { 70.0 } else { 54.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let bg = if selected {
        if liquid {
            palette.accent.gamma_multiply(0.20)
        } else {
            palette.surface_active
        }
    } else if resp.hovered() {
        if liquid {
            Color32::from_white_alpha(18)
        } else {
            palette.surface_hover
        }
    } else {
        Color32::TRANSPARENT
    };
    let border = if selected {
        palette.accent.gamma_multiply(0.45)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(12), bg);
    if selected {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
    }

    // Color dot.
    let dot_center = pos2(rect.left() + 16.0, rect.top() + 20.0);
    ui.painter()
        .circle_filled(dot_center, 4.5, color_rgb(note.color));

    let content_left = rect.left() + 29.0;
    let content_right = rect.right() - 10.0;
    let stamp = crate::util::chat_stamp(locale, note.updated_at);
    let title = if note.title.trim().is_empty() {
        gettext(locale, "Untitled note").into_owned()
    } else {
        note.title.clone()
    };
    let snippet = {
        let flat = note.body.replace('\n', " ");
        let trimmed = flat.trim();
        if !trimmed.is_empty() {
            trimmed.to_owned()
        } else if let Some(first_todo) = note.todos.first() {
            first_todo.text.clone()
        } else {
            gettext(locale, "Empty…").into_owned()
        }
    };

    // Title + timestamp row.
    let time_galley = crate::bidi::layout_job(
        ui,
        egui::text::LayoutJob::simple_singleline(stamp, theme::regular(11.0), palette.dim),
    );
    let time_x = content_right - time_galley.size().x;
    let title_max = (time_x - 8.0 - content_left).max(20.0);
    let mut title_job =
        egui::text::LayoutJob::simple_singleline(title, theme::semibold(13.0), palette.text);
    title_job.wrap = egui::text::TextWrapping {
        max_width: title_max,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    let title_galley = crate::bidi::layout_job(ui, title_job);
    ui.painter().galley(
        pos2(content_left, rect.top() + 11.0),
        title_galley,
        palette.text,
    );
    ui.painter().galley(
        pos2(time_x, rect.top() + 12.0),
        time_galley,
        palette.dim,
    );

    // Snippet line.
    let mut snip_job =
        egui::text::LayoutJob::simple_singleline(snippet, theme::regular(12.0), palette.secondary);
    snip_job.wrap = egui::text::TextWrapping {
        max_width: (content_right - content_left).max(20.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    let snip_galley = crate::bidi::layout_job(ui, snip_job);
    ui.painter().galley(
        pos2(content_left, rect.top() + 30.0),
        snip_galley,
        palette.secondary,
    );

    // Meta line (Pinned + Checklist progress).
    if has_meta {
        let mut x = content_left;
        let y = rect.top() + 49.0;
        if note.pinned {
            let pin_galley = crate::bidi::layout_job(
                ui,
                egui::text::LayoutJob::simple_singleline(
                    gettext(locale, "Pinned").into_owned(),
                    theme::medium(11.0),
                    palette.accent,
                ),
            );
            let w = pin_galley.size().x;
            ui.painter().galley(pos2(x, y), pin_galley, palette.accent);
            x += w + 8.0;
        }
        if !note.todos.is_empty() {
            let done = note.todos.iter().filter(|t| t.done).count();
            let text = format!("{done}/{} done", note.todos.len());
            let todo_galley = crate::bidi::layout_job(
                ui,
                egui::text::LayoutJob::simple_singleline(
                    text,
                    theme::regular(11.0),
                    palette.secondary,
                ),
            );
            let badge_rect = Rect::from_min_size(
                pos2(x, y - 1.0),
                vec2(todo_galley.size().x + 10.0, todo_galley.size().y + 2.0),
            );
            ui.painter().rect_filled(
                badge_rect,
                CornerRadius::same(6),
                if liquid {
                    Color32::from_white_alpha(20)
                } else {
                    palette.surface_hover
                },
            );
            ui.painter().galley(
                pos2(x + 5.0, y),
                todo_galley,
                palette.secondary,
            );
        }
    }

    if resp.clicked() {
        actions.push(Action::SelectNote(Some(note.id.clone())));
    }
}

/// Renders the main right-hand Note Editor pane.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let liquid = palette.is_liquid_glass();

    let selected = app
        .selected_note
        .as_deref()
        .and_then(|id| app.notes.iter().find(|n| n.id == id))
        .cloned();

    let Some(mut note) = selected else {
        if liquid {
            let title = gettext(locale, "Private Notes");
            let desc = gettext(
                locale,
                "Jot down thoughts, links, or checklists. Everything stays encrypted locally on this device.",
            );
            let card = super::welcome::Card {
                icon: Some(Icon::FileText),
                title: &title,
                description: &desc,
                footer: "",
                actions: &[],
            };
            card.show(ui, &palette);
        } else {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.34);
                    theme::icon(ui, Icon::FileText, 44.0, palette.dim);
                    ui.add_space(10.0);
                    theme::text(
                        ui,
                        gettext(locale, "Select a note or create a new one").as_ref(),
                        theme::semibold(16.0),
                        palette.text,
                    );
                    ui.add_space(10.0);
                    if theme::pill_button(
                        ui,
                        &palette,
                        gettext(locale, "New note").as_ref(),
                        true,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::CreateNote);
                    }
                });
            });
        }
        return;
    };

    let divider = if liquid {
        Color32::from_white_alpha(24)
    } else {
        palette.outline
    };
    let mut changed_debounced = false;
    let mut changed_immediate = false;

    let outer = ui.available_rect_before_wrap();
    let plate = liquid.then(|| super::glass::Plate::begin(ui, super::glass::Surface::Welcome));
    let card_rect = outer.shrink(if liquid { 8.0 } else { 0.0 });
    let frame = if liquid {
        Frame::new()
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(22))
            .inner_margin(Margin::ZERO)
    } else {
        Frame::new()
            .fill(palette.panel)
            .inner_margin(Margin::ZERO)
    };

    let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(card_rect), |ui| {
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(ui.available_height());
            ui.spacing_mut().item_spacing.y = 0.0;

            // Header bar.
            Frame::new()
                .inner_margin(Margin::symmetric(18, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 4.5, color_rgb(note.color));
                        ui.add_space(6.0);
                        let meta = gettext(locale, "Edited {time} · saved locally").replace(
                            "{time}",
                            &crate::util::moment_stamp(locale, note.updated_at),
                        );
                        theme::text(ui, &meta, theme::regular(12.0), palette.secondary);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if theme::icon_button(
                                ui,
                                Icon::Trash,
                                16.0,
                                palette.secondary,
                                palette.danger,
                                gettext(locale, "Delete note").as_ref(),
                            )
                            .clicked()
                            {
                                app.actions.push(Action::DeleteNote(note.id.clone()));
                            }
                            if theme::pill_button(
                                ui,
                                &palette,
                                gettext(locale, "+ Checklist").as_ref(),
                                false,
                            )
                            .clicked()
                            {
                                note.todos.push(NoteTodo {
                                    text: gettext(locale, "New item").into_owned(),
                                    done: false,
                                });
                                changed_immediate = true;
                            }
                            if theme::pill_button(
                                ui,
                                &palette,
                                gettext(locale, if note.pinned { "Unpin" } else { "Pin" }).as_ref(),
                                note.pinned,
                            )
                            .clicked()
                            {
                                note.pinned = !note.pinned;
                                changed_immediate = true;
                            }
                            ui.add_space(4.0);
                            // Color dots (reversed order due to right-to-left layout).
                            for color in NoteColor::ALL.into_iter().rev() {
                                let (c_rect, c_resp) =
                                    ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                                let c_resp = c_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let selected = note.color == color;
                                ui.painter().circle_filled(
                                    c_rect.center(),
                                    if selected { 6.5 } else { 5.5 },
                                    color_rgb(color),
                                );
                                if selected {
                                    ui.painter().circle_stroke(
                                        c_rect.center(),
                                        8.0,
                                        Stroke::new(1.5, palette.text.gamma_multiply(0.8)),
                                    );
                                }
                                if c_resp.clicked() && note.color != color {
                                    note.color = color;
                                    changed_immediate = true;
                                }
                            }
                        });
                    });
                });

            ui.painter().hline(
                ui.available_rect_before_wrap().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, divider),
            );

            // Scrollable editor body.
            let footer_h = 34.0;
            let body_h = (ui.available_height() - footer_h).max(120.0);
            egui::ScrollArea::vertical()
                .id_salt(("note-editor-body", &note.id))
                .max_height(body_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(Margin::symmetric(24, 18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 12.0;

                            // Title field.
                            let title_resp = ui.add(
                                egui::TextEdit::singleline(&mut note.title)
                                    .id(egui::Id::unique(("note-title", &note.id)))
                                    .hint_text(gettext(locale, "Note title…").as_ref())
                                    .font(theme::bold(21.0))
                                    .text_color(palette.text)
                                    .frame(Frame::NONE)
                                    .desired_width(f32::INFINITY),
                            );
                            if title_resp.changed() {
                                changed_debounced = true;
                            }

                            // Tags strip.
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                for (tag_key, tag_label) in
                                    [("idea", "Idea"), ("personal", "Personal")]
                                {
                                    let has = note.tags.iter().any(|t| t == tag_key);
                                    let chip = Frame::new()
                                        .fill(if has {
                                            palette.accent.gamma_multiply(0.18)
                                        } else {
                                            Color32::TRANSPARENT
                                        })
                                        .stroke(Stroke::new(
                                            1.0,
                                            if has {
                                                palette.accent.gamma_multiply(0.55)
                                            } else {
                                                divider
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(Margin::symmetric(9, 2))
                                        .show(ui, |ui| {
                                            let prefix = if has { "#" } else { "+ " };
                                            theme::text(
                                                ui,
                                                &format!(
                                                    "{prefix}{}",
                                                    gettext(locale, tag_label).as_ref()
                                                ),
                                                theme::medium(11.5),
                                                if has {
                                                    palette.accent
                                                } else {
                                                    palette.secondary
                                                },
                                            );
                                        });
                                    if ui
                                        .interact(
                                            chip.response.rect,
                                            ui.scope_id().with(("note-tag", tag_key)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        if has {
                                            note.tags.retain(|t| t != tag_key);
                                        } else {
                                            note.tags.push(tag_key.to_owned());
                                        }
                                        changed_immediate = true;
                                    }
                                }
                            });

                            // Interactive checklist items.
                            if !note.todos.is_empty() {
                                let mut remove_idx = None;
                                for (idx, todo) in note.todos.iter_mut().enumerate() {
                                    Frame::new()
                                        .fill(if liquid {
                                            Color32::from_white_alpha(14)
                                        } else {
                                            palette.surface_hover
                                        })
                                        .stroke(Stroke::new(1.0, divider))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                if ui.checkbox(&mut todo.done, "").changed() {
                                                    changed_immediate = true;
                                                }
                                                let todo_color = if todo.done {
                                                    palette.dim
                                                } else {
                                                    palette.text
                                                };
                                                let edit = ui.add(
                                                    egui::TextEdit::singleline(&mut todo.text)
                                                        .id(egui::Id::unique((
                                                            "note-todo",
                                                            &note.id,
                                                            idx,
                                                        )))
                                                        .font(theme::regular(13.0))
                                                        .text_color(todo_color)
                                                        .frame(Frame::NONE)
                                                        .desired_width(
                                                            (ui.available_width() - 28.0).max(60.0),
                                                        ),
                                                );
                                                if edit.changed() {
                                                    changed_debounced = true;
                                                }
                                                if theme::icon_button(
                                                    ui,
                                                    Icon::X,
                                                    13.0,
                                                    palette.dim,
                                                    palette.danger,
                                                    gettext(locale, "Remove item").as_ref(),
                                                )
                                                .clicked()
                                                {
                                                    remove_idx = Some(idx);
                                                }
                                            });
                                        });
                                }
                                if let Some(idx) = remove_idx {
                                    note.todos.remove(idx);
                                    changed_immediate = true;
                                }
                            }

                            // Freeform note body.
                            let body_resp = ui.add(
                                egui::TextEdit::multiline(&mut note.body)
                                    .id(egui::Id::unique(("note-body", &note.id)))
                                    .hint_text(
                                        gettext(
                                            locale,
                                            "Write anything here… auto-saved locally as you type.",
                                        )
                                        .as_ref(),
                                    )
                                    .font(theme::regular(14.0))
                                    .text_color(palette.text)
                                    .frame(Frame::NONE)
                                    .desired_rows(12)
                                    .desired_width(f32::INFINITY),
                            );
                            if body_resp.changed() {
                                changed_debounced = true;
                            }
                        });
                });

            // Bottom status bar.
            ui.painter().hline(
                ui.available_rect_before_wrap().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, divider),
            );
            Frame::new()
                .inner_margin(Margin::symmetric(18, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let words = note.title.split_whitespace().count()
                        + note.body.split_whitespace().count();
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            &format!("{words} words"),
                            theme::regular(11.5),
                            palette.dim,
                        );
                        if !note.todos.is_empty() {
                            let done = note.todos.iter().filter(|t| t.done).count();
                            ui.add_space(12.0);
                            theme::text(
                                ui,
                                &format!("{done}/{} checklist done", note.todos.len()),
                                theme::regular(11.5),
                                palette.secondary,
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            theme::text(
                                ui,
                                gettext(locale, "Auto-save active").as_ref(),
                                theme::regular(11.5),
                                palette.dim,
                            );
                            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter().circle_filled(
                                dot.center(),
                                3.0,
                                Color32::from_rgb(0x22, 0xc5, 0x5e),
                            );
                        });
                    });
                });
        })
    });

    if let Some(plate) = plate {
        plate.finish(ui, &palette, shown.response.rect);
    }

    if changed_immediate || changed_debounced {
        note.updated_at = crate::util::now();
        app.actions.push(Action::UpdateNote {
            note,
            immediate: changed_immediate,
        });
    }
}
