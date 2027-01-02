//! Shell-level route, launch, install, glass, and Viewer-mode action helpers.

use gpui_kit::{App, SharedString, Window};
use irori_core::{GameId, Runner, StatusKind};
use irori_ui::glass::{self, Glass};
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::Route;

use super::notices::with_dismiss_action;

/// The glass the window should have on `route`, fullscreen aside. Big Picture
/// covers the screen with its own art, so it is opaque.
pub fn initial_glass(route: &Route, cx: &App) -> Glass {
    if matches!(route, Route::BigPicture) {
        Glass::Opaque
    } else {
        glass::resolve(models(cx).settings.read(cx).app.ui.translucency, cx)
    }
}

struct ViewerModeBlockedNote;

/// Notify the user that Viewer mode blocked a launch or install action, with a
/// one-click button to exit Viewer mode immediately.
pub fn notify_viewer_mode_blocked(window: &mut Window, cx: &mut App) {
    let toast = irori_ui::toast::Toast::info(t("shell.viewer_mode.blocked_body"))
        .id::<ViewerModeBlockedNote>()
        .title(t("shell.viewer_mode.blocked_title"));
    with_dismiss_action(
        toast,
        "viewer-mode-exit-notice",
        t("shell.viewer_mode.exit_action"),
        false,
        |_, cx| irori_ui::models::set_viewer_mode(false, cx),
    )
    .push(window, cx);
}

/// Resolve a launch failure via the save-conflict/fix sheet, or push an error
/// toast. Returns `true` when an interactive recovery sheet was shown.
pub(crate) fn report_launch_error(
    id: &GameId,
    e: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if irori_ui_dialogs::save_conflict::resolve_launch_error(id, Default::default(), e, window, cx)
    {
        return true;
    }
    irori_ui::toast::Toast::error(format!("{e:#}"))
        .title(t("shell.launch_failed"))
        .push(window, cx);
    false
}

/// If Viewer mode is active, notify the user with a one-click exit button and
/// return `true` so the caller aborts the launch or install.
pub(crate) fn block_in_viewer_mode(window: &mut Window, cx: &mut App) -> bool {
    if !irori_ui::models::viewer_mode(cx) {
        return false;
    }
    notify_viewer_mode_blocked(window, cx);
    true
}

/// Install a game, refusing with a notice when Viewer mode is active.
pub fn install_game(id: GameId, window: &mut Window, cx: &mut App) {
    if block_in_viewer_mode(window, cx) {
        return;
    }
    irori_game::ops::install(&id, window, cx);
}

/// Launch a game, reporting failures as a notification.
pub fn launch_game(id: GameId, window: &mut Window, cx: &mut App) {
    if block_in_viewer_mode(window, cx) {
        return;
    }
    let b = irori_ui::backend(cx);
    let busy = models(cx)
        .statuses
        .read(cx)
        .kind(&id)
        .is_some_and(StatusKind::is_busy);
    if busy {
        return;
    }
    if irori_ui::hooks::before_launch(&id, &irori_services::LaunchParams::default(), window, cx) {
        return;
    }
    if id.runner == irori_core::Runner::Steam {
        irori_game::ops::play(&id, None, window, cx).detach();
        return;
    }
    irori_ui::ambient_media::hold_for_launch(id.clone(), cx);
    let launch_id = id.clone();
    let task = irori_ui::run(
        cx,
        async move { b.launch(&launch_id, None, Vec::new()).await },
    );
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    report_launch_error(&id, &e, window, cx);
                });
            }
        })
        .detach();
}

/// Default route at startup: the welcome flow until the user finished or
/// skipped it, else the library.
pub fn initial_route(cx: &App) -> Route {
    if irori_core::platform::in_standalone_session() {
        Route::BigPicture
    } else if wants_onboarding(cx) {
        Route::Onboarding
    } else {
        Route::Library
    }
}

pub(super) fn wants_onboarding(cx: &App) -> bool {
    let has_sideload = models(cx)
        .library
        .read(cx)
        .snapshot
        .count(&Runner::Sideload)
        > 0;
    irori_onboarding::should_show_onboarding(cx) && !has_sideload
}

/// Whether a game exiting should bring Irori's window to the front: when
/// this game minimized it on launch, or while Big Picture is open.
pub(super) fn should_activate_on_exit(
    minimized_for: Option<&GameId>,
    exited: &GameId,
    route: &Route,
) -> bool {
    minimized_for == Some(exited) || *route == Route::BigPicture
}

/// Key for the page entrance animation. Switching between sections inside
/// Settings reuses one key so the Settings sidebar stays steady.
pub(super) fn page_transition_key(route: &Route) -> SharedString {
    if route.section() == "settings" {
        "page:settings".into()
    } else {
        format!("page:{route:?}").into()
    }
}

/// Where to go once the stores have loaded, if not where the user is.
pub(super) fn route_once_loaded(current: &Route, wants_onboarding: bool) -> Option<Route> {
    (*current == Route::Onboarding && !wants_onboarding).then_some(Route::Library)
}
