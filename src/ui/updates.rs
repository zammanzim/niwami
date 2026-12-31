//! The Updates page: the account's status ("story") updates, newest first,
//! and the viewer and composer beside them.
//!
//! Statuses live for 24 hours. The worker files them in the archive and the
//! page reads one list per poster: a ring marks a poster with something new,
//! and opening one marks their posts viewed here and on WhatsApp.

use egui::{
    Align, Color32, CornerRadius, Frame, Key, Layout, Margin, Rect, RichText, Sense, Stroke, Vec2,
    pos2, vec2,
};

use crate::app::App;
use crate::bidi::{PainterExt as _, ResponseExt as _, TextEditExt as _};
use crate::i18n::{Locale, gettext};
use crate::model::{Action, ChatId, Content, STATUS_LIFE_SECS, StatusUpdate};
use crate::theme::{self, Icon, Palette};
use crate::ui::widgets;

/// The backgrounds a text status can be posted on, as 0xAARRGGBB.
pub const BACKGROUNDS: [u32; 6] = [
    0xFF1E6E4F, 0xFF1F3A5F, 0xFF5B2A6E, 0xFF7A2E1D, 0xFF2E4A2E, 0xFF3A3A3A,
];

/// The name of a background, in the reader's language, for the swatches'
/// accessible names. Each name is its own literal, so extraction finds it.
fn background_name(locale: Locale, background: u32) -> std::borrow::Cow<'static, str> {
    match BACKGROUNDS.iter().position(|known| *known == background) {
        Some(0) => gettext(locale, "Green"),
        Some(1) => gettext(locale, "Blue"),
        Some(2) => gettext(locale, "Purple"),
        Some(3) => gettext(locale, "Red"),
        Some(4) => gettext(locale, "Olive"),
        Some(5) => gettext(locale, "Gray"),
        _ => gettext(locale, "Color"),
    }
}

/// A background as a colour.
fn background_color(background: u32) -> Color32 {
    let [alpha, red, green, blue] = background.to_be_bytes();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// The room around a pane's contents, the same on every side.
const PAD: f32 = 20.0;
/// The gap between a pane's parts.
const GAP: f32 = 12.0;
/// The height of the composer's row of controls under its card.
const CONTROLS: f32 = 36.0;
/// A post's card's corners.
const CARD_RADIUS: u8 = 10;
/// Prefix for the local preview player id of a picked draft video status.
pub const STATUS_DRAFT_VIDEO_PREFIX: &str = "status-draft-video:";

/// The player id for the status composer's current draft video pick.
pub(crate) fn status_draft_video_id(token: u64) -> String {
    format!("{STATUS_DRAFT_VIDEO_PREFIX}{token}")
}

/// Whether `path` names an MP4 clip supported for video status updates.
pub(crate) fn is_video_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
}

/// Asks for a repaint when the next status reaches its 24 hours, so an open
/// Updates page drops it without waiting for another event.
fn schedule_expiry(ctx: &egui::Context, statuses: &[StatusUpdate]) {
    let now = crate::util::now();
    if let Some(next) = statuses
        .iter()
        .filter(|status| status.is_live(now))
        .map(|status| status.timestamp + STATUS_LIFE_SECS)
        .min()
    {
        ctx.request_repaint_after(std::time::Duration::from_secs((next - now).max(1) as u64));
    }
}

/// One poster's run of statuses, oldest first, with their newest time.
#[derive(Clone, Debug)]
pub struct Group {
    pub sender: ChatId,
    pub name: String,
    pub statuses: Vec<StatusUpdate>,
}

impl Group {
    /// The newest time in the run.
    pub fn latest(&self) -> i64 {
        self.statuses
            .last()
            .map(|status| status.timestamp)
            .unwrap_or(0)
    }

    /// Whether these are our own posts.
    pub fn ours(&self) -> bool {
        self.statuses.iter().any(|status| status.from_me)
    }

    /// The name the list and the viewer give the poster: ours are "My
    /// status", as on the phone.
    pub fn title(&self, locale: Locale) -> String {
        if self.ours() {
            gettext(locale, "My status").into_owned()
        } else {
            self.name.clone()
        }
    }

    /// How many posts this device has not shown yet.
    pub fn unseen(&self) -> usize {
        self.statuses.iter().filter(|status| !status.viewed).count()
    }
}

/// Groups the statuses still inside their 24 hours by poster: ours first,
/// then the rest by their newest post, each run oldest first so the viewer
/// plays them in order.
pub fn grouped(statuses: &[StatusUpdate]) -> Vec<Group> {
    let now = crate::util::now();
    let mut groups: Vec<Group> = Vec::new();
    for status in statuses.iter().filter(|status| status.is_live(now)) {
        match groups
            .iter_mut()
            .find(|group| group.sender == status.sender)
        {
            Some(group) => group.statuses.push(status.clone()),
            None => groups.push(Group {
                sender: status.sender.clone(),
                name: status.display_name(),
                statuses: vec![status.clone()],
            }),
        }
    }
    for group in &mut groups {
        group.statuses.sort_by_key(|status| status.timestamp);
    }
    groups.sort_by(|left, right| {
        right
            .ours()
            .cmp(&left.ours())
            .then_with(|| right.latest().cmp(&left.latest()))
    });
    groups
}

/// Names are resolved when drawn, so contact changes also reach posts that
/// were filed earlier. Keep the archived label when there is no saved name.
fn groups_for_app(app: &App) -> Vec<Group> {
    let mut groups = grouped(&app.statuses);
    for group in &mut groups {
        if !group.ours()
            && let Some(name) = app
                .contacts
                .get(&group.sender)
                .and_then(|contact| contact.full_name.as_ref())
                .filter(|name| !name.trim().is_empty())
        {
            group.name.clone_from(name);
        }
    }
    groups
}

/// Stable id of a poster's row, for tests.
pub fn row_id(sender: &str) -> egui::Id {
    egui::Id::unique(("status-row", sender))
}

/// The list pane under the header: My status at the top, active statuses,
/// and the collapsible Hidden section below.
pub fn list(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    schedule_expiry(ui.ctx(), &app.statuses);
    let groups = groups_for_app(app);
    let mine = groups.iter().find(|group| group.ours()).cloned();
    let muted_set = &app.account().settings.muted_status_senders;
    let needle = crate::util::search_key(app.status_search.trim());
    let searching = !needle.is_empty();
    let mut recent = Vec::new();
    let mut viewed = Vec::new();
    let mut hidden = Vec::new();
    for group in &groups {
        if group.ours() {
            continue;
        }
        if searching && !crate::util::search_key(&group.name).contains(&needle) {
            continue;
        }
        if muted_set.iter().any(|id| id == &group.sender) {
            hidden.push(group);
        } else if group.unseen() > 0 {
            recent.push(group);
        } else {
            viewed.push(group);
        }
    }
    let mut actions = Vec::new();
    // The rows start right under the header, as the chat header's line.
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .id_salt("status-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if app.status_ghost_peek {
                Frame::new()
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        let fill = if palette.is_liquid_glass() {
                            palette.accent.gamma_multiply(0.20)
                        } else {
                            palette.surface_hover
                        };
                        let pill = Frame::new()
                            .fill(fill)
                            .stroke(Stroke::new(1.0, palette.accent.gamma_multiply(0.50)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    theme::icon(ui, Icon::EyeOff, 14.0, palette.accent);
                                    theme::text(
                                        ui,
                                        gettext(app.locale, "Ghost peek on · click to exit")
                                            .as_ref(),
                                        theme::medium(11.5),
                                        palette.accent,
                                    );
                                });
                            });
                        if ui
                            .interact(
                                pill.response.rect,
                                ui.scope_id().with("status-global-ghost-peek"),
                                Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            actions.push(Action::ToggleStatusGhostPeek);
                        }
                    });
            }
            if !searching {
                my_status_row(app, ui, mine.as_ref(), &mut actions);
            }
            if !recent.is_empty() {
                status_section_header(ui, &palette, gettext(app.locale, "Recent").as_ref());
                for group in &recent {
                    row(app, ui, group, false, &mut actions);
                }
            }
            if !viewed.is_empty() {
                status_section_header(ui, &palette, gettext(app.locale, "Viewed").as_ref());
                for group in &viewed {
                    row(app, ui, group, false, &mut actions);
                }
            }
            if searching && recent.is_empty() && viewed.is_empty() && hidden.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(gettext(app.locale, "No matching status updates").as_ref())
                            .font(theme::regular(13.0))
                            .color(palette.secondary),
                    );
                });
                return;
            }
            if !app.statuses_loaded && recent.is_empty() && viewed.is_empty() && hidden.is_empty() {
                Frame::new()
                    .inner_margin(Margin::symmetric(24, 16))
                    .show(ui, |ui| {
                        widgets::empty_state(
                            ui,
                            &palette,
                            Icon::CircleDashed,
                            gettext(app.locale, "Loading…").as_ref(),
                            gettext(app.locale, "Reading this account's status updates.").as_ref(),
                        );
                    });
                return;
            }
            if !searching {
                hidden_section_header(app, ui, &mut actions);
            }
            if (searching && !hidden.is_empty()) || (!searching && app.status_hidden_expanded) {
                if searching {
                    status_section_header(ui, &palette, gettext(app.locale, "Hidden").as_ref());
                }
                if hidden.is_empty() {
                    Frame::new()
                        .inner_margin(Margin::symmetric(18, 6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    gettext(app.locale, "No hidden status updates").as_ref(),
                                )
                                .font(theme::regular(13.0))
                                .color(palette.dim),
                            );
                        });
                } else {
                    for group in &hidden {
                        row(app, ui, group, true, &mut actions);
                    }
                }
            }
        });
    app.actions.extend(actions);
}

/// Muted section heading ("Recent", "Viewed") matching WhatsApp Web Status.
fn status_section_header(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    ui.add_space(12.0);
    Frame::new()
        .inner_margin(Margin {
            left: 18,
            right: 18,
            top: 0,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .font(theme::medium(13.5))
                    .color(palette.secondary),
            );
        });
}

/// Pinned "My status" row at the top of the Status list, matching WhatsApp Web.
fn my_status_row(
    app: &mut App,
    ui: &mut egui::Ui,
    mine: Option<&Group>,
    actions: &mut Vec<Action>,
) {
    super::mirror::row(ui, |ui| {
        use super::chats::row_layout as layout;
        let palette = app.palette;
        let locale = app.locale;
        let selected = mine.is_some_and(|group| {
            app.status_viewer.as_deref() == Some(group.sender.as_str()) && !app.status_composing
        });
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, theme::ROW_HEIGHT), Sense::hover());
        let response = ui
            .interact(rect, egui::Id::unique("status-my-row"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        theme::reveal_focus(&response);
        if response.clicked() {
            if let Some(group) = mine {
                actions.push(Action::OpenStatusSender(group.sender.clone()));
            } else {
                actions.push(Action::ComposeStatus);
            }
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        if selected {
            widgets::row_highlight(ui, &palette, rect, palette.surface_active);
        } else if response.hovered() {
            widgets::row_highlight(ui, &palette, rect, palette.surface_hover);
        }
        let avatar_rect = Rect::from_center_size(
            pos2(rect.left() + layout::AVATAR_CENTER, rect.center().y),
            Vec2::splat(layout::AVATAR),
        );
        let me_id = app.me.as_deref().unwrap_or("me").to_owned();
        let me_name = app
            .contacts
            .get(&me_id)
            .and_then(|c| c.full_name.as_deref().or(c.push_name.as_deref()))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("Me")
            .to_owned();
        if let Some(group) = mine {
            paint_status_preview(app, ui, avatar_rect, group, &me_name, &me_id);
            paint_status_ring(
                ui.painter(),
                avatar_rect.center(),
                layout::AVATAR / 2.0 + RING_GAP + RING_WIDTH / 2.0,
                &group.statuses,
                palette.accent,
                Color32::from_rgb(0x5f, 0x66, 0x69),
            );
        } else {
            let picture = app.avatar(&me_id);
            widgets::paint_avatar(
                ui,
                &palette,
                avatar_rect,
                &me_name,
                &me_id,
                picture.as_deref(),
            );
            let badge_center = pos2(avatar_rect.right() - 4.0, avatar_rect.bottom() - 4.0);
            ui.painter()
                .circle_filled(badge_center, 10.5, palette.panel);
            ui.painter()
                .circle_filled(badge_center, 8.5, palette.accent);
            let plus_rect = Rect::from_center_size(badge_center, Vec2::splat(11.0));
            theme::paint_icon(ui, Icon::Plus, plus_rect, 11.0, Color32::WHITE);
        }
        let left = rect.left() + layout::TEXT_LEFT;
        let right = rect.right() - layout::RIGHT_INSET;
        let name_top = rect.top() + layout::NAME_TOP;
        let title = gettext(locale, "My status");
        let subtitle = match mine {
            Some(group) => row_summary(locale, group),
            None => gettext(locale, "Click to add status update").into_owned(),
        };
        let stamp_width = if let Some(group) = mine {
            let stamp = crate::util::chat_stamp(locale, group.latest());
            let galley = ui.painter().bidi_layout_no_wrap(
                stamp,
                theme::regular(layout::STAMP_SIZE),
                palette.dim,
            );
            let w = galley.size().x;
            ui.painter()
                .galley(pos2(right - w, name_top + 1.0), galley, palette.dim);
            w + 8.0
        } else {
            0.0
        };
        let name_width = (right - stamp_width - left).max(0.0);
        widgets::line(
            ui,
            title.as_ref(),
            theme::semibold(layout::NAME_SIZE),
            palette.text,
            name_width,
            1,
        )
        .paint(ui, pos2(left, name_top), palette.text);
        widgets::line(
            ui,
            &subtitle,
            theme::regular(layout::LINE_SIZE),
            palette.secondary,
            (right - left).max(0.0),
            1,
        )
        .paint(
            ui,
            pos2(left, rect.top() + layout::LINE_TOP),
            palette.secondary,
        );
    });
}

/// The "Hidden" section header with the green Show/Hide toggle on the right.
fn hidden_section_header(app: &mut App, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let palette = app.palette;
    let locale = app.locale;
    let expanded = app.status_hidden_expanded;
    ui.add_space(12.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    let left = rect.left() + 18.0;
    let right = rect.right() - 18.0;
    let label = gettext(locale, "Hidden");
    let label_galley = ui.painter().bidi_layout_no_wrap(
        label.into_owned(),
        theme::medium(13.5),
        palette.secondary,
    );
    ui.painter().galley(
        pos2(left, rect.center().y - label_galley.size().y / 2.0),
        label_galley,
        palette.secondary,
    );
    let toggle_text = if expanded {
        gettext(locale, "Hide")
    } else {
        gettext(locale, "Show")
    };
    let toggle_galley = ui.painter().bidi_layout_no_wrap(
        toggle_text.into_owned(),
        theme::semibold(13.5),
        palette.accent,
    );
    let toggle_size = toggle_galley.size() + vec2(12.0, 8.0);
    let toggle_rect = Rect::from_center_size(
        pos2(right - toggle_galley.size().x / 2.0, rect.center().y),
        toggle_size,
    );
    let toggle_resp = ui
        .interact(
            toggle_rect,
            egui::Id::unique("status-hidden-toggle"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if toggle_resp.hovered() {
        ui.painter()
            .rect_filled(toggle_rect, 6.0, palette.accent.linear_multiply(0.12));
    }
    ui.painter().galley(
        pos2(
            right - toggle_galley.size().x,
            rect.center().y - toggle_galley.size().y / 2.0,
        ),
        toggle_galley,
        palette.accent,
    );
    if toggle_resp.clicked() {
        actions.push(Action::ToggleHiddenStatuses);
    }
    ui.add_space(4.0);
}

/// What a poster's row says under their name: how many posts, and how many
/// of them are new.
fn row_summary(locale: Locale, group: &Group) -> String {
    let count = group.statuses.len();
    let summary = if count == 1 {
        gettext(locale, "1 update").into_owned()
    } else {
        gettext(locale, "{count} updates").replace("{count}", &count.to_string())
    };
    match group.unseen() {
        0 => summary,
        unseen => format!(
            "{summary} · {}",
            gettext(locale, "{count} new").replace("{count}", &unseen.to_string())
        ),
    }
}

/// One poster's row, laid out as a chat row is: their picture with a ring
/// (the accent's while something is unseen), their name, what they posted,
/// and when.
fn row(app: &mut App, ui: &mut egui::Ui, group: &Group, muted: bool, actions: &mut Vec<Action>) {
    super::mirror::row(ui, |ui| row_ltr(app, ui, group, muted, actions))
}

fn row_ltr(
    app: &mut App,
    ui: &mut egui::Ui,
    group: &Group,
    muted: bool,
    actions: &mut Vec<Action>,
) {
    use super::chats::row_layout as layout;
    let palette = app.palette;
    let locale = app.locale;
    let selected =
        app.status_viewer.as_deref() == Some(group.sender.as_str()) && !app.status_composing;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, theme::ROW_HEIGHT), Sense::hover());
    let response = ui
        .interact(rect, row_id(&group.sender), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    theme::reveal_focus(&response);
    let unseen = group.unseen() > 0;
    let stamp = crate::util::chat_stamp(locale, group.latest());
    let summary = row_summary(locale, group);
    let name = group.title(locale);
    let spoken = format!("{name}, {summary}, {stamp}");
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            ui.is_enabled(),
            selected,
            spoken.as_str(),
        )
    });
    if response.clicked() {
        actions.push(Action::OpenStatusSender(group.sender.clone()));
    }
    if !group.ours() {
        let peeking_sender = app.status_ghost_peek_senders.contains(&group.sender);
        fastframe_ui::Menu::new().show_context(&response, |ui| {
            if !peeking_sender
                && super::menu::item(
                    ui,
                    Some(Icon::EyeOff),
                    gettext(locale, "Ghost peek").as_ref(),
                )
            {
                actions.push(Action::GhostPeekStatusSender(group.sender.clone()));
            } else if peeking_sender
                && super::menu::item(
                    ui,
                    Some(Icon::Eye),
                    gettext(locale, "Exit ghost peek").as_ref(),
                )
            {
                actions.push(Action::ToggleStatusSenderGhostPeek(group.sender.clone()));
            }
            let label = if muted {
                gettext(locale, "Unhide status")
            } else {
                gettext(locale, "Hide status")
            };
            let icon = if muted { Icon::Eye } else { Icon::EyeOff };
            if super::menu::item(ui, Some(icon), label.as_ref()) {
                actions.push(Action::SetStatusMuted {
                    sender: group.sender.clone(),
                    muted: !muted,
                });
            }
        });
    }
    if !ui.is_rect_visible(rect) {
        return;
    }
    if selected {
        widgets::row_highlight(ui, &palette, rect, palette.surface_active);
    } else if response.hovered() {
        widgets::row_highlight(ui, &palette, rect, palette.surface_hover);
    }
    let avatar_rect = Rect::from_center_size(
        pos2(rect.left() + layout::AVATAR_CENTER, rect.center().y),
        Vec2::splat(layout::AVATAR),
    );
    paint_status_preview(app, ui, avatar_rect, group, &group.name, &group.sender);
    // Segmented ring around the preview: green for unseen, muted grey for viewed.
    paint_status_ring(
        ui.painter(),
        avatar_rect.center(),
        layout::AVATAR / 2.0 + RING_GAP + RING_WIDTH / 2.0,
        &group.statuses,
        palette.accent,
        Color32::from_rgb(0x5f, 0x66, 0x69),
    );
    let left = rect.left() + layout::TEXT_LEFT;
    let right = rect.right() - layout::RIGHT_INSET;
    let name_top = rect.top() + layout::NAME_TOP;
    let name_font = if unseen {
        theme::semibold(layout::NAME_SIZE)
    } else {
        theme::medium(layout::NAME_SIZE)
    };
    let text_width = (right - left).max(0.0);
    widgets::line(ui, &name, name_font, palette.text, text_width, 1).paint(
        ui,
        pos2(left, name_top),
        palette.text,
    );
    widgets::line(
        ui,
        &stamp,
        theme::regular(layout::LINE_SIZE),
        palette.secondary,
        text_width,
        1,
    )
    .paint(
        ui,
        pos2(left, rect.top() + layout::LINE_TOP),
        palette.secondary,
    );
}

/// Draws an image URI center-cropped into a circle. Returns `true` when the
/// texture was ready and painted.
fn paint_circular_uri(ui: &egui::Ui, rect: Rect, uri: String) -> bool {
    let image = egui::Image::new(uri);
    match image.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            let uv = crate::video::square_uv(texture.size.x, texture.size.y);
            image
                .uv(uv)
                .fit_to_exact_size(rect.size())
                .corner_radius(rect.width() / 2.0)
                .paint_at(ui, rect);
            true
        }
        _ => false,
    }
}

/// Paints a circular preview of a poster's latest status update inside `rect`,
/// falling back to their profile picture when no preview content is available.
fn paint_status_preview(
    app: &mut App,
    ui: &egui::Ui,
    rect: Rect,
    group: &Group,
    fallback_name: &str,
    fallback_id: &str,
) {
    let palette = app.palette;
    let size = rect.width();
    let radius = size / 2.0;
    if let Some(latest) = group.statuses.last() {
        match &latest.content {
            Content::Image { media, .. } => {
                if let Some(path) = media.path.as_deref().filter(|p| p.is_file()) {
                    let uri = crate::bounded_image::scaled_uri(
                        path,
                        Vec2::splat(size),
                        ui.ctx().pixels_per_point(),
                    );
                    crate::image_cache::touch(ui.ctx(), &uri);
                    if paint_circular_uri(ui, rect, uri) {
                        return;
                    }
                }
                if let Some(bytes) = latest.thumbnail.as_deref() {
                    let uri =
                        super::conversation::thumbnail_uri(ui.ctx(), "status", &latest.id, bytes);
                    if paint_circular_uri(ui, rect, uri) {
                        return;
                    }
                }
            }
            Content::Video { .. } => {
                if let Some(bytes) = latest.thumbnail.as_deref() {
                    let uri =
                        super::conversation::thumbnail_uri(ui.ctx(), "status", &latest.id, bytes);
                    if paint_circular_uri(ui, rect, uri) {
                        return;
                    }
                }
            }
            Content::Text { text, .. } => {
                ui.painter().circle_filled(
                    rect.center(),
                    radius,
                    background_color(latest.background.unwrap_or(BACKGROUNDS[0])),
                );
                let snippet: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !snippet.is_empty() {
                    let laid = widgets::line(
                        ui,
                        &snippet,
                        theme::semibold(9.5),
                        Color32::WHITE,
                        (size - 10.0).max(8.0),
                        3,
                    );
                    let pos = pos2(
                        rect.center().x - laid.size().x / 2.0,
                        rect.center().y - laid.size().y / 2.0,
                    );
                    laid.paint(ui, pos, Color32::WHITE);
                }
                return;
            }
            Content::Audio { .. } => {
                ui.painter().circle_filled(
                    rect.center(),
                    radius,
                    background_color(latest.background.unwrap_or(BACKGROUNDS[0])),
                );
                theme::paint_icon(ui, Icon::Mic, rect, 18.0, Color32::WHITE);
                return;
            }
            _ => {}
        }
    }
    let picture = app.avatar(fallback_id);
    widgets::paint_avatar(
        ui,
        &palette,
        rect,
        fallback_name,
        fallback_id,
        picture.as_deref(),
    );
}

/// Draws a WhatsApp-style segmented status ring around an avatar.
fn paint_status_ring(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    statuses: &[StatusUpdate],
    unseen_color: Color32,
    viewed_color: Color32,
) {
    let count = statuses.len().min(20);
    if count <= 1 {
        let color = if statuses.first().is_some_and(|s| !s.viewed) {
            unseen_color
        } else {
            viewed_color
        };
        painter.circle_stroke(center, radius, (RING_WIDTH, color));
        return;
    }
    let gap = 0.14_f32;
    let step = std::f32::consts::TAU / count as f32;
    let arc_span = (step - gap).max(0.08);
    let samples = 10usize;
    for (idx, status) in statuses.iter().take(count).enumerate() {
        let start = -std::f32::consts::FRAC_PI_2 + idx as f32 * step + gap * 0.5;
        let pts: Vec<egui::Pos2> = (0..=samples)
            .map(|s| {
                let a = start + arc_span * (s as f32 / samples as f32);
                pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        let color = if !status.viewed {
            unseen_color
        } else {
            viewed_color
        };
        painter.add(egui::Shape::line(pts, (RING_WIDTH, color)));
    }
}

/// The ring around a poster's picture: its width, and its gap to the picture.
const RING_WIDTH: f32 = 2.0;
const RING_GAP: f32 = 2.0;

/// The pane beside the list: the viewer, the composer, or WhatsApp Web's
/// Share statuses empty pane.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    schedule_expiry(ui.ctx(), &app.statuses);
    // The header and the body meet with no gap: the body keeps its own room.
    ui.spacing_mut().item_spacing.y = 0.0;
    let key = if app.status_composing {
        super::panel_slide::Key::new(0, 1, 0)
    } else if let Some(sender) = app.status_viewer.as_deref() {
        super::panel_slide::Key::new(0, 1, super::panel_slide::hash(sender))
    } else {
        super::panel_slide::Key::new(0, 0, 0)
    };
    super::panel_slide::show(
        ui,
        egui::Id::unique("updates-central-slide"),
        key,
        true,
        |ui| show_inner(app, ui),
    );
}

fn show_inner(app: &mut App, ui: &mut egui::Ui) {
    if app.status_composing {
        composer(app, ui);
    } else if let Some(sender) = app.status_viewer.clone() {
        viewer(app, ui, &sender);
    } else {
        let palette = app.palette;
        let locale = app.locale;
        if palette.is_liquid_glass() {
            let title = gettext(locale, "Share statuses");
            let description = gettext(
                locale,
                "Share photos, videos and text that disappear after 24 hours.",
            );
            let footer = gettext(locale, "Your status updates are end-to-end encrypted");
            let shortcuts = [
                (
                    egui::Id::unique(("status-empty-action", 0u8)),
                    Icon::SquarePen,
                    gettext(locale, "Text status"),
                ),
                (
                    egui::Id::unique(("status-empty-action", 1u8)),
                    Icon::Camera,
                    gettext(locale, "Photo and video"),
                ),
            ];
            let card = super::welcome::Card {
                icon: Some(Icon::CircleDashed),
                title: &title,
                description: &description,
                footer: &footer,
                actions: &shortcuts,
            };
            if let Some(index) = card.show(ui, &palette) {
                app.actions.push(Action::ComposeStatus);
                if index == 1 {
                    app.actions.push(Action::PickStatusImage);
                }
            }
            return;
        }
        let rect = ui.max_rect();
        let center = rect.center() - vec2(0.0, 20.0);
        let icon_rect = Rect::from_center_size(center - vec2(0.0, 74.0), Vec2::splat(52.0));
        theme::paint_icon(ui, Icon::CircleDashed, icon_rect, 48.0, palette.dim);
        ui.painter().bidi_text(
            center - vec2(0.0, 14.0),
            egui::Align2::CENTER_CENTER,
            gettext(app.locale, "Share statuses"),
            theme::semibold(28.0),
            palette.text,
        );
        ui.painter().bidi_text(
            center + vec2(0.0, 20.0),
            egui::Align2::CENTER_CENTER,
            gettext(
                app.locale,
                "Share photos, videos and text that disappear after 24 hours.",
            ),
            theme::regular(14.0),
            palette.secondary,
        );
        let actions_row = [
            ("Text status", Icon::SquarePen, false),
            ("Photo and video", Icon::Camera, true),
        ];
        let circle = 52.0;
        let gap = 40.0;
        let total_w = 2.0 * circle + gap;
        let start_x = center.x - total_w / 2.0 + circle / 2.0;
        let y = center.y + 78.0;
        for (idx, (label, icon, pick_image)) in actions_row.into_iter().enumerate() {
            let cx = start_x + idx as f32 * (circle + gap);
            let btn_rect = Rect::from_center_size(pos2(cx, y), Vec2::splat(circle));
            let resp = ui
                .interact(
                    btn_rect,
                    egui::Id::unique(("status-empty-action", idx as u8)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let liquid = palette.is_liquid_glass();
            let fill = if liquid {
                palette
                    .panel
                    .gamma_multiply(if resp.hovered() { 0.72 } else { 0.56 })
            } else if resp.hovered() {
                Color32::from_rgb(0x3a, 0x3d, 0x3d)
            } else {
                palette.surface
            };
            ui.painter().circle_filled(btn_rect.center(), circle / 2.0, fill);
            if liquid {
                ui.painter().circle_stroke(
                    btn_rect.center(),
                    circle / 2.0,
                    egui::Stroke::new(
                        1.0,
                        Color32::from_white_alpha(if resp.hovered() { 84 } else { 52 }),
                    ),
                );
            }
            theme::paint_icon(ui, icon, btn_rect, 22.0, palette.text);
            ui.painter().bidi_text(
                pos2(cx, btn_rect.bottom() + 14.0),
                egui::Align2::CENTER_CENTER,
                gettext(app.locale, label),
                theme::regular(12.0),
                palette.secondary,
            );
            if resp.clicked() {
                app.actions.push(Action::ComposeStatus);
                if pick_image {
                    app.actions.push(Action::PickStatusImage);
                }
            }
        }
    }
}

/// Where the pane's header was last laid out, for layout tests.
pub(crate) fn header_rect_id() -> egui::Id {
    egui::Id::unique("updates-header")
}

/// The pane's header, as tall as the chat header and laid out as it is: a
/// picture when the pane shows a person's posts, the title with a line
/// under it, and Close at the right. Returns whether Close was clicked.
fn header(
    app: &mut App,
    ui: &mut egui::Ui,
    person: Option<(&str, &str)>,
    title: &str,
    subtitle: Option<&str>,
    peek_sender: Option<&str>,
) -> bool {
    let palette = app.palette;
    let liquid = palette.is_liquid_glass();
    const GLASS_INSET: Margin = Margin {
        left: 12,
        right: 12,
        top: super::glass::FLOAT_GAP,
        bottom: 10,
    };
    let plate = liquid.then(|| super::glass::Plate::begin(ui, super::glass::Surface::Header));
    let mut close = false;
    let rect = Frame::new()
        .fill(if liquid {
            Color32::TRANSPARENT
        } else {
            palette.panel
        })
        .inner_margin(if liquid {
            GLASS_INSET + Margin::symmetric(12, 6)
        } else {
            Margin::symmetric(14, 8)
        })
        .show(ui, |ui| {
            let room = if liquid {
                super::CaptionRoom::default()
            } else {
                super::pane::caption_header(ui, vec2(14.0, 8.0))
            };
            let (liquid_left, liquid_right) = if liquid {
                let panel_bounds = Rect::from_min_max(
                    pos2(
                        ui.max_rect().left() - f32::from(GLASS_INSET.left) - 12.0,
                        ui.max_rect().top() - f32::from(GLASS_INSET.top) - 6.0,
                    ),
                    pos2(
                        ui.max_rect().right() + f32::from(GLASS_INSET.right) + 12.0,
                        ui.max_rect().bottom(),
                    ),
                );
                super::liquid_caption_reserve(ui.ctx(), &palette, panel_bounds)
            } else {
                (0.0, 0.0)
            };
            // The window's caption buttons keep their corners, so the room
            // for them stays on its side when the row is mirrored.
            let rtl = super::mirror::rtl(ui.ctx());
            super::mirror::horizontal(ui, rtl, |ui| {
                ui.set_min_height(super::conversation::HEADER_ROW);
                let (start, end) = if liquid_left > 0.0 || liquid_right > 0.0 {
                    let cap_start = if rtl { liquid_right } else { liquid_left };
                    let cap_end = if rtl { liquid_left } else { liquid_right };
                    (
                        (cap_start - f32::from(GLASS_INSET.left)).max(0.0),
                        (cap_end - f32::from(GLASS_INSET.right)).max(0.0),
                    )
                } else if rtl {
                    (room.right, room.left)
                } else {
                    (room.left, room.right)
                };
                ui.add_space(start);
                ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
                    ui.add_space(end);
                    close = theme::icon_button(
                        ui,
                        Icon::X,
                        18.0,
                        palette.secondary,
                        palette.text,
                        gettext(app.locale, "Close").as_ref(),
                    )
                    .clicked();
                    if let Some(peek_id) = peek_sender {
                        let global_on = app.status_ghost_peek;
                        let sender_on = app.status_ghost_peek_senders.contains(peek_id);
                        let active = global_on || sender_on;
                        ui.add_space(6.0);
                        let fill = if active {
                            palette.accent.gamma_multiply(0.22)
                        } else if liquid {
                            Color32::from_white_alpha(18)
                        } else {
                            palette.surface_hover
                        };
                        let stroke = if active {
                            palette.accent.gamma_multiply(0.60)
                        } else if liquid {
                            Color32::from_white_alpha(30)
                        } else {
                            palette.outline
                        };
                        let fg = if active {
                            palette.accent
                        } else {
                            palette.secondary
                        };
                        let pill = Frame::new()
                            .fill(fill)
                            .stroke(Stroke::new(1.0, stroke))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(9, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    theme::icon(
                                        ui,
                                        if active { Icon::EyeOff } else { Icon::Eye },
                                        13.0,
                                        fg,
                                    );
                                    theme::text(
                                        ui,
                                        gettext(app.locale, "Ghost peek").as_ref(),
                                        theme::semibold(11.5),
                                        fg,
                                    );
                                });
                            });
                        let resp = ui
                            .interact(
                                pill.response.rect,
                                ui.scope_id().with("status-viewer-ghost-peek"),
                                Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(
                                gettext(
                                    app.locale,
                                    if active {
                                        "Status views are paused. Click to exit ghost peek."
                                    } else {
                                        "View statuses without marking them seen."
                                    },
                                )
                                .as_ref(),
                            );
                        if resp.clicked() {
                            if global_on {
                                app.actions.push(Action::ToggleStatusGhostPeek);
                            } else {
                                app.actions
                                    .push(Action::ToggleStatusSenderGhostPeek(peek_id.to_owned()));
                            }
                        }
                        ui.add_space(6.0);
                    }
                    ui.with_layout(super::mirror::from_start(ui, Align::Center), |ui| {
                        if let Some((name, id)) = person {
                            let picture = app.avatar(id);
                            widgets::avatar(ui, &palette, name, id, 40.0, picture.as_deref());
                            ui.add_space(4.0);
                        }
                        let width = ui.available_width().max(1.0);
                        let start = if rtl { Align::Max } else { Align::Min };
                        ui.allocate_ui_with_layout(
                            vec2(width, 40.0),
                            match subtitle {
                                // The name and the line under it align with
                                // the picture's edges, as the chat header's.
                                Some(_) => super::mirror::down(ui),
                                None => super::mirror::from_start(ui, Align::Center),
                            },
                            |ui| match subtitle {
                                Some(subtitle) => {
                                    widgets::rich_text(
                                        ui,
                                        title,
                                        theme::semibold(15.0),
                                        palette.text,
                                    );
                                    ui.with_layout(Layout::bottom_up(start), |ui| {
                                        widgets::rich_text(
                                            ui,
                                            subtitle,
                                            theme::regular(12.5),
                                            palette.secondary,
                                        );
                                    });
                                }
                                None => {
                                    widgets::rich_text(
                                        ui,
                                        title,
                                        theme::semibold(17.0),
                                        palette.text,
                                    );
                                }
                            },
                        );
                    });
                });
            });
        })
        .response
        .rect;
    if let Some(plate) = plate {
        let mut plate_rect = rect - GLASS_INSET;
        let (cap_left, cap_right) = super::liquid_caption_reserve(ui.ctx(), &palette, rect);
        if cap_left > 0.0 {
            plate_rect.min.x = plate_rect.min.x.max(rect.left() + cap_left);
        }
        if cap_right > 0.0 {
            plate_rect.max.x = plate_rect.max.x.min(rect.right() - cap_right);
        }
        plate.finish(ui, &palette, plate_rect);
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(header_rect_id(), rect));
    // The hairline sits inside the header, as the chat header's does. A
    // vibrant or Liquid Glass header has none.
    if !palette.vibrant() && !liquid {
        ui.painter().rect_filled(
            Rect::from_x_y_ranges(rect.x_range(), (rect.bottom() - 1.0)..=rect.bottom()),
            0.0,
            palette.outline,
        );
    }
    close
}

/// The pane's body under its header, with [`PAD`] on every side.
fn body(palette: &Palette, ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    let frame = if palette.is_liquid_glass() {
        Frame::NONE
    } else {
        Frame::new().fill(palette.panel)
    };
    frame
        .inner_margin(Margin::same(PAD as i8))
        .show(ui, |ui| {
            let size = ui.available_size();
            ui.set_min_size(size);
            ui.set_max_size(size);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            contents(ui);
        });
}

/// Where the shown post's card was last laid out, for layout tests.
pub(crate) fn card_rect_id() -> egui::Id {
    egui::Id::unique("updates-card")
}

/// Auto-advance duration for non-video status updates (photos and text).
const STORY_DURATION_SECS: f64 = 5.5;

#[derive(Clone)]
struct StoryTimer {
    sender: String,
    index: usize,
    id: String,
    elapsed: f64,
    last_time: f64,
    video_started: bool,
}

/// The poster's run of statuses, one at a time, with a bar for each.
fn viewer(app: &mut App, ui: &mut egui::Ui, sender: &str) {
    let palette = app.palette;
    let locale = app.locale;
    let groups = groups_for_app(app);
    let Some(group) = groups
        .into_iter()
        .find(|group| group.sender == sender && !group.statuses.is_empty())
    else {
        // The poster's statuses expired or were revoked: the page closes the
        // viewer after drawing, as it applies every action.
        app.actions.push(Action::CloseStatusViewer);
        return;
    };
    // A local clamp keeps the drawing safe; the stored position is
    // normalized where actions are applied.
    let index = app.status_index.min(group.statuses.len() - 1);
    let status = group.statuses[index].clone();
    let peeking =
        app.status_ghost_peek || app.status_ghost_peek_senders.contains(&group.sender);
    // What is drawn is seen: the app marks it, when the window shows it and Ghost Peek is off.
    if !status.viewed && !peeking {
        app.actions.push(Action::MarkStatusViewed {
            id: status.id.clone(),
            sender: group.sender.clone(),
        });
    }
    let stamp = crate::util::chat_stamp(locale, status.timestamp);
    let title = group.title(locale);
    let peek_sender = (!group.ours()).then_some(group.sender.as_str());
    if header(
        app,
        ui,
        Some((&group.name, &group.sender)),
        &title,
        Some(&stamp),
        peek_sender,
    ) {
        app.actions.push(Action::CloseStatusViewer);
    }
    let mut actions = Vec::new();
    // Pre-buffer the next video status in the run while the current one shows.
    if let Some(next) = group.statuses.get(index + 1)
        && !next.download_failed
        && matches!(
            &next.content,
            Content::Video { media, .. } if media.path.as_deref().is_none_or(|path| !path.is_file())
        )
    {
        actions.push(Action::FetchStatusVideo {
            id: next.id.clone(),
        });
    }

    let now = ui.ctx().input(|input| input.time);
    let timer_id = egui::Id::unique("status-story-timer");
    let mut timer = ui
        .ctx()
        .data(|data| data.get_temp::<StoryTimer>(timer_id))
        .filter(|entry| {
            entry.sender == sender && entry.index == index && entry.id == status.id
        })
        .unwrap_or(StoryTimer {
            sender: sender.to_owned(),
            index,
            id: status.id.clone(),
            elapsed: 0.0,
            last_time: now,
            video_started: false,
        });
    let mut buffering = false;
    let mut advance = false;
    let current_fraction = match &status.content {
        Content::Video { media, .. } => {
            let ready = media.path.as_deref().is_some_and(|path| path.is_file())
                || app
                    .status_streams
                    .get(&status.id)
                    .is_some_and(|s| !s.is_failed());
            if let (true, Some(playing)) = (ready, app.video.status(&status.id)) {
                if playing.state == crate::video::State::Playing {
                    timer.video_started = true;
                    if now > 0.0 {
                        ui.ctx().request_repaint();
                    }
                } else if now > 0.0
                    && timer.video_started
                    && !playing.total.is_zero()
                    && playing.state == crate::video::State::Paused
                    && playing.fraction() >= 0.985
                {
                    advance = true;
                }
                playing.fraction()
            } else {
                buffering = !(media.path.is_some() || status.download_failed);
                0.0
            }
        }
        Content::Image { media, .. } => {
            let waiting = media.path.as_deref().is_none_or(|path| !path.is_file())
                && !status.download_failed;
            let holding = ui.ctx().input(|input| input.pointer.primary_down());
            let paused = waiting
                || holding
                || egui::Popup::is_any_open(ui.ctx())
                || !app.window_focused;
            if now > 0.0 && !paused {
                timer.elapsed += (now - timer.last_time).clamp(0.0, 0.25);
                ui.ctx().request_repaint();
                if timer.elapsed >= STORY_DURATION_SECS {
                    advance = true;
                }
            }
            buffering = waiting;
            (timer.elapsed / STORY_DURATION_SECS).clamp(0.0, 1.0) as f32
        }
        _ => {
            let holding = ui.ctx().input(|input| input.pointer.primary_down());
            let paused = holding || egui::Popup::is_any_open(ui.ctx()) || !app.window_focused;
            if now > 0.0 && !paused {
                timer.elapsed += (now - timer.last_time).clamp(0.0, 0.25);
                ui.ctx().request_repaint();
                if timer.elapsed >= STORY_DURATION_SECS {
                    advance = true;
                }
            }
            (timer.elapsed / STORY_DURATION_SECS).clamp(0.0, 1.0) as f32
        }
    };
    timer.last_time = now;
    ui.ctx()
        .data_mut(|data| data.insert_temp(timer_id, timer));
    if advance {
        if index + 1 < group.statuses.len() {
            actions.push(Action::NextStatus);
        } else {
            actions.push(Action::CloseStatusViewer);
        }
    }

    let liquid = palette.is_liquid_glass();
    body(&palette, ui, |ui| {
        progress(
            ui,
            &palette,
            group.statuses.len(),
            index,
            current_fraction,
            buffering,
        );
        ui.add_space(GAP);
        let (card, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        ui.ctx()
            .data_mut(|data| data.insert_temp(card_rect_id(), card));
        post(app, ui, card, &status, &mut actions);
        // Previous and Next ride on the card's edges, as on the phone.
        let arrow = |ui: &mut egui::Ui, center: egui::Pos2, icon: Icon, label: &str| {
            let rect = Rect::from_center_size(center, Vec2::splat(ARROW));
            ui.painter().circle_filled(
                center,
                ARROW / 2.0,
                if liquid {
                    palette.panel.gamma_multiply(0.68)
                } else {
                    Color32::from_black_alpha(90)
                },
            );
            if liquid {
                ui.painter().circle_stroke(
                    center,
                    ARROW / 2.0,
                    egui::Stroke::new(1.0, Color32::from_white_alpha(super::glass::PLATE_EDGE)),
                );
            }
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
            );
            theme::icon_button(
                &mut child,
                icon,
                18.0,
                Color32::WHITE,
                Color32::WHITE,
                label,
            )
            .clicked()
        };
        let inset = GAP + ARROW / 2.0;
        if index > 0
            && arrow(
                ui,
                pos2(card.left() + inset, card.center().y),
                Icon::ChevronLeft,
                gettext(locale, "Previous").as_ref(),
            )
        {
            actions.push(Action::PreviousStatus);
        }
        if index + 1 < group.statuses.len()
            && arrow(
                ui,
                pos2(card.right() - inset, card.center().y),
                Icon::ChevronRight,
                gettext(locale, "Next").as_ref(),
            )
        {
            actions.push(Action::NextStatus);
        }
    });
    // Arrow keys step through the run while no field holds the keyboard.
    if !ui.memory(|memory| memory.focused().is_some()) {
        if ui.input(|input| input.key_pressed(Key::ArrowRight)) && index + 1 < group.statuses.len()
        {
            actions.push(Action::NextStatus);
        }
        if ui.input(|input| input.key_pressed(Key::ArrowLeft)) && index > 0 {
            actions.push(Action::PreviousStatus);
        }
    }
    app.actions.extend(actions);
}

/// The round buttons on a card's edges that step through a run.
const ARROW: f32 = 36.0;

fn paint_status_card_bg(
    ui: &egui::Ui,
    palette: &Palette,
    card: Rect,
    radius: egui::CornerRadius,
    solid_fill: Color32,
) {
    if palette.is_liquid_glass() {
        ui.painter()
            .rect_filled(card, radius, palette.panel.gamma_multiply(0.56));
        ui.painter().rect_stroke(
            card,
            radius,
            egui::Stroke::new(1.0, Color32::from_white_alpha(52)),
            egui::StrokeKind::Inside,
        );
    } else {
        ui.painter().rect_filled(card, radius, solid_fill);
    }
}

/// One post on its card filling `card`: text on its background, a picture
/// or video with its caption, or what WhatsApp sent that this page does not
/// show.
fn post(
    app: &App,
    ui: &mut egui::Ui,
    card: Rect,
    status: &StatusUpdate,
    actions: &mut Vec<Action>,
) {
    let palette = app.palette;
    let locale = app.locale;
    let liquid = palette.is_liquid_glass();
    let radius = egui::CornerRadius::same(if liquid { 20 } else { CARD_RADIUS });
    // Room for the arrows on both sides of whatever the card holds.
    let inner = card.shrink2(vec2(GAP * 2.0 + ARROW, PAD));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Center)),
    );
    let ui = &mut child;
    match &status.content {
        Content::Text { text, .. } => {
            ui.painter().rect_filled(
                card,
                radius,
                background_color(status.background.unwrap_or(BACKGROUNDS[0])),
            );
            if liquid {
                ui.painter().rect_stroke(
                    card,
                    radius,
                    egui::Stroke::new(1.0, Color32::from_white_alpha(48)),
                    egui::StrokeKind::Inside,
                );
            }
            // Laid out as a message body is, so Arabic and Hebrew read
            // right to left (#1409), with each row centred on the card.
            let laid = widgets::paragraph(
                ui,
                text,
                theme::semibold(22.0),
                Color32::WHITE,
                inner.width(),
                Align::Center,
            );
            let height = laid.size().y;
            // Long statuses scroll inside the card instead of leaving it.
            egui::ScrollArea::vertical()
                .id_salt(("status-text", &status.id))
                .max_height(inner.height())
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(((inner.height() - height) / 2.0).max(0.0));
                        laid.show(ui, Color32::WHITE);
                    });
                });
        }
        Content::Image { caption, media, .. } => {
            paint_status_card_bg(ui, &palette, card, radius, palette.surface);
            let caption_height = caption
                .as_ref()
                .map_or(0.0, |caption| caption_height(ui, &palette, inner, caption));
            let path = media.path.as_deref().filter(|path| path.is_file());
            let room = vec2(inner.width(), (inner.height() - caption_height).max(0.0));
            // A picture and its caption sit together in the card's middle;
            // a picture of unknown size fills the room.
            let picture = match (path, media.width, media.height) {
                (Some(_), Some(width), Some(height)) if width > 0 && height > 0 => {
                    let size = vec2(width as f32, height as f32);
                    let scale = (room.x / size.x).min(room.y / size.y);
                    size * scale
                }
                _ => room,
            };
            let top = inner.top() + ((inner.height() - picture.y - caption_height) / 2.0).max(0.0);
            let picture_area =
                Rect::from_center_size(pos2(inner.center().x, top + picture.y / 2.0), picture);
            match path {
                Some(path) => {
                    ui.put(
                        picture_area,
                        widgets::file_image(ui, path)
                            .fit_to_exact_size(picture_area.size())
                            .corner_radius(if liquid { 12.0 } else { 0.0 }),
                    );
                }
                None => missing(
                    ui,
                    &palette,
                    picture_area,
                    MissingMedia {
                        failed: media.path.is_some() || status.download_failed,
                        downloading: gettext(locale, "Downloading the picture…"),
                        could_not: gettext(locale, "Could not download the picture"),
                        try_again: gettext(locale, "Try again"),
                    },
                    &status.id,
                    actions,
                ),
            }
            if let Some(caption) = caption {
                caption_below(ui, &palette, inner, picture_area, caption);
            }
        }
        Content::Video { caption, media, .. } => {
            paint_status_card_bg(ui, &palette, card, radius, palette.surface);
            let caption_height = caption
                .as_ref()
                .map_or(0.0, |caption| caption_height(ui, &palette, inner, caption));
            let path = media.path.as_deref().filter(|path| path.is_file());
            let room = vec2(inner.width(), (inner.height() - caption_height).max(0.0));
            // Keep reading playback state while streaming before the file lands on disk.
            let playing = app
                .video
                .status(&status.id)
                .filter(|_| path.is_some() || app.status_streams.contains_key(&status.id));
            // The decoded frame knows the clip's shape; until then the size
            // WhatsApp sent, and a clip of unknown size fills the room.
            let shape = playing
                .as_ref()
                .and_then(|playing| playing.frame.as_ref())
                .map(|frame| frame.resolution_vec2())
                .or_else(|| match (media.width, media.height) {
                    (Some(width), Some(height)) if width > 0 && height > 0 => {
                        Some(vec2(width as f32, height as f32))
                    }
                    _ => None,
                })
                .filter(|shape| shape.x > 0.0 && shape.y > 0.0);
            let picture = shape.map_or(room, |shape| {
                shape * (room.x / shape.x).min(room.y / shape.y)
            });
            let top = inner.top() + ((inner.height() - picture.y - caption_height) / 2.0).max(0.0);
            let picture_area =
                Rect::from_center_size(pos2(inner.center().x, top + picture.y / 2.0), picture);
            match path {
                Some(path) => clip(
                    app,
                    ui,
                    ClipArea {
                        picture: picture_area,
                        controls: controls_area(picture_area, inner),
                    },
                    status,
                    path,
                    playing,
                    actions,
                ),
                None => {
                    let failed = media.path.is_some() || status.download_failed;
                    let stream = (!failed)
                        .then(|| app.status_streams.get(&status.id).cloned())
                        .flatten()
                        .filter(|s| !s.is_failed());
                    // Start fetching once the post (or previous post) is on screen.
                    if !failed {
                        actions.push(Action::FetchStatusVideo {
                            id: status.id.clone(),
                        });
                    }
                    if let Some(stream) = stream {
                        if app.video_status.as_deref() != Some(status.id.as_str()) {
                            actions.push(Action::PlayVideoStream {
                                message: status.id.clone(),
                            });
                        }
                        app.video.saw(&status.id);
                        let frame = playing.as_ref().and_then(|playing| playing.frame.clone());
                        let pct = (stream.fraction() * 100.0).round() as u32;
                        match &frame {
                            Some(frame) => {
                                ui.painter().image(
                                    frame.id(),
                                    picture_area,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                                let resp = ui
                                    .interact(
                                        picture_area,
                                        ui.scope_id().with(("status-video-stream", &status.id)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if resp.clicked() {
                                    actions.push(Action::PlayVideoStream {
                                        message: status.id.clone(),
                                    });
                                }
                                if !stream.is_complete() {
                                    // Subtle streaming progress badge & buffered track.
                                    let badge_text = format!("Streaming · {pct}%");
                                    let galley = ui.painter().layout_no_wrap(
                                        badge_text,
                                        theme::medium(11.0),
                                        Color32::WHITE,
                                    );
                                    let badge_rect = Rect::from_min_size(
                                        pos2(
                                            picture_area.right() - galley.size().x - 26.0,
                                            picture_area.top() + 10.0,
                                        ),
                                        vec2(galley.size().x + 16.0, 22.0),
                                    );
                                    ui.painter().rect_filled(
                                        badge_rect,
                                        11.0,
                                        Color32::from_black_alpha(140),
                                    );
                                    ui.painter().galley(
                                        pos2(
                                            badge_rect.left() + 8.0,
                                            badge_rect.center().y - galley.size().y / 2.0,
                                        ),
                                        galley,
                                        Color32::WHITE,
                                    );
                                    let bar = Rect::from_min_max(
                                        pos2(picture_area.left() + 10.0, picture_area.bottom() - 8.0),
                                        pos2(picture_area.right() - 10.0, picture_area.bottom() - 4.0),
                                    );
                                    ui.painter().rect_filled(
                                        bar,
                                        2.0,
                                        Color32::from_white_alpha(48),
                                    );
                                    let buf_w = bar.width() * stream.fraction();
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(bar.min, vec2(buf_w, bar.height())),
                                        2.0,
                                        Color32::from_white_alpha(150),
                                    );
                                    if let Some(p) = &playing {
                                        let play_w = bar.width() * p.fraction();
                                        ui.painter().rect_filled(
                                            Rect::from_min_size(bar.min, vec2(play_w, bar.height())),
                                            2.0,
                                            palette.accent,
                                        );
                                    }
                                }
                                if playing
                                    .as_ref()
                                    .is_some_and(|p| p.state == crate::video::State::Paused)
                                {
                                    let disc = Rect::from_center_size(
                                        picture_area.center(),
                                        Vec2::splat(64.0),
                                    );
                                    ui.painter().circle_filled(
                                        disc.center(),
                                        32.0,
                                        Color32::from_black_alpha(140),
                                    );
                                    theme::paint_icon(ui, Icon::Play, disc, 28.0, Color32::WHITE);
                                }
                            }
                            None => {
                                if let Some(bytes) = status.thumbnail.as_deref() {
                                    let uri = super::conversation::thumbnail_uri(
                                        ui.ctx(),
                                        "status",
                                        &status.id,
                                        bytes,
                                    );
                                    egui::Image::new(uri)
                                        .fit_to_exact_size(picture_area.size())
                                        .corner_radius(12.0)
                                        .paint_at(ui, picture_area);
                                    ui.painter().rect_filled(
                                        picture_area,
                                        12.0,
                                        Color32::from_black_alpha(110),
                                    );
                                }
                                let disc = Rect::from_center_size(
                                    picture_area.center() - vec2(0.0, 12.0),
                                    Vec2::splat(52.0),
                                );
                                ui.painter().circle_filled(
                                    disc.center(),
                                    26.0,
                                    Color32::from_black_alpha(130),
                                );
                                theme::paint_spinner(ui, disc, 24.0, Color32::WHITE);
                                let label = if pct > 0 {
                                    format!("{} {pct}%", gettext(locale, "Streaming…").as_ref())
                                } else {
                                    gettext(locale, "Buffering video…").into_owned()
                                };
                                ui.painter().bidi_text(
                                    picture_area.center() + vec2(0.0, 28.0),
                                    egui::Align2::CENTER_CENTER,
                                    label,
                                    theme::medium(13.5),
                                    Color32::WHITE,
                                );
                            }
                        }
                    } else if !failed {
                        if let Some(bytes) = status.thumbnail.as_deref() {
                            let uri = super::conversation::thumbnail_uri(
                                ui.ctx(),
                                "status",
                                &status.id,
                                bytes,
                            );
                            egui::Image::new(uri)
                                .fit_to_exact_size(picture_area.size())
                                .corner_radius(12.0)
                                .paint_at(ui, picture_area);
                            ui.painter().rect_filled(
                                picture_area,
                                12.0,
                                Color32::from_black_alpha(110),
                            );
                        }
                        let disc = Rect::from_center_size(
                            picture_area.center() - vec2(0.0, 12.0),
                            Vec2::splat(52.0),
                        );
                        ui.painter()
                            .circle_filled(disc.center(), 26.0, Color32::from_black_alpha(130));
                        theme::paint_spinner(ui, disc, 24.0, Color32::WHITE);
                        ui.painter().bidi_text(
                            picture_area.center() + vec2(0.0, 28.0),
                            egui::Align2::CENTER_CENTER,
                            gettext(locale, "Connecting…"),
                            theme::medium(13.5),
                            Color32::WHITE,
                        );
                    } else {
                        missing(
                            ui,
                            &palette,
                            picture_area,
                            MissingMedia {
                                failed,
                                downloading: gettext(locale, "Buffering video…"),
                                could_not: gettext(locale, "Could not download the video"),
                                try_again: gettext(locale, "Try again"),
                            },
                            &status.id,
                            actions,
                        );
                    }
                }
            }
            if let Some(caption) = caption {
                caption_below(ui, &palette, inner, picture_area, caption);
            }
        }
        other => {
            paint_status_card_bg(ui, &palette, card, radius, palette.surface);
            ui.add_space(((inner.height() - 20.0) / 2.0).max(0.0));
            theme::text(
                ui,
                other.summary_in(locale).as_str(),
                theme::regular(14.0),
                palette.secondary,
            );
        }
    }
}

/// A caption laid out as a message body is, so right-to-left text reads in
/// its order (#1409), each row centred under the picture.
fn caption_text(ui: &egui::Ui, palette: &Palette, inner: Rect, caption: &str) -> widgets::Line {
    widgets::paragraph(
        ui,
        caption,
        theme::regular(14.0),
        palette.text,
        inner.width(),
        Align::Center,
    )
}

/// The room a caption takes under a post's picture or video.
fn caption_height(ui: &egui::Ui, palette: &Palette, inner: Rect, caption: &str) -> f32 {
    GAP + caption_text(ui, palette, inner, caption).size().y
}

/// A caption under the picture or video it describes.
fn caption_below(ui: &mut egui::Ui, palette: &Palette, inner: Rect, above: Rect, caption: &str) {
    let mut below = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                pos2(inner.left(), above.bottom() + GAP),
                inner.max,
            ))
            .layout(Layout::top_down(Align::Center)),
    );
    caption_text(&below, palette, inner, caption).show(&mut below, palette.text);
}

/// What a post says while its picture or video is not here.
struct MissingMedia<'a> {
    failed: bool,
    downloading: std::borrow::Cow<'a, str>,
    could_not: std::borrow::Cow<'a, str>,
    try_again: std::borrow::Cow<'a, str>,
}

/// A picture or video still downloading, or one that could not, with Try
/// again while the post is live.
fn missing(
    ui: &mut egui::Ui,
    palette: &Palette,
    area: Rect,
    texts: MissingMedia<'_>,
    id: &str,
    actions: &mut Vec<Action>,
) {
    let message = if texts.failed {
        texts.could_not
    } else {
        texts.downloading
    };
    let mut middle = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .layout(Layout::top_down(Align::Center)),
    );
    let height = if texts.failed { 64.0 } else { 20.0 };
    middle.add_space(((area.height() - height) / 2.0).max(0.0));
    theme::text(
        &mut middle,
        message.as_ref(),
        theme::regular(14.0),
        palette.secondary,
    );
    if texts.failed {
        middle.add_space(8.0);
    }
    if texts.failed
        && theme::icon_button(
            &mut middle,
            Icon::Refresh,
            18.0,
            palette.secondary,
            palette.text,
            texts.try_again.as_ref(),
        )
        .clicked()
    {
        actions.push(Action::RetryStatusMedia { id: id.to_owned() });
    }
}

/// The narrowest bar that holds the video's play button, time, seek track,
/// speed and sound without overlapping.
const CONTROLS_MIN_WIDTH: f32 = 240.0;

/// Where a status clip's controls go: along the clip's foot, but at least
/// [`CONTROLS_MIN_WIDTH`] wide (as far as the card allows), so a tall clip in
/// a short window keeps its seek track and buttons apart.
fn controls_area(picture: Rect, room: Rect) -> Rect {
    let width = picture
        .width()
        .max(CONTROLS_MIN_WIDTH)
        .min(room.width().max(picture.width()));
    let left = (picture.center().x - width / 2.0)
        .max(room.left())
        .min(room.right() - width);
    Rect::from_min_max(
        pos2(left, picture.top()),
        pos2(left + width, picture.bottom()),
    )
}

/// Where a status clip draws: the picture, and the bar under its controls.
struct ClipArea {
    picture: Rect,
    controls: Rect,
}

/// A downloaded video status, played by the chats' video player: it starts
/// on its own when its post is reached, a click on it pauses or plays it,
/// and the chats' controls run along its bottom.
fn clip(
    app: &App,
    ui: &mut egui::Ui,
    ClipArea {
        picture: area,
        controls,
    }: ClipArea,
    status: &StatusUpdate,
    path: &std::path::Path,
    playing: Option<crate::video::Status>,
    actions: &mut Vec<Action>,
) {
    let palette = app.palette;
    let play = || Action::PlayVideo {
        message: status.id.clone(),
        path: path.to_owned(),
    };
    // Once per visit: a clip that ended, or that the system player took,
    // waits for a click instead of starting over.
    if app.video_status.as_deref() != Some(status.id.as_str()) {
        actions.push(play());
    }
    // The player pauses a clip it is not told is on screen.
    app.video.saw(&status.id);
    let frame = playing.as_ref().and_then(|playing| playing.frame.clone());
    match &frame {
        Some(frame) => {
            ui.painter().image(
                frame.id(),
                area,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            ui.painter().rect_filled(area, 8.0, palette.shadow);
        }
    }
    let response = ui
        .interact(
            area,
            ui.scope_id().with(("status-video", &status.id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let label = gettext(app.locale, "Play or pause the video");
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label.as_ref())
    });
    theme::reveal_focus(&response);
    if response.clicked() {
        actions.push(play());
    }
    let disc = Rect::from_center_size(area.center(), Vec2::splat(64.0));
    match playing {
        Some(playing) => {
            if frame.is_none() {
                theme::paint_spinner(ui, disc, 28.0, palette.text);
            }
            crate::ui::conversation::video_controls(
                ui,
                &crate::ui::conversation::VideoControls {
                    player: &app.video,
                    locale: app.locale,
                    accent: palette.accent,
                    expanded: false,
                    window: false,
                },
                &status.id,
                path,
                controls,
                &playing,
                actions,
            );
        }
        None => {
            ui.painter()
                .circle_filled(disc.center(), 32.0, palette.shadow);
            theme::paint_icon(ui, Icon::Play, disc, 28.0, palette.text);
        }
    }
}

/// One bar per post in the run: completed segments filled, current segment
/// animating smoothly from start to end (or pulsing while buffering).
fn progress(
    ui: &mut egui::Ui,
    palette: &Palette,
    count: usize,
    index: usize,
    current_fraction: f32,
    buffering: bool,
) {
    let count = count.max(1);
    let spacing = 4.0;
    let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.5), Sense::hover());
    let width = (strip.width() - spacing * (count - 1) as f32) / count as f32;
    let rtl = super::mirror::rtl(ui.ctx());
    let track = if palette.is_liquid_glass() {
        Color32::from_white_alpha(52)
    } else {
        palette.outline
    };
    let rounding = egui::CornerRadius::same(2);
    for position in 0..count {
        let visual_idx = if rtl { count - 1 - position } else { position };
        let left = strip.left() + visual_idx as f32 * (width + spacing);
        let bar = Rect::from_min_size(pos2(left, strip.top()), vec2(width, strip.height()));
        ui.painter().rect_filled(bar, rounding, track);
        if position < index {
            ui.painter().rect_filled(bar, rounding, palette.accent);
        } else if position == index {
            if buffering {
                let now = ui.ctx().input(|input| input.time);
                if now > 0.0 {
                    let phase = (now * 0.9).fract() as f32;
                    let pulse_w = bar.width() * 0.32;
                    let start = bar.left() + (bar.width() + pulse_w) * phase - pulse_w;
                    let seg = Rect::from_x_y_ranges(
                        start.max(bar.left())..=(start + pulse_w).min(bar.right()),
                        bar.y_range(),
                    );
                    if seg.is_positive() {
                        ui.painter()
                            .rect_filled(seg, rounding, palette.accent.gamma_multiply(0.8));
                    }
                    ui.ctx().request_repaint();
                }
            } else {
                let fill_w = (bar.width() * current_fraction.clamp(0.0, 1.0)).max(0.0);
                if fill_w > 0.5 {
                    let active = if rtl {
                        Rect::from_min_size(
                            pos2(bar.right() - fill_w, bar.top()),
                            vec2(fill_w, bar.height()),
                        )
                    } else {
                        Rect::from_min_size(bar.left_top(), vec2(fill_w, bar.height()))
                    };
                    ui.painter().rect_filled(active, rounding, palette.accent);
                }
            }
        }
    }
}

/// Where a new status is written: text on a background, or a picture with a
/// caption (matching the chat attachment review), and the button that posts it.
fn composer(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let liquid = palette.is_liquid_glass();
    if header(
        app,
        ui,
        None,
        gettext(locale, "New status").as_ref(),
        None,
        None,
    ) {
        app.actions.push(Action::ComposeStatus);
    }
    let posting = app.status_posting.is_some();
    let mut actions = Vec::new();
    body(&palette, ui, |ui| {
        let dock_h = if liquid { 46.0 } else { CONTROLS };
        let card_height = (ui.available_height() - GAP - dock_h).max(0.0);
        let (card, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), card_height), Sense::hover());
        ui.ctx()
            .data_mut(|data| data.insert_temp(card_rect_id(), card));
        ui.add_space(GAP);
        let radius = egui::CornerRadius::same(if liquid { 20 } else { CARD_RADIUS });
        if let Some(path) = app.status_image.clone() {
            let is_video = is_video_path(&path);
            let can_edit = !is_video && crate::app::Pending::is_picture_file(&path);
            let card_plate = (liquid && can_edit)
                .then(|| super::glass::Plate::begin(ui, super::glass::Surface::Inspector));
            if card_plate.is_none() {
                paint_status_card_bg(ui, &palette, card, radius, palette.surface);
            }
            if can_edit {
                let target_opt = app.status_image_id;
                let editor_ready = target_opt.is_some_and(|id| {
                    app.picture_edit
                        .as_ref()
                        .is_some_and(|edit| edit.target == id)
                });
                if editor_ready && let Some(id) = target_opt {
                    super::image_editor::show_inline(app, ui, palette, card, id, |ui| {
                        if theme::icon_button(
                            ui,
                            Icon::X,
                            18.0,
                            palette.secondary,
                            palette.text,
                            gettext(locale, "Remove media").as_ref(),
                        )
                        .clicked()
                        {
                            actions.push(Action::ClearStatusImage);
                        }
                        ui.add_space(4.0);
                        if theme::icon_button(
                            ui,
                            Icon::Image,
                            18.0,
                            palette.secondary,
                            palette.text,
                            gettext(locale, "Change photo or video").as_ref(),
                        )
                        .clicked()
                        {
                            actions.push(Action::PickStatusImage);
                        }
                    });
                } else {
                    match target_opt {
                        None => actions.push(Action::EditStatusPicture),
                        Some(id)
                            if !app.picture_applying.contains_key(&id)
                                && app.picture_inspecting != Some(id)
                                && !app.picture_inspect_failed(id) =>
                        {
                            actions.push(Action::EnsureInlinePictureEdit(id));
                        }
                        Some(_) => {}
                    }
                    let busy = target_opt.is_some_and(|id| {
                        app.picture_applying.contains_key(&id)
                            || app.picture_inspecting == Some(id)
                    });
                    let bar_rect = Rect::from_min_max(
                        pos2(card.left() + 12.0, card.top() + 8.0),
                        pos2(card.right() - 12.0, card.top() + 40.0),
                    );
                    let mut bar_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(bar_rect)
                            .layout(super::mirror::from_end(ui, Align::Center)),
                    );
                    if theme::icon_button(
                        &mut bar_ui,
                        Icon::X,
                        18.0,
                        palette.secondary,
                        palette.text,
                        gettext(locale, "Remove media").as_ref(),
                    )
                    .clicked()
                    {
                        actions.push(Action::ClearStatusImage);
                    }
                    bar_ui.add_space(4.0);
                    if theme::icon_button(
                        &mut bar_ui,
                        Icon::Image,
                        18.0,
                        palette.secondary,
                        palette.text,
                        gettext(locale, "Change photo or video").as_ref(),
                    )
                    .clicked()
                    {
                        actions.push(Action::PickStatusImage);
                    }
                    let preview_rect = Rect::from_min_max(
                        pos2(card.left() + PAD, card.top() + 44.0),
                        pos2(card.right() - PAD, card.bottom() - PAD),
                    );
                    if preview_rect.is_positive() {
                        let image = widgets::file_image(ui, &path).corner_radius(12.0);
                        match image.load_for_size(ui.ctx(), preview_rect.size()) {
                            Ok(egui::load::TexturePoll::Ready { texture }) => {
                                let scale = (preview_rect.width() / texture.size.x)
                                    .min(preview_rect.height() / texture.size.y);
                                let fitted = Rect::from_center_size(
                                    preview_rect.center(),
                                    texture.size * scale,
                                );
                                image.paint_at(ui, fitted);
                            }
                            Ok(egui::load::TexturePoll::Pending { .. }) => {
                                theme::paint_spinner(ui, preview_rect, 24.0, palette.secondary);
                            }
                            Err(_) => {
                                image
                                    .max_size(preview_rect.size())
                                    .paint_at(ui, preview_rect);
                            }
                        }
                        if busy {
                            theme::paint_spinner(ui, preview_rect, 24.0, palette.secondary);
                        }
                    }
                }
                if let Some(plate) = card_plate {
                    plate.finish(ui, &palette, card);
                }
            } else {
            if is_video {
                let badge_right = (card.right() - 104.0).max(card.left() + 12.0);
                let badge_rect = Rect::from_min_max(
                    pos2(card.left() + 12.0, card.top() + 8.0),
                    pos2(badge_right, card.top() + 40.0),
                );
                let mut badge_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(badge_rect)
                        .layout(super::mirror::from_start(ui, Align::Center)),
                );
                let label = path
                    .file_name()
                    .map(|name| format!("MP4 · {}", name.to_string_lossy()))
                    .unwrap_or_else(|| "MP4".to_owned());
                Frame::new()
                    .fill(palette.panel.gamma_multiply(0.85))
                    .corner_radius(egui::CornerRadius::same(11))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(&mut badge_ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(label)
                                    .font(theme::medium(11.5))
                                    .color(palette.text),
                            )
                            .truncate(),
                        );
                    });
            }
            // Top-right toolbar inside the preview card, matching attachment_preview.
            let bar_rect = Rect::from_min_max(
                pos2(card.left() + 12.0, card.top() + 8.0),
                pos2(card.right() - 12.0, card.top() + 40.0),
            );
            let mut bar_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(bar_rect)
                    .layout(super::mirror::from_end(ui, Align::Center)),
            );
            if theme::icon_button(
                &mut bar_ui,
                Icon::X,
                18.0,
                palette.secondary,
                palette.text,
                gettext(locale, "Remove media").as_ref(),
            )
            .clicked()
            {
                actions.push(Action::ClearStatusImage);
            }
            bar_ui.add_space(4.0);
            if theme::icon_button(
                &mut bar_ui,
                Icon::Image,
                18.0,
                palette.secondary,
                palette.text,
                gettext(locale, "Change photo or video").as_ref(),
            )
            .clicked()
            {
                actions.push(Action::PickStatusImage);
            }

            // Aspect-ratio-preserving centered preview matching chat attachment review.
            let preview_rect = Rect::from_min_max(
                pos2(card.left() + PAD, card.top() + 44.0),
                pos2(card.right() - PAD, card.bottom() - PAD),
            );
            if preview_rect.is_positive() {
                if is_video {
                    let draft_id = status_draft_video_id(app.status_pick_token);
                    let playing = app.video.status(&draft_id);
                    if playing.is_some() {
                        app.video.saw(&draft_id);
                    }
                    let frame = playing.as_ref().and_then(|state| state.frame.clone());
                    let fitted_for = |size: Vec2| {
                        if size.x <= 0.0 || size.y <= 0.0 {
                            return preview_rect;
                        }
                        let scale = (preview_rect.width() / size.x)
                            .min(preview_rect.height() / size.y);
                        Rect::from_center_size(preview_rect.center(), size * scale)
                    };
                    let video_area = match &frame {
                        Some(texture) => {
                            let fitted = fitted_for(texture.resolution_vec2());
                            ui.painter().image(
                                texture.id(),
                                fitted,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                            fitted
                        }
                        None => match crate::animation::frame(ui, &path, preview_rect, false) {
                            crate::animation::Frame::Ready(poster) => {
                                let fitted = fitted_for(poster.resolution_vec2());
                                ui.painter().image(
                                    poster.id(),
                                    fitted,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                                fitted
                            }
                            crate::animation::Frame::Pending
                            | crate::animation::Frame::Unavailable => {
                                ui.painter()
                                    .rect_filled(preview_rect, 12.0, palette.shadow);
                                preview_rect
                            }
                        },
                    };
                    let response = ui
                        .interact(
                            video_area,
                            ui.scope_id()
                                .with(("status-draft-video", app.status_pick_token)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let label = gettext(locale, "Play or pause the video");
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            label.as_ref(),
                        )
                    });
                    theme::reveal_focus(&response);
                    if response.clicked() {
                        actions.push(Action::PlayVideo {
                            message: draft_id.clone(),
                            path: path.clone(),
                        });
                    }
                    match playing {
                        Some(playing) => {
                            let disc = Rect::from_center_size(
                                video_area.center(),
                                Vec2::splat(64.0),
                            );
                            if frame.is_none() {
                                theme::paint_spinner(ui, disc, 28.0, palette.text);
                            }
                            let controls = controls_area(video_area, preview_rect);
                            crate::ui::conversation::video_controls(
                                ui,
                                &crate::ui::conversation::VideoControls {
                                    player: &app.video,
                                    locale,
                                    accent: palette.accent,
                                    expanded: false,
                                    window: false,
                                },
                                &draft_id,
                                &path,
                                controls,
                                &playing,
                                &mut actions,
                            );
                        }
                        None => {
                            let disc = Rect::from_center_size(
                                video_area.center(),
                                Vec2::splat(56.0),
                            );
                            ui.painter().circle_filled(
                                disc.center(),
                                28.0,
                                Color32::from_black_alpha(150),
                            );
                            theme::paint_icon(ui, Icon::Play, disc, 26.0, Color32::WHITE);
                        }
                    }
                } else {
                    let image = widgets::file_image(ui, &path).corner_radius(12.0);
                    match image.load_for_size(ui.ctx(), preview_rect.size()) {
                        Ok(egui::load::TexturePoll::Ready { texture }) => {
                            let scale = (preview_rect.width() / texture.size.x)
                                .min(preview_rect.height() / texture.size.y);
                            let fitted = Rect::from_center_size(
                                preview_rect.center(),
                                texture.size * scale,
                            );
                            image.paint_at(ui, fitted);
                        }
                        Ok(egui::load::TexturePoll::Pending { .. }) => {
                            theme::paint_spinner(ui, preview_rect, 24.0, palette.secondary);
                        }
                        Err(_) => {
                            image
                                .max_size(preview_rect.size())
                                .paint_at(ui, preview_rect);
                        }
                    }
                }
            }
            }

            // Bottom Caption + Send dock (no overlapping right-to-left TextEdit).
            let dock_width = ui.available_width();
            let send_size = if liquid { 40.0 } else { 36.0 };
            let caption_width = (dock_width - send_size - GAP).max(80.0);
            let mut post_now = false;
            ui.allocate_ui_with_layout(
                vec2(dock_width, dock_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    let pill_plate = liquid
                        .then(|| super::glass::Plate::begin(ui, super::glass::Surface::Composer));
                    let field_rect = Frame::new()
                        .fill(if liquid {
                            Color32::TRANSPARENT
                        } else {
                            palette.surface
                        })
                        .stroke(if liquid {
                            egui::Stroke::NONE
                        } else {
                            egui::Stroke::new(1.0, palette.outline)
                        })
                        .corner_radius(egui::CornerRadius::same(if liquid { 23 } else { 18 }))
                        .inner_margin(Margin::symmetric(14, if liquid { 8 } else { 6 }))
                        .show(ui, |ui| {
                            ui.set_width((caption_width - 28.0).max(40.0));
                            let hint = gettext(locale, "Add a caption…");
                            let resp = ui
                                .add(
                                    super::widgets::one_line(&mut app.status_caption)
                                        .frame(Frame::NONE)
                                        .font(theme::regular(14.0))
                                        .text_color(palette.text)
                                        .bidi_hint_text(ui, &*hint, theme::regular(14.0))
                                        .desired_width(ui.available_width()),
                                )
                                .bidi_hint(&hint);
                            if resp.lost_focus()
                                && ui.input(|input| input.key_pressed(Key::Enter))
                                && !posting
                            {
                                post_now = true;
                            }
                        })
                        .response
                        .rect;
                    if let Some(plate) = pill_plate {
                        plate.finish(ui, &palette, field_rect);
                    }
                    let send_clicked = if posting {
                        let (btn_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(send_size), Sense::hover());
                        ui.painter().circle_filled(
                            btn_rect.center(),
                            send_size / 2.0,
                            palette.accent.gamma_multiply(0.7),
                        );
                        theme::paint_spinner(ui, btn_rect, 18.0, palette.on_accent);
                        false
                    } else {
                        theme::circle_button(
                            ui,
                            Icon::Send,
                            send_size,
                            palette.accent,
                            palette.accent_hover,
                            palette.on_accent,
                            gettext(locale, "Post").as_ref(),
                        )
                        .clicked()
                    };
                    if send_clicked || post_now {
                        let caption = (!app.status_caption.trim().is_empty())
                            .then(|| app.status_caption.trim().to_owned());
                        actions.push(if is_video {
                            Action::PostStatusVideo {
                                path: path.clone(),
                                caption,
                            }
                        } else {
                            Action::PostStatusImage {
                                path: path.clone(),
                                caption,
                            }
                        });
                    }
                },
            );
            return;
        }
        ui.painter()
            .rect_filled(card, radius, background_color(app.status_background));
        if liquid {
            ui.painter().rect_stroke(
                card,
                radius,
                egui::Stroke::new(1.0, Color32::from_white_alpha(48)),
                egui::StrokeKind::Inside,
            );
        }
        let field_rect = card.shrink(PAD);
        let mut field = ui.new_child(egui::UiBuilder::new().max_rect(field_rect));
        let hint = gettext(locale, "Type a status");
        field
            .add(
                egui::TextEdit::multiline(&mut app.status_text)
                    .bidi_hint_text(
                        ui,
                        RichText::new(&*hint).color(Color32::from_white_alpha(160)),
                        theme::semibold(22.0),
                    )
                    .text_color(Color32::WHITE)
                    .font(theme::semibold(22.0))
                    .align(egui::Align2::CENTER_CENTER)
                    .min_size(field_rect.size())
                    .desired_width(f32::INFINITY)
                    .frame(egui::Frame::NONE),
            )
            .bidi_hint(&hint);
        let bar_plate =
            liquid.then(|| super::glass::Plate::begin(ui, super::glass::Surface::Composer));
        let bar_rect = Frame::new()
            .fill(Color32::TRANSPARENT)
            .inner_margin(if liquid {
                Margin::symmetric(12, 4)
            } else {
                Margin::ZERO
            })
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), (dock_h - if liquid { 8.0 } else { 0.0 }).max(CONTROLS)),
                    super::mirror::from_start(ui, Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for background in BACKGROUNDS {
                            swatch(app, ui, background);
                        }
                        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = GAP;
                            let ready = !posting && !app.status_text.trim().is_empty();
                            let send_clicked = ui
                                .add_enabled_ui(ready, |ui| {
                                    theme::circle_button(
                                        ui,
                                        Icon::Send,
                                        34.0,
                                        palette.accent,
                                        palette.accent_hover,
                                        palette.on_accent,
                                        gettext(locale, "Post").as_ref(),
                                    )
                                    .clicked()
                                })
                                .inner;
                            if send_clicked {
                                actions.push(Action::PostStatusText {
                                    text: app.status_text.trim().to_owned(),
                                    background: app.status_background,
                                });
                            }
                            if theme::icon_button(
                                ui,
                                Icon::Image,
                                18.0,
                                palette.secondary,
                                palette.text,
                                gettext(locale, "Add a photo or video").as_ref(),
                            )
                            .clicked()
                            {
                                actions.push(Action::PickStatusImage);
                            }
                        });
                    },
                );
            })
            .response
            .rect;
        if let Some(plate) = bar_plate {
            plate.finish(ui, &palette, bar_rect);
        }
    });
    app.actions.extend(actions);
}

/// One background to pick for a text status.
fn swatch(app: &mut App, ui: &mut egui::Ui, background: u32) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let selected = app.status_background == background;
    let name = background_name(app.locale, background);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::RadioButton,
            ui.is_enabled(),
            selected,
            name.as_ref(),
        )
    });
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .bidi_hover_text(name.as_ref());
    ui.painter()
        .circle_filled(rect.center(), 11.0, background_color(background));
    if selected {
        ui.painter()
            .circle_stroke(rect.center(), 14.0, (2.0, app.palette.accent));
    }
    if response.clicked() {
        app.status_background = background;
    }
}

/// Dialog for configuring who can see our status updates.
pub(super) fn privacy_dialog(app: &mut App, ui: &mut egui::Ui) {
    use crate::model::StatusPrivacyMode;
    let palette = app.palette;
    let locale = app.locale;
    let mut draft = app.status_privacy_draft.clone();

    ui.horizontal(|ui| {
        theme::text(
            ui,
            gettext(locale, "Status privacy"),
            theme::semibold(18.0),
            palette.text,
        );
        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
            if theme::icon_button(
                ui,
                Icon::X,
                16.0,
                palette.secondary,
                palette.text,
                gettext(locale, "Close").as_ref(),
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
    theme::text(
        ui,
        gettext(locale, "Who can see my status updates"),
        theme::regular(13.0),
        palette.secondary,
    );
    ui.add_space(6.0);

    let modes = [
        (
            StatusPrivacyMode::Contacts,
            gettext(locale, "My contacts"),
            gettext(locale, "Share with all of your contacts"),
        ),
        (
            StatusPrivacyMode::DenyList,
            gettext(locale, "My contacts except…"),
            gettext(locale, "Exclude selected contacts"),
        ),
        (
            StatusPrivacyMode::AllowList,
            gettext(locale, "Only share with…"),
            gettext(locale, "Share only with selected contacts"),
        ),
    ];
    for (mode, label, desc) in modes {
        let selected = draft.mode == mode;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if ui.is_rect_visible(rect) {
            if selected {
                widgets::dialog_row_highlight(ui, rect, palette.surface_active);
            } else if response.hovered() {
                widgets::dialog_row_highlight(ui, rect, palette.surface_hover);
            }
            let ring_center = pos2(rect.left() + 20.0, rect.center().y);
            ui.painter().circle_stroke(
                ring_center,
                8.5,
                egui::Stroke::new(
                    1.8,
                    if selected {
                        palette.accent
                    } else {
                        palette.secondary
                    },
                ),
            );
            if selected {
                ui.painter()
                    .circle_filled(ring_center, 4.0, palette.accent);
            }
            let badge_room = if selected
                && mode != StatusPrivacyMode::Contacts
                && !draft.contacts.is_empty()
            {
                let count_text = draft.contacts.len().to_string();
                let galley = ui.painter().bidi_layout_no_wrap(
                    count_text,
                    theme::medium(12.0),
                    palette.text,
                );
                let pill_w = (galley.size().x + 14.0).max(24.0);
                let pill_rect = Rect::from_center_size(
                    pos2(rect.right() - 14.0 - pill_w * 0.5, rect.center().y),
                    vec2(pill_w, 22.0),
                );
                ui.painter().rect_filled(
                    pill_rect,
                    egui::CornerRadius::same(11),
                    theme::blend(palette.panel, palette.accent, 0.22),
                );
                ui.painter().galley(
                    pill_rect.center() - galley.size() * 0.5,
                    galley,
                    palette.text,
                );
                pill_w + 16.0
            } else {
                0.0
            };
            let text_left = rect.left() + 42.0;
            let text_width = (rect.right() - 12.0 - badge_room - text_left).max(1.0);
            let title_line = widgets::line(
                ui,
                label.as_ref(),
                theme::medium(14.0),
                palette.text,
                text_width,
                1,
            );
            title_line.paint(ui, pos2(text_left, rect.top() + 8.0), palette.text);
            let desc_line = widgets::line(
                ui,
                desc.as_ref(),
                theme::regular(12.0),
                palette.dim,
                text_width,
                1,
            );
            desc_line.paint(ui, pos2(text_left, rect.top() + 28.0), palette.dim);
        }
        if response.clicked() {
            draft.mode = mode;
        }
    }

    let show_picker = matches!(
        draft.mode,
        StatusPrivacyMode::DenyList | StatusPrivacyMode::AllowList
    );
    if show_picker {
        ui.add_space(6.0);
        let hint = gettext(locale, "Search contacts…");
        let mut query_text = app.status_privacy_search.clone();
        widgets::search_field(
            ui,
            locale,
            &palette,
            egui::Id::unique("status-privacy-search"),
            &mut query_text,
            hint.as_ref(),
            ui.available_width(),
        );
        app.status_privacy_search = query_text;

        let needle = crate::util::search_key(app.status_privacy_search.trim());
        let mut contacts: Vec<(ChatId, String)> = app
            .contacts
            .iter()
            .filter(|(id, contact)| {
                (contact.saved || draft.contacts.iter().any(|c| c == *id))
                    && (id.ends_with("@s.whatsapp.net") || id.ends_with("@lid"))
            })
            .map(|(id, contact)| {
                let name = contact
                    .full_name
                    .as_deref()
                    .filter(|n| !n.trim().is_empty())
                    .or(contact.push_name.as_deref())
                    .filter(|n| !n.trim().is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| id.split('@').next().unwrap_or(id).to_owned());
                (id.clone(), name)
            })
            .filter(|(id, name)| {
                needle.is_empty()
                    || crate::util::search_key(name).contains(&needle)
                    || crate::util::search_key(id).contains(&needle)
            })
            .collect();
        contacts.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

        ui.add_space(4.0);
        let list_height = (ui.ctx().content_rect().height() - 380.0).clamp(160.0, 300.0);
        egui::ScrollArea::vertical()
            .id_salt("status-privacy-contacts")
            .max_height(list_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if contacts.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "No matching contacts"),
                            theme::regular(13.0),
                            palette.dim,
                        );
                    });
                } else {
                    for (id, name) in contacts {
                        let checked = draft.contacts.iter().any(|c| c == &id);
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 54.0),
                            Sense::click(),
                        );
                        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if ui.is_rect_visible(rect) {
                            if checked {
                                widgets::dialog_row_highlight(ui, rect, palette.surface_active);
                            } else if response.hovered() {
                                widgets::dialog_row_highlight(ui, rect, palette.surface_hover);
                            }
                            let box_rect = Rect::from_center_size(
                                pos2(rect.left() + 20.0, rect.center().y),
                                Vec2::splat(18.0),
                            );
                            if checked {
                                ui.painter().rect_filled(
                                    box_rect,
                                    egui::CornerRadius::same(4),
                                    palette.accent,
                                );
                                theme::paint_icon(
                                    ui,
                                    Icon::Check,
                                    box_rect,
                                    13.0,
                                    palette.on_accent,
                                );
                            } else {
                                ui.painter().rect_stroke(
                                    box_rect,
                                    egui::CornerRadius::same(4),
                                    egui::Stroke::new(1.8, palette.secondary),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let avatar_rect = Rect::from_center_size(
                                pos2(rect.left() + 62.0, rect.center().y),
                                Vec2::splat(40.0),
                            );
                            let picture = app.avatar(&id);
                            widgets::paint_avatar(
                                ui,
                                &palette,
                                avatar_rect,
                                &name,
                                &id,
                                picture.as_deref(),
                            );
                            let text_left = rect.left() + 94.0;
                            let name_line = widgets::line(
                                ui,
                                &name,
                                theme::medium(14.5),
                                palette.text,
                                (rect.right() - 16.0 - text_left).max(1.0),
                                1,
                            );
                            name_line.paint(
                                ui,
                                pos2(text_left, rect.center().y - name_line.size().y * 0.5),
                                palette.text,
                            );
                        }
                        if response.clicked() {
                            if checked {
                                draft.contacts.retain(|c| c != &id);
                            } else if !draft.contacts.iter().any(|c| c == &id) {
                                draft.contacts.push(id);
                            }
                        }
                    }
                }
            });
    }

    app.status_privacy_draft = draft;
    ui.add_space(10.0);
    let saving = app.status_privacy_saving;
    ui.horizontal(|ui| {
        if show_picker {
            let count = app.status_privacy_draft.contacts.len();
            theme::text(
                ui,
                format!("{count} selected"),
                theme::regular(12.5),
                palette.secondary,
            );
            if count > 0
                && ui
                    .add(
                        egui::Button::new(
                            RichText::new(gettext(locale, "Clear").as_ref())
                                .font(theme::medium(12.5))
                                .color(palette.accent),
                        )
                        .frame(false),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                app.status_privacy_draft.contacts.clear();
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save_label = if saving {
                gettext(locale, "Saving…")
            } else {
                gettext(locale, "Save")
            };
            if ui
                .add_enabled_ui(!saving, |ui| {
                    theme::pill_button(ui, &palette, save_label.as_ref(), true)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                })
                .inner
                .clicked()
            {
                app.actions
                    .push(Action::SaveStatusPrivacy(app.status_privacy_draft.clone()));
            }
            if theme::pill_button(ui, &palette, gettext(locale, "Cancel").as_ref(), false)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    /// A tall clip in a short window keeps controls wide enough to use,
    /// centred on it and inside the card; a wide clip keeps its own width.
    #[test]
    fn a_tall_clip_keeps_room_for_its_controls() {
        use super::{CONTROLS_MIN_WIDTH, controls_area};
        use egui::{Rect, pos2, vec2};
        let room = Rect::from_min_size(pos2(10.0, 0.0), vec2(360.0, 240.0));
        // 9:16 at 240 points tall is 135 wide.
        let picture = Rect::from_center_size(room.center(), vec2(135.0, 240.0));
        let controls = controls_area(picture, room);
        assert_eq!(controls.width(), CONTROLS_MIN_WIDTH);
        assert_eq!(controls.center().x, picture.center().x);
        assert_eq!(controls.bottom(), picture.bottom());
        assert!(room.contains_rect(controls));
        // A card narrower than the minimum gives the controls all of it.
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), vec2(180.0, 240.0));
        let picture = Rect::from_center_size(narrow.center(), vec2(60.0, 240.0));
        assert_eq!(controls_area(picture, narrow), narrow);
        // A wide clip's controls are its own width.
        let picture = Rect::from_center_size(room.center(), vec2(320.0, 180.0));
        assert_eq!(controls_area(picture, room), picture);
    }

    use super::*;

    fn status(id: &str, sender: &str, timestamp: i64, viewed: bool) -> StatusUpdate {
        StatusUpdate {
            id: id.into(),
            sender: sender.into(),
            sender_name: None,
            timestamp,
            from_me: sender == "me@s.whatsapp.net",
            content: Content::text(format!("post {id}")),
            background: None,
            viewed,
            download_failed: false,
            thumbnail: None,
        }
    }

    #[test]
    fn groups_put_ours_first_and_play_oldest_first() {
        let now = crate::util::now();
        let statuses = vec![
            status("a-new", "ada@s.whatsapp.net", now - 100, false),
            status("mine", "me@s.whatsapp.net", now - 300, true),
            status("a-old", "ada@s.whatsapp.net", now - 200, true),
            status("b", "bob@s.whatsapp.net", now - 50, false),
        ];
        let groups = grouped(&statuses);
        assert_eq!(
            groups
                .iter()
                .map(|group| group.sender.as_str())
                .collect::<Vec<_>>(),
            [
                "me@s.whatsapp.net",
                "bob@s.whatsapp.net",
                "ada@s.whatsapp.net"
            ]
        );
        let ada = groups.last().unwrap();
        assert_eq!(
            ada.statuses
                .iter()
                .map(|status| status.id.as_str())
                .collect::<Vec<_>>(),
            ["a-old", "a-new"]
        );
        assert_eq!(ada.unseen(), 1);
        assert_eq!(ada.latest(), now - 100);
    }

    #[test]
    fn updates_prefer_current_saved_names_without_changing_the_posts() {
        use crate::model::Contact;

        let directory = tempfile::tempdir().unwrap();
        let (mut app, _commands) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let now = crate::util::now();
        let saved = "12025550101@s.whatsapp.net";
        let unsaved = "12025550102@s.whatsapp.net";
        let unnamed = "12025550103@s.whatsapp.net";
        let own = "me@s.whatsapp.net";
        let post = |sender, name: Option<&str>| {
            let mut post = status(sender, sender, now, false);
            post.sender_name = name.map(str::to_owned);
            post
        };
        app.statuses = vec![
            post(saved, Some("Profile name")),
            post(unsaved, Some("Visitor")),
            post(unnamed, None),
            post(own, Some("My profile")),
        ];
        let contact = |id: &str, name: Option<&str>| Contact {
            id: id.into(),
            full_name: name.map(str::to_owned),
            push_name: Some("Profile name".into()),
            saved: name.is_some(),
            ..Contact::default()
        };
        for entry in [
            contact(saved, Some("Saved name")),
            contact(unsaved, None),
            contact(unnamed, Some("   ")),
            contact(own, Some("Own address-book name")),
        ] {
            app.contacts.insert(entry.id.clone(), entry);
        }

        let title = |app: &App, sender| {
            groups_for_app(app)
                .into_iter()
                .find(|group| group.sender == sender)
                .unwrap()
                .title(Locale::English)
        };
        assert_eq!(title(&app, saved), "Saved name");
        assert_eq!(title(&app, unsaved), "Visitor");
        assert_eq!(title(&app, unnamed), "12025550103");
        assert_eq!(title(&app, own), "My status");

        app.contacts
            .insert(saved.into(), contact(saved, Some("New name")));
        assert_eq!(title(&app, saved), "New name");
        assert_eq!(app.statuses[0].sender_name.as_deref(), Some("Profile name"));
    }

    #[test]
    fn groups_drop_posts_past_their_24_hours() {
        let now = crate::util::now();
        let statuses = vec![
            status("fresh", "ada@s.whatsapp.net", now - 60, false),
            status(
                "expired",
                "bob@s.whatsapp.net",
                now - STATUS_LIFE_SECS - 1,
                false,
            ),
        ];
        let groups = grouped(&statuses);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].statuses[0].id, "fresh");
    }
}
