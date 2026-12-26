//! Controller management, button remapping, calibration/tester, and instant
//! replay settings panels.
//!
//! Public seam:
//! - [`init`] registers the scoped `settings.` translation catalogs.
//! - [`controllers_panel_view`], [`button_map_panel_view`],
//!   [`controller_test_panel_handle`], and [`replay_panel_view`] build views and
//!   handles wired into [`irori_ui::hooks::Hooks`].

pub mod controller_map;
pub mod controllers;
pub mod replay;
mod steam_guide_panel;

use std::rc::Rc;
use std::sync::Once;

use gpui_kit::{AnyView, App, AppContext as _, Window};
use irori_core::GameId;
use irori_ui::hooks::{ButtonMapMode, ControllerTestHandle};

pub use controller_map::ButtonMapPanel;
pub use controllers::ControllersPanel;
pub use replay::ReplayPanel;

/// Register the `settings.` translations used by the controller and replay panels.
pub fn init(_cx: &mut App) {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    });
}

/// Build the connected-controllers panel for [`irori_ui::hooks::Hooks`].
pub fn controllers_panel_view(_window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(ControllersPanel::new).into()
}

/// Build a [`ButtonMapPanel`] in `Overview`, `Games`, or `Test` mode.
pub fn button_map_panel_view(mode: ButtonMapMode, window: &mut Window, cx: &mut App) -> AnyView {
    match mode {
        ButtonMapMode::Devices => cx.new(|cx| ButtonMapPanel::new_devices(window, cx)).into(),
        ButtonMapMode::Navigation => cx
            .new(|cx| ButtonMapPanel::new_navigation(window, cx))
            .into(),
        ButtonMapMode::Overview => cx.new(|cx| ButtonMapPanel::new_overview(window, cx)).into(),
        ButtonMapMode::Games => cx.new(|cx| ButtonMapPanel::new_games(window, cx)).into(),
        ButtonMapMode::Test => cx.new(|cx| ButtonMapPanel::new_test(window, cx)).into(),
    }
}

/// Build a live controller tester panel with an opaque telemetry toggle handle.
pub fn controller_test_panel_handle(window: &mut Window, cx: &mut App) -> ControllerTestHandle {
    let entity = cx.new(|cx| ButtonMapPanel::new_test(window, cx));
    let view = entity.clone().into();
    ControllerTestHandle {
        view,
        set_telemetry_active: Rc::new(move |active, cx| {
            entity.update(cx, |p, cx| p.set_telemetry_active(active, cx));
        }),
    }
}

/// Build the instant replay settings panel for global (`None`) or per-game (`Some`) scope.
pub fn replay_panel_view(game_id: Option<GameId>, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| ReplayPanel::new(game_id, window, cx)).into()
}

/// Build the Big Screen toggle for Steam's Home button focus and global overlay.
pub fn steam_guide_overlay_panel_view(window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| steam_guide_panel::SteamGuideOverlayPanel::new(window, cx))
        .into()
}

#[cfg(test)]
pub(crate) fn lock_test_settings() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod ui_tests;
