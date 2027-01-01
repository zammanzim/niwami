//! Local Smart Unread Digest: filters important unread messages (mentions,
//! replies to you, links, documents/polls, group admins, and pinned contacts)
//! directly from the loaded archive with zero external calls.

use std::collections::HashSet;

use egui::{Align, CornerRadius, Frame, Margin, Rect, Sense, Stroke, pos2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Chat, Content, DigestFilter, Message};
use crate::theme::{self, Icon};

#[derive(Clone, Debug)]
pub(super) struct DigestItem {
    pub id: String,
    pub sender_label: String,
    pub timestamp: i64,
    pub preview: String,
    pub is_mention: bool,
    pub is_link: bool,
    pub is_file_or_poll: bool,
    pub is_admin_or_pinned: bool,
}

impl DigestItem {
    fn matches(&self, filter: DigestFilter) -> bool {
        match filter {
            DigestFilter::All => true,
            DigestFilter::Mentions => self.is_mention,
            DigestFilter::Links => self.is_link,
            DigestFilter::FilesAndPolls => self.is_file_or_poll,
            DigestFilter::AdminsAndPinned => self.is_admin_or_pinned,
        }
    }
}

fn text_has_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("http://") || lower.contains("https://") || lower.contains("www.")
}

fn message_has_link(message: &Message) -> bool {
    match &message.content {
        Content::Text { text, preview } => preview.is_some() || text_has_url(text),
        Content::Interactive { text, .. } => text_has_url(text),
        Content::Image { caption, .. }
        | Content::Video { caption, .. }
        | Content::Document { caption, .. } => caption.as_deref().is_some_and(text_has_url),
        _ => false,
    }
}

fn classify_message(
    app: &App,
    chat: &Chat,
    message: &Message,
    my_ids: &HashSet<&str>,
    pinned_contacts: &HashSet<&str>,
) -> Option<(bool, bool, bool, bool)> {
    if message.from_me
        || crate::model::local_message_id(&message.id)
        || matches!(
            message.content,
            Content::Revoked | Content::DisappearingTimer { .. }
        )
    {
        return None;
    }
    let is_mention = app.addresses_us(message)
        || message
            .quoted
            .as_ref()
            .is_some_and(|quoted| my_ids.contains(quoted.id.as_str()));
    let is_link = message_has_link(message);
    let is_file_or_poll = matches!(message.content, Content::Document { .. } | Content::Poll { .. });
    let is_admin_or_pinned = (chat.is_group()
        && (chat.is_group_admin(&message.sender) || chat.is_group_creator(&message.sender)))
        || pinned_contacts.contains(message.sender.as_str());
    (is_mention || is_link || is_file_or_poll || is_admin_or_pinned).then_some((
        is_mention,
        is_link,
        is_file_or_poll,
        is_admin_or_pinned,
    ))
}

fn collect_from_messages<'a>(
    app: &'a App,
    messages: &'a [Message],
    window_count: u32,
) -> (Vec<&'a Message>, HashSet<&'a str>, HashSet<&'a str>) {
    let my_ids: HashSet<&str> = messages
        .iter()
        .filter(|message| message.from_me)
        .map(|message| message.id.as_str())
        .collect();
    let pinned_contacts: HashSet<&str> = app
        .chats
        .iter()
        .filter(|known| !known.is_group() && known.pinned)
        .map(|known| known.id.as_str())
        .collect();
    let limit = window_count.max(1) as usize;
    let mut incoming: Vec<&Message> = messages
        .iter()
        .rev()
        .filter(|message| !message.from_me && !crate::model::local_message_id(&message.id))
        .take(limit)
        .collect();
    incoming.reverse();
    (incoming, my_ids, pinned_contacts)
}

fn collect_window<'a>(
    app: &'a App,
    chat: &Chat,
    window_count: u32,
) -> (Vec<&'a Message>, HashSet<&'a str>, HashSet<&'a str>) {
    let Some(conversation) = app.conversations.get(&chat.id) else {
        return (Vec::new(), HashSet::new(), HashSet::new());
    };
    collect_from_messages(app, &conversation.messages, window_count)
}

/// Counts important incoming messages inside the latest `window_count` unread rows
/// from an already-borrowed message slice (used while `conversation` is taken out of `app`).
pub(super) fn important_count_in_messages(
    app: &App,
    chat: &Chat,
    messages: &[Message],
    window_count: u32,
) -> usize {
    if window_count == 0 {
        return 0;
    }
    let (incoming, my_ids, pinned_contacts) = collect_from_messages(app, messages, window_count);
    incoming
        .into_iter()
        .filter(|message| classify_message(app, chat, message, &my_ids, &pinned_contacts).is_some())
        .count()
}

fn build_items(app: &App, chat: &Chat, window_count: u32) -> Vec<DigestItem> {
    let (incoming, my_ids, pinned_contacts) = collect_window(app, chat, window_count);
    let mut items = Vec::new();
    for message in incoming {
        let Some((is_mention, is_link, is_file_or_poll, is_admin_or_pinned)) =
            classify_message(app, chat, message, &my_ids, &pinned_contacts)
        else {
            continue;
        };
        let sender_label = if chat.is_group() {
            app.display_name_or(&message.sender, message.sender_name.as_deref())
        } else {
            app.chat_title(chat)
        };
        let raw_preview = message.summary();
        let preview = app
            .preview_line(&raw_preview, message)
            .replace('\n', " ")
            .trim()
            .to_owned();
        items.push(DigestItem {
            id: message.id.clone(),
            sender_label,
            timestamp: message.timestamp,
            preview,
            is_mention,
            is_link,
            is_file_or_poll,
            is_admin_or_pinned,
        });
    }
    items
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    if !app.is_linked() || app.app_lock.is_locked() {
        app.unread_digest = None;
        return;
    }
    let Some(view) = app.unread_digest.clone() else {
        return;
    };
    let Some(chat) = app.chat(&view.chat).cloned() else {
        app.unread_digest = None;
        return;
    };

    let items = build_items(app, &chat, view.count);
    let counts = [
        items.len(),
        items.iter().filter(|i| i.is_mention).count(),
        items.iter().filter(|i| i.is_link).count(),
        items.iter().filter(|i| i.is_file_or_poll).count(),
        items.iter().filter(|i| i.is_admin_or_pinned).count(),
    ];
    let palette = app.chat_palette(&chat.id);
    let liquid = palette.is_liquid_glass();
    let locale = app.locale;
    let chat_title = app.chat_title(&chat);
    let screen = ctx.content_rect();
    let card_w = 460.0_f32.min((screen.width() - 32.0).max(300.0));
    let card_h = 520.0_f32.min((screen.height() - 48.0).max(320.0));

    let backdrop = egui::Area::new(egui::Id::unique("unread-digest-backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(130));
            resp
        });
    if backdrop.inner.clicked() {
        app.actions.push(Action::CloseUnreadDigest);
    }

    let card_pos = pos2(
        screen.center().x - card_w / 2.0,
        screen.center().y - card_h / 2.0,
    );
    let card_rect = Rect::from_min_size(card_pos, vec2(card_w, card_h));
    let fill = if liquid {
        palette.overlay.gamma_multiply(0.92)
    } else {
        palette.overlay
    };
    let stroke = if liquid {
        Stroke::new(1.0, egui::Color32::from_white_alpha(super::glass::PLATE_EDGE))
    } else {
        Stroke::new(1.0, palette.outline)
    };
    let corner = CornerRadius::same(if liquid { 22 } else { 16 });

    egui::Area::new(egui::Id::unique("unread-digest-card"))
        .order(egui::Order::Foreground)
        .fixed_pos(card_rect.min)
        .show(ctx, |ui| {
            Frame::new()
                .fill(fill)
                .stroke(stroke)
                .corner_radius(corner)
                .shadow(palette.modal_shadow())
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(card_w - 36.0);
                    ui.set_max_height(card_h - 36.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            theme::text(
                                ui,
                                gettext(locale, "Unread digest"),
                                theme::semibold(17.0),
                                palette.text,
                            );
                            let subtitle = format!(
                                "{chat_title} · {}",
                                gettext(locale, "{count} unread checked")
                                    .replace("{count}", &view.count.to_string())
                            );
                            theme::text(ui, subtitle, theme::regular(12.5), palette.secondary);
                        });
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if theme::icon_button(
                                ui,
                                Icon::X,
                                18.0,
                                palette.secondary,
                                palette.text,
                                gettext(locale, "Close").as_ref(),
                            )
                            .clicked()
                            {
                                app.actions.push(Action::CloseUnreadDigest);
                            }
                        });
                    });
                    ui.add_space(10.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for (index, filter) in DigestFilter::ALL.into_iter().enumerate() {
                            let label = match filter {
                                DigestFilter::All => gettext(locale, "All"),
                                DigestFilter::Mentions => gettext(locale, "Mentions"),
                                DigestFilter::Links => gettext(locale, "Links"),
                                DigestFilter::FilesAndPolls => gettext(locale, "Files & Polls"),
                                DigestFilter::AdminsAndPinned => gettext(locale, "Admins & Pinned"),
                            };
                            let text = format!("{label} ({})", counts[index]);
                            let active = view.filter == filter;
                            let chip_fill = if active {
                                palette.accent.gamma_multiply(0.24)
                            } else {
                                palette.surface
                            };
                            let chip_stroke = if active {
                                Stroke::new(1.0, palette.accent.gamma_multiply(0.75))
                            } else {
                                Stroke::new(1.0, palette.outline)
                            };
                            let chip_color = if active {
                                palette.accent
                            } else {
                                palette.secondary
                            };
                            let resp = Frame::new()
                                .fill(chip_fill)
                                .stroke(chip_stroke)
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(Margin::symmetric(10, 4))
                                .show(ui, |ui| {
                                    theme::text(ui, text, theme::medium(12.0), chip_color);
                                })
                                .response;
                            if ui
                                .interact(
                                    resp.rect,
                                    ui.scope_id().with(("digest-filter", index)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                app.actions.push(Action::SetUnreadDigestFilter(filter));
                            }
                        }
                    });
                    ui.add_space(10.0);

                    let filtered: Vec<&DigestItem> = items
                        .iter()
                        .filter(|item| item.matches(view.filter))
                        .collect();
                    if filtered.is_empty() {
                        ui.add_space(28.0);
                        ui.vertical_centered(|ui| {
                            theme::text(
                                ui,
                                gettext(locale, "No highlights in this unread window."),
                                theme::regular(13.5),
                                palette.secondary,
                            );
                        });
                        ui.add_space(28.0);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("unread-digest-scroll")
                            .max_height((card_h - 160.0).max(160.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                for item in filtered {
                                    let row = Frame::new()
                                        .fill(palette.surface.gamma_multiply(if liquid {
                                            0.55
                                        } else {
                                            0.85
                                        }))
                                        .stroke(Stroke::new(1.0, palette.outline))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(Margin::symmetric(12, 9))
                                        .show(ui, |ui| {
                                            ui.set_width((card_w - 68.0).max(180.0));
                                            ui.horizontal(|ui| {
                                                theme::text(
                                                    ui,
                                                    item.sender_label.as_str(),
                                                    theme::semibold(12.5),
                                                    palette.text,
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        theme::text(
                                                            ui,
                                                            crate::util::clock(item.timestamp),
                                                            theme::regular(11.0),
                                                            palette.dim,
                                                        );
                                                    },
                                                );
                                            });
                                            ui.add_space(2.0);
                                            let preview = if item.preview.is_empty() {
                                                gettext(locale, "Message").into_owned()
                                            } else {
                                                item.preview.clone()
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(preview)
                                                        .font(theme::regular(12.5))
                                                        .color(palette.secondary),
                                                )
                                                .truncate(),
                                            );
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                                for (flag, tag) in [
                                                    (item.is_mention, "Mention / Reply"),
                                                    (item.is_link, "Link"),
                                                    (item.is_file_or_poll, "File / Poll"),
                                                    (item.is_admin_or_pinned, "Admin / Pinned"),
                                                ] {
                                                    if !flag {
                                                        continue;
                                                    }
                                                    Frame::new()
                                                        .fill(palette.accent.gamma_multiply(0.18))
                                                        .corner_radius(CornerRadius::same(8))
                                                        .inner_margin(Margin::symmetric(6, 2))
                                                        .show(ui, |ui| {
                                                            theme::text(
                                                                ui,
                                                                gettext(locale, tag),
                                                                theme::medium(10.5),
                                                                palette.accent,
                                                            );
                                                        });
                                                }
                                            });
                                        })
                                        .response;
                                    if ui
                                        .interact(
                                            row.rect,
                                            ui.scope_id().with(("digest-item", &item.id)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        app.actions.push(Action::OpenMessage {
                                            chat: chat.id.clone(),
                                            message: item.id.clone(),
                                        });
                                        app.actions.push(Action::CloseUnreadDigest);
                                    }
                                }
                            });
                    }
                });
        });
}
