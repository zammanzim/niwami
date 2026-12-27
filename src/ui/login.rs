//! Phone linking with a QR code or pairing code.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Stroke, Vec2};

use crate::app::App;
use crate::backend::LinkStatus;
use crate::bidi::PainterExt as _;
use crate::model::{Action, Dialog};
use crate::qr::Qr;
use crate::theme::{self, Icon};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let wide_qr = ui.ctx().content_rect().width() >= 720.0
        && matches!(
            app.link,
            LinkStatus::Unlinked {
                qr: Some(_),
                pair_code: None,
                pairing_phone: None,
            }
        );
    if wide_qr && let LinkStatus::Unlinked { qr: Some(code), .. } = app.link.clone() {
        wide_qr_card(app, ui, &code);
        return;
    }
    card(
        app,
        ui,
        "login",
        &crate::i18n::gettext(app.locale, "A native WhatsApp client."),
        |app, ui| {
            settings_button(app, ui);
            body(app, ui);
        },
    );
}

/// Sleek two-column horizontal desktop pairing card for Niwami.
fn wide_qr_card(app: &mut App, ui: &mut egui::Ui, code: &str) {
    let palette = app.palette;
    let locale = app.locale;
    egui::CentralPanel::default()
        .frame(Frame::new().fill(palette.window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let top = theme::blend(palette.window, palette.accent, 0.12);
            super::widgets::paint_vertical_gradient(ui, rect, top, palette.window);

            let card_w = 760.0_f32.min(rect.width() - 48.0).max(0.0);
            let card_h = 460.0_f32.min(rect.height() - 48.0).max(0.0);
            let card_rect = egui::Rect::from_center_size(rect.center(), Vec2::new(card_w, card_h));
            let mut card_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(card_rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0, palette.outline))
                .corner_radius(CornerRadius::same(22))
                .inner_margin(Margin::same(0))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 48,
                    spread: 0,
                    color: palette.shadow,
                })
                .show(&mut card_ui, |ui| {
                    ui.set_min_size(Vec2::new(card_w, card_h));
                    ui.set_max_size(Vec2::new(card_w, card_h));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let left_w = (card_w * 0.54).round();
                        let right_w = card_w - left_w;

                        // Left pane: branding, numbered steps, actions.
                        ui.allocate_ui_with_layout(
                            Vec2::new(left_w, card_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                Frame::new().inner_margin(Margin::same(38)).show(ui, |ui| {
                                    ui.set_width((left_w - 76.0).max(0.0));
                                    ui.horizontal(|ui| {
                                        let (logo, _) = ui.allocate_exact_size(
                                            Vec2::splat(48.0),
                                            egui::Sense::hover(),
                                        );
                                        theme::mark(ui, logo.center(), 48.0);
                                        ui.add_space(12.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            theme::text(
                                                ui,
                                                "Niwami",
                                                theme::bold(26.0),
                                                palette.text,
                                            );
                                            theme::text(
                                                ui,
                                                crate::i18n::gettext(
                                                    locale,
                                                    "Native WhatsApp for Windows",
                                                ),
                                                theme::regular(13.5),
                                                palette.secondary,
                                            );
                                        });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::TOP),
                                            |ui| {
                                                let label = super::keys::label(
                                                    &crate::i18n::gettext(
                                                        locale,
                                                        "Settings (Ctrl+,)",
                                                    ),
                                                );
                                                if theme::icon_button(
                                                    ui,
                                                    Icon::Settings,
                                                    18.0,
                                                    palette.secondary,
                                                    palette.text,
                                                    &label,
                                                )
                                                .clicked()
                                                {
                                                    app.actions.push(Action::Open(
                                                        crate::model::Page::Settings,
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(28.0);
                                    theme::text(
                                        ui,
                                        crate::i18n::gettext(locale, "Link your device"),
                                        theme::semibold(18.0),
                                        palette.text,
                                    );
                                    ui.add_space(16.0);
                                    let steps = [
                                        crate::i18n::gettext(
                                            locale,
                                            "Open WhatsApp on your phone",
                                        ),
                                        crate::i18n::gettext(
                                            locale,
                                            "Go to Settings → Linked devices",
                                        ),
                                        crate::i18n::gettext(
                                            locale,
                                            "Tap Link a device and scan the QR code",
                                        ),
                                    ];
                                    for (i, step) in steps.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 12.0;
                                            let (badge, _) = ui.allocate_exact_size(
                                                Vec2::splat(24.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                badge.center(),
                                                12.0,
                                                palette.accent.gamma_multiply(0.16),
                                            );
                                            ui.painter().bidi_text(
                                                badge.center(),
                                                egui::Align2::CENTER_CENTER,
                                                (i + 1).to_string(),
                                                theme::semibold(12.0),
                                                palette.accent,
                                            );
                                            theme::text(
                                                ui,
                                                step.as_ref(),
                                                theme::regular(13.5),
                                                palette.text,
                                            );
                                        });
                                        ui.add_space(10.0);
                                    }
                                    ui.add_space(14.0);
                                    if theme::soft_button(
                                        ui,
                                        &palette,
                                        Some(Icon::Smartphone),
                                        &crate::i18n::gettext(
                                            locale,
                                            "Link with phone number",
                                        ),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        app.actions
                                            .push(Action::ShowDialog(Dialog::PairWithPhone));
                                    }
                                    ui.add_space(26.0);
                                    theme::paragraph(
                                        ui,
                                        crate::i18n::gettext(
                                            locale,
                                            "Unofficial client. Using it may be against WhatsApp's terms of service.",
                                        ),
                                        theme::regular(11.0),
                                        palette.dim,
                                    );
                                });
                            },
                        );

                        // Vertical hairline divider.
                        let div_x = ui.cursor().left();
                        ui.painter().vline(
                            div_x,
                            card_rect.y_range().shrink(32.0),
                            Stroke::new(1.0, palette.outline),
                        );

                        // Right pane: clean framed elevated QR tile.
                        ui.allocate_ui_with_layout(
                            Vec2::new(right_w, card_h),
                            Layout::centered_and_justified(egui::Direction::TopDown),
                            |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.add_space((card_h - 320.0).max(0.0) / 2.0);
                                    let qr_tile = 256.0;
                                    let pad = 16.0;
                                    let (frame_rect, _) = ui.allocate_exact_size(
                                        Vec2::splat(qr_tile + pad * 2.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        frame_rect,
                                        CornerRadius::same(18),
                                        egui::Color32::WHITE,
                                    );
                                    ui.painter().rect_stroke(
                                        frame_rect,
                                        CornerRadius::same(18),
                                        Stroke::new(
                                            1.5,
                                            palette.accent.gamma_multiply(0.32),
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                    let inner_rect = frame_rect.shrink(pad);
                                    match Qr::encode(code) {
                                        Some(qr) => qr.paint(
                                            ui,
                                            inner_rect,
                                            egui::Color32::BLACK,
                                            egui::Color32::WHITE,
                                        ),
                                        None => {
                                            theme::paint_icon(
                                                ui,
                                                Icon::CircleAlert,
                                                inner_rect,
                                                32.0,
                                                palette.danger,
                                            );
                                        }
                                    }
                                    ui.add_space(14.0);
                                    theme::text(
                                        ui,
                                        crate::i18n::gettext(locale, "Scan with WhatsApp"),
                                        theme::medium(13.0),
                                        palette.secondary,
                                    );
                                });
                            },
                        );
                    });
                });
        });
}

/// Opens Settings before anything is linked: where WhatsApp is blocked, only
/// a proxy set there brings a code to scan (#1705). It sits in the card's own
/// corner, clear of the window's buttons.
fn settings_button(app: &mut App, ui: &mut egui::Ui) {
    const SIDE: f32 = 32.0;
    // How far the button reaches into the card's margin.
    const OUT: f32 = 18.0;
    let content = ui.max_rect();
    let left = if app.locale.rtl() {
        content.left() - OUT
    } else {
        content.right() + OUT - SIDE
    };
    let corner = egui::Rect::from_min_size(
        egui::pos2(left, ui.min_rect().top() - OUT),
        Vec2::splat(SIDE),
    );
    let label = super::keys::label(&crate::i18n::gettext(app.locale, "Settings (Ctrl+,)"));
    let mut corner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(corner)
            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    let response = theme::icon_button(
        &mut corner,
        Icon::Settings,
        18.0,
        app.palette.secondary,
        app.palette.text,
        &label,
    );
    if response.clicked() {
        app.actions.push(Action::Open(crate::model::Page::Settings));
    }
}

/// The centred card of the linking and lock screens: the logo, the name,
/// a line under it, and `body`.
pub(super) fn card(
    app: &mut App,
    ui: &mut egui::Ui,
    salt: &str,
    tagline: &str,
    body: impl FnOnce(&mut App, &mut egui::Ui),
) {
    let palette = app.palette;
    egui::CentralPanel::default()
        .frame(Frame::new().fill(palette.window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let top = theme::blend(palette.window, palette.accent, 0.10);
            super::widgets::paint_vertical_gradient(ui, rect, top, palette.window);
            let card_width = (460.0_f32.min(rect.width() - 24.0)).max(0.0);
            // Center the card using its previous height. Its content determines
            // the next frame's height.
            let height_id = ui.scope_id().with(format!("{salt}-card-height"));
            let known_height = ui
                .ctx()
                .data(|data| data.get_temp::<f32>(height_id))
                .unwrap_or(560.0);
            let card_height = (known_height.min(rect.height() - 24.0)).max(0.0);
            let card =
                egui::Rect::from_center_size(rect.center(), Vec2::new(card_width, card_height));
            let mut card_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(card)
                    .layout(Layout::top_down(Align::Center)),
            );
            let shown = Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0, palette.outline))
                .corner_radius(CornerRadius::same(theme::RADIUS + 8))
                .inner_margin(Margin::same(32))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 16],
                    blur: 48,
                    spread: 0,
                    color: palette.shadow,
                })
                .show(&mut card_ui, |ui| {
                    ui.set_width((card_width - 64.0).max(0.0));
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let (logo, _) = ui.allocate_exact_size(Vec2::splat(64.0), egui::Sense::hover());
                    theme::mark(ui, logo.center(), 64.0);
                    ui.add_space(4.0);
                    theme::text(ui, "Niwami", theme::bold(28.0), palette.text);
                    theme::text(ui, tagline, theme::regular(14.5), palette.secondary);
                    ui.add_space(16.0);
                    body(app, ui);
                });
            let height = shown.response.rect.height();
            if (height - known_height).abs() > 2.0 {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(height_id, height.round()));
                ui.ctx().request_repaint();
            }
        });
}

fn body(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let key_lost = matches!(app.link, LinkStatus::KeyLost(_));
    match app.link.clone() {
        LinkStatus::Starting | LinkStatus::Connecting => {
            busy(
                ui,
                palette.accent,
                &crate::i18n::gettext(locale, "Connecting to WhatsApp…"),
            );
        }
        LinkStatus::Connected | LinkStatus::Disconnected { .. } => {
            busy(
                ui,
                palette.accent,
                &crate::i18n::gettext(locale, "Linked. Waiting for your chats…"),
            );
        }
        LinkStatus::LoggedOut => {
            theme::icon(ui, Icon::Smartphone, 28.0, palette.warning);
            theme::paragraph(
                ui,
                crate::i18n::gettext(
                    locale,
                    "This computer was unlinked from your phone. Requesting a new code.",
                ),
                theme::regular(14.0),
                palette.text,
            );
            ui.add_space(8.0);
            busy(
                ui,
                palette.accent,
                &crate::i18n::gettext(locale, "Requesting a new code…"),
            );
        }
        LinkStatus::Failed(message) | LinkStatus::KeyLost(message) => {
            theme::icon(ui, Icon::CircleAlert, 28.0, palette.danger);
            ui.add(crate::bidi::label_widget(
                ui,
                egui::RichText::new(message)
                    .font(theme::regular(13.5))
                    .color(palette.danger),
                egui::TextWrapMode::Wrap,
            ));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if theme::pill_button(
                    ui,
                    &palette,
                    &crate::i18n::gettext(locale, "Try again"),
                    true,
                )
                .clicked()
                {
                    app.actions.push(Action::Reconnect);
                }
                if key_lost
                    && theme::pill_button(
                        ui,
                        &palette,
                        &crate::i18n::gettext(locale, "Start over…"),
                        false,
                    )
                    .clicked()
                {
                    app.actions
                        .push(Action::ShowDialog(crate::model::Dialog::ConfirmStartOver));
                }
            });
        }
        LinkStatus::Unlinked {
            qr,
            pair_code,
            pairing_phone,
        } => {
            if let Some(code) = pair_code {
                pair_code_view(app, ui, &code, pairing_phone.as_deref());
            } else if let Some(phone) = pairing_phone {
                let requesting = crate::i18n::gettext(locale, "Requesting a code for +{phone}…")
                    .replace("{phone}", &phone);
                busy(ui, palette.accent, &requesting);
            } else if let Some(qr) = qr {
                qr_view(app, ui, &qr);
            } else {
                busy(
                    ui,
                    palette.accent,
                    &crate::i18n::gettext(locale, "Waiting for a code from WhatsApp…"),
                );
            }
        }
    }
    super::accounts::login_choices(app, ui);
    ui.add_space(18.0);
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            locale,
            "Unofficial client. Using it may be against WhatsApp's terms of service.",
        ),
        theme::regular(11.5),
        palette.dim,
    );
}

pub(super) fn busy(ui: &mut egui::Ui, color: egui::Color32, label: &str) {
    ui.horizontal(|ui| {
        let width = 24.0
            + 8.0
            + ui.painter()
                .bidi_layout_no_wrap(label.to_owned(), theme::medium(14.0), color)
                .size()
                .x;
        ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
        theme::spinner(ui, 18.0, color);
        theme::text(ui, label, theme::medium(14.0), ui.visuals().text_color());
    });
}

fn qr_view(app: &mut App, ui: &mut egui::Ui, code: &str) {
    let palette = app.palette;
    let locale = app.locale;
    theme::text(
        ui,
        crate::i18n::gettext(locale, "Link this computer"),
        theme::semibold(16.0),
        palette.text,
    );
    let side = 260.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    match Qr::encode(code) {
        Some(qr) => qr.paint(ui, rect, egui::Color32::BLACK, egui::Color32::WHITE),
        None => {
            ui.painter().rect_filled(rect, 8.0, palette.surface);
            theme::paint_icon(ui, Icon::CircleAlert, rect, 32.0, palette.danger);
        }
    }
    ui.add_space(4.0);
    let step1 = crate::i18n::gettext(locale, "Open WhatsApp on your phone");
    let step2 = crate::i18n::gettext(locale, "Tap Menu or Settings, then Linked devices");
    let step3 = crate::i18n::gettext(locale, "Tap Link a device and point the phone at this code");
    let steps = [&step1, &step2, &step3];
    for (index, step) in steps.iter().enumerate() {
        super::mirror::horizontal(ui, locale.rtl(), |ui| {
            ui.add_space(12.0);
            theme::text(
                ui,
                format!("{}.", index + 1),
                theme::semibold(13.0),
                palette.accent,
            );
            theme::text(ui, step.as_ref(), theme::regular(13.0), palette.secondary);
        });
    }
    ui.add_space(10.0);
    if theme::link(
        ui,
        crate::i18n::gettext(locale, "Link with phone number instead"),
        theme::medium(13.0),
        palette.link,
    )
    .clicked()
    {
        app.actions.push(Action::ShowDialog(Dialog::PairWithPhone));
    }
}

fn pair_code_view(app: &mut App, ui: &mut egui::Ui, code: &str, phone: Option<&str>) {
    let palette = app.palette;
    let locale = app.locale;
    theme::text(
        ui,
        crate::i18n::gettext(locale, "Enter this code on your phone"),
        theme::semibold(16.0),
        palette.text,
    );
    if let Some(phone) = phone {
        let for_phone = crate::i18n::gettext(locale, "for +{phone}").replace("{phone}", phone);
        theme::text(ui, for_phone, theme::regular(13.0), palette.secondary);
    }
    ui.add_space(8.0);
    let shown = if code.len() == 8 && !code.contains('-') {
        format!("{}-{}", &code[..4], &code[4..])
    } else {
        code.to_owned()
    };
    Frame::new()
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(22, 12))
        .show(ui, |ui| {
            theme::text(ui, &shown, theme::bold(30.0), palette.text);
        });
    ui.add_space(8.0);
    let step1 = crate::i18n::gettext(locale, "Open WhatsApp on your phone");
    let step2 = crate::i18n::gettext(locale, "Tap Menu or Settings, then Linked devices");
    let step3 = crate::i18n::gettext(
        locale,
        "Tap Link a device, then Link with phone number instead",
    );
    let steps = [&step1, &step2, &step3];
    for (index, step) in steps.iter().enumerate() {
        super::mirror::horizontal(ui, locale.rtl(), |ui| {
            ui.add_space(12.0);
            theme::text(
                ui,
                format!("{}.", index + 1),
                theme::semibold(13.0),
                palette.accent,
            );
            theme::text(ui, step.as_ref(), theme::regular(13.0), palette.secondary);
        });
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - 200.0).max(0.0) / 2.0);
        if theme::soft_button(
            ui,
            &palette,
            Some(Icon::Copy),
            &crate::i18n::gettext(locale, "Copy code"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::CopyText(code.to_owned()));
        }
    });
}
