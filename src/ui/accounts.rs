//! Our profile avatar at the foot of the navigation rail.
//!
//! Niwami runs in single-account mode, so multi-account switching and login
//! account management are intentionally disabled. Clicking the avatar opens
//! Settings.

use crate::app::App;
use crate::bidi::ResponseExt as _;
use crate::i18n::gettext;
use crate::model::Action;

use super::widgets;

/// Stable id of the avatar button, for tests and the demo.
pub fn button_id() -> egui::Id {
    egui::Id::unique("account-switcher")
}

/// Our avatar button at the foot of the navigation rail. Clicking opens Settings.
pub fn avatar_button(app: &mut App, ui: &mut egui::Ui, size: f32) -> egui::Response {
    let palette = app.palette;
    let me = app.me.clone().unwrap_or_default();
    let name = app
        .me_name
        .clone()
        .unwrap_or_else(|| gettext(app.locale, "You").into_owned());
    let picture = app.avatar(&me);
    let label = gettext(app.locale, "Settings");
    let response = ui
        .push_id(button_id(), |ui| {
            widgets::clickable_avatar(ui, &palette, &name, &me, size, picture.as_deref(), &label)
        })
        .inner;
    #[cfg(any(test, feature = "demo"))]
    super::focus::name_button(ui.ctx(), &label, response.id);
    let tooltip = match &app.me_about {
        Some(about) => format!("{name}\n{about}"),
        None => name,
    };
    let response = response
        .bidi_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        app.actions.push(Action::ToggleSettings);
    }
    response
}

/// Multi-account choices on the login screen are disabled in single-account mode.
pub fn login_choices(_app: &mut App, _ui: &mut egui::Ui) {}

/// Multi-account corner switcher is disabled in single-account mode.
pub fn corner(_app: &mut App, _ctx: &egui::Context) {}
