//! The settings page.

use std::borrow::Cow;

use egui::{Align, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, Vec2, pos2, vec2};

use crate::app::App;
use crate::bidi::{PainterExt as _, ResponseExt as _, TextEditExt as _};
use crate::calls::DeviceKind;
use crate::i18n::Locale;
use crate::model::{Action, Dialog, Page};
use crate::privacy::{PrivacyChoice, PrivacyKind};
use crate::settings::{Settings, ThemeChoice, WallpaperColor};
use crate::theme::{self, Icon, Palette};
use crate::wallpaper;

use super::{glass, widgets};

/// The settings search field, which Ctrl+F focuses on this page.
pub const SEARCH_ID: &str = "settings-search";

/// A settings string with its English source, so the search finds a
/// translated setting by either wording.
#[derive(Clone, Debug, Default)]
struct Text {
    shown: Cow<'static, str>,
    source: Cow<'static, str>,
}

impl From<&'static str> for Text {
    fn from(text: &'static str) -> Self {
        Self {
            shown: text.into(),
            source: text.into(),
        }
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self {
            source: text.clone().into(),
            shown: text.into(),
        }
    }
}

/// Translates a settings string and keeps its English source for the search.
fn translated(locale: Locale, source: &'static str) -> Text {
    Text {
        shown: crate::i18n::gettext(locale, source),
        source: source.into(),
    }
}

/// The categories listed in the left sidebar of the two-column Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Profile,
    General,
    Privacy,
    Chats,
    VideoVoice,
    Notifications,
    Storage,
    Shortcuts,
    Help,
}

impl Category {
    /// Categories shown in the left list below the Profile card.
    const SIDEBAR: [Self; 8] = [
        Self::General,
        Self::Privacy,
        Self::Chats,
        Self::VideoVoice,
        Self::Notifications,
        Self::Storage,
        Self::Shortcuts,
        Self::Help,
    ];

    /// Every category in display order, used for global settings search.
    const ALL: [Self; 9] = [
        Self::Profile,
        Self::General,
        Self::Privacy,
        Self::Chats,
        Self::VideoVoice,
        Self::Notifications,
        Self::Storage,
        Self::Shortcuts,
        Self::Help,
    ];

    fn title(self, locale: Locale) -> Text {
        match self {
            Self::Profile => translated(locale, "Profile"),
            Self::General => translated(locale, "General"),
            Self::Privacy => translated(locale, "Privacy"),
            Self::Chats => translated(locale, "Chats"),
            Self::VideoVoice => translated(locale, "Video & voice"),
            Self::Notifications => translated(locale, "Notifications"),
            Self::Storage => translated(locale, "Storage & files"),
            Self::Shortcuts => translated(locale, "Keyboard shortcuts"),
            Self::Help => translated(locale, "Help & about"),
        }
    }

    fn subtitle(self, locale: Locale) -> Text {
        match self {
            Self::Profile => translated(locale, "Name, about, profile picture"),
            Self::General => translated(locale, "Startup, tray, language, font, zoom, proxy"),
            Self::Privacy => translated(locale, "Read receipts, status privacy, app lock, blocked"),
            Self::Chats => translated(locale, "Wallpaper, auto-download, history, locked chats"),
            Self::VideoVoice => translated(locale, "Microphone, speaker, camera"),
            Self::Notifications => translated(locale, "Desktop alerts, sound, message preview"),
            Self::Storage => translated(locale, "Archive, downloads, cache & log"),
            Self::Shortcuts => translated(locale, "Shortcut keys and hints"),
            Self::Help => translated(locale, "Version, licenses, unofficial client notice"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Profile => Icon::User,
            Self::General => Icon::Settings,
            Self::Privacy => Icon::Lock,
            Self::Chats => Icon::MessageCircle,
            Self::VideoVoice => Icon::Video,
            Self::Notifications => Icon::Bell,
            Self::Storage => Icon::Inbox,
            Self::Shortcuts => Icon::Keyboard,
            Self::Help => Icon::Info,
        }
    }
}

/// The words a settings row is found by: its title and description, and for
/// rows that draw themselves, the labels of what they contain.
#[derive(Debug, Default)]
struct Row {
    title: Text,
    description: Text,
    keywords: Vec<Text>,
}

/// The settings search, folded like chat search so case and accents do not
/// matter.
struct Filter {
    needle: String,
}

impl Filter {
    fn new(query: &str) -> Self {
        Self {
            needle: crate::util::search_key(query.trim()),
        }
    }

    fn is_empty(&self) -> bool {
        self.needle.is_empty()
    }

    fn finds(&self, text: &Text) -> bool {
        crate::util::search_key(&text.shown).contains(&self.needle)
            || crate::util::search_key(&text.source).contains(&self.needle)
    }

    /// Whether a row shows. A match on the section title keeps the whole
    /// section, as a match on the row keeps the row.
    fn shows(&self, section: &Text, row: &Row) -> bool {
        self.is_empty()
            || self.finds(section)
            || self.finds(&row.title)
            || self.finds(&row.description)
            || row.keywords.iter().any(|keyword| self.finds(keyword))
    }
}

type Draw = Box<dyn FnOnce(&mut egui::Ui, &mut App)>;

enum Control {
    /// The control beside a titled row.
    Row(Draw),
    /// A switch bound to a setting.
    Toggle(fn(&mut Settings) -> &mut bool),
    /// A switch bound to the active WhatsApp account.
    AccountToggle(fn(&mut crate::settings::AccountSettings) -> &mut bool),
    /// Something that lays itself out, like the account card.
    Block(Draw),
}

/// A titled card of settings, drawn only when the search leaves a row in it.
struct Section {
    title: Text,
    entries: Vec<(Row, Control)>,
}

impl Section {
    fn new(title: Text) -> Self {
        Self {
            title,
            entries: Vec::new(),
        }
    }

    fn row(
        &mut self,
        title: impl Into<Text>,
        description: impl Into<Text>,
        control: impl FnOnce(&mut egui::Ui, &mut App) + 'static,
    ) {
        let row = Row {
            title: title.into(),
            description: description.into(),
            keywords: Vec::new(),
        };
        self.entries.push((row, Control::Row(Box::new(control))));
    }

    fn toggle(
        &mut self,
        title: impl Into<Text>,
        description: impl Into<Text>,
        field: fn(&mut Settings) -> &mut bool,
    ) {
        let row = Row {
            title: title.into(),
            description: description.into(),
            keywords: Vec::new(),
        };
        self.entries.push((row, Control::Toggle(field)));
    }

    fn account_toggle(
        &mut self,
        title: impl Into<Text>,
        description: impl Into<Text>,
        field: fn(&mut crate::settings::AccountSettings) -> &mut bool,
    ) {
        let row = Row {
            title: title.into(),
            description: description.into(),
            keywords: Vec::new(),
        };
        self.entries.push((row, Control::AccountToggle(field)));
    }

    fn block(&mut self, keywords: Vec<Text>, draw: impl FnOnce(&mut egui::Ui, &mut App) + 'static) {
        let row = Row {
            keywords,
            ..Row::default()
        };
        self.entries.push((row, Control::Block(Box::new(draw))));
    }

    /// The rows the search leaves, in order.
    fn visible(self, filter: &Filter) -> (Text, Vec<(Row, Control)>) {
        let entries = self
            .entries
            .into_iter()
            .filter(|(row, _)| filter.shows(&self.title, row))
            .collect();
        (self.title, entries)
    }

    /// Whether at least one row in this section matches `filter`.
    fn matches(&self, filter: &Filter) -> bool {
        self.entries
            .iter()
            .any(|(row, _)| filter.shows(&self.title, row))
    }

    /// Draws the section, returning whether anything in it matched.
    fn show(self, ui: &mut egui::Ui, app: &mut App, filter: &Filter) -> bool {
        let (title, entries) = self.visible(filter);
        if entries.is_empty() {
            return false;
        }
        let palette = app.palette;
        section(ui, &palette, &title.shown, |ui| {
            for (row, control) in entries {
                match control {
                    Control::Row(control) => widgets::setting_row(
                        ui,
                        &palette,
                        &row.title.shown,
                        &row.description.shown,
                        |ui| control(ui, app),
                    ),
                    Control::Toggle(field) => {
                        toggle(ui, app, &row.title.shown, &row.description.shown, field);
                    }
                    Control::AccountToggle(field) => {
                        account_toggle(ui, app, &row.title.shown, &row.description.shown, field);
                    }
                    Control::Block(draw) => draw(ui, app),
                }
            }
        });
        true
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    super::banner(app, ui);
    let palette = app.palette;
    let page = ui.available_rect_before_wrap();
    let rtl = super::mirror::rtl(ui.ctx());
    let linked = app.is_linked();

    let cat_id = egui::Id::unique("settings-category");
    let narrow_detail_id = egui::Id::unique("settings-narrow-detail");
    let mut selected = ui
        .ctx()
        .data(|data| data.get_temp::<Category>(cat_id))
        .unwrap_or(Category::General);
    if !linked && selected == Category::Profile {
        selected = Category::General;
    }
    let mut narrow_detail = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(narrow_detail_id))
        .unwrap_or(false);

    let filter = Filter::new(&app.settings_search);
    let narrow = page.width() < NARROW_BREAKPOINT;
    let liquid = palette.is_liquid_glass();
    if liquid && !linked {
        // Before linking there is no account wallpaper behind Settings.
        wallpaper::paint_waves(ui, page, palette.accent);
    }

    let gap = if liquid {
        f32::from(glass::FLOAT_GAP)
    } else {
        0.0
    };
    if narrow {
        let detail = page.shrink2(vec2(gap, 0.0));
        if !filter.is_empty() {
            show_narrow_search(app, ui, detail, &filter);
        } else if narrow_detail {
            show_detail(app, ui, detail, selected, &filter, Some(&mut narrow_detail));
        } else {
            show_sidebar(
                app,
                ui,
                page.shrink(gap),
                &mut selected,
                &mut narrow_detail,
                &filter,
                true,
                false,
            );
        }
    } else if linked {
        // The shared rail and left list panel already draw the Settings
        // sidebar identically to Chats, Calls, Updates, Channels and
        // Communities; this central pane draws only the selected category.
        let detail = page.shrink2(vec2(gap, 0.0));
        show_detail(app, ui, detail, selected, &filter, None);
    } else {
        // Pre-linking Settings has no rail or shared list panel beside it.
        let panel = settings_panel(ui, app.locale, |ui| {
            let mut rect = ui.max_rect().shrink2(vec2(0.0, gap));
            if liquid {
                rect = if rtl {
                    rect.with_max_x(rect.right() - 6.0)
                } else {
                    rect.with_min_x(rect.left() + 6.0)
                };
            }
            show_sidebar(
                app,
                ui,
                rect,
                &mut selected,
                &mut narrow_detail,
                &filter,
                false,
                false,
            );
        });
        let detail = ui.available_rect_before_wrap().shrink2(vec2(gap, 0.0));
        show_detail(app, ui, detail, selected, &filter, None);
        if !liquid {
            let divider_x = if rtl { panel.left() } else { panel.right() };
            ui.painter().line_segment(
                [pos2(divider_x, page.top()), pos2(divider_x, page.bottom())],
                Stroke::new(1.0, palette.outline),
            );
        }
    }

    ui.ctx().data_mut(|data| {
        data.insert_temp(cat_id, selected);
        data.insert_temp(narrow_detail_id, narrow_detail);
    });
}

/// Renders the Settings category sidebar inside the shared `"chats"` list
/// panel so its position, width, glass plate, and header match every other tab.
pub(super) fn show_sidebar_in_panel(app: &mut App, ui: &mut egui::Ui) {
    let cat_id = egui::Id::unique("settings-category");
    let narrow_detail_id = egui::Id::unique("settings-narrow-detail");
    let mut selected = ui
        .ctx()
        .data(|data| data.get_temp::<Category>(cat_id))
        .unwrap_or(Category::General);
    if !app.is_linked() && selected == Category::Profile {
        selected = Category::General;
    }
    let mut narrow_detail = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(narrow_detail_id))
        .unwrap_or(false);
    let filter = Filter::new(&app.settings_search);
    let rect = ui.max_rect();
    show_sidebar(
        app,
        ui,
        rect,
        &mut selected,
        &mut narrow_detail,
        &filter,
        false,
        true,
    );
    ui.ctx().data_mut(|data| {
        data.insert_temp(cat_id, selected);
        data.insert_temp(narrow_detail_id, narrow_detail);
    });
}

fn settings_panel(ui: &mut egui::Ui, locale: Locale, draw: impl FnOnce(&mut egui::Ui)) -> Rect {
    let width = ui.available_width();
    let max = (width - DETAIL_MIN).clamp(SIDEBAR_MIN, SIDEBAR_MAX);
    super::start_panel(locale, "settings-sidebar")
        .resizable(true)
        .default_size(SIDEBAR_WIDTH.min(width * 0.38))
        .size_range(SIDEBAR_MIN..=max)
        .show_separator_line(false)
        .frame(Frame::NONE)
        .show(ui, |ui| {
            // Even a short filtered list occupies the whole requested width.
            ui.set_min_width(ui.max_rect().width());
            draw(ui);
        })
        .response
        .rect
}

/// Leave room for the caption inside the scrolling content. The viewport
/// itself reaches both window edges, including in narrow search results.
fn detail_top(ui: &egui::Ui, palette: &Palette, rect: Rect, width: f32) -> f32 {
    if !palette.is_liquid_glass() {
        return TOP_MARGIN;
    }
    let start = below_caption(ui, palette, rect, width).top();
    (start - rect.top()).max(f32::from(glass::FLOAT_GAP))
}

/// Apply the blur after the cards, without adding input targets over them.
fn detail_edges(ui: &egui::Ui, viewport: Rect) {
    let viewport = viewport.intersect(ui.clip_rect());
    if !viewport.is_positive() {
        return;
    }
    let height = (viewport.height() * 0.5).min(32.0);
    let top = viewport.with_max_y(viewport.top() + height);
    let bottom = viewport.with_min_y(viewport.bottom() - height);
    ui.painter().add(glass::top_fade(top, height));
    ui.painter().add(glass::bottom_fade(bottom, height));
}

/// Keep the initial controls clear of the floating caption buttons.
/// A centred column on a wide display may already clear them.
fn below_caption(ui: &egui::Ui, palette: &Palette, rect: Rect, width: f32) -> Rect {
    let column = Rect::from_center_size(rect.center(), vec2(width, rect.height()));
    let (left, right) = super::liquid_caption_reserve(ui.ctx(), palette, column);
    if left > 0.0 || right > 0.0 {
        let top = ui.ctx().content_rect().top()
            + super::LIQUID_CAPTION_TOP
            + super::LIQUID_CAPTION_HEIGHT
            + super::LIQUID_CAPTION_GAP;
        rect.with_min_y(top.min(rect.bottom()))
    } else {
        rect
    }
}

/// Section 1 (left column): title, search field, profile card, category list,
/// and the pinned red Log out action at the bottom.
fn show_sidebar(
    app: &mut App,
    ui: &mut egui::Ui,
    rect: Rect,
    selected: &mut Category,
    narrow_detail: &mut bool,
    filter: &Filter,
    narrow: bool,
    in_shared_panel: bool,
) {
    let palette = app.palette;
    let locale = app.locale;
    let rtl = super::mirror::rtl(ui.ctx());
    let align = if rtl { Align::Max } else { Align::Min };
    let linked = app.is_linked();
    let rect = if in_shared_panel {
        rect
    } else {
        below_caption(ui, &palette, rect, rect.width())
    };
    let footer_height = if linked { LOGOUT_FOOTER_HEIGHT } else { 0.0 };
    let room = if in_shared_panel {
        super::caption_room(
            ui.ctx(),
            Rect::from_min_size(
                pos2(rect.left() + 14.0, rect.top() + 8.0),
                vec2((rect.width() - 28.0).max(0.0), super::conversation::HEADER_ROW),
            ),
            TITLE_MIN_CONTENT,
        )
    } else if !linked || narrow {
        super::caption_room(
            ui.ctx(),
            Rect::from_min_size(
                pos2(rect.left() + 16.0, rect.top() + 14.0),
                vec2((rect.width() - 32.0).max(0.0), 32.0),
            ),
            TITLE_MIN_CONTENT,
        )
    } else {
        super::CaptionRoom::default()
    };

    if !in_shared_panel {
        if palette.is_liquid_glass() {
            glass::Plate::begin(ui, glass::Surface::Sidebar).finish(ui, &palette, rect);
        } else {
            ui.painter().rect_filled(rect, 0.0, palette.panel);
        }
    }
    let body_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - footer_height));

    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(align)),
        |ui| {
            ui.set_width(body_rect.width());
            let inner_pad = 14.0;
            let content_w = (body_rect.width() - 2.0 * inner_pad).max(0.0);

            if in_shared_panel {
                ui.add_space(8.0 + room.top);
                ui.allocate_ui_with_layout(
                    vec2(body_rect.width(), super::conversation::HEADER_ROW),
                    super::mirror::start_to_end(rtl, Align::Center),
                    |ui| {
                        ui.add_space(inner_pad + if rtl { room.right } else { room.left });
                        theme::text(
                            ui,
                            crate::i18n::gettext(locale, "Settings"),
                            theme::bold(22.0),
                            palette.text,
                        );
                    },
                );
                ui.add_space(8.0);
            } else {
                ui.add_space(14.0 + room.top);
                ui.horizontal(|ui| {
                    ui.add_space(inner_pad + if rtl { room.right } else { room.left });
                    if !linked
                        && theme::icon_button(
                            ui,
                            super::mirror::icon(Icon::ArrowLeft, rtl),
                            20.0,
                            palette.secondary,
                            palette.text,
                            crate::i18n::gettext(locale, "Back (Esc)").as_ref(),
                        )
                        .clicked()
                    {
                        app.actions.push(Action::Open(Page::Chats));
                    }
                    theme::text(
                        ui,
                        crate::i18n::gettext(locale, "Settings"),
                        theme::bold(22.0),
                        palette.text,
                    );
                });
                ui.add_space(12.0);
            }
            ui.horizontal(|ui| {
                ui.add_space(inner_pad);
                ui.scope(|ui| {
                    ui.set_width(content_w);
                    search(app, ui);
                });
            });
            ui.add_space(10.0);

            egui::ScrollArea::vertical()
                .id_salt("settings-nav")
                .animated(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(body_rect.width());
                    let row_pad = 8.0;
                    let row_w = (body_rect.width() - 2.0 * row_pad).max(0.0);

                    if linked && category_matches(app, Category::Profile, filter) {
                        ui.horizontal(|ui| {
                            ui.add_space(row_pad);
                            if profile_card_row(
                                app,
                                ui,
                                row_w,
                                !narrow && filter.is_empty() && *selected == Category::Profile,
                            ) {
                                *selected = Category::Profile;
                                *narrow_detail = true;
                                if !app.settings_search.is_empty() {
                                    app.actions.push(Action::SearchSettings(String::new()));
                                }
                            }
                        });
                        ui.add_space(6.0);
                        let (div, _) =
                            ui.allocate_exact_size(vec2(body_rect.width(), 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [
                                pos2(div.left() + 16.0, div.center().y),
                                pos2(div.right() - 16.0, div.center().y),
                            ],
                            Stroke::new(1.0, palette.outline),
                        );
                        ui.add_space(6.0);
                    }

                    let mut any_cat = false;
                    for cat in Category::SIDEBAR {
                        if !category_matches(app, cat, filter) {
                            continue;
                        }
                        any_cat = true;
                        let active = !narrow && filter.is_empty() && *selected == cat;
                        ui.horizontal(|ui| {
                            ui.add_space(row_pad);
                            if category_row(ui, &palette, locale, cat, row_w, active) {
                                *selected = cat;
                                *narrow_detail = true;
                                if !app.settings_search.is_empty() {
                                    app.actions.push(Action::SearchSettings(String::new()));
                                }
                            }
                        });
                        ui.add_space(2.0);
                    }

                    if !any_cat && !filter.is_empty() {
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            ui.add_space(inner_pad);
                            ui.scope(|ui| {
                                ui.set_width(content_w);
                                theme::paragraph(
                                    ui,
                                    crate::i18n::gettext(locale, "No settings match “{query}”.")
                                        .replace("{query}", app.settings_search.trim()),
                                    theme::regular(13.0),
                                    palette.secondary,
                                );
                            });
                        });
                    }
                    ui.add_space(8.0);
                });
        },
    );

    if linked {
        let footer_rect =
            Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
        let div_inset = if in_shared_panel { 8.0 } else { 0.0 };
        ui.painter().line_segment(
            [
                pos2(footer_rect.left() + div_inset, footer_rect.top()),
                pos2(footer_rect.right() - div_inset, footer_rect.top()),
            ],
            Stroke::new(1.0, palette.outline),
        );
        let btn_rect = footer_rect.shrink2(vec2(8.0, 6.0));
        let response = ui
            .interact(
                btn_rect,
                ui.scope_id().with("settings-logout"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        category_background(ui, &palette, btn_rect, &response, false);
        let icon_rect = if rtl {
            Rect::from_center_size(
                pos2(btn_rect.right() - 24.0, btn_rect.center().y),
                Vec2::splat(20.0),
            )
        } else {
            Rect::from_center_size(
                pos2(btn_rect.left() + 24.0, btn_rect.center().y),
                Vec2::splat(20.0),
            )
        };
        theme::paint_icon(ui, Icon::LogOut, icon_rect, 19.0, palette.danger);
        let (label, action) = if app.has_several_accounts() {
            (
                crate::i18n::gettext(locale, "Remove this account"),
                Action::ShowDialog(Dialog::ConfirmRemoveAccount(app.account().id.clone())),
            )
        } else {
            (
                crate::i18n::gettext(locale, "Log out"),
                Action::ShowDialog(Dialog::ConfirmUnlink),
            )
        };
        let text = widgets::line(
            ui,
            label.as_ref(),
            theme::medium(14.5),
            palette.danger,
            (btn_rect.width() - 56.0).max(0.0),
            1,
        );
        let text_x = if rtl {
            btn_rect.right() - 48.0 - text.size().x
        } else {
            btn_rect.left() + 48.0
        };
        text.paint(
            ui,
            pos2(text_x, btn_rect.center().y - text.size().y / 2.0),
            palette.danger,
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label.as_ref())
        });
        if response.clicked() {
            app.actions.push(action);
        }
    }
}

fn category_background(
    ui: &egui::Ui,
    palette: &Palette,
    rect: Rect,
    response: &egui::Response,
    active: bool,
) {
    if palette.is_liquid_glass() {
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.14);
        let radius = rect.height() * 0.5;
        if active {
            ui.painter().rect_filled(
                rect,
                radius,
                palette.accent.gamma_multiply(0.18 + 0.06 * hover),
            );
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, palette.accent.gamma_multiply(0.40 + 0.12 * hover)),
                egui::StrokeKind::Inside,
            );
        } else if hover > 0.01 {
            ui.painter().rect_filled(
                rect,
                radius,
                palette.accent.gamma_multiply(0.09 * hover),
            );
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, palette.accent.gamma_multiply(0.18 * hover)),
                egui::StrokeKind::Inside,
            );
        }
    } else if active || response.hovered() {
        let fill = if active {
            palette.surface_active
        } else {
            palette.surface_hover
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    }
}

/// The clickable Profile card at the top of Section 1.
fn profile_card_row(app: &mut App, ui: &mut egui::Ui, width: f32, active: bool) -> bool {
    let palette = app.palette;
    let locale = app.locale;
    let rtl = super::mirror::rtl(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    theme::reveal_focus(&response);
    category_background(ui, &palette, rect, &response, active);

    let me = app.me.clone().unwrap_or_default();
    let name = app.me_name.as_deref().unwrap_or_default();
    let shown_name = if name.is_empty() {
        crate::i18n::gettext(locale, "Linked device").into_owned()
    } else {
        name.to_owned()
    };
    let shown_about = app
        .me_about
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| crate::i18n::gettext(locale, "Profile").into_owned());

    let avatar_size = 44.0;
    let avatar_rect = if rtl {
        Rect::from_center_size(
            pos2(rect.right() - 10.0 - avatar_size / 2.0, rect.center().y),
            Vec2::splat(avatar_size),
        )
    } else {
        Rect::from_center_size(
            pos2(rect.left() + 10.0 + avatar_size / 2.0, rect.center().y),
            Vec2::splat(avatar_size),
        )
    };
    let picture = app.avatar(&me);
    widgets::paint_avatar(
        ui,
        &palette,
        avatar_rect,
        &shown_name,
        &me,
        picture.as_deref(),
    );

    let text_w = (rect.width() - avatar_size - 32.0).max(0.0);
    let title = widgets::line(ui, &shown_name, theme::medium(15.0), palette.text, text_w, 1);
    let sub = widgets::line(
        ui,
        &shown_about,
        theme::regular(12.5),
        palette.secondary,
        text_w,
        1,
    );
    let total_h = title.size().y + 2.0 + sub.size().y;
    let top_y = rect.center().y - total_h / 2.0;
    let title_x = if rtl {
        avatar_rect.left() - 12.0 - title.size().x
    } else {
        avatar_rect.right() + 12.0
    };
    let sub_x = if rtl {
        avatar_rect.left() - 12.0 - sub.size().x
    } else {
        avatar_rect.right() + 12.0
    };
    title.paint(ui, pos2(title_x, top_y), palette.text);
    sub.paint(
        ui,
        pos2(sub_x, top_y + title.size().y + 2.0),
        palette.secondary,
    );

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, &shown_name)
    });
    response.clicked()
}

/// One clickable category row in Section 1.
fn category_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: Locale,
    category: Category,
    width: f32,
    active: bool,
) -> bool {
    let rtl = super::mirror::rtl(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    theme::reveal_focus(&response);
    category_background(ui, palette, rect, &response, active);

    let icon_color = if active {
        palette.text
    } else {
        palette.secondary
    };
    let icon_rect = if rtl {
        Rect::from_center_size(
            pos2(rect.right() - 24.0, rect.center().y),
            Vec2::splat(20.0),
        )
    } else {
        Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(20.0))
    };
    theme::paint_icon(ui, category.icon(), icon_rect, 19.0, icon_color);

    let title_text = category.title(locale);
    let sub_text = category.subtitle(locale);
    let text_w = (rect.width() - 60.0).max(0.0);
    let title = widgets::line(
        ui,
        title_text.shown.as_ref(),
        theme::medium(14.5),
        palette.text,
        text_w,
        1,
    );
    let sub = widgets::line(
        ui,
        sub_text.shown.as_ref(),
        theme::regular(12.0),
        palette.secondary,
        text_w,
        1,
    );
    let total_h = title.size().y + 2.0 + sub.size().y;
    let top_y = rect.center().y - total_h / 2.0;
    let title_x = if rtl {
        rect.right() - 48.0 - title.size().x
    } else {
        rect.left() + 48.0
    };
    let sub_x = if rtl {
        rect.right() - 48.0 - sub.size().x
    } else {
        rect.left() + 48.0
    };
    title.paint(ui, pos2(title_x, top_y), palette.text);
    sub.paint(
        ui,
        pos2(sub_x, top_y + title.size().y + 2.0),
        palette.secondary,
    );

    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            ui.is_enabled(),
            active,
            title_text.shown.as_ref(),
        )
    });
    response.clicked()
}

/// Whether `category` matches `filter` by its title, subtitle, or any row inside it.
fn category_matches(app: &App, category: Category, filter: &Filter) -> bool {
    if filter.is_empty() {
        return true;
    }
    let locale = app.locale;
    if filter.finds(&category.title(locale)) || filter.finds(&category.subtitle(locale)) {
        return true;
    }
    category_sections(app, category)
        .iter()
        .any(|section| section.matches(filter))
}

/// Section 2 (right column): the selected category's controls, or global search
/// results across every category while `filter` is non-empty.
fn show_detail(
    app: &mut App,
    ui: &mut egui::Ui,
    rect: Rect,
    selected: Category,
    filter: &Filter,
    mut back_to_list: Option<&mut bool>,
) {
    let palette = app.palette;
    let locale = app.locale;
    let rtl = super::mirror::rtl(ui.ctx());
    let align = if rtl { Align::Max } else { Align::Min };
    let liquid = palette.is_liquid_glass();
    let side = if liquid { 0.0 } else { SIDE_MARGIN };
    let column_width = (rect.width() - 2.0 * side).clamp(0.0, COLUMN_WIDTH);
    let top = detail_top(ui, &palette, rect, column_width);
    let room = super::caption_room(
        ui.ctx(),
        Rect::from_min_size(
            pos2(rect.left() + side, rect.top() + top),
            vec2(column_width, 32.0),
        ),
        TITLE_MIN_CONTENT,
    );

    if !liquid {
        ui.painter().rect_filled(rect, 0.0, palette.panel);
    }
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(align)),
        |ui| {
            let scroll = egui::ScrollArea::vertical()
                .id_salt("settings")
                .animated(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let full = ui.available_width();
                    let width = (full - 2.0 * side).clamp(0.0, COLUMN_WIDTH);
                    let side_pad = if liquid {
                        (full - width) / 2.0
                    } else {
                        side.min((full - width).max(0.0) / 2.0)
                    };
                    let col_x = if rtl {
                        ui.cursor().right() - side_pad - width
                    } else {
                        ui.cursor().left() + side_pad
                    };
                    let column = Rect::from_min_size(
                        pos2(col_x, ui.cursor().top() + top),
                        vec2(width, ui.available_height()),
                    );
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(column_id(), column.x_range()));

                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(column)
                            .layout(Layout::top_down(align)),
                        |ui| {
                            ui.set_width(width);
                            ui.add_space(room.top);
                            heading(ui, &palette, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_space(if rtl { room.right } else { room.left });
                                    if let Some(in_detail) = back_to_list.as_deref_mut()
                                        && theme::icon_button(
                                            ui,
                                            super::mirror::icon(Icon::ArrowLeft, rtl),
                                            20.0,
                                            palette.secondary,
                                            palette.text,
                                            crate::i18n::gettext(locale, "Back").as_ref(),
                                        )
                                        .clicked()
                                    {
                                        *in_detail = false;
                                    }
                                    let heading = if filter.is_empty() {
                                        selected.title(locale).shown
                                    } else {
                                        crate::i18n::gettext(locale, "Search results")
                                    };
                                    theme::text(ui, heading, theme::bold(22.0), palette.text);
                                });
                                if filter.is_empty() {
                                    ui.add_space(2.0);
                                    theme::paragraph(
                                        ui,
                                        selected.subtitle(locale).shown,
                                        theme::regular(13.0),
                                        palette.secondary,
                                    );
                                }
                            });
                            if !liquid {
                                ui.add_space(10.0);
                            }

                            if !filter.is_empty() {
                                let mut found = false;
                                for section in all_sections(app) {
                                    found |= section.show(ui, app, filter);
                                }
                                if !found {
                                    ui.add_space(24.0);
                                    heading(ui, &palette, |ui| {
                                        theme::paragraph(
                                            ui,
                                            crate::i18n::gettext(
                                                locale,
                                                "No settings match “{query}”.",
                                            )
                                            .replace("{query}", app.settings_search.trim()),
                                            theme::regular(14.0),
                                            palette.secondary,
                                        );
                                    });
                                }
                            } else {
                                let empty = Filter::new("");
                                for section in category_sections(app, selected) {
                                    section.show(ui, app, &empty);
                                }
                            }
                        },
                    );
                    ui.add_space(if liquid {
                        TOP_MARGIN + f32::from(glass::FLOAT_GAP)
                    } else {
                        TOP_MARGIN
                    });
                });
            if liquid {
                detail_edges(ui, scroll.inner_rect);
            }
        },
    );
}

/// Narrow-window view while a settings search is active: keeps the search field
/// reachable above the matching rows.
fn show_narrow_search(app: &mut App, ui: &mut egui::Ui, rect: Rect, filter: &Filter) {
    let palette = app.palette;
    let locale = app.locale;
    let rtl = super::mirror::rtl(ui.ctx());
    let align = if rtl { Align::Max } else { Align::Min };
    let liquid = palette.is_liquid_glass();
    let side = if liquid { 0.0 } else { SIDE_MARGIN };
    let column_width = (rect.width() - 2.0 * side).clamp(0.0, COLUMN_WIDTH);
    let top = detail_top(ui, &palette, rect, column_width);
    let room = super::caption_room(
        ui.ctx(),
        Rect::from_min_size(
            pos2(rect.center().x - column_width / 2.0, rect.top() + top),
            vec2(column_width, 32.0),
        ),
        TITLE_MIN_CONTENT,
    );

    if !liquid {
        ui.painter().rect_filled(rect, 0.0, palette.panel);
    }
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(align)),
        |ui| {
            let scroll = egui::ScrollArea::vertical()
                .id_salt("settings")
                .animated(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let full = ui.available_width();
                    let width = (full - 2.0 * side).clamp(0.0, COLUMN_WIDTH);
                    let column = Rect::from_min_size(
                        ui.cursor().min + vec2((full - width) / 2.0, top),
                        vec2(width, ui.available_height()),
                    );
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(column_id(), column.x_range()));
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(column)
                            .layout(Layout::top_down(align)),
                        |ui| {
                            ui.set_width(width);
                            ui.add_space(room.top);
                            heading(ui, &palette, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_space(if rtl { room.right } else { room.left });
                                    theme::text(
                                        ui,
                                        crate::i18n::gettext(locale, "Settings"),
                                        theme::bold(22.0),
                                        palette.text,
                                    );
                                });
                                ui.add_space(12.0);
                                search(app, ui);
                            });
                            if !liquid {
                                ui.add_space(6.0);
                            }
                            let mut found = false;
                            for section in all_sections(app) {
                                found |= section.show(ui, app, filter);
                            }
                            if !found {
                                ui.add_space(24.0);
                                heading(ui, &palette, |ui| {
                                    theme::paragraph(
                                        ui,
                                        crate::i18n::gettext(
                                            locale,
                                            "No settings match “{query}”.",
                                        )
                                        .replace("{query}", app.settings_search.trim()),
                                        theme::regular(14.0),
                                        palette.secondary,
                                    );
                                });
                            }
                        },
                    );
                    ui.add_space(if liquid {
                        TOP_MARGIN + f32::from(glass::FLOAT_GAP)
                    } else {
                        TOP_MARGIN
                    });
                });
            if liquid {
                detail_edges(ui, scroll.inner_rect);
            }
        },
    );
}

/// Width of Section 1 (the category sidebar) in wide mode.
const SIDEBAR_WIDTH: f32 = 320.0;
const SIDEBAR_MIN: f32 = 260.0;
const SIDEBAR_MAX: f32 = 520.0;
/// Preserve room for the settings cards and their controls during a drag.
const DETAIL_MIN: f32 = 400.0;
/// Window width below which Settings switches to a single-column drill-down.
const NARROW_BREAKPOINT: f32 = 680.0;
/// Height of the pinned Log out footer at the bottom of Section 1.
const LOGOUT_FOOTER_HEIGHT: f32 = 56.0;
/// Widest the settings detail column grows.
const COLUMN_WIDTH: f32 = 640.0;
/// Least space beside the settings detail column.
const SIDE_MARGIN: f32 = 32.0;
/// Space above and below the settings detail column.
const TOP_MARGIN: f32 = 24.0;
/// What the title row needs beside the caption buttons Niwami draws.
const TITLE_MIN_CONTENT: f32 = 200.0;

/// Where the settings column was laid out, for layout tests.
pub fn column_id() -> egui::Id {
    egui::Id::unique("settings-column")
}

/// The search field above the settings. Ctrl+F focuses it.
fn search(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let mut text = app.settings_search.clone();
    let response = widgets::search_field(
        ui,
        app.locale,
        &palette,
        egui::Id::unique(SEARCH_ID),
        &mut text,
        &crate::i18n::gettext(app.locale, "Search settings"),
        ui.available_width(),
    );
    if text != app.settings_search {
        app.actions.push(Action::SearchSettings(text));
    }
    if app.focus_settings_search {
        app.focus_settings_search = false;
        response.request_focus();
        response.scroll_to_me(Some(Align::Min));
    }
}

/// What the Theme row says: the themes' status or the Omarchy line, then,
/// with several accounts linked, that each keeps its own theme.
#[cfg(test)]
fn theme_detail(
    locale: Locale,
    status: Option<fastframe_theme::Status>,
    omarchy: bool,
    accounts: usize,
) -> Text {
    let detail = if let Some(status) = status {
        theme_status(locale, status)
    } else if omarchy {
        translated(locale, "Follow system uses your Omarchy colours.")
    } else {
        Text::default()
    };
    if accounts < 2 {
        return detail;
    }
    // Said after whatever else the row says, never instead of it.
    let note = translated(locale, "Each account keeps its own theme.");
    let join = |first: &str, note: &str| {
        if first.is_empty() {
            note.to_owned()
        } else {
            format!("{first} {note}")
        }
    };
    Text {
        shown: join(&detail.shown, &note.shown).into(),
        source: join(&detail.source, &note.source).into(),
    }
}

/// What the theme setting says under it while the catalogue loads or when
/// something went wrong. Each message is asked for by itself, so every
/// language can say it its own way, and through `translated`, so that the
/// search keeps its English words.
#[cfg(test)]
fn theme_status(locale: Locale, status: fastframe_theme::Status) -> Text {
    use fastframe_theme::{Problem, Status};
    match status {
        Status::Loading => translated(locale, "Loading local themes…"),
        Status::SelectedUnavailable => translated(
            locale,
            "The selected theme is unavailable. Keeping the last usable appearance. See the log for details.",
        ),
        Status::Problem(Problem::Unreadable) => translated(
            locale,
            "The themes folder could not be read. See the log for details.",
        ),
        Status::Problem(Problem::TooManyEntries) => translated(
            locale,
            "The themes folder has more than 512 entries. Keep fewer files there to list the custom palettes.",
        ),
        Status::Problem(Problem::TooManyThemes) => translated(
            locale,
            "Only 128 custom palettes can be listed. Keep fewer JSON files in the themes folder to see the rest.",
        ),
        Status::Problem(Problem::OmarchyUnreadable) => translated(
            locale,
            "The Omarchy palette could not be loaded. Keeping the last usable appearance. See the log for details.",
        ),
        Status::Problem(Problem::LoaderFailed | _) => translated(
            locale,
            "Custom themes could not be loaded. Run niwami reload-themes to try again.",
        ),
    }
}

/// Every section across every category, used for global settings search.
fn all_sections(app: &App) -> Vec<Section> {
    let mut all = Vec::new();
    for category in Category::ALL {
        all.extend(category_sections(app, category));
    }
    all
}

/// The sections belonging to a single category.
fn category_sections(app: &App, category: Category) -> Vec<Section> {
    let locale = app.locale;
    let palette = app.palette;
    let linked = app.is_linked();

    match category {
        Category::Profile => {
            let mut account_section = Section::new(translated(locale, "Account"));
            if linked {
                account_section.block(
                    vec![
                        translated(locale, "Your name"),
                        Text {
                            shown: crate::i18n::pgettext(locale, "profile", "About"),
                            source: "About".into(),
                        },
                        translated(locale, "Change profile picture"),
                        translated(locale, "Unlink this computer"),
                        translated(locale, "Add account"),
                        translated(locale, "Remove this account"),
                        translated(locale, "Log out"),
                    ],
                    |ui, app| account(app, ui),
                );
            }
            vec![account_section]
        }
        Category::General => {
            let mut system = Section::new(translated(locale, "System"));
            // A closed Mac app stays in the Dock, which brings its window back, so
            // on macOS the same setting decides only the menu-bar item.
            if cfg!(target_os = "macos") {
                system.toggle(
                    translated(locale, "Show in the menu bar"),
                    keyed(translated(
                        locale,
                        "Closing the window keeps Niwami in the Dock. Quit with Ctrl+Q.",
                    )),
                    |settings| &mut settings.keep_running_in_background,
                );
            } else {
                system.toggle(
                    translated(locale, "Keep running when the window closes"),
                    keyed(translated(locale, "Quit from the tray or with Ctrl+Q.")),
                    |settings| &mut settings.keep_running_in_background,
                );
                // The macOS menu bar already draws its icon black or white to match.
                system.row(
                    translated(locale, "Tray icon"),
                    translated(locale, "White or black can match your panel or taskbar."),
                    tray_icon_choice,
                );
            }
            if app.start_with_system.is_some() {
                system.row(
                    translated(locale, "Start at login"),
                    translated(locale, "Starts in the tray, without a window."),
                    move |ui, app| {
                        let Some(mut enabled) = app.start_with_system else {
                            return;
                        };
                        let response = widgets::switch(ui, &mut enabled);
                        theme::reveal_focus(&response);
                        let label = crate::i18n::gettext(app.locale, "Start at login");
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::CheckBox,
                                ui.is_enabled(),
                                enabled,
                                label.as_ref(),
                            )
                        });
                        if response.changed() {
                            app.actions.push(Action::SetStartWithSystem(enabled));
                        }
                    },
                );
            }
            // macOS keeps its own traffic lights over Niwami's headers.
            if cfg!(any(windows, target_os = "linux")) {
                system.row(
                    translated(locale, "Custom title bar"),
                    translated(
                        locale,
                        "Draw Niwami's own title bar and window buttons instead of the desktop's.",
                    ),
                    custom_titlebar_switch,
                );
            }

            let mut display = Section::new(translated(locale, "Display & language"));
            display.row(translated(locale, "Language"), "", language_picker);
            display.block(
                vec![
                    translated(locale, "Font"),
                    translated(locale, "Custom font"),
                    translated(locale, "System"),
                    translated(locale, "Custom"),
                ],
                font_picker,
            );
            display.row(
                translated(locale, "Zoom"),
                keyed(translated(
                    locale,
                    "Ctrl+Plus and Ctrl+Minus work anywhere, and Ctrl+0 resets it.",
                )),
                move |ui, app| {
                    if theme::icon_button(
                        ui,
                        Icon::Plus,
                        16.0,
                        palette.secondary,
                        palette.text,
                        &crate::i18n::gettext(app.locale, "Larger"),
                    )
                    .clicked()
                    {
                        app.actions.push(Action::ZoomBy(0.1));
                    }
                    theme::text(
                        ui,
                        format!("{:.0}%", app.settings.zoom * 100.0),
                        theme::medium(13.5),
                        palette.text,
                    );
                    if theme::icon_button(
                        ui,
                        Icon::Minus,
                        16.0,
                        palette.secondary,
                        palette.text,
                        &crate::i18n::gettext(app.locale, "Smaller"),
                    )
                    .clicked()
                    {
                        app.actions.push(Action::ZoomBy(-0.1));
                    }
                },
            );

            let mut network = Section::new(translated(locale, "Network"));
            let environment = app
                .settings
                .proxy
                .is_empty()
                .then(crate::proxy::for_whatsapp)
                .flatten();
            let description = if crate::proxy::downloads_blocked() {
                translated(
                    locale,
                    "This proxy address can't be used for downloads, so they are blocked. Check the user name and password.",
                )
            } else if let Some(proxy) = environment {
                let redacted = proxy.redacted();
                let text = translated(locale, "Using {proxy} from the environment.");
                Text {
                    shown: text.shown.replace("{proxy}", &redacted).into(),
                    source: text.source.replace("{proxy}", &redacted).into(),
                }
            } else {
                translated(
                    locale,
                    "For WhatsApp and media. Empty uses ALL_PROXY or HTTPS_PROXY.",
                )
            };
            network.row(translated(locale, "Proxy"), description, move |ui, app| {
                let id = egui::Id::unique("settings-proxy-draft");
                let mut draft = ui
                    .data(|data| data.get_temp::<String>(id))
                    .unwrap_or_else(|| app.settings.proxy.clone());
                let response = ui.add(
                    widgets::one_line(&mut draft)
                        .bidi_hint_text(ui, "socks5h://127.0.0.1:9050", theme::regular(13.0))
                        .font(theme::regular(13.0))
                        .text_color(palette.text)
                        .desired_width(220.0),
                );
                if response.lost_focus() {
                    app.actions.push(Action::SetProxy(draft.clone()));
                    ui.data_mut(|data| data.remove::<String>(id));
                } else if response.has_focus() {
                    ui.data_mut(|data| data.insert_temp(id, draft));
                }
            });
            network.row(
                translated(locale, "GIPHY API key"),
                if crate::settings::BUILT_IN_GIPHY_KEY.is_some() {
                    translated(
                        locale,
                        "For GIF search. Replaces the key this build includes.",
                    )
                } else {
                    translated(
                        locale,
                        "For GIF search. Get a free key at developers.giphy.com.",
                    )
                },
                move |ui, app| {
                    let response = ui.add(
                        widgets::one_line(&mut app.settings.giphy_key)
                            .font(theme::regular(13.0))
                            .text_color(palette.text)
                            .desired_width(220.0),
                    );
                    if response.changed() {
                        app.actions.push(Action::SettingsChanged);
                    }
                },
            );

            vec![system, display, network]
        }
        Category::Chats => {
            let mut chats = Section::new(translated(locale, "Chats"));
            chats.row(translated(locale, "Theme"), "", theme_picker);
            if palette.is_liquid_glass() {
                chats.block(
                    vec![
                        translated(locale, "Accent colour"),
                        translated(locale, "Match wallpaper"),
                    ],
                    glass_accents,
                );
            }
            chats.row(
                translated(locale, "Wallpaper"),
                Text::default(),
                move |ui, app| {
                    let label = if app.account().settings.wallpaper_image.is_some() {
                        crate::i18n::gettext(app.locale, "Image").into_owned()
                    } else {
                        wallpaper_label(app.locale, app.settings.wallpaper_color_for(palette.dark))
                    };
                    if theme::soft_button(
                        ui,
                        &palette,
                        Some(super::mirror::icon(
                            Icon::ChevronRight,
                            super::mirror::rtl(ui.ctx()),
                        )),
                        &label,
                        false,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::Open(Page::Wallpaper));
                    }
                },
            );
            chats.block(
                vec![
                    translated(locale, "Emoji style"),
                    "Apple Color Emoji".into(),
                    "Google Noto Color Emoji".into(),
                    translated(locale, "Custom"),
                    translated(locale, "System"),
                ],
                emoji_style_picker,
            );
            chats.toggle(
                translated(locale, "Enter sends"),
                keyed(translated(locale, "When off, Ctrl+Enter sends.")),
                |settings| &mut settings.enter_sends,
            );
            chats.block(
                vec![
                    translated(locale, "Media auto-download"),
                    translated(locale, "Download files automatically"),
                    translated(locale, "Auto-download media"),
                    translated(locale, "Photos"),
                    translated(locale, "Audio"),
                    translated(locale, "Videos"),
                    translated(locale, "Documents"),
                ],
                auto_download_block,
            );
            chats.account_toggle(
                translated(locale, "Fetch older history"),
                translated(
                    locale,
                    "Asks your phone in the background for older messages in the open, pinned and ten most recent chats.",
                ),
                |settings| &mut settings.history_prefetch,
            );
            // macOS has no public API to pause other apps' media.
            if crate::media_pause::SUPPORTED {
                chats.toggle(
                    translated(locale, "Pause other media while recording or playing"),
                    translated(locale, "Music and videos in other apps resume afterwards."),
                    |settings| &mut settings.pause_other_media,
                );
            }
            chats.row(
                translated(locale, "Keep chats archived"),
                translated(
                    locale,
                    "When off, a new message brings an archived chat back to the list.",
                ),
                move |ui, app| {
                    let mut keep = app.settings.keep_chats_archived;
                    let response = widgets::switch(ui, &mut keep);
                    theme::reveal_focus(&response);
                    let label = crate::i18n::gettext(app.locale, "Keep chats archived");
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::CheckBox,
                            ui.is_enabled(),
                            keep,
                            label.as_ref(),
                        )
                    });
                    if response.changed() {
                        app.actions.push(Action::SetKeepChatsArchived(keep));
                    }
                },
            );
            chats.row(
                translated(locale, "Locked chats code"),
                translated(
                    locale,
                    "Opens the Locked tab on this computer. It hides chats, it does not encrypt them.",
                ),
                move |ui, app| {
                    let code_id = egui::Id::unique("settings-chat-lock-code");
                    let mut code: String =
                        ui.data_mut(|data| data.get_temp(code_id).unwrap_or_default());
                    let hint = crate::i18n::gettext(app.locale, "Secret code");
                    let response = ui
                        .add(
                            widgets::one_line(&mut code)
                                .font(theme::regular(13.0))
                                .text_color(palette.text)
                                .desired_width(220.0)
                                .bidi_hint_text(ui, &*hint, theme::regular(13.0))
                                .password(true),
                        )
                        .bidi_hint(&hint);
                    if response.changed() {
                        let trimmed = code.trim().to_owned();
                        app.actions.push(Action::SetChatLockCode(Some(trimmed)));
                    }
                    if app.settings.chat_lock_code_hash.is_some()
                        && ui
                            .small_button(crate::i18n::gettext(app.locale, "Clear"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        code.clear();
                        app.actions.push(Action::SetChatLockCode(None));
                    }
                    ui.data_mut(|data| data.insert_temp(code_id, code));
                },
            );
            vec![chats]
        }
        Category::Notifications => {
            let mut notifications = Section::new(translated(locale, "Notifications"));
            notifications.account_toggle(
                translated(locale, "Desktop notifications"),
                translated(
                    locale,
                    "For chats you are not looking at. Muted chats stay quiet.",
                ),
                |settings| &mut settings.notifications,
            );
            if app.account().settings.notifications {
                let (title, description) = sound_text(locale, false);
                notifications.toggle(
                    translated(locale, "Show message content in notifications"),
                    translated(locale, "When off, they say only “New message”."),
                    |settings| &mut settings.notification_content,
                );
                notifications.row(title, description, |ui, app| sound_control(ui, app, false));
                notifications.row(
                    translated(locale, "Limit repeat notifications"),
                    translated(
                        locale,
                        "After one notification, a chat stays quiet for 10 minutes. Opening the chat resets this. In groups, mentions and replies to you still notify.",
                    ),
                    |ui, app| {
                        let palette = app.palette;
                        let locale = app.locale;
                        let selected = app.account().settings.limit_notifications;
                        let shown = selected.label(locale);
                        let response = picker(
                            ui,
                            &palette,
                            egui::ComboBox::from_id_salt("limit_notifications")
                                .selected_text(crate::bidi::atom(&*shown))
                                .width(200.0_f32.min(ui.available_width())),
                            |ui| {
                                for limit in crate::settings::NotificationLimit::ALL {
                                    if theme_option(
                                        ui,
                                        &palette,
                                        limit.label(locale).as_ref(),
                                        limit == selected,
                                    ) {
                                        app.account_mut().settings.limit_notifications = limit;
                                        app.account_mut().mark_settings_dirty();
                                    }
                                }
                            },
                        );
                        let response = response.bidi_selected(&shown);
                        theme::reveal_focus(&response);
                    },
                );
                notifications.toggle(
                    translated(locale, "Play sounds for group messages"),
                    translated(
                        locale,
                        "When off, only mentions and replies to you make a sound.",
                    ),
                    |settings| &mut settings.group_sounds,
                );
                let (title, description) = sound_text(locale, true);
                notifications.row(title, description, |ui, app| sound_control(ui, app, true));
            }
            vec![notifications]
        }
        Category::VideoVoice => {
            let mut devices = Section::new(translated(locale, "Audio and video"));
            devices.row(
                translated(locale, "Microphone"),
                translated(locale, "For voice messages and calls."),
                |ui, app| device_picker(ui, app, DeviceKind::Microphone),
            );
            devices.row(
                translated(locale, "Speaker"),
                translated(
                    locale,
                    "For voice messages, videos, sounds and calls. A sound already playing finishes where it started.",
                ),
                |ui, app| device_picker(ui, app, DeviceKind::Speaker),
            );
            devices.row(
                translated(locale, "Camera"),
                translated(locale, "For video calls."),
                |ui, app| device_picker(ui, app, DeviceKind::Camera),
            );
            vec![devices]
        }
        Category::Privacy => {
            let mut privacy = Section::new(translated(locale, "Privacy"));
            let receipts_note = if app.account_receipts_off {
                translated(locale, "Off for your account, so only groups get them.")
            } else {
                translated(locale, "Let people see when you read their messages.")
            };
            privacy.account_toggle(
                translated(locale, "Send read receipts"),
                receipts_note,
                |settings| &mut settings.send_read_receipts,
            );
            privacy.account_toggle(
                translated(locale, "Show when you are typing"),
                "",
                |settings| &mut settings.send_typing,
            );
            if linked {
                privacy.row(
                    translated(locale, "Status privacy"),
                    translated(locale, "Choose who can see your status updates."),
                    move |ui, app| {
                        if theme::pill_button(
                            ui,
                            &app.palette,
                            &crate::i18n::gettext(locale, "Manage"),
                            false,
                        )
                        .clicked()
                        {
                            app.actions.push(Action::LoadStatusPrivacy);
                            app.actions
                                .push(Action::ShowDialog(Dialog::StatusPrivacy));
                        }
                    },
                );
            }
            app_lock_rows(app, &mut privacy);
            if linked {
                privacy.row(
                    translated(locale, "Blocked contacts"),
                    "",
                    move |ui, app| {
                        if theme::pill_button(
                            ui,
                            &app.palette,
                            &crate::i18n::gettext(locale, "Manage"),
                            false,
                        )
                        .clicked()
                        {
                            app.actions
                                .push(Action::ShowDialog(Dialog::BlockedContacts));
                        }
                    },
                );
            }
            // The account values live on the phone: they are shown once fetched and
            // edited only while connected with a fresh snapshot.
            let editable = app.is_connected() && app.account_privacy.editable();
            let note = if !linked {
                None
            } else if app.account_privacy.fetch_failed {
                Some(crate::i18n::gettext(
                    locale,
                    "Could not load your account privacy. Trying again when Niwami reconnects.",
                ))
            } else if !app.is_connected() {
                Some(crate::i18n::gettext(
                    locale,
                    "Connect to WhatsApp to change your account privacy.",
                ))
            } else if !app.account_privacy.loaded {
                Some(crate::i18n::gettext(
                    locale,
                    "Loading your account privacy…",
                ))
            } else {
                None
            };
            if let Some(note) = note {
                privacy.block(Vec::new(), move |ui, _app| {
                    widgets::rich_text(ui, &note, theme::regular(12.5), palette.secondary);
                    ui.add_space(10.0);
                });
            }
            for kind in PrivacyKind::ALL {
                let Some(current) = app.account_privacy.get(kind) else {
                    continue;
                };
                let title = Text {
                    shown: kind.label(locale),
                    source: kind.label(Locale::English),
                };
                let mut description = Text {
                    shown: kind.hint(locale),
                    source: kind.hint(Locale::English),
                };
                // The people an Except list leaves out are chosen on the phone.
                if current == PrivacyChoice::Except {
                    let note = translated(locale, "Change who is excluded on your phone.");
                    let join = |hint: &str, note: &str| {
                        if hint.is_empty() {
                            note.to_owned()
                        } else {
                            format!("{hint} {note}")
                        }
                    };
                    description = Text {
                        shown: join(&description.shown, &note.shown).into(),
                        source: join(&description.source, &note.source).into(),
                    };
                }
                privacy.row(title, description, move |ui, app| {
                    ui.add_enabled_ui(editable, |ui| privacy_control(ui, app, kind));
                });
            }
            vec![privacy]
        }
        Category::Storage => {
            let mut files = Section::new(translated(locale, "Files"));
            let state = app.account().dirs.state.clone();
            let open_folder = crate::i18n::gettext(locale, "Open folder");
            files.row(
                translated(locale, "Message archive"),
                app.account().dirs.archive_db().display().to_string(),
                {
                    let open_folder = open_folder.clone();
                    move |ui, app| {
                        if theme::soft_button(
                            ui,
                            &palette,
                            Some(Icon::ExternalLink),
                            &open_folder,
                            false,
                        )
                        .clicked()
                        {
                            app.actions.push(Action::OpenFolder(state));
                        }
                    }
                },
            );
            let custom = app.settings.download_folder.clone();
            let media = custom
                .clone()
                .unwrap_or_else(|| app.account().dirs.media_cache_dir());
            files.row(
                translated(locale, "Downloads"),
                media.display().to_string(),
                move |ui, app| {
                    if theme::soft_button(
                        ui,
                        &palette,
                        Some(Icon::ExternalLink),
                        &open_folder,
                        false,
                    )
                    .clicked()
                    {
                        let _ = std::fs::create_dir_all(&media);
                        app.actions.push(Action::OpenFolder(media.clone()));
                    }
                    if theme::soft_button(
                        ui,
                        &palette,
                        None,
                        &crate::i18n::gettext(app.locale, "Change…"),
                        false,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::PickDownloadFolder);
                    }
                    if custom.is_some()
                        && theme::soft_button(
                            ui,
                            &palette,
                            None,
                            &crate::i18n::gettext(app.locale, "Use default"),
                            false,
                        )
                        .clicked()
                    {
                        app.actions.push(Action::SetDownloadFolder(None));
                    }
                },
            );
            files.block(
                vec![
                    translated(locale, "Storage used"),
                    translated(locale, "Media cache"),
                    translated(locale, "Images"),
                    translated(locale, "Videos and GIFs"),
                    translated(locale, "Stickers"),
                    translated(locale, "Other"),
                    translated(locale, "Clear…"),
                ],
                storage_usage,
            );
            let log = app.dirs.log_file();
            files.row(
                translated(locale, "Log"),
                log.display().to_string(),
                move |ui, app| {
                    if theme::soft_button(
                        ui,
                        &palette,
                        Some(Icon::FileText),
                        &crate::i18n::gettext(app.locale, "Open"),
                        false,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::OpenLog(log));
                    }
                },
            );
            vec![files]
        }
        Category::Shortcuts => {
            let mut shortcuts_section = Section::new(translated(locale, "Keyboard shortcuts"));
            shortcuts_section.block(
                vec![
                    translated(locale, "Keyboard shortcuts"),
                    translated(locale, "Shortcut hints"),
                ],
                |ui, app| {
                    super::dialogs::shortcuts_body(app, ui, None);
                    ui.add_space(8.0);
                },
            );
            vec![shortcuts_section]
        }
        Category::Help => {
            let mut about_section = Section::new(translated(locale, "About"));
            about_section.block(
                vec![
                    "Niwami".into(),
                    translated(locale, "Source code"),
                    translated(locale, "Unofficial"),
                ],
                |ui, app| about(app, ui),
            );
            vec![about_section]
        }
    }
}

/// Per-media-type automatic download checkboxes inside Settings > Chats.
fn auto_download_block(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let locale = app.locale;
    theme::text(
        ui,
        crate::i18n::gettext(locale, "Media auto-download"),
        theme::medium(14.0),
        palette.text,
    );
    ui.add_space(2.0);
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            locale,
            "Files up to 64 MiB download as they come into view.",
        ),
        theme::regular(12.5),
        palette.secondary,
    );
    ui.add_space(8.0);

    let s = &app.account().settings;
    let mut photos = s.auto_download && s.auto_download_photos;
    let mut audio = s.auto_download && s.auto_download_audio;
    let mut videos = s.auto_download && s.auto_download_videos;
    let mut documents = s.auto_download && s.auto_download_documents;
    let mut changed = false;

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(20.0, 8.0);
        for (value, label) in [
            (&mut photos, crate::i18n::gettext(locale, "Photos")),
            (&mut audio, crate::i18n::gettext(locale, "Audio")),
            (&mut videos, crate::i18n::gettext(locale, "Videos")),
            (&mut documents, crate::i18n::gettext(locale, "Documents")),
        ] {
            if super::mirror::in_place(ui, |ui| ui.checkbox(value, crate::bidi::atom(&*label)))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .bidi_name(&label)
                .changed()
            {
                changed = true;
            }
        }
    });

    if changed {
        let s = &mut app.account_mut().settings;
        s.auto_download_photos = photos;
        s.auto_download_audio = audio;
        s.auto_download_videos = videos;
        s.auto_download_documents = documents;
        s.auto_download = photos || audio || videos || documents;
        app.account_mut().mark_settings_dirty();
    }
    ui.add_space(12.0);
}

/// The app lock: a password, how long Niwami may go unused, and the form
/// that sets, changes, or removes the password.
fn app_lock_rows(app: &App, privacy: &mut Section) {
    use crate::app_lock::FormMode;
    let locale = app.locale;
    let palette = app.palette;
    let enabled = app.settings.app_lock_hash.is_some();
    privacy.row(
        translated(locale, "App lock"),
        translated(
            locale,
            "Asks for a password at start and after a while unused. It keeps people using this computer out of your chats and encrypts nothing more. A forgotten password means unlinking.",
        ),
        move |ui, app| {
            use crate::i18n::gettext;
            // The row lays its controls out from the right.
            let modes = if enabled {
                vec![
                    (FormMode::TurnOff, gettext(app.locale, "Turn off…")),
                    (FormMode::Change, gettext(app.locale, "Change password…")),
                ]
            } else {
                vec![(FormMode::Set, gettext(app.locale, "Set password…"))]
            };
            for (mode, label) in modes {
                if theme::soft_button(ui, &palette, None, &label, false).clicked() {
                    app.actions.push(Action::AppLockForm(Some(mode)));
                }
            }
        },
    );
    if app.app_lock.form.is_some() {
        // Found by the same words as its row, so a search keeps them together.
        privacy.block(
            vec![
                translated(locale, "App lock"),
                translated(locale, "Lock after"),
            ],
            app_lock_form,
        );
    }
    if enabled {
        privacy.row(
            translated(locale, "Lock after"),
            keyed(translated(
                locale,
                "Time without using Niwami, also counted while it is in the tray. Ctrl+Shift+L locks it at once.",
            )),
            move |ui, app| {
                let selected = app.settings.app_lock_after;
                let shown = selected.label(app.locale);
                let response = picker(
                    ui,
                    &palette,
                    egui::ComboBox::from_id_salt("app_lock_after")
                        .selected_text(crate::bidi::atom(&*shown))
                        .width(200.0_f32.min(ui.available_width())),
                    |ui| {
                        for after in crate::settings::AutoLock::ALL {
                            if theme_option(
                                ui,
                                &palette,
                                after.label(app.locale).as_ref(),
                                after == selected,
                            ) {
                                app.actions.push(Action::SetAutoLock(after));
                            }
                        }
                    },
                );
                let response = response.bidi_selected(&shown);
                theme::reveal_focus(&response);
            },
        );
    }
}

/// The password form under the app lock row. Its fields belong to the view;
/// the passwords leave them only for the checking thread.
fn app_lock_form(ui: &mut egui::Ui, app: &mut App) {
    use crate::app_lock::{FormError, FormMode, MIN_PASSWORD_CHARS};
    use crate::i18n::gettext;
    let palette = app.palette;
    let locale = app.locale;
    let Some(form) = app.app_lock.form.as_mut() else {
        return;
    };
    let mode = form.mode;
    let busy = form.busy;
    let mut submit = false;
    ui.add_space(4.0);
    theme::text(
        ui,
        match mode {
            FormMode::Set => gettext(locale, "Set an app lock password"),
            FormMode::Change => gettext(locale, "Change the app lock password"),
            FormMode::TurnOff => gettext(locale, "Turn off the app lock"),
        },
        theme::semibold(14.0),
        palette.text,
    );
    let count = MIN_PASSWORD_CHARS.to_string();
    let mut fields: Vec<(&mut String, String, &'static str)> = Vec::new();
    if mode != FormMode::Set {
        fields.push((
            &mut form.current,
            gettext(locale, "Current password").into_owned(),
            "app-lock-current",
        ));
    }
    if mode != FormMode::TurnOff {
        fields.push((
            &mut form.new,
            gettext(locale, "New password, at least {count} characters").replace("{count}", &count),
            "app-lock-new",
        ));
        fields.push((
            &mut form.confirm,
            gettext(locale, "Type the new password again").into_owned(),
            "app-lock-confirm",
        ));
    }
    let focus_first = ui.memory(|memory| memory.focused().is_none());
    for (index, (text, hint, id)) in fields.into_iter().enumerate() {
        let id = egui::Id::unique(id);
        // TextEdit surrenders focus on Enter; take the key before drawing it.
        submit |= ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let response = ui
            .add_enabled(
                !busy,
                widgets::one_line(text)
                    .id(id)
                    .password(true)
                    .bidi_hint_text(ui, &*hint, theme::regular(13.0))
                    .font(theme::regular(13.0))
                    .desired_width(320.0_f32.min(ui.available_width())),
            )
            .bidi_hint(&hint);
        if index == 0 && focus_first && !busy {
            response.request_focus();
        }
    }
    let error = form.error.map(|error| match error {
        FormError::TooShort => gettext(locale, "The password needs at least {count} characters.")
            .replace("{count}", &count),
        FormError::Mismatch => gettext(locale, "The two new passwords are different.").into_owned(),
        FormError::WrongCurrent => gettext(locale, "Wrong password. Try again.").into_owned(),
    });
    if let Some(error) = error {
        widgets::rich_text(ui, &error, theme::regular(12.5), palette.danger);
    }
    ui.horizontal(|ui| {
        let confirm = match mode {
            FormMode::Set => gettext(locale, "Turn on"),
            FormMode::Change => gettext(locale, "Change password"),
            FormMode::TurnOff => gettext(locale, "Turn off"),
        };
        submit |= ui
            .add_enabled_ui(!busy, |ui| theme::pill_button(ui, &palette, &confirm, true))
            .inner
            .clicked();
        if busy {
            theme::spinner(ui, 16.0, palette.accent);
        } else if theme::pill_button(ui, &palette, &gettext(locale, "Cancel"), false).clicked() {
            app.actions.push(Action::AppLockForm(None));
        }
    });
    ui.add_space(10.0);
    if submit && !busy {
        app.actions.push(Action::SubmitAppLockForm);
    }
}

/// A translated description that names keys, with Cmd and Option on macOS.
/// The search still finds it by its English source.
fn keyed(text: Text) -> Text {
    Text {
        shown: super::keys::label(&text.shown).into(),
        source: text.source,
    }
}

/// Keep swatches independent from Wallpaper so changing the accent never
/// replaces a picture. The picker also accepts a custom sRGB colour.
fn glass_accents(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let selected = app.settings.glass_accent;
    theme::text(
        ui,
        crate::i18n::gettext(app.locale, "Accent colour"),
        theme::medium(14.0),
        palette.text,
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        for rgb in theme::GLASS_ACCENTS {
            let [r, g, b] = rgb;
            let color = egui::Color32::from_rgb(r, g, b);
            let label = format!("#{r:02X}{g:02X}{b:02X}");
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
            let picked = selected == Some(rgb);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), picked, &label)
            });
            theme::reveal_focus(&response);
            theme::focus_outline(ui, response.id, rect, 15.0);
            ui.painter().circle_filled(
                rect.center(),
                if response.hovered() { 14.0 } else { 12.5 },
                color,
            );
            if picked {
                theme::paint_icon(ui, Icon::Check, rect, 16.0, palette.on_accent);
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(label)
                .clicked()
            {
                app.actions.push(Action::SetGlassAccent(Some(rgb)));
            }
        }
        let [r, g, b, _] = palette.accent.to_array();
        let mut rgb = selected.unwrap_or([r, g, b]);
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            app.actions.push(Action::SetGlassAccent(Some(rgb)));
        }
        let mut automatic = selected.is_none();
        if ui
            .checkbox(
                &mut automatic,
                crate::i18n::gettext(app.locale, "Match wallpaper").as_ref(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .changed()
        {
            app.actions
                .push(Action::SetGlassAccent((!automatic).then_some([r, g, b])));
        }
    });
    ui.add_space(12.0);
}

/// Retain the native combo box's keyboard, focus and bidi behaviour. Its
/// popup uses the same translucent fill as the animated menus.
fn picker<R>(
    ui: &mut egui::Ui,
    palette: &Palette,
    combo: egui::ComboBox<'_>,
    items: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::Response {
    if !palette.is_liquid_glass() {
        return super::mirror::combo(ui, combo, items);
    }
    let original = ui.style().clone();
    let menu = widgets::menu_frame(palette);
    let saved = original.clone();
    let accent = palette.accent;
    let combo = combo.popup_style(egui::style::StyleModifier::new(move |style| {
        style.spacing.menu_margin = menu.inner_margin;
        style.visuals.widgets = saved.visuals.widgets.clone();
        style.visuals.window_fill = menu.fill;
        style.visuals.window_stroke = menu.stroke;
        style.visuals.menu_corner_radius = menu.corner_radius;
        style.visuals.popup_shadow = menu.shadow;
        style.visuals.window_shadow = menu.shadow;
        style.visuals.selection.bg_fill = accent.gamma_multiply(0.22);
        style.visuals.selection.stroke = Stroke::new(1.0, accent.gamma_multiply(0.45));
        style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        style.visuals.widgets.inactive.corner_radius = CornerRadius::same(10);
        style.visuals.widgets.hovered.weak_bg_fill = accent.gamma_multiply(0.14);
        style.visuals.widgets.hovered.bg_fill = accent.gamma_multiply(0.14);
        style.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        style.visuals.widgets.hovered.corner_radius = CornerRadius::same(10);
        style.visuals.widgets.active.weak_bg_fill = accent.gamma_multiply(0.24);
        style.visuals.widgets.active.bg_fill = accent.gamma_multiply(0.24);
        style.visuals.widgets.active.bg_stroke = Stroke::NONE;
        style.visuals.widgets.active.corner_radius = CornerRadius::same(10);
    }));
    ui.spacing_mut().interact_size.y = 32.0;
    let controls = &mut ui.visuals_mut().widgets;
    for (state, fill, edge) in [
        (
            &mut controls.inactive,
            egui::Color32::from_white_alpha(22),
            egui::Color32::from_white_alpha(52),
        ),
        (
            &mut controls.hovered,
            palette.accent.gamma_multiply(0.14),
            palette.accent.gamma_multiply(0.45),
        ),
        (
            &mut controls.active,
            palette.accent.gamma_multiply(0.24),
            palette.accent.gamma_multiply(0.60),
        ),
        (
            &mut controls.open,
            palette.accent.gamma_multiply(0.16),
            palette.accent,
        ),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.corner_radius = CornerRadius::same(16);
        state.bg_stroke = Stroke::new(1.0, edge);
    }
    let response = super::mirror::combo(ui, combo, |ui| {
        super::menu_fx::note(ui);
        items(ui)
    });
    ui.set_style(original);
    response
}

fn theme_picker(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let selected = app.settings.theme.said(app.locale);
    let response = picker(
        ui,
        &palette,
        egui::ComboBox::from_id_salt("appearance_theme")
            .selected_text(crate::bidi::atom(&*selected))
            .width(200.0_f32.min(ui.available_width())),
        |ui| {
            for &choice in ThemeChoice::ALL {
                if theme_option(
                    ui,
                    &app.palette,
                    &choice.said(app.locale),
                    app.settings.theme == choice,
                ) {
                    app.actions.push(Action::SetTheme(choice));
                }
            }
        },
    );
    let response = response.bidi_selected(&selected);
    theme::reveal_focus(&response);
}

fn emoji_style_picker(ui: &mut egui::Ui, app: &mut App) {
    use crate::settings::EmojiStyle;
    let selected = app.settings.emoji_style;
    let palette = app.palette;
    let locale = app.locale;
    let label = |choice: EmojiStyle| match choice {
        EmojiStyle::System => crate::i18n::gettext(locale, "System"),
        EmojiStyle::Custom => crate::i18n::gettext(locale, "Custom"),
        _ => Cow::Borrowed(choice.label()),
    };
    let busy = app.emoji_fonts.busy();
    let ready = app.emoji_fonts.ready(selected);
    let detail = if busy {
        crate::i18n::gettext(locale, "Importing emoji font…")
    } else if !ready {
        crate::i18n::gettext(
            locale,
            "Font unavailable. Using System until you import it again.",
        )
    } else if app.emoji_fonts.needs_restart(selected) {
        crate::i18n::gettext(locale, "Quit and reopen Niwami to apply the emoji style.")
    } else if selected == EmojiStyle::Google {
        Cow::Borrowed("Noto Color Emoji")
    } else if selected == EmojiStyle::Apple {
        Cow::Borrowed("Apple Color Emoji")
    } else {
        crate::i18n::gettext(locale, "Only changes how emoji look on this device.")
    };
    ui.add_enabled_ui(!busy, |ui| {
        widgets::setting_row(
            ui,
            &palette,
            &crate::i18n::gettext(locale, "Emoji style"),
            &detail,
            |ui| {
                let shown = label(selected);
                let response = picker(
                    ui,
                    &palette,
                    egui::ComboBox::from_id_salt("emoji_style")
                        .selected_text(crate::bidi::atom(shown.as_ref()))
                        .width(200.0_f32.min(ui.available_width())),
                    |ui| {
                        for choice in EmojiStyle::ALL {
                            if theme_option(ui, &palette, &label(choice), selected == choice)
                                && (choice != selected || !ready)
                            {
                                app.actions.push(Action::SetEmojiStyle(choice));
                            }
                        }
                    },
                );
                theme::reveal_focus(&response.bidi_selected(&shown));
            },
        );
        if selected.needs_file() {
            let button = if ready {
                crate::i18n::gettext(locale, "Replace font…")
            } else {
                crate::i18n::gettext(locale, "Import font…")
            };
            widgets::setting_row(
                ui,
                &palette,
                &crate::i18n::gettext(locale, "Emoji font"),
                &crate::i18n::gettext(
                    locale,
                    "Niwami keeps a local copy of the TTF, TTC or OTF file.",
                ),
                |ui| {
                    if theme::soft_button(ui, &palette, None, &button, false).clicked() {
                        app.actions.push(Action::ReplaceEmojiFont);
                    }
                },
            );
        }
    });
}

/// The interface font menu with bundled presets and custom file import.
fn font_picker(ui: &mut egui::Ui, app: &mut App) {
    use crate::settings::FontChoice;
    let palette = app.palette;
    let locale = app.locale;
    let selected = app.settings.font;
    let label = |choice: FontChoice| match choice {
        FontChoice::System => crate::i18n::gettext(locale, "System").into_owned(),
        FontChoice::Custom => crate::i18n::gettext(locale, "Custom").into_owned(),
        _ => choice.label().to_owned(),
    };
    let busy = app.custom_fonts.busy();
    let ready = app.custom_fonts.ready();
    let detail = if busy {
        crate::i18n::gettext(locale, "Importing font…")
    } else if selected == FontChoice::Custom {
        if let Some(name) = app.custom_fonts.name() {
            Cow::Owned(name.to_owned())
        } else if !ready {
            crate::i18n::gettext(locale, "Font unavailable. Using System until you import one.")
        } else {
            crate::i18n::gettext(locale, "Using your imported font file.")
        }
    } else {
        crate::i18n::gettext(
            locale,
            "Choose a built-in typeface or import your own TTF/OTF file.",
        )
    };
    ui.add_enabled_ui(!busy, |ui| {
        widgets::setting_row(
            ui,
            &palette,
            &crate::i18n::gettext(locale, "Font"),
            &detail,
            |ui| {
                let shown = label(selected);
                let response = picker(
                    ui,
                    &palette,
                    egui::ComboBox::from_id_salt("interface_font")
                        .selected_text(crate::bidi::atom(shown.as_str()))
                        .width(200.0_f32.min(ui.available_width())),
                    |ui| {
                        for choice in FontChoice::ALL {
                            if theme_option(ui, &palette, &label(choice), selected == choice)
                                && (choice != selected || (choice.needs_file() && !ready))
                            {
                                app.actions.push(Action::SetFont(choice));
                            }
                        }
                    },
                );
                theme::reveal_focus(&response.bidi_selected(&shown));
            },
        );
        if selected == FontChoice::Custom {
            let button = if ready {
                crate::i18n::gettext(locale, "Replace font…")
            } else {
                crate::i18n::gettext(locale, "Import font…")
            };
            widgets::setting_row(
                ui,
                &palette,
                &crate::i18n::gettext(locale, "Custom font"),
                &crate::i18n::gettext(
                    locale,
                    "Niwami keeps a local copy of the TTF, OTF, TTC or OTC file.",
                ),
                |ui| {
                    if theme::soft_button(ui, &palette, None, &button, false).clicked() {
                        app.actions.push(Action::ReplaceInterfaceFont);
                    }
                },
            );
        }
    });
}

fn language_picker(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let selected = app.settings.interface_language;
    let label = match selected {
        Some(locale) => locale.label().to_owned(),
        None => crate::i18n::gettext(app.locale, "Auto").into_owned(),
    };
    let response = picker(
        ui,
        &palette,
        egui::ComboBox::from_id_salt("interface_language")
            .selected_text(crate::bidi::atom(label.as_str()))
            .width(200.0_f32.min(ui.available_width())),
        |ui| {
            if theme_option(
                ui,
                &palette,
                crate::i18n::gettext(app.locale, "Auto").as_ref(),
                selected.is_none(),
            ) {
                app.actions.push(Action::SetInterfaceLanguage(None));
            }
            for locale in Locale::ALL {
                if theme_option(ui, &palette, locale.label(), selected == Some(locale)) {
                    app.actions.push(Action::SetInterfaceLanguage(Some(locale)));
                }
            }
        },
    );
    let response = response.bidi_selected(&label);
    theme::reveal_focus(&response);
}

/// Wallpaper colour picker and live preview.
pub fn wallpaper_show(app: &mut App, ui: &mut egui::Ui) {
    super::banner(app, ui);
    let palette = app.palette;
    let body_height = ui.available_height().max(0.0);
    // Mirrored, the colours are on the right and the preview on the left.
    let rtl = app.locale.rtl();
    let start = if rtl { Align::Max } else { Align::Min };
    ui.with_layout(
        super::mirror::start_to_end(rtl, Align::Min).with_main_align(start),
        |ui| {
            const HEADER_HEIGHT: f32 = 52.0;
            const MIN_PREVIEW_WIDTH: f32 = 180.0;
            let total_width = ui.available_width();
            let left_width = (total_width * 0.42)
                .clamp(220.0, 520.0)
                .min((total_width - MIN_PREVIEW_WIDTH).max(0.0));
            let palette_width = (left_width - 40.0).max(0.0);
            let preview_width = (total_width - left_width).max(0.0);
            ui.allocate_ui_with_layout(
                vec2(left_width, body_height),
                Layout::top_down(Align::Min).with_main_align(Align::Min),
                |ui| {
                    let section = ui.max_rect();
                    let header = Rect::from_min_size(
                        section.left_top(),
                        vec2(left_width, HEADER_HEIGHT),
                    );
                    ui.painter().rect_filled(header, 0.0, palette.panel);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(header)
                            .layout(
                                super::mirror::start_to_end(rtl, Align::Center)
                                    .with_main_align(start),
                            ),
                        |ui| {
                            ui.add_space(24.0);
                            if theme::icon_button(
                                ui,
                                super::mirror::icon(Icon::ArrowLeft, super::mirror::rtl(ui.ctx())),
                                20.0,
                                palette.secondary,
                                palette.text,
                                crate::i18n::gettext(app.locale, "Back to settings").as_ref(),
                            )
                            .clicked()
                            {
                                app.actions.push(Action::Open(Page::Settings));
                            }
                            theme::text(
                                ui,
                                crate::i18n::gettext(app.locale, "Set chat wallpaper"),
                                theme::bold(18.0),
                                palette.text,
                            );
                        },
                    );

                    let palette_rect = Rect::from_min_size(
                        pos2(section.left() + 20.0, header.bottom() + 20.0),
                        vec2(palette_width, (body_height - HEADER_HEIGHT - 20.0).max(0.0)),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(palette_rect)
                            .layout(Layout::top_down(Align::Min).with_main_align(Align::Min)),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("wallpaper-palette")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.allocate_ui_with_layout(
                                        vec2(palette_width, 28.0),
                                        Layout::top_down(Align::Center),
                                        |ui| {
                                            let mut doodles = app.settings.show_wallpaper;
                                            if palette.is_liquid_glass() && app.settings.dark_wallpaper_color == WallpaperColor::Theme {
                                                theme::text(ui, "Liquid Glass", theme::medium(14.0), palette.secondary);
                                                return;
                                            }
                                            let add_doodles = crate::i18n::gettext(app.locale, "Add doodles");
                                            let checkbox = super::mirror::in_place(ui, |ui| ui.checkbox(&mut doodles, crate::bidi::atom(&*add_doodles)))
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .bidi_name(&add_doodles);
                                            checkbox.bidi_hover_text(crate::i18n::gettext(
                                                app.locale,
                                                "Show the default doodles over the selected colour.",
                                            ));
                                            if doodles != app.settings.show_wallpaper {
                                                app.actions.push(Action::SetWallpaperDoodles(doodles));
                                            }
                                        },
                                    );
                                    ui.add_space(12.0);
                                    image_buttons(app, ui, palette_width);
                                    ui.add_space(14.0);
                                    wallpaper_dim_slider(app, ui, palette_width);
                                    ui.add_space(18.0);
                                    let button_width = 80.0;
                                    let item_spacing = ui.spacing().item_spacing.x;
                                    let columns = ((palette_width + item_spacing)
                                        / (button_width + item_spacing))
                                        .floor()
                                        .max(1.0)
                                        as usize;
                                    let grid_width = button_width * columns as f32
                                        + item_spacing * columns.saturating_sub(1) as f32;
                                    ui.horizontal(|ui| {
                                        ui.add_space((palette_width - grid_width).max(0.0) / 2.0);
                                        ui.horizontal_wrapped(|ui| {
                                            let selected =
                                                app.settings.wallpaper_color_for(palette.dark);
                                            for color in WallpaperColor::choices(palette.dark) {
                                                if wallpaper_color_button(
                                                    ui,
                                                    &palette,
                                                    app.locale,
                                                    *color,
                                                    selected,
                                                ) {
                                                    app.actions.push(Action::SetWallpaperColor(*color));
                                                }
                                            }
                                        });
                                    });
                                });
                        },
                    );
                },
            );
            // Between the two: where the preview starts, after the colours.
            let divider_x = if rtl {
                ui.cursor().right()
            } else {
                ui.cursor().left()
            };
            let divider_top = ui.cursor().top();
            ui.allocate_ui_with_layout(
                vec2(preview_width, body_height),
                Layout::top_down(Align::Min).with_main_align(Align::Min),
                |ui| {
                    let section = ui.max_rect();
                    let header = Rect::from_min_size(
                        section.left_top(),
                        vec2(preview_width, HEADER_HEIGHT),
                    );
                    ui.painter().rect_filled(header, 0.0, palette.panel);
                    ui.painter().bidi_text(
                        header.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::gettext(app.locale, "Wallpaper preview").as_ref(),
                        theme::bold(18.0),
                        palette.text,
                    );
                    let preview = Rect::from_min_size(
                        header.left_bottom(),
                        vec2(preview_width, (body_height - HEADER_HEIGHT).max(0.0)),
                    );
                    // The same look the chat draws, image and theme colour included.
                    wallpaper::paint_rect(ui, preview, &app.wallpaper());
                },
            );
            ui.painter().line_segment(
                [
                    pos2(divider_x, divider_top),
                    pos2(divider_x, divider_top + body_height),
                ],
                Stroke::new(1.0, palette.outline),
            );
        },
    );
}

/// "Choose image…", and "Remove image" while one is set, centred over the
/// colours. An image replaces the colour and doodles in the chat.
fn image_buttons(app: &mut App, ui: &mut egui::Ui, width: f32) {
    let palette = app.palette;
    let choose = crate::i18n::gettext(app.locale, "Choose image…");
    let remove = crate::i18n::gettext(app.locale, "Remove image");
    let has_image = app.account().settings.wallpaper_image.is_some();
    let spacing = ui.spacing().item_spacing.x;
    let mut row_width = theme::soft_button_width(ui, &choose, true);
    if has_image {
        row_width += spacing + theme::soft_button_width(ui, &remove, true);
    }
    ui.allocate_ui_with_layout(
        vec2(width, 32.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add_space(((width - row_width) / 2.0).max(0.0));
            if theme::soft_button(ui, &palette, Some(Icon::Image), &choose, false).clicked() {
                app.actions.push(Action::PickWallpaperImage);
            }
            if has_image
                && theme::soft_button(ui, &palette, Some(Icon::Trash), &remove, false).clicked()
            {
                app.actions.push(Action::RemoveWallpaperImage);
            }
        },
    );
}

/// Persistent wallpaper dimming slider (`0%`–`80%`) shared across empty screen
/// and active chats.
fn wallpaper_dim_slider(app: &mut App, ui: &mut egui::Ui, width: f32) {
    let palette = app.palette;
    let control_width = width.min(260.0).max(120.0);
    let current = (app.settings.wallpaper_dim.clamp(0.0, 0.8) * 100.0).round() as u8;
    let mut percent = current;
    ui.allocate_ui_with_layout(
        vec2(width, 44.0),
        Layout::top_down(Align::Center),
        |ui| {
            ui.allocate_ui_with_layout(
                vec2(control_width, 44.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            crate::i18n::gettext(app.locale, "Wallpaper dimming"),
                            theme::medium(13.0),
                            palette.secondary,
                        );
                        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
                            theme::text(
                                ui,
                                format!("{percent}%"),
                                theme::regular(12.5),
                                palette.dim,
                            );
                        });
                    });
                    ui.spacing_mut().slider_width = control_width;
                    ui.add(egui::Slider::new(&mut percent, 0..=80).show_value(false))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                },
            );
        },
    );
    if percent != current {
        app.actions
            .push(Action::SetWallpaperDim(f32::from(percent) / 100.0));
    }
}

/// A wallpaper colour's name in the interface language.
fn wallpaper_label(locale: Locale, color: WallpaperColor) -> String {
    match color {
        WallpaperColor::Theme => {
            crate::i18n::pgettext(locale, "wallpaper colour", "Theme").into_owned()
        }
        color => color.label().to_owned(),
    }
}

fn wallpaper_color_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: Locale,
    color: WallpaperColor,
    selected: WallpaperColor,
) -> bool {
    let fill = color.color32(palette);
    let label = wallpaper_label(locale, color);
    // Theme follows the palette, so its swatch names itself.
    let text = if color == WallpaperColor::Theme {
        egui::RichText::new(label.as_str())
            .font(theme::medium(13.0))
            .color(palette.text)
    } else {
        egui::RichText::new(" ")
    };
    let button = egui::Button::new(crate::bidi::atom(text))
        .min_size(Vec2::splat(80.0))
        .fill(fill)
        .stroke(if color == selected && palette.is_liquid_glass() {
            Stroke::new(2.0, palette.accent)
        } else if color == selected {
            Stroke::new(4.0, fill.gamma_multiply(0.5))
        } else if color == WallpaperColor::Theme {
            // Otherwise the swatch vanishes into a panel of the same colour.
            Stroke::new(1.0, palette.outline)
        } else {
            Stroke::NONE
        })
        .corner_radius(CornerRadius::ZERO);
    let response = ui
        .add(button)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .bidi_hover_text(label.as_str());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            ui.is_enabled(),
            color == selected,
            label.as_str(),
        )
    });
    response.clicked()
}

/// The space this account's media cache takes, split by kind, with the
/// button that empties it.
fn storage_usage(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let locale = app.locale;
    let stats = app.storage_stats.unwrap_or_default();
    let measured = app.storage_stats.is_some();
    let total = stats.bytes_total();
    ui.horizontal(|ui| {
        theme::text(
            ui,
            crate::i18n::gettext(locale, "Storage used"),
            theme::medium(14.0),
            palette.text,
        );
        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
            let clearing = app.storage_clearing;
            let label = crate::i18n::gettext(locale, "Clear…");
            let clear = ui
                .add_enabled_ui(measured && total > 0 && !clearing, |ui| {
                    theme::soft_button(ui, &palette, Some(Icon::Trash), &label, false)
                })
                .inner;
            if clear.clicked() {
                let id = app.account().id.clone();
                app.actions
                    .push(Action::ShowDialog(Dialog::ConfirmClearMediaCache(id)));
            }
            // A reading that never arrived shows no size rather than zero.
            if measured {
                theme::text(
                    ui,
                    crate::util::bytes(total),
                    theme::semibold(14.0),
                    palette.text,
                );
            }
        });
    });
    ui.add_space(2.0);
    // Each number has a cache of its own: say whose this is.
    let account = app.account().display_label(locale);
    let hint = widgets::line(
        ui,
        &crate::i18n::gettext(
            locale,
            "Photos, videos, stickers and files {account} downloaded to this computer. Clearing them keeps your messages; attachments download again when you open them.",
        )
        .replace("{account}", &account),
        theme::regular(12.5),
        palette.secondary,
        ui.available_width(),
        usize::MAX,
    );
    let (rect, _) = ui.allocate_exact_size(hint.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        hint.paint(ui, rect.min, palette.secondary);
    }
    if !measured {
        return;
    }
    ui.add_space(10.0);
    // Other only shows when there is something in it.
    for (label, count, bytes, always) in [
        (
            crate::i18n::gettext(locale, "Images"),
            stats.images,
            stats.image_bytes,
            true,
        ),
        (
            crate::i18n::gettext(locale, "Videos and GIFs"),
            stats.videos,
            stats.video_bytes,
            true,
        ),
        (
            crate::i18n::gettext(locale, "Stickers"),
            stats.stickers,
            stats.sticker_bytes,
            true,
        ),
        (
            crate::i18n::gettext(locale, "Other"),
            stats.other,
            stats.other_bytes,
            false,
        ),
    ] {
        if always || count > 0 {
            storage_bar_row(ui, &palette, &label, count, bytes, total);
        }
    }
}

/// One labelled bar: the kind, how many files and how much they weigh, and
/// the share of the total they take.
fn storage_bar_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    label: &str,
    count: u64,
    bytes: u64,
    total: u64,
) {
    ui.horizontal(|ui| {
        theme::text(ui, label, theme::medium(14.0), palette.text);
        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
            theme::text(
                ui,
                format!("{count} · {}", crate::util::bytes(bytes)),
                theme::regular(12.5),
                palette.secondary,
            );
        });
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, rect.height() / 2.0, palette.outline);
        let width = crate::model::StorageStats::bar_width(bytes, total, rect.width());
        if width > 0.5 {
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, vec2(width, rect.height())),
                rect.height() / 2.0,
                palette.accent,
            );
        }
    }
    ui.add_space(8.0);
}

/// Reserve the backdrop before layout so only the wallpaper is refracted.
/// A partially scrolled card keeps its original corners outside the viewport.
fn glass_card(
    ui: &mut egui::Ui,
    palette: &Palette,
    margin: Margin,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let idx = ui.painter().add(egui::Shape::Noop);
    let card = Frame::NONE.inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        contents(ui);
    });
    let rect = card.response.rect;
    ui.painter()
        .set(idx, glass::card_shape(ui, palette, rect, false));
    // Frame::show has already advanced the cursor by the usual row gap.
    ui.add_space((f32::from(glass::FLOAT_GAP) - ui.spacing().item_spacing.y).max(0.0));
}

fn heading(ui: &mut egui::Ui, palette: &Palette, contents: impl FnOnce(&mut egui::Ui)) {
    if palette.is_liquid_glass() {
        glass_card(ui, palette, Margin::symmetric(20, 14), contents);
    } else {
        contents(ui);
    }
}

/// A titled group of settings on a rounded card.
fn section(
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    // Every row ends with its own gap, so the bottom margin is smaller.
    let margin = Margin {
        left: 20,
        right: 20,
        top: 16,
        bottom: 6,
    };
    if palette.is_liquid_glass() {
        glass_card(ui, palette, margin, |ui| {
            theme::text(ui, title, theme::bold(18.0), palette.text);
            ui.add_space(12.0);
            add_contents(ui);
        });
        return;
    }
    ui.add_space(12.0);
    theme::text(ui, title, theme::bold(18.0), palette.text);
    ui.add_space(8.0);
    Frame::new()
        .fill(theme::blend(palette.panel, palette.surface, 0.5))
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(CornerRadius::same(theme::RADIUS + 2))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(8.0);
}

/// The profile picture's side in Settings > Account.
const ACCOUNT_AVATAR: f32 = 56.0;
/// The gap between the picture, the profile, and each account button.
const ACCOUNT_GAP: f32 = 14.0;
/// The least room the profile keeps for its name and number beside the
/// account buttons; with less, the buttons take a row of their own.
const ACCOUNT_NAME_MIN: f32 = 200.0;
/// The pencil beside our name that edits it, and the gap before it.
const ACCOUNT_PENCIL: f32 = 15.0;
const ACCOUNT_PENCIL_GAP: f32 = 6.0;
/// What the pencil takes from the name's row: its button and the gap.
pub(crate) const ACCOUNT_PENCIL_ROOM: f32 =
    ACCOUNT_PENCIL + theme::ICON_BUTTON_PAD + ACCOUNT_PENCIL_GAP;

/// The buttons under our profile, left to right, each with what it does.
/// With other numbers here, unlinking this one also takes it off the
/// switcher; the last one stays, waiting to be linked again.
fn account_buttons(app: &App) -> Vec<(Icon, String, Action)> {
    let leave = if app.has_several_accounts() {
        (
            Icon::LogOut,
            crate::i18n::gettext(app.locale, "Remove this account").to_string(),
            Action::ShowDialog(Dialog::ConfirmRemoveAccount(app.account().id.clone())),
        )
    } else {
        (
            Icon::LogOut,
            crate::i18n::gettext(app.locale, "Unlink this computer").to_string(),
            Action::ShowDialog(Dialog::ConfirmUnlink),
        )
    };
    vec![
        (
            Icon::Plus,
            crate::i18n::gettext(app.locale, "Add account").to_string(),
            Action::AddAccount,
        ),
        leave,
    ]
}

/// Whether account buttons `buttons` points wide fit beside the profile in a
/// row `row` points wide, leaving the name its least room.
fn account_buttons_beside(row: f32, buttons: f32) -> bool {
    row - ACCOUNT_AVATAR - 2.0 * ACCOUNT_GAP - buttons >= ACCOUNT_NAME_MIN
}

/// Our WhatsApp profile, which can be edited in place, and unlinking.
fn account(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let name = app.me_name.clone().unwrap_or_default();
    let me = app.me.clone().unwrap_or_default();
    let phone = crate::model::phone_of(&me)
        .map(crate::util::phone)
        .unwrap_or_else(|| me.clone());
    // The name and About being edited; `None` while not editing.
    let draft_id = ui.scope_id().with("profile_draft");
    let mut draft: Option<(String, String)> = ui.data_mut(|data| data.get_temp(draft_id));
    let mut submitted = false;
    // The buttons are measured in the reader's language: a fixed slot beside
    // the profile let longer labels run over the name and number (#1303).
    let buttons = account_buttons(app);
    let buttons_width = buttons
        .iter()
        .map(|(_, label, _)| theme::soft_button_width(ui, label, true))
        .sum::<f32>()
        + ACCOUNT_GAP * buttons.len().saturating_sub(1) as f32;
    let row = ui.available_width();
    let beside = account_buttons_beside(row, buttons_width);
    let name_width = if beside {
        row - ACCOUNT_AVATAR - 2.0 * ACCOUNT_GAP - buttons_width
    } else {
        row - ACCOUNT_AVATAR - ACCOUNT_GAP
    }
    .max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ACCOUNT_GAP;
        let picture = app.avatar_full(&me).or_else(|| app.avatar(&me));
        let change_picture = crate::i18n::gettext(app.locale, "Change profile picture");
        if widgets::clickable_avatar(
            ui,
            &palette,
            &name,
            &me,
            ACCOUNT_AVATAR,
            picture.as_deref(),
            &change_picture,
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .bidi_hover_text(change_picture.as_ref())
        .clicked()
        {
            app.actions.push(Action::PickProfilePicture);
        }
        super::mirror::vertical(ui, |ui| {
            ui.set_width(name_width);
            if let Some((draft_name, draft_about)) = &mut draft {
                submitted |= profile_field(
                    ui,
                    &palette,
                    draft_name,
                    &crate::i18n::gettext(app.locale, "Your name"),
                    25,
                );
                ui.add_space(6.0);
                submitted |= profile_field(
                    ui,
                    &palette,
                    draft_about,
                    &crate::i18n::pgettext(app.locale, "profile", "About"),
                    139,
                );
                return;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = ACCOUNT_PENCIL_GAP;
                let shown = if name.is_empty() {
                    crate::i18n::gettext(app.locale, "Linked device")
                } else {
                    name.clone().into()
                };
                // A long name is cut short of the pencil, so the pair stays
                // inside the room the buttons leave it.
                ui.scope(|ui| {
                    ui.set_max_width((name_width - ACCOUNT_PENCIL_ROOM).max(0.0));
                    theme::text(ui, shown, theme::semibold(16.0), palette.text);
                });
                if theme::icon_button(
                    ui,
                    Icon::Pencil,
                    ACCOUNT_PENCIL,
                    palette.secondary,
                    palette.text,
                    &crate::i18n::gettext(app.locale, "Edit your name and About"),
                )
                .clicked()
                {
                    draft = Some((name.clone(), app.me_about.clone().unwrap_or_default()));
                }
            });
            theme::text(ui, &phone, theme::regular(13.0), palette.secondary);
            if let Some(about) = &app.me_about {
                theme::paragraph(ui, about, theme::regular(13.0), palette.secondary);
            }
        });
        if beside {
            ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
                // Right to left: the last button is the rightmost.
                for (icon, label, action) in buttons.iter().rev() {
                    if theme::soft_button(ui, &palette, Some(*icon), label, false).clicked() {
                        app.actions.push(action.clone());
                    }
                }
            });
        }
    });
    if !beside {
        // Too narrow for the buttons beside the profile: a row of their own
        // under the name, which wraps when even that is too narrow.
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(ACCOUNT_AVATAR + ACCOUNT_GAP);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(ACCOUNT_GAP, 8.0);
                for (icon, label, action) in &buttons {
                    if theme::soft_button(ui, &palette, Some(*icon), label, false).clicked() {
                        app.actions.push(action.clone());
                    }
                }
            });
        });
    }
    if let Some((draft_name, draft_about)) = &draft {
        ui.add_space(10.0);
        let mut done = false;
        ui.horizontal(|ui| {
            ui.add_space(ACCOUNT_AVATAR + ACCOUNT_GAP);
            let name = draft_name.trim();
            let about = draft_about.trim();
            let changed_name =
                (!name.is_empty() && app.me_name.as_deref() != Some(name)).then(|| name.to_owned());
            let changed_about =
                (app.me_about.as_deref().unwrap_or_default() != about).then(|| about.to_owned());
            let save = crate::i18n::gettext(app.locale, "Save");
            if theme::pill_button(ui, &palette, &save, true).clicked() || submitted {
                if changed_name.is_some() || changed_about.is_some() {
                    app.actions.push(Action::SetProfile {
                        name: changed_name,
                        about: changed_about,
                    });
                }
                done = true;
            }
            let cancel = crate::i18n::gettext(app.locale, "Cancel");
            if theme::pill_button(ui, &palette, &cancel, false).clicked() {
                done = true;
            }
        });
        if done {
            draft = None;
        }
    }
    ui.add_space(10.0);
    ui.data_mut(|data| {
        if let Some(draft) = draft {
            data.insert_temp(draft_id, draft);
        } else {
            data.remove::<(String, String)>(draft_id);
        }
    });
}

/// A single-line profile text field with its caption above it. Returns
/// whether Enter submitted it.
fn profile_field(
    ui: &mut egui::Ui,
    palette: &Palette,
    value: &mut String,
    label: &str,
    limit: usize,
) -> bool {
    theme::text(ui, label, theme::medium(12.5), palette.secondary);
    let response = ui.add(
        widgets::one_line(value)
            .font(theme::regular(14.0))
            .text_color(palette.text)
            .char_limit(limit)
            .desired_width(ui.available_width()),
    );
    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

/// The version, links to more about Niwami, and who made it.
fn about(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let (logo, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
        theme::mark(ui, logo.center(), 44.0);
        super::mirror::vertical(ui, |ui| {
            theme::text(
                ui,
                format!("Niwami {}", env!("CARGO_PKG_VERSION")),
                theme::semibold(16.0),
                palette.text,
            );
            theme::paragraph(
                ui,
                crate::i18n::gettext(
                    app.locale,
                    "A native WhatsApp client built with Rust, egui, and whatsapp-rust.",
                ),
                theme::regular(13.0),
                palette.secondary,
            );
        });
    });
    ui.add_space(10.0);
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            app.locale,
            "Unofficial WhatsApp companion client. Use is subject to WhatsApp's terms.",
        ),
        theme::regular(12.5),
        palette.secondary,
    );
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        if theme::soft_button(
            ui,
            &palette,
            Some(Icon::Info),
            &crate::i18n::gettext(app.locale, "About"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::ShowDialog(Dialog::About));
        }
        if theme::soft_button(
            ui,
            &palette,
            Some(Icon::ExternalLink),
            &crate::i18n::gettext(app.locale, "Source code"),
            false,
        )
        .clicked()
        {
            app.actions
                .push(Action::OpenUrl(env!("CARGO_PKG_REPOSITORY").to_owned()));
        }
    });
    ui.add_space(14.0);
    if widgets::credit(ui, &palette, app.locale) {
        app.actions
            .push(Action::OpenUrl(widgets::AUTHOR_URL.to_owned()));
    }
}

/// The Custom title bar switch. Turning it over replaces the window, so it
/// goes through its action rather than straight into the settings.
fn custom_titlebar_switch(ui: &mut egui::Ui, app: &mut App) {
    let label = crate::i18n::gettext(app.locale, "Custom title bar");
    let mut value = app.settings.custom_titlebar;
    let response = widgets::switch(ui, &mut value);
    theme::reveal_focus(&response);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, &label)
    });
    if response.changed() {
        app.actions.push(Action::SetCustomTitlebar(value));
    }
}

/// The Tray icon setting's three buttons, side by side where they fit and
/// one under another where long labels leave no room.
fn tray_icon_choice(ui: &mut egui::Ui, app: &mut App) {
    use crate::settings::TrayIcon;
    const GAP: f32 = 6.0;
    let palette = app.palette;
    let locale = app.locale;
    let choices = [
        (
            TrayIcon::Colour,
            crate::i18n::pgettext(locale, "tray icon", "Colour"),
        ),
        (
            TrayIcon::White,
            crate::i18n::pgettext(locale, "tray icon", "White"),
        ),
        (
            TrayIcon::Black,
            crate::i18n::pgettext(locale, "tray icon", "Black"),
        ),
    ];
    let width = choices
        .iter()
        .map(|(_, label)| theme::soft_button_width(ui, label, false))
        .sum::<f32>()
        + GAP * (choices.len() - 1) as f32;
    let mut choose = |ui: &mut egui::Ui, icon: TrayIcon, label: &str| {
        let chosen = app.settings.tray_icon == icon;
        if theme::soft_button(ui, &palette, None, label, chosen).clicked() && !chosen {
            app.settings.tray_icon = icon;
            app.actions.push(Action::SettingsChanged);
        }
    };
    if ui.available_width() >= width {
        ui.spacing_mut().item_spacing.x = GAP;
        // The row is laid out right to left, so the last choice goes first.
        for (icon, label) in choices.iter().rev() {
            choose(ui, *icon, label);
        }
    } else {
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            for (icon, label) in &choices {
                choose(ui, *icon, label);
            }
        });
    }
}

fn toggle(
    ui: &mut egui::Ui,
    app: &mut App,
    label: &str,
    description: &str,
    field: impl Fn(&mut crate::settings::Settings) -> &mut bool,
) {
    let palette = app.palette;
    let mut value = *field(&mut app.settings);
    let mut changed = false;
    widgets::setting_row(ui, &palette, label, description, |ui| {
        let response = widgets::switch(ui, &mut value);
        theme::reveal_focus(&response);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, label)
        });
        changed = response.changed();
    });
    if changed {
        *field(&mut app.settings) = value;
        app.actions.push(Action::SettingsChanged);
    }
}

fn account_toggle(
    ui: &mut egui::Ui,
    app: &mut App,
    label: &str,
    description: &str,
    field: impl Fn(&mut crate::settings::AccountSettings) -> &mut bool,
) {
    let palette = app.palette;
    let mut value = *field(&mut app.account_mut().settings);
    let mut changed = false;
    widgets::setting_row(ui, &palette, label, description, |ui| {
        let response = widgets::switch(ui, &mut value);
        theme::reveal_focus(&response);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, label)
        });
        changed = response.changed();
    });
    if changed {
        *field(&mut app.account_mut().settings) = value;
        app.account_mut().mark_settings_dirty();
    }
}

/// Title and description of the sound for new messages or for mentions and
/// replies to us, as Pidgin plays one sound for messages and alerts when a
/// chat says your name.
fn sound_text(locale: Locale, mention: bool) -> (Text, Text) {
    if mention {
        (
            translated(locale, "Mention sound"),
            translated(locale, "When a group mentions you or replies to you."),
        )
    } else {
        (translated(locale, "Message sound"), Text::default())
    }
}

/// The sound menu, with a button that plays the current choice.
fn sound_control(ui: &mut egui::Ui, app: &mut App, mention: bool) {
    use crate::i18n::{gettext, pgettext};
    use crate::settings::NotificationSound;
    let palette = app.palette;
    let locale = app.locale;
    let current = if mention {
        app.settings.mention_sound.clone()
    } else {
        app.settings.message_sound.clone()
    };
    let choices = [
        (NotificationSound::Receive, "Pidgin".into()),
        (NotificationSound::Alert, gettext(locale, "Pidgin alert")),
        (NotificationSound::System, gettext(locale, "System default")),
        // Translators: no notification sound.
        (NotificationSound::None, pgettext(locale, "sound", "None")),
    ];
    let selected = match &current {
        NotificationSound::Custom(path) => path.file_name().map_or_else(
            || crate::i18n::gettext(locale, "Custom").into_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        sound => choices
            .iter()
            .find(|(choice, _)| choice == sound)
            .map(|(_, name)| name.to_string())
            .unwrap_or_default(),
    };
    if !matches!(current, NotificationSound::System | NotificationSound::None)
        && theme::icon_button(
            ui,
            Icon::Play,
            16.0,
            palette.secondary,
            palette.text,
            &gettext(locale, "Play"),
        )
        .clicked()
    {
        app.actions.push(Action::PreviewSound(current.clone()));
    }
    let response = picker(
        ui,
        &palette,
        egui::ComboBox::from_id_salt(("notification-sound", mention))
            .selected_text(crate::bidi::atom(selected.as_str()))
            .width(170.0_f32.min(ui.available_width())),
        |ui| {
            for (sound, name) in choices {
                if ui
                    .selectable_label(current == sound, crate::bidi::atom(&*name))
                    .bidi_name(&name)
                    .clicked()
                {
                    app.actions
                        .push(Action::SetNotificationSound { mention, sound });
                }
            }
            let choose = gettext(locale, "Choose a file…");
            if ui
                .selectable_label(false, crate::bidi::atom(&*choose))
                .bidi_name(&choose)
                .clicked()
            {
                app.actions.push(Action::PickNotificationSound { mention });
            }
        },
    );
    let response = response.bidi_selected(&selected);
    theme::reveal_focus(&response);
}

/// One account privacy category's picker: what the phone holds, and the
/// values it takes. While a write is in flight it is disabled, so a second
/// pick cannot race the first.
fn privacy_control(ui: &mut egui::Ui, app: &mut App, kind: PrivacyKind) {
    let palette = app.palette;
    let current = app.account_privacy.get(kind);
    let locale = app.locale;
    let selected = current.map_or(Cow::Borrowed("\u{2014}"), |choice| choice.label(locale));
    let pending = app.account_privacy.pending(kind);
    ui.add_enabled_ui(!pending, |ui| {
        ui.with_layout(super::mirror::down_to_end(ui), |ui| {
            let salt = format!("privacy_{}", kind.wire_name());
            let response = picker(
                ui,
                &palette,
                egui::ComboBox::from_id_salt(salt)
                    .selected_text(" ")
                    .width(220.0_f32.min(ui.available_width())),
                |ui| {
                    for choice in kind.choices() {
                        if theme_option(
                            ui,
                            &palette,
                            &choice.label(locale),
                            current == Some(*choice),
                        ) {
                            app.actions.push(Action::SetAccountPrivacy {
                                kind,
                                choice: *choice,
                            });
                        }
                    }
                },
            );
            theme::reveal_focus(&response);
            let rect = response.rect;
            let text = widgets::line(
                ui,
                &selected,
                theme::regular(14.0),
                palette.text,
                rect.width() - 36.0,
                1,
            );
            text.paint(ui, combo_text_pos(ui, rect, text.size()), palette.text);
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(
                    egui::Role::ComboBox,
                    ui.is_enabled(),
                    kind.label(locale),
                );
                info.current_text_value = Some(selected.to_string());
                info
            });
        });
    });
}

/// The devices of one kind the machine reports, as `(id, name)`.
fn listed_devices(app: &App, kind: DeviceKind) -> Vec<(String, String)> {
    let list = &app.call_devices;
    match kind {
        DeviceKind::Microphone => list
            .microphones
            .iter()
            .map(|device| (device.id.clone(), device.label.clone()))
            .collect(),
        DeviceKind::Speaker => list
            .speakers
            .iter()
            .map(|device| (device.id.clone(), device.label.clone()))
            .collect(),
        DeviceKind::Camera => list
            .cameras
            .iter()
            .map(|device| (device.id.clone(), device.label.clone()))
            .collect(),
    }
}

/// What a device picker shows for the current choice: the device's name, the
/// default, or, for a device that is not plugged in now, the name saved when
/// it was picked or last seen (its id, for a choice saved before names were)
/// and that it is not connected.
fn device_label(
    locale: Locale,
    devices: &crate::settings::DevicePreferences,
    kind: DeviceKind,
    listed: &[(String, String)],
) -> String {
    let Some(id) = devices.get(kind) else {
        return default_device_label(locale, kind);
    };
    if let Some((_, name)) = listed.iter().find(|(known, _)| known == id) {
        return name.clone();
    }
    let saved = devices.name(kind).unwrap_or(id).to_owned();
    // An empty list means discovery has not answered yet, not that nothing is
    // plugged in.
    if listed.is_empty() {
        return saved;
    }
    format!(
        "{saved} ({})",
        crate::i18n::gettext(locale, "not connected")
    )
}

/// The picker's first entry: the system default for sound, the first camera
/// for video, since a camera has no system default.
fn default_device_label(locale: Locale, kind: DeviceKind) -> String {
    match kind {
        DeviceKind::Camera => crate::i18n::gettext(locale, "First camera").into_owned(),
        DeviceKind::Microphone | DeviceKind::Speaker => {
            crate::i18n::gettext(locale, "System default").into_owned()
        }
    }
}

/// A picker for the microphone, speaker or camera every recording, sound and
/// call uses, from the devices the machine reports.
fn device_picker(ui: &mut egui::Ui, app: &mut App, kind: DeviceKind) {
    let palette = app.palette;
    let listed = listed_devices(app, kind);
    let current = app.settings.devices.get(kind).map(str::to_owned);
    let salt = match kind {
        DeviceKind::Microphone => "settings-microphone",
        DeviceKind::Speaker => "settings-speaker",
        DeviceKind::Camera => "settings-camera",
    };
    let shown = device_label(app.locale, &app.settings.devices, kind, &listed);
    let response = picker(
        ui,
        &palette,
        egui::ComboBox::from_id_salt(salt)
            .selected_text(crate::bidi::atom(shown.as_str()))
            .width(240.0_f32.min(ui.available_width()))
            .truncate(),
        |ui| {
            let default = default_device_label(app.locale, kind);
            if theme_option(ui, &palette, &default, current.is_none()) {
                app.actions.push(Action::SetPreferredDevice(kind, None));
            }
            for (id, name) in &listed {
                if theme_option(ui, &palette, name, current.as_deref() == Some(id.as_str())) {
                    app.actions
                        .push(Action::SetPreferredDevice(kind, Some(id.clone())));
                }
            }
        },
    );
    let response = response.bidi_selected(&shown);
    theme::reveal_focus(&response);
}

/// Where a combo box's own-painted choice goes: at the reading start of
/// `rect`, clear of the arrow at the end.
fn combo_text_pos(ui: &egui::Ui, rect: egui::Rect, size: egui::Vec2) -> egui::Pos2 {
    let x = if super::mirror::rtl(ui.ctx()) {
        rect.right() - 8.0 - size.x
    } else {
        rect.left() + 8.0
    };
    egui::pos2(x, rect.center().y - size.y / 2.0)
}

/// Theme filenames can contain emoji, so paint them through the shared line renderer.
fn theme_option(ui: &mut egui::Ui, palette: &theme::Palette, text: &str, selected: bool) -> bool {
    let response = ui
        .add(
            egui::Button::selectable(selected, " ").min_size(egui::vec2(ui.available_width(), 28.0)),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let rect = response.rect;
    let line = widgets::line(
        ui,
        text,
        theme::regular(14.0),
        palette.text,
        rect.width() - 16.0,
        1,
    );
    if ui.is_rect_visible(rect) {
        line.paint(
            ui,
            egui::pos2(rect.left() + 8.0, rect.center().y - line.size().y / 2.0),
            palette.text,
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, text)
    });
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_resize_keeps_both_columns_and_cannot_collapse() {
        use egui::{Event, PointerButton};
        for locale in [Locale::English, Locale::Arabic] {
            let ctx = egui::Context::default();
            let at = |width| pos2(if locale.rtl() { 960.0 - width } else { width }, 320.0);
            let press = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let frame = |events| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(960.0, 640.0))),
                    events,
                    ..Default::default()
                };
                let mut width = 0.0;
                let mut out = ctx.run_ui(input, |ui| {
                    width = settings_panel(ui, locale, |_| {}).width();
                    let detail = ui.available_rect_before_wrap();
                    assert!(detail.width() >= DETAIL_MIN);
                    assert_eq!(detail.height(), 640.0);
                });
                out.textures_delta.clear();
                width
            };
            let edge = at(frame(vec![]));
            frame(vec![Event::PointerMoved(edge)]);
            frame(vec![press(edge, true)]);
            assert_eq!(frame(vec![Event::PointerMoved(at(450.0))]), 450.0);
            assert_eq!(frame(vec![Event::PointerMoved(at(40.0))]), SIDEBAR_MIN);
            frame(vec![press(at(40.0), false)]);
            assert_eq!(frame(vec![]), SIDEBAR_MIN);
        }
    }

    #[test]
    fn detail_blur_is_confined_to_both_edges_even_in_a_short_window() {
        for height in [48.0, 640.0] {
            let viewport = Rect::from_min_size(pos2(320.0, 10.0), vec2(500.0, height));
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| detail_edges(ui, viewport));
            out.textures_delta.clear();
            let edges: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Callback(callback) => Some(callback.rect),
                    _ => None,
                })
                .collect();
            assert_eq!(edges.len(), 2);
            assert_eq!(edges[0].top(), viewport.top());
            assert_eq!(edges[1].bottom(), viewport.bottom());
            assert!(edges[0].bottom() <= edges[1].top());
            assert!(
                edges
                    .iter()
                    .all(|edge| edge.x_range() == viewport.x_range())
            );
        }
    }

    #[test]
    fn glass_cards_fit_the_column_and_restore_picker_styles() {
        for width in [280.0, COLUMN_WIDTH] {
            let ctx = egui::Context::default();
            let palette = Palette::liquid_glass([75, 159, 255]);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(width);
                let left = ui.cursor().left();
                let style = ui.style().clone();
                let mut bottom = 0.0;
                heading(ui, &palette, |ui| {
                    bottom = ui.label("Settings").rect.bottom();
                });
                glass_card(ui, &palette, Margin::same(20), |ui| {
                    let response = picker(
                        ui,
                        &palette,
                        egui::ComboBox::from_id_salt("glass-test").selected_text("Glass"),
                        |_| {},
                    );
                    assert!(response.rect.top() > bottom);
                    assert!(response.rect.left() >= left + 19.0);
                    assert!(response.rect.right() <= left + width - 19.0);
                    assert_eq!(ui.visuals().widgets, style.visuals.widgets);
                    assert_eq!(ui.spacing().interact_size, style.spacing.interact_size);
                });
            });
            output.textures_delta.clear();
        }
    }

    /// A picked device that is not plugged in shows the name saved for it,
    /// or its id when it was picked before names were saved; one that is
    /// listed shows its name now, and before the list arrives nothing is
    /// called unplugged.
    #[test]
    fn an_unplugged_device_is_shown_by_its_saved_name() {
        let locale = Locale::English;
        let listed = vec![("0".to_owned(), "Integrated Camera".to_owned())];
        let mut devices = crate::settings::DevicePreferences {
            camera: Some("usb-webcam".into()),
            camera_name: Some("USB Webcam".into()),
            ..Default::default()
        };
        assert_eq!(
            device_label(locale, &devices, DeviceKind::Camera, &listed),
            "USB Webcam (not connected)"
        );
        assert_eq!(
            device_label(locale, &devices, DeviceKind::Camera, &[]),
            "USB Webcam"
        );
        devices.camera_name = None;
        assert_eq!(
            device_label(locale, &devices, DeviceKind::Camera, &listed),
            "usb-webcam (not connected)"
        );
        devices.camera = Some("0".into());
        assert_eq!(
            device_label(locale, &devices, DeviceKind::Camera, &listed),
            "Integrated Camera"
        );
    }

    #[test]
    fn account_buttons_move_below_the_profile_when_they_leave_the_name_too_little() {
        // The picture, two gaps and the buttons, then the name's least room.
        let buttons = 330.0;
        let fits = ACCOUNT_AVATAR + 2.0 * ACCOUNT_GAP + buttons + ACCOUNT_NAME_MIN;
        assert!(account_buttons_beside(fits, buttons));
        assert!(account_buttons_beside(fits + 300.0, buttons));
        assert!(!account_buttons_beside(fits - 1.0, buttons));
        // Longer labels, as a translation has them, need a wider row.
        assert!(!account_buttons_beside(fits, buttons + 40.0));
        assert!(!account_buttons_beside(0.0, 0.0));
    }

    fn titles(section: Section, filter: &Filter) -> Vec<String> {
        let (_, rows) = section.visible(filter);
        rows.into_iter()
            .map(|(row, _)| row.title.shown.into_owned())
            .collect()
    }

    fn window(locale: Locale) -> Section {
        let mut window = Section::new(translated(locale, "Notifications"));
        window.toggle("Check for updates", "Ask GitHub once a day.", |settings| {
            &mut settings.check_for_updates
        });
        let (title, description) = sound_text(locale, false);
        window.row(title, description, |_, _| {});
        window.toggle(
            translated(locale, "Play sounds for group messages"),
            "",
            |settings| &mut settings.group_sounds,
        );
        window
    }

    #[test]
    fn an_empty_search_shows_every_row() {
        let filter = Filter::new("  ");
        assert!(filter.is_empty());
        assert_eq!(window(Locale::English).visible(&filter).1.len(), 3);
    }

    #[test]
    fn the_search_matches_titles_and_descriptions_ignoring_case_and_accents() {
        let rows = |query| titles(window(Locale::English), &Filter::new(query));
        assert_eq!(
            rows("SOUND"),
            ["Message sound", "Play sounds for group messages"]
        );
        assert_eq!(rows("github"), ["Check for updates"]);
        assert!(rows("proxy").is_empty(), "an empty section is left out");
        // German folds its umlauts, so "tone" finds "Töne".
        let german = |query| titles(window(Locale::German), &Filter::new(query));
        assert_eq!(german("tone"), ["Töne für Gruppennachrichten abspielen"]);
    }

    #[test]
    fn a_translated_setting_is_found_in_english_too() {
        let german = |query| titles(window(Locale::German), &Filter::new(query));
        assert_eq!(german("Nachrichtenton"), ["Nachrichtenton"]);
        assert_eq!(german("message sound"), ["Nachrichtenton"]);
    }

    /// What the theme setting says of a status is found in English too. It is
    /// asked for through `translated`, as the rows are: text asked for
    /// through `gettext` keeps no English words for the search.
    #[test]
    fn a_theme_status_is_found_in_english_too() {
        const SOURCE: &str = include_str!("settings.rs");
        // A checkout may hold the file's lines ended with CRLF.
        let source = SOURCE.replace("\r\n", "\n");
        let said = source
            .split("fn theme_status(")
            .nth(1)
            .and_then(|rest| rest.split("\n}\n").next())
            .expect("the function that says them");
        assert!(
            !said.contains("gettext("),
            "asked for through gettext, a status loses its English words: {said}"
        );
        let text = theme_status(Locale::German, fastframe_theme::Status::Loading);
        assert_eq!(text.source, "Loading local themes…");
        assert_eq!(
            text.shown,
            crate::i18n::gettext(Locale::German, "Loading local themes…")
        );
    }

    /// With several accounts linked the Theme row says each keeps its own
    /// theme, after the themes' status or the Omarchy line rather than in
    /// their place, and in English too for the search.
    #[test]
    fn the_theme_row_says_each_account_keeps_its_own_theme() {
        use fastframe_theme::Status;
        let note = "Each account keeps its own theme.";
        let loading = "Loading local themes…";
        let omarchy = "Follow system uses your Omarchy colours.";
        let german =
            |source: &'static str| crate::i18n::gettext(Locale::German, source).into_owned();

        let one = theme_detail(Locale::German, None, false, 1);
        assert!(one.shown.is_empty() && one.source.is_empty());
        let one = theme_detail(Locale::German, Some(Status::Loading), false, 1);
        assert_eq!(one.source, loading);

        let two = theme_detail(Locale::German, None, false, 2);
        assert_eq!(two.source, note);
        assert_eq!(two.shown, german(note));

        let two = theme_detail(Locale::German, Some(Status::Loading), false, 2);
        assert_eq!(two.source, format!("{loading} {note}"));
        assert_eq!(two.shown, format!("{} {}", german(loading), german(note)));

        let two = theme_detail(Locale::German, None, true, 2);
        assert_eq!(two.source, format!("{omarchy} {note}"));
        assert_eq!(two.shown, format!("{} {}", german(omarchy), german(note)));
    }

    #[test]
    fn a_matching_section_title_keeps_all_its_rows() {
        let rows = titles(window(Locale::German), &Filter::new("notifications"));
        assert_eq!(rows.len(), 3);
        let rows = titles(window(Locale::German), &Filter::new("benachrichtigungen"));
        assert_eq!(rows.len(), 3);
        let rows = titles(window(Locale::Turkish), &Filter::new("bildirimler"));
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn blocks_are_found_by_their_keywords() {
        let mut account = Section::new(translated(Locale::English, "Account"));
        account.block(
            vec![translated(Locale::English, "Unlink this computer")],
            |_, _| {},
        );
        assert_eq!(account.visible(&Filter::new("unlink")).1.len(), 1);
        let mut account = Section::new(translated(Locale::English, "Account"));
        account.block(Vec::new(), |_, _| {});
        assert!(account.visible(&Filter::new("unlink")).1.is_empty());
    }
}
