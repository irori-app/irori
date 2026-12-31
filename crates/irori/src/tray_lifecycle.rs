//! System tray startup, live icon-mode switching, replay clip menu sync, and
//! Light/Dark theme tracking for Linux (`ksni`) and Windows/macOS (`tray_native`).

use std::sync::Arc;

use futures::channel::mpsc;
use gpui_kit::App;
use irori_services::Backend;
use irori_settings_schema::TrayIconMode;
use irori_ui::models::models;
use parking_lot::Mutex;

#[cfg(not(target_os = "linux"))]
use crate::menu_theme;
#[cfg(target_os = "linux")]
use crate::open_main_window;
#[cfg(not(target_os = "linux"))]
use crate::tray_recent::push_initial_tray_games;
use crate::tray_recent::watch_recent_for_tray;
#[cfg(target_os = "linux")]
use crate::tray_recent::{resolve_tray_pair, tray_game_specs};
use crate::{AppHandles, ShellCommand, tray};

#[cfg(target_os = "linux")]
pub(crate) fn start_tray(
    backend: &Backend,
    tx: mpsc::UnboundedSender<ShellCommand>,
    app: Arc<Mutex<AppHandles>>,
    cx: &mut App,
) {
    use std::cell::RefCell;
    use std::rc::Rc;

    struct TrayLifecycle {
        mode: TrayIconMode,
        generation: u64,
        icon_rev: u64,
        starting: bool,
    }
    impl TrayLifecycle {
        fn next_rev(&mut self) -> u64 {
            self.icon_rev = self.icon_rev.wrapping_add(1);
            self.icon_rev
        }
    }

    let initial = backend.settings.app().tray_icon_mode();
    let state = Rc::new(RefCell::new(TrayLifecycle {
        mode: initial,
        generation: 0,
        icon_rev: 0,
        starting: false,
    }));

    let spawn_tray =
        {
            let (state, app, tx) = (state.clone(), app.clone(), tx.clone());
            move |mode: TrayIconMode, open_window_on_unavailable: bool, cx: &mut App| {
                let my_gen = {
                    let mut s = state.borrow_mut();
                    s.generation = s.generation.wrapping_add(1);
                    s.starting = true;
                    s.generation
                };
                let tx = tx.clone();
                let dark = gpui_kit::component::ActiveTheme::theme(cx).is_dark();
                let task = irori_ui::state::run_infallible(cx, async move {
                    tray::start(tx, mode, dark).await
                });
                let (state, app) = (state.clone(), app.clone());
                cx.spawn(async move |cx| {
                    let Some(Some(handle)) = task.await else {
                        cx.update(|cx| {
                            let mut s = state.borrow_mut();
                            if s.generation == my_gen {
                                s.starting = false;
                            }
                            if open_window_on_unavailable {
                                open_main_window(&app, cx);
                            }
                        });
                        return;
                    };
                    cx.update(|cx| {
                        let b = irori_ui::backend(cx);
                        let stale_or_off = {
                            let mut s = state.borrow_mut();
                            if s.generation != my_gen || s.mode == TrayIconMode::Off {
                                true
                            } else {
                                s.starting = false;
                                false
                            }
                        };
                        if stale_or_off {
                            b.spawn(async move { tray::stop(&handle).await });
                            return;
                        }
                        app.lock().tray = Some(handle.clone());
                        let desired = state.borrow().mode;
                        if desired != mode {
                            let rev = state.borrow_mut().next_rev();
                            let h = handle.clone();
                            b.spawn(async move { tray::set_icon(&h, desired, rev).await });
                        }
                        let replay = crate::active_replay_title(&b).is_some();
                        let (h, b_work) = (handle.clone(), b.clone());
                        b.spawn(async move {
                            let (recent, favorites) = irori_core::task::spawn_blocking(move || {
                                let (recent_specs, fav_specs) = tray_game_specs(&b_work);
                                resolve_tray_pair(recent_specs, fav_specs)
                            })
                            .await
                            .unwrap_or_default();
                            tray::set_games(&h, recent, favorites).await;
                            tray::set_replay(&h, replay).await;
                        });
                    });
                })
                .detach();
            }
        };

    watch_replay_for_tray(app.clone(), cx);
    watch_recent_for_tray(app.clone(), cx);
    watch_theme_for_tray(app.clone(), cx);

    if initial != TrayIconMode::Off {
        spawn_tray(initial, true, cx);
    }

    let settings = models(cx).settings.clone();
    let observed = settings.clone();
    let last_lang = std::rc::Rc::new(std::cell::RefCell::new(
        backend.settings.app().ui_language.clone(),
    ));
    cx.observe(&observed, move |_, cx| {
        let app_settings = settings.read(cx).app.clone();
        let next = app_settings.tray_icon_mode();
        if last_lang.borrow().as_str() != app_settings.ui_language {
            *last_lang.borrow_mut() = app_settings.ui_language.clone();
            if let Some(handle) = app.lock().tray.clone() {
                irori_ui::backend(cx).spawn(async move { tray::refresh_language(&handle).await });
            }
        }
        if next == state.borrow().mode {
            return;
        }
        state.borrow_mut().mode = next;
        let b = irori_ui::backend(cx);
        if next == TrayIconMode::Off {
            let mut s = state.borrow_mut();
            s.generation = s.generation.wrapping_add(1);
            s.starting = false;
            drop(s);
            if let Some(old) = app.lock().tray.take() {
                b.spawn(async move { tray::stop(&old).await });
            }
            return;
        }
        if let Some(handle) = app.lock().tray.clone() {
            let rev = state.borrow_mut().next_rev();
            b.spawn(async move { tray::set_icon(&handle, next, rev).await });
        } else if !state.borrow().starting {
            spawn_tray(next, false, cx);
        }
    })
    .detach();
}

/// Offer "Save clip" in the tray while the replay buffer records. It starts
/// and stops with the "playing" status, so the status model says when.
#[cfg(target_os = "linux")]
fn watch_replay_for_tray(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    let statuses = models(cx).statuses.clone();
    let last = std::rc::Rc::new(std::cell::Cell::new(false));
    cx.observe(&statuses, move |_, cx| {
        let b = irori_ui::backend(cx);
        let replay = crate::active_replay_title(&b).is_some();
        if last.replace(replay) != replay
            && let Some(h) = app.lock().tray.clone()
        {
            b.spawn(async move { tray::set_replay(&h, replay).await });
        }
    })
    .detach();
}

/// Keep Linux tray menu Lucide icon colors aligned with Irori's Light/Dark theme.
#[cfg(target_os = "linux")]
fn watch_theme_for_tray(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    use gpui_kit::component::{ActiveTheme as _, Theme};
    let last = std::rc::Rc::new(std::cell::Cell::new(Some(cx.theme().is_dark())));
    cx.observe_global::<Theme>(move |cx| {
        let dark = cx.theme().is_dark();
        if last.replace(Some(dark)) != Some(dark)
            && let Some(h) = app.lock().tray.clone()
        {
            irori_ui::backend(cx).spawn(async move { tray::set_dark(&h, dark).await });
        }
    })
    .detach();
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn start_tray(
    backend: &Backend,
    tx: mpsc::UnboundedSender<ShellCommand>,
    app: Arc<Mutex<AppHandles>>,
    cx: &mut App,
) {
    use gpui_kit::component::ActiveTheme as _;

    follow_theme_in_menus(app.clone(), cx);
    watch_recent_for_tray(app.clone(), cx);

    let initial = backend.settings.app().tray_icon_mode();
    let dark = cx.theme().is_dark();
    if initial != TrayIconMode::Off
        && let Some(handle) = tray::start(tx.clone(), initial, dark)
    {
        app.lock().tray = Some(handle.clone());
        push_initial_tray_games(handle, cx);
    }

    let settings = models(cx).settings.clone();
    let observed = settings.clone();
    let last = std::rc::Rc::new(std::cell::Cell::new(initial));
    let last_lang = std::rc::Rc::new(std::cell::RefCell::new(
        backend.settings.app().ui_language.clone(),
    ));
    cx.observe(&observed, move |_, cx| {
        let app_settings = settings.read(cx).app.clone();
        if last_lang.borrow().as_str() != app_settings.ui_language {
            *last_lang.borrow_mut() = app_settings.ui_language.clone();
            if let Some(handle) = app.lock().tray.clone() {
                tray::refresh_language(&handle);
            }
        }
        let next = app_settings.tray_icon_mode();
        if last.replace(next) == next {
            return;
        }
        if next == TrayIconMode::Off {
            if app.lock().tray.take().is_some() {
                tray::stop();
            }
            return;
        }
        if app.lock().tray.is_some() {
            tray::set_icon(next);
        } else if let Some(handle) = tray::start(tx.clone(), next, cx.theme().is_dark()) {
            app.lock().tray = Some(handle.clone());
            push_initial_tray_games(handle, cx);
        }
    })
    .detach();
}

/// Draw the tray's menu in Irori's light or dark, as its window is
/// (Windows; macOS menus follow the system on their own).
#[cfg(not(target_os = "linux"))]
fn follow_theme_in_menus(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    use gpui_kit::component::{ActiveTheme as _, Theme};
    let last = std::rc::Rc::new(std::cell::Cell::new(None));
    let apply = move |cx: &mut App| {
        let dark = cx.theme().is_dark();
        if last.replace(Some(dark)) != Some(dark) {
            menu_theme::follow(dark);
            if let Some(h) = app.lock().tray.clone() {
                tray::set_dark(&h, dark);
            }
        }
    };
    apply(cx);
    cx.observe_global::<Theme>(apply).detach();
}
