//! Shared Liquid Glass card for the empty chat and call panes.
use std::borrow::Cow;

use egui::{Align, Color32, Id, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::{glass, widgets};
use crate::theme::{self, Icon, Palette};

pub(super) struct Card<'a> {
    pub icon: Option<Icon>,
    pub title: &'a str,
    pub description: &'a str,
    pub footer: &'a str,
    pub actions: &'a [(Id, Icon, Cow<'a, str>)],
}

impl Card<'_> {
    /// Measure at the actual pane width before centring, including translated
    /// labels. A short window scrolls the whole card as one unit.
    pub fn show(&self, ui: &mut Ui, palette: &Palette) -> Option<usize> {
        let pane = ui.available_rect_before_wrap();
        if !pane.is_positive() {
            return None;
        }
        let has_actions = !self.actions.is_empty();
        let has_footer = !self.footer.is_empty();
        let gap = f32::from(glass::FLOAT_GAP);
        let width = (pane.width() - 2.0 * gap).clamp(1.0, 484.0);
        let inner = (width - 56.0).max(1.0);
        let title = widgets::paragraph(
            ui,
            self.title,
            theme::semibold(26.0),
            palette.text,
            inner,
            Align::Center,
        );
        let body = widgets::paragraph(
            ui,
            self.description,
            theme::regular(14.0),
            palette.secondary,
            inner,
            Align::Center,
        );
        let footer = has_footer.then(|| {
            widgets::paragraph(
                ui,
                self.footer,
                theme::regular(12.5),
                palette.secondary,
                (inner - 19.0).max(1.0),
                Align::Center,
            )
        });
        let columns = if inner >= 336.0 {
            4
        } else if inner >= 168.0 {
            2
        } else {
            1
        };
        let columns = columns.min(self.actions.len()).max(1);
        let cell = (inner / columns as f32).min(if columns == 1 { inner } else { 100.0 });
        let labels: Vec<_> = self
            .actions
            .iter()
            .map(|(_, _, name)| {
                widgets::paragraph(
                    ui,
                    name,
                    theme::regular(12.0),
                    palette.secondary,
                    (cell - 6.0).max(1.0),
                    Align::Center,
                )
            })
            .collect();
        let row_height = |row: &[widgets::Line]| {
            48.0 + 8.0 + row.iter().map(|label| label.size().y).fold(0.0, f32::max)
        };
        let actions_h = if has_actions {
            labels.chunks(columns).map(row_height).sum::<f32>()
                + 16.0 * (labels.len().div_ceil(columns) - 1) as f32
        } else {
            0.0
        };
        let mark_y = 28.0 + 32.0;
        let title_top = mark_y + 32.0 + 14.0;
        let body_top = title_top + title.size().y + 8.0;
        let actions_top = body_top + body.size().y + if has_actions { 26.0 } else { 0.0 };
        let divider = actions_top + actions_h + if has_footer { 20.0 } else { 0.0 };
        let footer_top = divider + if has_footer { 16.0 } else { 0.0 };
        let height = if let Some(footer) = &footer {
            footer_top + footer.size().y + 20.0
        } else {
            actions_top + actions_h + 28.0
        };
        let salt = self.actions.first().map_or_else(
            || Id::unique(("welcome-card-title", self.title)),
            |(id, _, _)| Id::unique(("welcome-card", *id)),
        );
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let top = ui.cursor().top() + ((pane.height() - height) * 0.5).max(gap);
                let cx = pane.center().x;
                let card = Rect::from_min_size(pos2(cx - width * 0.5, top), vec2(width, height));
                ui.expand_to_include_rect(card.expand2(vec2(0.0, gap)));
                let plate = glass::Plate::begin(ui, glass::Surface::Welcome);
                plate.finish(ui, palette, card);

                let mark = pos2(cx, top + mark_y);
                if let Some(icon) = self.icon {
                    let tile = Rect::from_center_size(mark, Vec2::splat(64.0));
                    ui.painter()
                        .rect_filled(tile, 18.0, palette.accent.gamma_multiply(0.18));
                    ui.painter().rect_stroke(
                        tile,
                        18.0,
                        (1.0, palette.accent.gamma_multiply(0.48)),
                        egui::StrokeKind::Inside,
                    );
                    theme::paint_icon(ui, icon, tile, 32.0, palette.accent);
                } else {
                    theme::mark(ui, mark, 64.0);
                }
                let paint = |line: &widgets::Line, x: f32, y: f32, color| {
                    let origin = pos2(x - line.galley.rect.center().x, y - line.galley.rect.top());
                    ui.painter().galley(origin, line.galley.clone(), color);
                };
                paint(&title, cx, top + title_top, palette.text);
                paint(&body, cx, top + body_top, palette.secondary);
                let mut y = top + actions_top;
                for (r, row) in labels.chunks(columns).enumerate() {
                    for (c, label) in row.iter().enumerate() {
                        let index = r * columns + c;
                        let (id, icon, ref name) = self.actions[index];
                        let x = cx + (c as f32 + 0.5 - row.len() as f32 * 0.5) * cell;
                        let button = Rect::from_center_size(pos2(x, y + 24.0), Vec2::splat(48.0));
                        let response = ui
                            .interact(button, id, Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                name.as_ref(),
                            )
                        });
                        theme::reveal_focus(&response);
                        theme::focus_outline(ui, id, button, 24.0);
                        let hover = response.hovered() || response.has_focus();
                        ui.painter().circle_filled(
                            button.center(),
                            24.0,
                            Color32::from_white_alpha(if hover { 44 } else { 22 }),
                        );
                        ui.painter().circle_stroke(
                            button.center(),
                            24.0,
                            Stroke::new(
                                1.0,
                                if hover {
                                    palette.accent
                                } else {
                                    Color32::from_white_alpha(62)
                                },
                            ),
                        );
                        theme::paint_icon(ui, icon, button, 20.0, palette.text);
                        paint(label, x, button.bottom() + 8.0, palette.secondary);
                        if response.clicked() {
                            clicked = Some(index);
                        }
                    }
                    y += row_height(row) + 16.0;
                }
                if let Some(footer) = &footer {
                    ui.painter().hline(
                        card.shrink(28.0).x_range(),
                        top + divider,
                        (1.0, Color32::from_white_alpha(38)),
                    );
                    let lock = pos2(
                        cx - (footer.size().x + 19.0) * 0.5 + 6.5,
                        top + footer_top + footer.size().y * 0.5,
                    );
                    theme::paint_icon(
                        ui,
                        Icon::Lock,
                        Rect::from_center_size(lock, Vec2::splat(13.0)),
                        13.0,
                        palette.secondary,
                    );
                    paint(footer, cx + 9.5, top + footer_top, palette.secondary);
                }
            });
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_wrap_in_a_narrow_pane_and_still_click() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let palette = Palette::liquid_glass([77, 213, 243]);
        let actions = ["New chat", "Add contact", "New call", "Settings"]
            .map(|label| (Id::unique(label), Icon::PhonePlus, Cow::Borrowed(label)));
        let card = Card {
            icon: Some(Icon::Video),
            title: "Niwami",
            description: "Call contacts by voice or video, or select a call from the list.",
            footer: "Your personal calls are end-to-end encrypted",
            actions: &actions,
        };
        let draw = |width, events| {
            let mut clicked = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 680.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    clicked = card.show(ui, &palette);
                },
            );
            output.textures_delta.clear();
            clicked
        };
        let button = |i: usize| ctx.read_response(actions[i].0).unwrap().rect;
        draw(640.0, vec![]);
        assert_eq!(button(0).top(), button(3).top());
        // read_response can still return the previous pass just after a resize.
        draw(320.0, vec![]);
        draw(320.0, vec![]);
        assert!(button(0).bottom() < button(2).top());
        assert_eq!(button(0).left(), button(2).left());
        let pos = button(2).center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(320.0, vec![egui::Event::PointerMoved(pos), press(true)]);
        assert_eq!(draw(320.0, vec![press(false)]), Some(2));
    }
}
