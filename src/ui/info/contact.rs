//! The direct-chat overview. Group settings and channel controls stay in their own views.
use super::*;
use crate::i18n::gettext;
use crate::ui::mirror;

pub(super) fn edit_button(app: &mut App, ui: &mut egui::Ui, inset: f32) {
    let Some(info) = &app.info else { return };
    let id = info.chat.as_str();
    if app.contact_edit.is_some()
        || app.our_ids().contains(&id)
        || crate::model::ChatKind::from_id(id) != crate::model::ChatKind::Direct
    {
        return;
    }
    let shown = Shown::of(app, id);
    if shown.phone.is_none() {
        return;
    }
    let label = if app.is_saved_contact(id) {
        gettext(app.locale, "Rename")
    } else {
        gettext(app.locale, "Add to contacts")
    };
    ui.with_layout(mirror::from_end(ui, Align::Center), |ui| {
        ui.add_space(inset);
        if theme::icon_button(
            ui,
            Icon::Pencil,
            17.0,
            app.palette.text,
            app.palette.accent,
            &label,
        )
        .tab_stop(Stop::InfoControl(PENCIL_STOP))
        .clicked()
        {
            app.actions.push(Action::EditContact {
                id: shown.id,
                name: shown.name.trim_start_matches('~').to_owned(),
            });
        }
    });
}

fn shortcuts(app: &mut App, ui: &mut egui::Ui, shown: &Shown, mine: bool) {
    let id = &shown.id;
    let palette = app.palette;
    let current = app.open_chat.as_ref() == Some(id);
    let mut buttons = Vec::new();
    if !mine {
        buttons.push((
            Icon::Phone,
            gettext(app.locale, "Voice"),
            Action::StartCall(id.clone()),
        ));
        buttons.push((
            Icon::Video,
            gettext(app.locale, "Video"),
            Action::StartVideoCall(id.clone()),
        ));
    }
    if current || shown.has_chat {
        buttons.push((
            Icon::Search,
            gettext(app.locale, "Search"),
            Action::OpenChatSearch,
        ));
    }
    if !current {
        buttons.push((
            Icon::MessageCircle,
            gettext(app.locale, "Message"),
            Action::StartChat {
                id: id.clone(),
                name: shown.name.clone(),
                dismiss_dialog: false,
            },
        ));
    }
    let n = buttons.len() as f32;
    let step = (ui.available_width() / n).min(66.0);
    mirror::horizontal(ui, app.locale.rtl(), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(((ui.available_width() - n * step) * 0.5).max(0.0));
        for (index, (icon, label, action)) in buttons.into_iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(step, 64.0), Sense::click());
            let response = response
                .tab_stop(Stop::InfoControl(ACTION_STOP + index as u8))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &*label));
            let tile = Rect::from_center_size(
                pos2(rect.center().x, rect.top() + 20.0),
                vec2(50.0_f32.min(step - 4.0), 40.0),
            );
            let fill = if response.hovered() || response.has_focus() {
                palette.surface_hover
            } else if palette.is_liquid_glass() {
                palette.text.gamma_multiply(0.10)
            } else {
                palette.surface
            };
            ui.painter().rect(
                tile,
                20.0,
                fill,
                Stroke::new(1.0, palette.outline),
                egui::StrokeKind::Inside,
            );
            theme::paint_icon(ui, icon, tile, 18.0, palette.text);
            let line = widgets::line(ui, &label, theme::medium(11.0), palette.text, step - 2.0, 1);
            line.paint(
                ui,
                pos2(rect.center().x - line.size().x * 0.5, rect.top() + 47.0),
                palette.text,
            );
            theme::reveal_focus(&response);
            theme::focus_outline(ui, response.id, tile, 20.0);
            if response.bidi_hover_text(&*label).clicked() {
                if matches!(action, Action::OpenChatSearch) && !current {
                    app.actions.push(Action::OpenChat(id.clone()));
                }
                let message = matches!(action, Action::StartChat { .. });
                app.actions.push(action);
                if message {
                    app.actions.push(Action::CloseInfo);
                }
            }
        }
    });
}

#[derive(Default)]
enum Detail<'a> {
    #[default]
    Plain,
    Count(&'a str),
    Timer(&'a str),
    Switch(bool),
    Danger,
}

struct Row<'a> {
    icon: Icon,
    label: &'a str,
    stop: u8,
    detail: Detail<'a>,
    enabled: bool,
}

impl<'a> Row<'a> {
    fn new(icon: Icon, label: &'a str, stop: u8) -> Self {
        Self {
            icon,
            label,
            stop,
            detail: Detail::Plain,
            enabled: true,
        }
    }

    fn show(self, app: &App, ui: &mut egui::Ui) -> egui::Response {
        let palette = app.palette;
        let danger = matches!(self.detail, Detail::Danger);
        let color = if danger { palette.danger } else { palette.text };
        let muted = if danger { color } else { palette.secondary };
        let height = if matches!(self.detail, Detail::Timer(_)) {
            56.0
        } else {
            48.0
        };
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (auto_id, rect) = ui.allocate_space(vec2(ui.available_width(), height));
        let id = if self.stop == TIMER_STOP {
            egui::Id::unique((
                "disappearing-timer-control",
                app.info.as_ref().map_or("", |info| info.chat.as_str()),
            ))
        } else {
            auto_id
        };
        let response = ui.interact(rect, id, sense);
        let response = if self.enabled {
            response
                .tab_stop(Stop::InfoControl(self.stop))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        };
        response.widget_info(|| match self.detail {
            Detail::Switch(on) => {
                egui::WidgetInfo::selected(egui::Role::CheckBox, self.enabled, on, self.label)
            }
            Detail::Timer(value) => egui::WidgetInfo::labeled(
                egui::Role::Button,
                self.enabled,
                format!("{} {value}", self.label),
            ),
            _ => egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, self.label),
        });
        theme::reveal_focus(&response);
        if ui.is_rect_visible(rect) {
            mirror::row(ui, |ui| {
                if self.enabled && response.hovered() {
                    ui.painter().rect_filled(
                        rect.expand2(vec2(5.0, 0.0)),
                        10.0,
                        palette.surface_hover,
                    );
                }
                let center = rect.center().y;
                let tile =
                    Rect::from_center_size(pos2(rect.left() + 23.0, center), Vec2::splat(18.0));
                let faded = |c: Color32| {
                    if self.enabled {
                        c
                    } else {
                        c.gamma_multiply(0.5)
                    }
                };
                theme::paint_icon(ui, self.icon, tile, 17.0, faded(muted));
                let left = rect.left() + 50.0;
                let right = rect.right() - 8.0;
                let space = match self.detail {
                    Detail::Switch(on) => {
                        let track =
                            Rect::from_center_size(pos2(right - 17.0, center), vec2(34.0, 20.0));
                        let fill = if on {
                            palette.accent
                        } else {
                            Color32::TRANSPARENT
                        };
                        let edge = if on {
                            palette.accent
                        } else {
                            palette.secondary
                        };
                        ui.painter().rect(
                            track,
                            10.0,
                            fill,
                            Stroke::new(1.25, edge),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().circle_filled(
                            pos2(track.center().x + if on { 7.0 } else { -7.0 }, center),
                            5.5,
                            if on { palette.panel } else { palette.secondary },
                        );
                        43.0
                    }
                    Detail::Count(value) => {
                        let used = ui.painter().bidi_text(
                            pos2(right, center),
                            Align2::RIGHT_CENTER,
                            value,
                            theme::regular(13.0),
                            palette.secondary,
                        );
                        used.width() + 8.0
                    }
                    _ => 0.0,
                };
                let width = (right - left - space).max(10.0);
                let line =
                    widgets::line(ui, self.label, theme::regular(13.5), faded(color), width, 1);
                let offset = if let Detail::Timer(value) = self.detail {
                    let sub = widgets::line(ui, value, theme::regular(12.5), muted, width, 1);
                    sub.paint(ui, pos2(left, center + 1.0), muted);
                    9.0
                } else {
                    0.0
                };
                line.paint(
                    ui,
                    pos2(left, center - line.size().y * 0.5 - offset),
                    faded(color),
                );
            });
        }
        theme::focus_outline(ui, response.id, rect, 8.0);
        response
    }
}

fn divider(app: &App, ui: &mut egui::Ui) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 22.0));
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, app.palette.outline),
    );
}

pub(super) fn more_button(app: &App, ui: &mut egui::Ui, label: &str, stop: u8) -> egui::Response {
    Row::new(Icon::ChevronDown, label, stop).show(app, ui)
}

pub(super) fn media_button(app: &App, ui: &mut egui::Ui, count: Option<&str>) -> egui::Response {
    Row {
        detail: count.map_or(Detail::Plain, Detail::Count),
        ..Row::new(Icon::Image, &media_title(app), MEDIA_ROW_STOP)
    }
    .show(app, ui)
}

pub(super) fn sections(app: &mut App, ui: &mut egui::Ui, shown: &Shown, mine: bool, overlay: bool) {
    let locale = app.locale;
    let id = shown.id.as_str();
    ui.spacing_mut().item_spacing.y = 0.0;
    if app.contact_edit.is_some() && app.is_saved_contact(id) {
        ui.vertical_centered(|ui| {
            delete_button(
                app,
                ui,
                id,
                &gettext(locale, "Delete contact"),
                Stop::InfoControl(10),
            )
        });
        ui.add_space(8.0);
    }
    shortcuts(app, ui, shown, mine);
    if app.info_media_allowed() {
        divider(app, ui);
        media_row(app, ui, id, overlay);
    }
    let chat = app.chat(id).map(|chat| (chat.favorite, chat.locked));
    ui.ctx().data_mut(|data| {
        data.remove::<Option<crate::ui::dialogs::TimerRow>>(
            crate::ui::dialogs::disappearing_timer_id(),
        )
    });
    if let Some((_, locked)) = chat {
        divider(app, ui);
        if !locked
            && Row::new(Icon::Star, &gettext(locale, "Starred messages"), 12)
                .show(app, ui)
                .clicked()
        {
            app.actions.push(Action::ShowInfo(InfoView::Starred));
        }
        let label = gettext(locale, "Mute notifications");
        let mute = Row {
            detail: Detail::Switch(shown.muted),
            ..Row::new(Icon::Bell, &label, 13)
        };
        if mute.show(app, ui).clicked() {
            app.actions
                .push(Action::SetMuted(id.to_owned(), (!shown.muted).then_some(0)));
        }
        if !shown.left {
            timer(app, ui, shown);
        }
        if !locked
            && Row::new(Icon::Palette, &gettext(locale, "Chat theme"), THEME_STOP)
                .show(app, ui)
                .clicked()
        {
            app.actions.push(Action::ShowInfo(InfoView::Theme));
        }
    }
    if !mine {
        let groups = groups_in_common(app, id);
        if !groups.is_empty() {
            divider(app, ui);
            common_groups(app, ui, &groups);
        }
    }
    divider(app, ui);
    if let Some((favorite, locked)) = chat {
        let label = if favorite {
            gettext(locale, "Remove from favorites")
        } else {
            gettext(locale, "Add to favorites")
        };
        if Row::new(Icon::Heart, &label, 20).show(app, ui).clicked() {
            app.actions
                .push(Action::SetFavorite(id.to_owned(), !favorite));
        }
        let lists = Row::new(Icon::Tag, &gettext(locale, "Add to list"), 21).show(app, ui);
        fastframe_ui::Menu::new().show(&lists, |ui| {
            if let Some(chat) = app.chat(id).cloned() {
                crate::ui::labels::chat_items(app, ui, &chat);
            }
        });
        let label = gettext(locale, "Export chat");
        let export = Row {
            enabled: !locked && app.chat_export.is_none(),
            ..Row::new(Icon::Download, &label, 22)
        };
        if export.show(app, ui).clicked() {
            app.actions.push(Action::ShowDialog(Dialog::ExportChat {
                chat: id.to_owned(),
                include_media: false,
            }));
        }
    }
    let connected = app.is_connected();
    let can_block = crate::blocking::eligible(id, app.me.as_deref(), app.me_lid.as_deref());
    let blocked = app.blocklist.contains(id);
    let editable = app.blocklist.editable();
    let mut danger = |icon, label: &str, stop, enabled, dialog| {
        let row = Row {
            detail: Detail::Danger,
            enabled: connected && enabled,
            ..Row::new(icon, label, stop)
        };
        if row.show(app, ui).clicked() {
            app.actions.push(Action::ShowDialog(dialog));
        }
    };
    if shown.has_chat {
        danger(
            Icon::Eraser,
            &gettext(locale, "Clear chat"),
            23,
            true,
            Dialog::ConfirmClearChat(id.to_owned()),
        );
    }
    if can_block {
        let verb = if blocked {
            gettext(locale, "Unblock")
        } else {
            gettext(locale, "Block")
        };
        danger(
            Icon::Ban,
            &format!("{verb} {}", shown.name),
            24,
            editable,
            Dialog::ConfirmBlock {
                chat: id.to_owned(),
                blocked: !blocked,
                from_list: false,
            },
        );
    }
    if shown.has_chat {
        danger(
            Icon::Trash,
            &gettext(locale, "Delete chat"),
            25,
            true,
            Dialog::ConfirmDeleteChat(id.to_owned()),
        );
    }
}

fn timer(app: &mut App, ui: &mut egui::Ui, shown: &Shown) {
    let label = gettext(app.locale, "Disappearing messages");
    let saving = app.timer_saving.contains(&shown.id);
    let value = if saving {
        Some(gettext(app.locale, "Saving…").into_owned())
    } else {
        shown
            .timer_seconds
            .map(|s| crate::util::disappearing_value(app.locale, s))
    };
    let row = Row {
        detail: value.as_deref().map_or(Detail::Plain, Detail::Timer),
        enabled: !saving,
        ..Row::new(Icon::Timer, &label, TIMER_STOP)
    }
    .show(app, ui);
    let marker = crate::ui::dialogs::TimerRow {
        rect: row.rect,
        text: shown.timer.clone().unwrap_or_else(|| label.into_owned()),
    };
    ui.ctx().data_mut(|data| {
        data.insert_temp(crate::ui::dialogs::disappearing_timer_id(), Some(marker))
    });
    timer_menu(app, ui, shown, &row, !saving);
}

pub(super) fn starred(app: &mut App, ui: &mut egui::Ui, chat: &str, overlay: bool) {
    let back = gettext(app.locale, "Back");
    let title = gettext(app.locale, "Starred messages");
    let focus = app.info_focus.take() == Some(InfoFocus::Back);
    header(
        app,
        ui,
        Icon::ChevronLeft,
        &back,
        &title,
        Action::ShowInfo(InfoView::Overview),
        focus,
    );
    if app.chat(chat).is_none_or(|chat| chat.locked) {
        app.actions.push(Action::ShowInfo(InfoView::Overview));
        return;
    }
    let before = app.actions.len();
    crate::ui::chats::starred_list(app, ui, Some(chat));
    if overlay
        && app.actions[before..]
            .iter()
            .any(|a| matches!(a, Action::OpenMessage { .. }))
    {
        app.actions.push(Action::CloseInfo);
    }
}
