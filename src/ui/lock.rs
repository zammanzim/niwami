//! The privacy lock screen: chats and dialogs are left undrawn behind a
//! frozen full-window blur. No hover-to-peek is shown; pressing Ctrl+L
//! (Cmd+L on macOS) reveals the password form over the blur.

use egui::{Align, Color32, CornerRadius, Frame, Key, Layout, Margin, Modifiers, Sense, Stroke, vec2};

use crate::app::App;
use crate::app_lock::Forgetting;
use crate::bidi::{ResponseExt as _, TextEditExt as _};
use crate::i18n::gettext;
use crate::model::Action;
use crate::theme::{self, Icon};

/// The password field, which takes the keyboard as the form appears.
pub const PASSWORD_ID: &str = "app-lock-password";

/// Tracks whether the previous frame was locked so unlock clears the blur copy.
pub(super) fn was_locked_id() -> egui::Id {
    egui::Id::unique("privacy-blur-was-locked")
}

/// Captures the live window into the frozen full-blur buffer on the frame Ctrl+L locks.
pub(super) fn capture_blur(ctx: &egui::Context) {
    let rect = ctx.content_rect();
    egui::Area::new(egui::Id::unique("privacy-blur-capture"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(false)
        .show(ctx, |ui| {
            let (area, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            ui.painter().add(super::glass::capture_privacy_blur(area));
        });
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    keys(app, ctx);
    let palette = app.palette;
    let rect = ctx.content_rect();
    let blur_ready = super::glass::privacy_blur_ready();
    let prompt_open = app.app_lock.prompt_open;
    if !prompt_open && let Some(focused) = ctx.memory(|memory| memory.focused()) {
        ctx.memory_mut(|memory| memory.surrender_focus(focused));
    }
    egui::Area::new(egui::Id::unique("privacy-blur-lock"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            // Absorb all pointer input so nothing reaches behind the lock.
            let (area, _) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
            if blur_ready {
                ui.painter().add(super::glass::draw_privacy_blur(area));
                ui.painter()
                    .rect_filled(area, 0.0, palette.window.gamma_multiply(0.32));
            } else {
                ui.painter().rect_filled(area, 0.0, palette.window);
            }
            if !prompt_open {
                blur_badge(app, ui, area);
            } else {
                prompt_card(app, ui, area, blur_ready);
            }
        });
}

fn blur_badge(app: &App, ui: &mut egui::Ui, area: egui::Rect) {
    let palette = app.palette;
    let locale = app.locale;
    let hint = super::keys::label(&gettext(locale, "Press Ctrl+L to unlock"));
    let fill = palette.panel.gamma_multiply(0.76);
    let stroke = if palette.dark {
        Stroke::new(1.0, Color32::from_white_alpha(48))
    } else {
        Stroke::new(1.0, palette.outline)
    };
    let mut badge_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    badge_ui.vertical_centered(|ui| {
        ui.add_space(((area.height() - 116.0) / 2.0).max(0.0));
        Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(22))
            .inner_margin(Margin::symmetric(28, 22))
            .shadow(egui::epaint::Shadow {
                offset: [0, 14],
                blur: 36,
                spread: 0,
                color: palette.shadow,
            })
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    theme::icon(ui, Icon::Lock, 26.0, palette.text);
                    theme::text(
                        ui,
                        gettext(locale, "Locked"),
                        theme::semibold(16.0),
                        palette.text,
                    );
                    theme::text(ui, &hint, theme::regular(13.0), palette.secondary);
                });
            });
    });
}

fn prompt_card(app: &mut App, ui: &mut egui::Ui, area: egui::Rect, blur_ready: bool) {
    let palette = app.palette;
    let locale = app.locale;
    let width = 360.0_f32.min((area.width() - 32.0).max(0.0));
    let fill = if blur_ready {
        palette.panel.gamma_multiply(0.92)
    } else {
        palette.panel
    };
    let stroke = if palette.dark {
        Stroke::new(1.0, Color32::from_white_alpha(52))
    } else {
        Stroke::new(1.0, palette.outline)
    };
    let mut overlay_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .layout(Layout::top_down(Align::Center)),
    );
    overlay_ui.add_space(((area.height() - 300.0) / 2.0).max(24.0));
    Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(22))
        .inner_margin(Margin::same(28))
        .shadow(egui::epaint::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: palette.shadow,
        })
        .show(&mut overlay_ui, |ui| {
            ui.set_width((width - 56.0).max(0.0));
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let (logo, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                theme::mark(ui, logo.center(), 44.0);
                theme::text(
                    ui,
                    gettext(locale, "Niwami is locked"),
                    theme::semibold(18.0),
                    palette.text,
                );
            });
            ui.add_space(10.0);
            match app.app_lock.forgetting {
                Forgetting::No => password(app, ui),
                Forgetting::Confirming => confirm_unlink(app, ui),
                Forgetting::Unlinking => {
                    let label = gettext(locale, "Unlinking this computer…");
                    super::login::busy(ui, palette.accent, &label);
                }
            }
        });
}

/// Only quitting, closing the window, toggling the unlock prompt with Ctrl+L,
/// and dismissing with Escape work while locked.
fn keys(app: &mut App, ctx: &egui::Context) {
    let prompt_open = app.app_lock.prompt_open;
    let confirming = app.app_lock.forgetting == Forgetting::Confirming;
    let checking = app.app_lock.checking();
    ctx.input_mut(|input| {
        if super::keys::take_quit(input) {
            app.actions.push(Action::Quit);
        }
        if input.consume_key(Modifiers::COMMAND, Key::W) {
            app.actions.push(Action::CloseWindow);
        }
        let toggle_key = input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::L)
            || input.consume_key(Modifiers::COMMAND, Key::L);
        if toggle_key && !prompt_open {
            app.actions.push(Action::SetUnlockPrompt(true));
        }
        if confirming && input.consume_key(Modifiers::NONE, Key::Escape) {
            app.actions.push(Action::ForgotAppPassword(false));
        } else if prompt_open && !checking && input.consume_key(Modifiers::NONE, Key::Escape) {
            app.actions.push(Action::SetUnlockPrompt(false));
        }
    });
}

fn password(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    theme::paragraph(
        ui,
        gettext(locale, "Enter your password to unlock."),
        theme::regular(13.5),
        palette.secondary,
    );
    let id = egui::Id::unique(PASSWORD_ID);
    // TextEdit surrenders focus on Enter; take the key before drawing it.
    let mut submit = ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    let checking = app.app_lock.checking();
    let hint = gettext(locale, "Password");
    let field = ui
        .add_enabled(
            !checking,
            super::widgets::one_line(&mut app.app_lock.entry)
                .id(id)
                .password(true)
                .bidi_hint_text(ui, &*hint, egui::FontSelection::Default)
                .desired_width(f32::INFINITY),
        )
        .bidi_hint(&hint);
    if ui.memory(|memory| memory.focused().is_none()) && !checking {
        field.request_focus();
    }
    if let Some(wait) = app.app_lock.wait_left() {
        let seconds = wait.as_secs_f32().ceil().max(1.0) as u64;
        let text = gettext(
            locale,
            "Too many wrong passwords. Try again in {seconds} s.",
        )
        .replace("{seconds}", &seconds.to_string());
        theme::paragraph(ui, text, theme::regular(13.0), palette.danger);
        ui.ctx()
            .request_repaint_after(wait.min(std::time::Duration::from_millis(250)));
    } else if app.app_lock.wrong {
        theme::paragraph(
            ui,
            gettext(locale, "Wrong password. Try again."),
            theme::regular(13.0),
            palette.danger,
        );
    }
    ui.add_space(4.0);
    let ready = app.app_lock.can_try();
    if checking {
        theme::spinner(ui, 20.0, palette.accent);
    } else {
        submit |= ui
            .add_enabled_ui(ready, |ui| {
                theme::pill_button(ui, &palette, &gettext(locale, "Unlock"), true)
            })
            .inner
            .clicked();
    }
    if submit && ready {
        app.actions.push(Action::UnlockApp);
    }
    ui.add_space(10.0);
    if theme::link(
        ui,
        gettext(locale, "Forgot password? Unlink this computer"),
        theme::regular(13.0),
        palette.accent,
    )
    .clicked()
    {
        app.actions.push(Action::ForgotAppPassword(true));
    }
}

fn confirm_unlink(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    theme::text(
        ui,
        gettext(locale, "Unlink this computer?"),
        theme::semibold(16.0),
        palette.text,
    );
    theme::paragraph(
        ui,
        gettext(
            locale,
            "Without the password, the only way back in is to unlink. This removes the device from WhatsApp, deletes the chats stored here, and turns the app lock off. You can link again with a new code.",
        ),
        theme::regular(13.5),
        palette.text,
    );
    ui.add_space(10.0);
    super::mirror::horizontal(ui, locale.rtl(), |ui| {
        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
            if super::dialogs::danger_button(ui, app, &gettext(locale, "Unlink")).clicked() {
                app.actions.push(Action::UnlinkLockedApp);
            }
            if theme::pill_button(ui, &palette, &gettext(locale, "Cancel"), false).clicked() {
                app.actions.push(Action::ForgotAppPassword(false));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the lock screen's keys on one Q press.
    fn press_q(modifiers: Modifiers) -> (Vec<Action>, bool) {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let ctx = egui::Context::default();
        let mut survived = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::Q,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |ui| {
                keys(&mut app, ui.ctx());
                survived = ui.ctx().input(|input| {
                    input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::Key { key: Key::Q, .. }))
                });
            },
        );
        output.textures_delta.clear();
        (std::mem::take(&mut app.actions), survived)
    }

    /// Ctrl+Q quits the locked app, but Ctrl+Alt+Q / AltGr+Q stays for the
    /// password field.
    #[test]
    fn alt_q_types_in_the_password_but_ctrl_q_quits() {
        for command in [
            Modifiers::COMMAND,
            Modifiers::CTRL | Modifiers::COMMAND,
            Modifiers::MAC_CMD | Modifiers::COMMAND,
        ] {
            let (actions, survived) = press_q(command);
            assert!(actions.iter().any(|a| matches!(a, Action::Quit)));
            assert!(!survived);
            let (actions, survived) = press_q(command | Modifiers::ALT);
            assert!(!actions.iter().any(|a| matches!(a, Action::Quit)));
            assert!(survived);
        }
    }
}
