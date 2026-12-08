//! Game launch, install, and third-party launcher requests arriving from
//! outside the main window (URLs, shortcuts, CLI flags, quick launcher, and
//! system tray), including Viewer mode guards.

use std::sync::Arc;

use gpui_kit::App;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use irori_core::GameId;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, nav};
use parking_lot::Mutex;

use crate::{AppHandles, open_main_window, shell, stores};

pub(crate) fn blocked_by_viewer_mode(app: &Arc<Mutex<AppHandles>>, cx: &mut App) -> bool {
    if !irori_ui::models::viewer_mode(cx) {
        return false;
    }
    open_main_window(app, cx);
    if let Some(handle) = app.lock().window {
        let _ = handle.update(cx, |_, window, cx| {
            window.defer(cx, shell::notify_viewer_mode_blocked)
        });
    }
    true
}

/// Open a third-party launcher Irori set up (its shortcut, `--open-launcher`,
/// `irori://launcher/<id>`). A failure becomes a notice.
pub(crate) fn open_launcher(id: &str, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    let backend = irori_ui::backend(cx);
    let Some(launcher) = irori_launchers::LauncherKind::from_id(id) else {
        tracing::warn!("no launcher is called {id}");
        return;
    };
    let Some(store) = stores::LAUNCHERS.get().cloned() else {
        return;
    };
    let b = backend.clone();
    backend.spawn(async move {
        if let Err(e) = store.open(launcher).await {
            let name = launcher.display_name();
            b.bus.notice(
                irori_core::Notice::new(
                    irori_core::NoticeLevel::Error,
                    format!("{name} didn't open"),
                )
                .message(format!("{e:#}"))
                .keys(
                    "shell.notice.launcher_open_failed",
                    None,
                    &[("launcher", name)],
                ),
            );
        }
    });
}

/// A link can come from any web page or program, and playing runs the game's
/// before-launch script: an installed game starts only when the user agrees.
pub(crate) fn confirm_link_launch(id: GameId, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    let Some(game) = irori_ui::backend(cx).game(&id).filter(|g| g.is_installed) else {
        launch_from_outside(id, app, cx);
        return;
    };
    open_main_window(app, cx);
    let window = app.lock().window;
    let Some(handle) = window else {
        return;
    };
    let app = app.clone();
    let heading = t_args("shell.link_launch.title", &[("title", &game.title)]);
    let _ = handle.update(cx, |_, window, cx| {
        window.defer(cx, move |window, cx| {
            // A page opening a link in a loop must not pile up prompts, or
            // cover a question the user is already answering.
            if window.has_active_dialog(cx) {
                return;
            }
            window.open_alert_dialog(cx, move |alert, _, _| {
                let (id, app) = (id.clone(), app.clone());
                alert
                    .title(heading.clone())
                    .description(t("shell.link_launch.body"))
                    .confirm()
                    .ok_text(t("shell.link_launch.confirm"))
                    .on_ok(move |_, _, cx| {
                        // This runs inside the window's update, which
                        // `launch_from_outside` needs for itself.
                        let (id, app) = (id.clone(), app.clone());
                        cx.defer(move |cx| launch_from_outside(id, &app, cx));
                        true
                    })
            });
        })
    });
}

/// Launch requested by a URL, shortcut or the tray.
pub(crate) fn launch_from_outside(id: GameId, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    // Steam shortcuts may name a game that isn't installed yet: offer the
    // install instead of failing to launch.
    if irori_ui::backend(cx)
        .game(&id)
        .is_some_and(|g| !g.is_installed && g.installable)
    {
        offer_install(id, app, cx);
        return;
    }
    let hide = irori_ui::backend(cx)
        .settings
        .app()
        .hide_window_on_protocol_launch;
    let window = app.lock().window;
    match window {
        Some(handle) if !hide => {
            let _ = handle.update(cx, |_, window, cx| shell::launch_game(id, window, cx));
        }
        _ => {
            let b = irori_ui::backend(cx);
            let launch_id = id.clone();
            let task = irori_ui::run(
                cx,
                async move { b.launch(&launch_id, None, Vec::new()).await },
            );
            let app = app.clone();
            cx.spawn(async move |cx| {
                if let Err(e) = task.await {
                    tracing::error!("launch failed: {e:#}");
                    // Nothing else would tell the user: no window shows.
                    cx.update(|cx| show_launch_error(id, e, &app, cx));
                }
            })
            .detach();
        }
    }
}

/// Bring the window up to explain a launch that failed while it was hidden,
/// with the same fixes the game page offers.
fn show_launch_error(id: GameId, e: anyhow::Error, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    open_main_window(app, cx);
    let window = app.lock().window;
    let Some(handle) = window else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        window.defer(cx, move |window, cx| {
            if !irori_ui::save_conflict::resolve_launch_error(
                &id,
                Default::default(),
                &e,
                window,
                cx,
            ) {
                window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("shell.launch_failed")),
                    cx,
                );
            }
        })
    });
}

/// Show a game that isn't installed with its install options: its commands
/// in Big Picture, else its page with the install sheet.
fn offer_install(id: GameId, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    open_main_window(app, cx);
    if nav::navigator(cx).read(cx).current() == &Route::BigPicture {
        irori_bigpicture::show_game(id, cx);
        return;
    }
    nav::navigate(Route::Game(id.clone()), cx);
    let window = app.lock().window;
    if let Some(handle) = window {
        let _ = handle.update(cx, |_, window, cx| {
            irori_game::open_install_sheet(id, window, cx)
        });
    }
}
