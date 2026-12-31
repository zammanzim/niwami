//! Right-hand island panel for per-chat custom wallpaper and bubble colours.

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, InfoView};
use crate::theme::{self, Icon};

struct Preset {
    name: &'static str,
    accent: Option<[u8; 3]>,
    wp_color: Option<[u8; 3]>,
    bubble_out: Option<[u8; 3]>,
    bubble_in: Option<[u8; 3]>,
    doodles: Option<bool>,
}

const PRESETS: &[Preset] = &[
    Preset {
        name: "Global Default",
        accent: None,
        wp_color: None,
        bubble_out: None,
        bubble_in: None,
        doodles: None,
    },
    Preset {
        name: "Ocean Blue",
        accent: Some([0x38, 0xbd, 0xf8]),
        wp_color: Some([0x0c, 0x18, 0x26]),
        bubble_out: Some([0x0c, 0x4a, 0x6e]),
        bubble_in: Some([0x1b, 0x28, 0x38]),
        doodles: Some(true),
    },
    Preset {
        name: "Midnight Violet",
        accent: Some([0xa7, 0x8b, 0xfa]),
        wp_color: Some([0x16, 0x11, 0x24]),
        bubble_out: Some([0x4c, 0x1d, 0x95]),
        bubble_in: Some([0x26, 0x1e, 0x38]),
        doodles: Some(true),
    },
    Preset {
        name: "Rose Dusk",
        accent: Some([0xfb, 0x71, 0x85]),
        wp_color: Some([0x1f, 0x12, 0x18]),
        bubble_out: Some([0x88, 0x13, 0x37]),
        bubble_in: Some([0x2d, 0x1c, 0x23]),
        doodles: Some(true),
    },
    Preset {
        name: "Warm Espresso",
        accent: Some([0xfb, 0xbf, 0x24]),
        wp_color: Some([0x1b, 0x16, 0x11]),
        bubble_out: Some([0x78, 0x35, 0x0f]),
        bubble_in: Some([0x2b, 0x24, 0x1d]),
        doodles: Some(true),
    },
    Preset {
        name: "Forest Sage",
        accent: Some([0x34, 0xd3, 0x99]),
        wp_color: Some([0x10, 0x1d, 0x16]),
        bubble_out: Some([0x14, 0x53, 0x2d]),
        bubble_in: Some([0x1d, 0x2d, 0x24]),
        doodles: Some(true),
    },
];

const ACCENT_SWATCHES: &[[u8; 3]] = &[
    [0x1e, 0xe2, 0x89],
    [0x4b, 0x9f, 0xff],
    [0xb6, 0x88, 0xff],
    [0xff, 0x68, 0x97],
    [0xff, 0xa9, 0x44],
    [0x4d, 0xd5, 0xf3],
    [0xf9, 0x73, 0x16],
    [0xca, 0xd2, 0xde],
];

const WP_SWATCHES: &[[u8; 3]] = &[
    [0x0b, 0x14, 0x1a],
    [0x0c, 0x18, 0x26],
    [0x16, 0x11, 0x24],
    [0x1f, 0x12, 0x18],
    [0x14, 0x1f, 0x18],
    [0x1b, 0x16, 0x11],
    [0x18, 0x18, 0x1b],
    [0x0f, 0x17, 0x2a],
];

const OUT_SWATCHES: &[[u8; 3]] = &[
    [0x14, 0x4d, 0x37],
    [0x0c, 0x4a, 0x6e],
    [0x4c, 0x1d, 0x95],
    [0x88, 0x13, 0x37],
    [0x78, 0x35, 0x0f],
    [0x0f, 0x76, 0x6e],
    [0x1d, 0x4e, 0xd8],
    [0x33, 0x41, 0x55],
];

const IN_SWATCHES: &[[u8; 3]] = &[
    [0x24, 0x26, 0x26],
    [0x1b, 0x28, 0x38],
    [0x26, 0x1e, 0x38],
    [0x2d, 0x1c, 0x23],
    [0x1e, 0x2b, 0x24],
    [0x2b, 0x24, 0x1d],
];

fn color_rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

fn swatch_button(
    ui: &mut egui::Ui,
    rgb: [u8; 3],
    selected: bool,
    accent: Color32,
    panel: Color32,
) -> egui::Response {
    let size = 26.0;
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let center = rect.center();
    if selected {
        ui.painter().circle_stroke(center, 12.5, Stroke::new(2.0, accent));
        ui.painter().circle_stroke(center, 10.5, Stroke::new(2.0, panel));
    }
    ui.painter().circle_filled(
        center,
        if selected { 9.0 } else { 10.5 },
        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
    );
    ui.painter().circle_stroke(
        center,
        if selected { 9.0 } else { 10.5 },
        Stroke::new(
            1.0,
            if response.hovered() {
                Color32::from_white_alpha(110)
            } else {
                Color32::from_white_alpha(45)
            },
        ),
    );
    response
}

fn section_divider(ui: &mut egui::Ui, outline: Color32) {
    ui.add_space(6.0);
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, outline),
    );
    ui.add_space(10.0);
}

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, chat_id: &str) {
    let global_palette = app.base_palette;
    let palette = app.chat_palette(chat_id);
    let locale = app.locale;
    let mut theme = app.chat_themes.get(chat_id).cloned().unwrap_or_default();
    let has_override = !theme.is_empty();
    let mut changed = false;

    Frame::new()
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            let room = super::pane::caption_header(ui, vec2(14.0, 8.0));
            let rtl = super::mirror::rtl(ui.ctx());
            super::mirror::horizontal(ui, rtl, |ui| {
                ui.set_min_height(super::conversation::HEADER_ROW);
                ui.add_space(if rtl { room.right } else { room.left });
                let back_label = gettext(locale, "Back");
                if theme::icon_button(
                    ui,
                    Icon::ArrowLeft,
                    18.0,
                    palette.secondary,
                    palette.text,
                    back_label.as_ref(),
                )
                .clicked()
                {
                    app.actions.push(Action::ShowInfo(InfoView::Overview));
                }
                ui.add_space(6.0);
                theme::text(
                    ui,
                    gettext(locale, "Chat theme").as_ref(),
                    theme::semibold(16.0),
                    palette.text,
                );
                ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
                    let reset = ui
                        .add_enabled_ui(has_override, |ui| {
                            theme::pill_button(
                                ui,
                                &palette,
                                gettext(locale, "Reset").as_ref(),
                                false,
                            )
                        })
                        .inner;
                    if reset.clicked() {
                        app.actions.push(Action::ResetChatTheme(chat_id.to_owned()));
                    }
                });
            });
        });

    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, palette.outline),
    );

    egui::ScrollArea::vertical()
        .id_salt(("chat-theme-scroll", chat_id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.0;

                    if let Some(chat) = app.chat(chat_id) {
                        let subtitle = format!("For: {}", app.chat_title(chat));
                        theme::text(ui, &subtitle, theme::regular(12.0), palette.secondary);
                    }

                    // 1. One-click Presets (2-column grid).
                    theme::text(
                        ui,
                        gettext(locale, "Quick presets").as_ref(),
                        theme::medium(12.5),
                        palette.text,
                    );
                    let col_w = ((ui.available_width() - 8.0) / 2.0).max(80.0);
                    for pair in PRESETS.chunks(2) {
                        ui.horizontal(|ui| {
                            for preset in pair {
                                let selected = theme.wallpaper_image.is_none()
                                    && theme.accent == preset.accent
                                    && theme.wallpaper_color == preset.wp_color
                                    && theme.bubble_out == preset.bubble_out
                                    && theme.bubble_in == preset.bubble_in;
                                let (rect, resp) = ui.allocate_exact_size(
                                    vec2(col_w, 34.0),
                                    Sense::click(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let bg = if selected {
                                    palette.accent.gamma_multiply(0.14)
                                } else if resp.hovered() {
                                    palette.surface_hover
                                } else {
                                    palette.surface
                                };
                                let edge = if selected {
                                    palette.accent
                                } else {
                                    palette.outline
                                };
                                ui.painter().rect(
                                    rect,
                                    CornerRadius::same(8),
                                    bg,
                                    Stroke::new(1.0, edge),
                                    egui::StrokeKind::Inside,
                                );
                                let swatch_rect = Rect::from_min_size(
                                    rect.left_center() + vec2(8.0, -9.0),
                                    vec2(18.0, 18.0),
                                );
                                let wp_c = preset.wp_color.map_or(
                                    global_palette.chat,
                                    |[r, g, b]| Color32::from_rgb(r, g, b),
                                );
                                let out_c = preset.bubble_out.map_or(
                                    global_palette.bubble_out,
                                    |[r, g, b]| Color32::from_rgb(r, g, b),
                                );
                                ui.painter().rect_filled(
                                    swatch_rect,
                                    CornerRadius::same(4),
                                    wp_c,
                                );
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        swatch_rect.right_bottom() - vec2(10.0, 8.0),
                                        vec2(8.0, 6.0),
                                    ),
                                    CornerRadius::same(2),
                                    out_c,
                                );
                                ui.painter().text(
                                    swatch_rect.right_center() + vec2(8.0, 0.0),
                                    egui::Align2::LEFT_CENTER,
                                    preset.name,
                                    theme::medium(12.0),
                                    palette.text,
                                );
                                if resp.clicked() {
                                    if preset.accent.is_none()
                                        && preset.wp_color.is_none()
                                        && preset.bubble_out.is_none()
                                        && preset.bubble_in.is_none()
                                    {
                                        app.actions
                                            .push(Action::ResetChatTheme(chat_id.to_owned()));
                                        return;
                                    }
                                    theme.accent = preset.accent;
                                    theme.wallpaper_color = preset.wp_color;
                                    theme.wallpaper_image = None;
                                    theme.bubble_out = preset.bubble_out;
                                    theme.bubble_in = preset.bubble_in;
                                    theme.doodles = preset.doodles;
                                    theme.dim = Some(0.0);
                                    changed = true;
                                }
                            }
                        });
                    }

                    section_divider(ui, palette.outline);

                    // 2. Accent colour (overrides global accent inside this chat).
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Accent colour").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut acc_rgb = theme
                                .accent
                                .unwrap_or_else(|| color_rgb(global_palette.accent));
                            if ui.color_edit_button_srgb(&mut acc_rgb).changed() {
                                theme.accent = Some(acc_rgb);
                                changed = true;
                            }
                            if theme.accent.is_some() {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(gettext(locale, "Global").as_ref())
                                                .font(theme::regular(11.5))
                                                .color(palette.accent),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    theme.accent = None;
                                    changed = true;
                                }
                            } else {
                                theme::text(
                                    ui,
                                    gettext(locale, "Global").as_ref(),
                                    theme::regular(11.5),
                                    palette.secondary,
                                );
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for &rgb in ACCENT_SWATCHES {
                            let selected = theme.accent == Some(rgb);
                            if swatch_button(ui, rgb, selected, palette.accent, palette.panel)
                                .clicked()
                            {
                                theme.accent = Some(rgb);
                                changed = true;
                            }
                        }
                    });

                    section_divider(ui, palette.outline);

                    // 3. Wallpaper background.
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Wallpaper").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mode = if theme.wallpaper_image.is_some() {
                                gettext(locale, "Photo")
                            } else if theme.wallpaper_color.is_some() {
                                gettext(locale, "Solid")
                            } else {
                                gettext(locale, "Global")
                            };
                            theme::text(ui, mode.as_ref(), theme::regular(11.5), palette.accent);
                        });
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for &rgb in WP_SWATCHES {
                            let selected =
                                theme.wallpaper_image.is_none() && theme.wallpaper_color == Some(rgb);
                            if swatch_button(ui, rgb, selected, palette.accent, palette.panel)
                                .clicked()
                            {
                                theme.wallpaper_color = Some(rgb);
                                theme.wallpaper_image = None;
                                changed = true;
                            }
                        }
                        let mut wp_rgb = theme.wallpaper_color.unwrap_or_else(|| color_rgb(palette.chat));
                        if ui.color_edit_button_srgb(&mut wp_rgb).changed() {
                            theme.wallpaper_color = Some(wp_rgb);
                            theme.wallpaper_image = None;
                            changed = true;
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        if theme::pill_button(
                            ui,
                            &palette,
                            gettext(locale, "Choose photo…").as_ref(),
                            false,
                        )
                        .clicked()
                        {
                            app.actions
                                .push(Action::PickChatWallpaperImage(chat_id.to_owned()));
                        }
                        if theme.wallpaper_image.is_some()
                            && theme::pill_button(
                                ui,
                                &palette,
                                gettext(locale, "Remove photo").as_ref(),
                                false,
                            )
                            .clicked()
                        {
                            app.actions
                                .push(Action::RemoveChatWallpaperImage(chat_id.to_owned()));
                        }
                    });

                    let mut doodles = theme.doodles.unwrap_or(app.settings.show_wallpaper);
                    let doodles_enabled = theme.wallpaper_image.is_none();
                    if ui
                        .add_enabled(
                            doodles_enabled,
                            egui::Checkbox::new(
                                &mut doodles,
                                gettext(locale, "Show doodle pattern").as_ref(),
                            ),
                        )
                        .changed()
                    {
                        theme.doodles = Some(doodles);
                        changed = true;
                    }

                    let mut dim_pct = (theme.dim.unwrap_or(0.0).clamp(0.0, 0.8) * 100.0).round() as i32;
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Dimming").as_ref(),
                            theme::regular(12.0),
                            palette.secondary,
                        );
                        if ui
                            .add(
                                egui::Slider::new(&mut dim_pct, 0..=80)
                                    .suffix("%")
                                    .show_value(true),
                            )
                            .changed()
                        {
                            theme.dim = Some(dim_pct as f32 / 100.0);
                            changed = true;
                        }
                    });

                    section_divider(ui, palette.outline);

                    // 4. Outgoing bubble colour (You / Right).
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Your bubble (right)").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut out_rgb = theme
                                .bubble_out
                                .unwrap_or_else(|| color_rgb(palette.bubble_out));
                            if ui.color_edit_button_srgb(&mut out_rgb).changed() {
                                theme.bubble_out = Some(out_rgb);
                                changed = true;
                            }
                            if theme.bubble_out.is_some()
                                && ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(gettext(locale, "Default").as_ref())
                                                .font(theme::regular(11.5))
                                                .color(palette.accent),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                theme.bubble_out = None;
                                changed = true;
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for &rgb in OUT_SWATCHES {
                            let selected = theme.bubble_out == Some(rgb);
                            if swatch_button(ui, rgb, selected, palette.accent, palette.panel)
                                .clicked()
                            {
                                theme.bubble_out = Some(rgb);
                                changed = true;
                            }
                        }
                    });

                    section_divider(ui, palette.outline);

                    // 5. Incoming bubble colour (Peer / Left).
                    ui.horizontal(|ui| {
                        theme::text(
                            ui,
                            gettext(locale, "Peer bubble (left)").as_ref(),
                            theme::medium(12.5),
                            palette.text,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut in_rgb = theme
                                .bubble_in
                                .unwrap_or_else(|| color_rgb(palette.bubble_in));
                            if ui.color_edit_button_srgb(&mut in_rgb).changed() {
                                theme.bubble_in = Some(in_rgb);
                                changed = true;
                            }
                            if theme.bubble_in.is_some()
                                && ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(gettext(locale, "Default").as_ref())
                                                .font(theme::regular(11.5))
                                                .color(palette.accent),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                theme.bubble_in = None;
                                changed = true;
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for &rgb in IN_SWATCHES {
                            let selected = theme.bubble_in == Some(rgb);
                            if swatch_button(ui, rgb, selected, palette.accent, palette.panel)
                                .clicked()
                            {
                                theme.bubble_in = Some(rgb);
                                changed = true;
                            }
                        }
                    });

                    section_divider(ui, palette.outline);
                    theme::text(
                        ui,
                        gettext(
                            locale,
                            "Overrides global theme (accent, bubbles & wallpaper) for this chat. Auto-contrast keeps bubble text readable. Saved locally on this device only.",
                        )
                        .as_ref(),
                        theme::regular(11.5),
                        palette.secondary,
                    );
                });
        });

    if changed {
        app.actions.push(Action::SetChatTheme {
            chat: chat_id.to_owned(),
            theme,
        });
    }
}
