//! The main window: title bar, sidebar navigation and the routed content area.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, TitleBar, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Decorations, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, NavigationDirection, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
    rems,
};
use irori_core::{GameId, NoticeLevel, Runner, StatusKind};
use irori_ui::glass::{self, Glass};
use irori_ui::i18n::t;
use irori_ui::models::{self, models};
use irori_ui::nav::{self, Route, navigator};

use crate::actions::*;
use crate::pages::Pages;
use crate::palette::Palette;
use crate::sidebar;

/// How far a newly shown page rises into place, in pixels.
const PAGE_RISE_PX: f32 = 8.0;

/// Debounced window placement waiting to be written to settings.
type PendingPlacement = std::sync::Arc<parking_lot::Mutex<Option<crate::placement::Saved>>>;

/// Persist any pending debounced window placement synchronously before close.
fn flush_pending_placement(pending: &PendingPlacement, cx: &App) {
    let Some(saved) = pending.lock().take() else {
        return;
    };
    let backend = irori_ui::backend(cx);
    let current = crate::placement::Saved::from_prefs(&backend.settings.app().ui);
    if current != saved {
        backend
            .settings
            .update_app(|s| crate::placement::store(&saved, &mut s.ui));
    }
}

/// Guard window close when closing would quit the app (not hiding to the tray)
/// and transfers are active, offering Keep open, Minimize (when tray is
/// available), and Pause & quit.
fn install_close_guard(window: &mut Window, pending: PendingPlacement, cx: &App) {
    let allow_close = std::rc::Rc::new(std::cell::Cell::new(false));
    window.on_window_should_close(cx, move |window, cx| {
        if allow_close.get() {
            flush_pending_placement(&pending, cx);
            return true;
        }
        let b = irori_ui::backend(cx);
        if crate::tray_hide::available(cx) || !b.has_active_transfers() {
            flush_pending_placement(&pending, cx);
            return true;
        }
        if window.has_active_dialog(cx) {
            return false;
        }
        let allow_quit = allow_close.clone();
        let pending_quit = pending.clone();
        let show_minimize = crate::tray_hide::tray_running(cx);
        let width = window.rem_size() * 30.;
        window.open_dialog(cx, move |dialog, _, cx| {
            let allow_quit = allow_quit.clone();
            let pending_quit = pending_quit.clone();
            dialog
                .title(t("shell.quit_downloads.title"))
                .w(width)
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("shell.quit_downloads.body")),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("quit-downloads-keep")
                                .ghost()
                                .label(t("shell.quit_downloads.keep_open"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .when(show_minimize, |row| {
                            row.child(
                                Button::new("quit-downloads-minimize")
                                    .outline()
                                    .label(t("shell.quit_downloads.minimize"))
                                    .on_click(|_, window, cx| {
                                        window.close_dialog(cx);
                                        window.minimize_window();
                                    }),
                            )
                        })
                        .child(
                            Button::new("quit-downloads-pause-quit")
                                .danger()
                                .label(t("shell.quit_downloads.pause_and_quit"))
                                .on_click(move |_, window, cx| {
                                    flush_pending_placement(&pending_quit, cx);
                                    let b = irori_ui::backend(cx);
                                    b.pause_all_downloads();
                                    allow_quit.set(true);
                                    window.close_dialog(cx);
                                    let shutdown_b = b.clone();
                                    let task = irori_ui::state::run_infallible(cx, async move {
                                        let _ = tokio::time::timeout(
                                            std::time::Duration::from_secs(5),
                                            shutdown_b.shutdown(),
                                        )
                                        .await;
                                    });
                                    cx.spawn(async move |cx| {
                                        task.await;
                                        cx.update(|cx| cx.quit());
                                    })
                                    .detach();
                                }),
                        ),
                )
        });
        false
    });
}

pub struct AppShell {
    focus: FocusHandle,
    sidebar_focus: FocusHandle,
    content_focus: FocusHandle,
    palette: Palette,
    pages: Pages,
    sidebar_collapsed: bool,
    /// The sidebar was opened by hand while the window is narrow, where it
    /// otherwise collapses on its own. Not saved: a wide window forgets it.
    narrow_expanded: bool,
    recent: Entity<sidebar::RecentGames>,
    saved_views: Entity<sidebar::SavedViewsNav>,
    /// The title bar's downloads pill and the sidebar's Downloads badge,
    /// each redrawn on its own as progress arrives.
    downloads_pill: Entity<irori_manage::DownloadsPill>,
    downloads_badge: Entity<irori_manage::DownloadsBadge>,
    /// Discreet, dismissible "Getting started" shortcut in the sidebar.
    getting_started_badge: Entity<irori_manage::GettingStartedBadge>,
    /// "Keep holding to open Big Picture" while a controller button is held.
    hold_hint: Entity<irori_bigpicture::gamepad::HoldHintView>,
    /// The start-with-system choice last written to the system.
    autostart: (bool, bool),
    /// Games we minimized the window for, to restore when they exit.
    minimized_for: Option<GameId>,
    /// The game seen playing, whose log was offered when it started.
    log_shown_for: Option<GameId>,
    /// Refreshes the title bar's elapsed play time while a game runs.
    playing_ticker: Option<Task<()>>,
    /// Appearance preferences last applied to the theme.
    applied_ui: Option<irori_core::settings::UiPrefs>,
    /// Glass last applied to the window, so it is changed only when the
    /// preference, route or fullscreen state calls for another.
    glass: Option<Glass>,
    /// The first route was chosen knowing the library and the accounts.
    start_settled: bool,
    /// Saves the window's place once it has stopped moving.
    placement_save: Option<Task<()>>,
    /// Latest placement waiting for the debounce timer or window close.
    pending_placement: PendingPlacement,
    /// Last observed `start_maximized` preference, so turning it off cancels
    /// any pending debounced maximized placement save.
    start_maximized: bool,
    /// Scrolling with the middle button held, when turned on.
    middle_scroll: irori_ui::middle_scroll::MiddleScroll,
    /// Fallback LRU image cache so no image inside the shell ever falls
    /// through to GPUI's unbounded `App::loading_assets`.
    images: Entity<irori_ui::art::LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl AppShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        models::restore_volatile_caches(cx);
        // Written at every start, so the entry names the program running now.
        let autostart = {
            let app = &models(cx).settings.read(cx).app;
            (app.start_with_system, app.start_with_system_minimized)
        };
        crate::autostart::sync(autostart.0, autostart.1, crate::autostart::Trigger::Start);
        let m = models(cx).clone();
        let nav = navigator(cx);
        let subs = vec![
            cx.observe_in(&nav, window, |this, _, window, cx| {
                this.sync_glass(window, cx);
                cx.notify();
            }),
            cx.observe_in(&m.downloads, window, |this, _, window, cx| {
                this.sync_power_countdown(window, cx);
                cx.notify();
            }),
            cx.observe(&m.components, |_, _, cx| cx.notify()),
            cx.observe(&m.library, |_, _, cx| cx.notify()),
            cx.observe(&m.accounts, |this, _, cx| {
                this.settle_start(cx);
                cx.notify();
            }),
            cx.observe_in(&m.notices, window, |this, notices, window, cx| {
                this.show_notices(&notices, window, cx);
            }),
            cx.observe_in(&m.statuses, window, |this, _, window, cx| {
                this.show_log_on_launch(window, cx);
                this.minimize_on_launch(window, cx);
                this.sync_playing_ticker(cx);
            }),
            cx.observe_in(&m.sessions, window, |this, sessions, window, cx| {
                this.on_sessions(&sessions, window, cx);
            }),
            cx.observe_in(&m.app_update, window, |_, _, window, cx| {
                crate::app_update::show(window, cx);
                cx.notify();
            }),
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let lang = settings.read(cx).app.ui_language.clone();
                if lang != irori_ui::i18n::language() {
                    irori_ui::i18n::set_language(&lang);
                    window.refresh();
                }
                let prefs = settings.read(cx).app.ui.clone();
                if this.start_maximized && !prefs.start_maximized {
                    this.placement_save = None;
                    this.pending_placement.lock().take();
                }
                this.start_maximized = prefs.start_maximized;
                // GPUI holds every animation still while this is set.
                let reduce = irori_ui::style::reduce_motion(cx);
                cx.set_reduce_motion(reduce);
                // Settings notify for every change; re-theme only when the
                // appearance preferences did.
                if this.applied_ui.as_ref() != Some(&prefs) {
                    irori_ui::theme::apply(&prefs, Some(window), cx);
                    this.applied_ui = Some(prefs);
                }
                this.sync_glass(window, cx);
                let app = &settings.read(cx).app;
                let autostart = (app.start_with_system, app.start_with_system_minimized);
                if autostart != this.autostart {
                    this.autostart = autostart;
                    crate::autostart::sync(
                        autostart.0,
                        autostart.1,
                        crate::autostart::Trigger::Changed,
                    );
                }
            }),
            // Entering or leaving fullscreen; moving or resizing.
            cx.observe_window_bounds(window, |this, window, cx| {
                this.sync_glass(window, cx);
                this.save_placement(window, cx);
            }),
            // The desktop moved its window buttons (Linux).
            cx.observe_button_layout_changed(window, |_, _, cx| cx.notify()),
            // "Follow system" follows the system while Irori runs, too.
            cx.observe_window_appearance(window, |_, window, cx| {
                let prefs = models(cx).settings.read(cx).app.ui.clone();
                irori_ui::theme::apply(&prefs, Some(window), cx);
            }),
        ];
        let pending_placement: PendingPlacement = Default::default();
        // The root view exists once this effect cycle ends, before the first
        // frame is drawn.
        cx.defer_in(window, |this, window, cx| this.sync_glass(window, cx));
        install_close_guard(window, pending_placement.clone(), cx);
        // Notices and sessions that ended while no window was open (started
        // in the tray, or closed to it).
        cx.defer_in(window, |this, window, cx| {
            this.settle_start(cx);
            let m = models(cx).clone();
            this.show_notices(&m.notices, window, cx);
            this.on_sessions(&m.sessions, window, cx);
            crate::app_update::show(window, cx);
            this.show_last_crash(window, cx);
            if *navigator(cx).read(cx).current() == Route::BigPicture {
                irori_ui::state::run_infallible(cx, irori_services::power::activate_window())
                    .detach();
            }
        });
        let initial_ui = m.settings.read(cx).app.ui.clone();
        let collapsed = initial_ui.sidebar_collapsed;
        let start_maximized = initial_ui.start_maximized;
        cx.on_release_in(window, |_, window, cx| {
            irori_ui::focus_zones::unregister_window(window, cx);
        })
        .detach();
        let reduce = irori_ui::style::reduce_motion(cx);
        cx.set_reduce_motion(reduce);
        Self {
            focus: cx.focus_handle(),
            sidebar_focus: cx.focus_handle(),
            content_focus: cx.focus_handle(),
            palette: Palette::default(),
            pages: Pages::default(),
            sidebar_collapsed: collapsed,
            narrow_expanded: false,
            recent: cx.new(sidebar::RecentGames::new),
            saved_views: cx.new(sidebar::SavedViewsNav::new),
            downloads_pill: cx.new(irori_manage::DownloadsPill::new),
            downloads_badge: cx.new(irori_manage::DownloadsBadge::new),
            getting_started_badge: cx.new(irori_manage::GettingStartedBadge::new),
            hold_hint: irori_bigpicture::gamepad::HoldHintView::new(window, cx),
            autostart,
            minimized_for: None,
            log_shown_for: None,
            playing_ticker: None,
            applied_ui: Some(initial_ui),
            glass: None,
            start_settled: false,
            placement_save: None,
            pending_placement,
            start_maximized,
            middle_scroll: Default::default(),
            images: irori_ui::art::LruImageCache::new(32, cx),
            _subscriptions: subs,
        }
    }

    /// The window opens before the stores have read their state, when
    /// nothing looks logged in and the library looks empty. Correct the first
    /// route once they have, but only then: logging in during onboarding
    /// must not end it.
    fn settle_start(&mut self, cx: &mut Context<Self>) {
        let backend = irori_ui::backend(cx);
        // The models follow the backend a moment later, and this reads them.
        let caught_up = models(cx).library.read(cx).snapshot.revision == backend.library().revision;
        if self.start_settled || !backend.stores_ready() || !caught_up {
            return;
        }
        self.start_settled = true;
        let nav = navigator(cx);
        if let Some(route) = route_once_loaded(nav.read(cx).current(), wants_onboarding(cx)) {
            nav.update(cx, |nav, cx| nav.replace(route, cx));
        }
    }

    fn show_last_crash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = crate::crash::take_pending(cx) else {
            return;
        };
        let note = last_crash_notification(
            path,
            std::rc::Rc::new(irori_settings::open_crash_report_sheet),
        );
        window.push_notification(note, cx);
    }

    fn show_notices(
        &mut self,
        notices: &gpui_kit::Entity<models::NoticeModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = notices.update(cx, |n, _| n.drain());
        for n in pending {
            let (title, message) = irori_ui::system_notify::notice_text(&n);
            let mut note = match n.level {
                NoticeLevel::Info => Notification::info(title.clone()),
                NoticeLevel::Success => Notification::success(title.clone()),
                NoticeLevel::Warning => Notification::warning(title.clone()),
                NoticeLevel::Error => Notification::error(title.clone()),
            };
            if let Some(msg) = message {
                note = note.title(title).message(msg);
            }
            if let Some(route) = irori_ui::system_notify::notice_route(&n) {
                note = note.on_click(move |_, _, cx| nav::navigate(route.clone(), cx));
            }
            if n.github_token_action {
                note = note.action(|_, _, cx| {
                    Button::new("notice-github-add-token")
                        .small()
                        .ghost()
                        .label(t("shell.notice.add_github_token"))
                        .on_click(cx.listener(|note, _, window, cx| {
                            cx.stop_propagation();
                            nav::navigate(Route::Settings("field:githubApiToken".into()), cx);
                            note.dismiss(window, cx);
                        }))
                });
            }
            if !cfg!(windows) && has_wine_rollback_shortcut(&n) {
                note = note.action(|_, _, cx| {
                    Button::new("component-rollback-shortcut")
                        .small()
                        .ghost()
                        .label(t("shell.notice.manage_rollback"))
                        .on_click(cx.listener(|note, _, window, cx| {
                            cx.stop_propagation();
                            nav::navigate(Route::WineManager, cx);
                            note.dismiss(window, cx);
                        }))
                });
            } else if n.title_key == Some("shell.notice.installed")
                && let Some(game_id) = n.game.clone()
                && game_id.runner.manages_installs()
                && game_id.runner != irori_core::Runner::Emulation
                && irori_ui::backend(cx).game(&game_id).is_some_and(|g| {
                    g.installed_platform() == Some(irori_core::InstallPlatform::Windows)
                })
            {
                note = note
                    .id::<irori_game::ops::GamePrepareNotice>()
                    .action(move |_, _, cx| {
                        let id = game_id.clone();
                        Button::new("installed-prepare-shortcut")
                            .small()
                            .ghost()
                            .label(t("shell.notice.prepare"))
                            .on_click(cx.listener(move |note, _, window, cx| {
                                cx.stop_propagation();
                                irori_game::ops::prepare_game(&id, window, cx).detach();
                                note.dismiss(window, cx);
                            }))
                    });
            }
            if is_logins_locked(&n) {
                let retrying = std::rc::Rc::new(std::cell::Cell::new(false));
                note = note
                    .id::<LoginsLockedNote>()
                    .autohide(false)
                    .action(move |_, _, cx| {
                        let is_retrying = retrying.get();
                        let retrying = retrying.clone();
                        Button::new("logins-locked-retry-unlock")
                            .small()
                            .primary()
                            .label(t("shell.notice.retry_unlock"))
                            .loading(is_retrying)
                            .disabled(is_retrying)
                            .on_click(cx.listener(move |_, _, window, cx| {
                                cx.stop_propagation();
                                if retrying.replace(true) {
                                    return;
                                }
                                cx.notify();
                                let backend = irori_ui::backend(cx);
                                let task = irori_ui::state::run_infallible(cx, async move {
                                    backend.retry_keyring_unlock().await
                                });
                                let retrying = retrying.clone();
                                cx.spawn_in(window, async move |note, cx| {
                                    let unlocked = task.await.unwrap_or(false);
                                    let _ = note.update_in(cx, |note, window, cx| {
                                        retrying.set(false);
                                        if unlocked {
                                            note.dismiss(window, cx);
                                        } else {
                                            cx.notify();
                                        }
                                    });
                                })
                                .detach();
                            }))
                    });
            }
            if is_power_countdown(&n) {
                // Stays until the countdown ends or is cancelled, with the
                // way to cancel it right there.
                note = note
                    .id::<PowerCountdownNote>()
                    .autohide(false)
                    .on_click(|_, _, cx| nav::navigate(Route::Downloads, cx))
                    .action(|_, _, cx| {
                        Button::new("power-countdown-keep-on")
                            .small()
                            .primary()
                            .label(t("shell.notice.keep_on"))
                            .on_click(cx.listener(|note, _, window, cx| {
                                cx.stop_propagation();
                                irori_manage::keep_on(cx);
                                note.dismiss(window, cx);
                            }))
                    });
            }
            window.push_notification(note, cx);
        }
    }

    /// Take the countdown's notice away once the countdown is over.
    fn sync_power_countdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if models(cx).downloads.read(cx).queue.countdown.is_none() {
            window.remove_notification::<PowerCountdownNote>(cx);
        }
    }

    fn show_log_on_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let enabled = models(cx).settings.read(cx).app.show_log_on_launch;
        let playing = models(cx).statuses.read(cx).playing().next().cloned();
        if let Some(id) =
            crate::playing::log_to_open(enabled, playing.as_ref(), self.log_shown_for.as_ref())
        {
            irori_game::open_log_sheet(id, window, cx);
        }
        self.log_shown_for = playing;
    }

    /// "Minimize when a game starts": close to the tray when "Close to tray"
    /// can bring the window back, else minimize.
    fn minimize_on_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let enabled = models(cx).settings.read(cx).app.minimize_on_launch;
        let route = navigator(cx).read(cx).current().clone();
        let action = crate::tray_hide::on_launch(
            enabled,
            route == Route::BigPicture,
            self.minimized_for.is_some(),
            crate::tray_hide::available(cx),
        );
        match action {
            crate::tray_hide::OnLaunch::Stay => {}
            crate::tray_hide::OnLaunch::Minimize => {
                let playing = models(cx).statuses.read(cx).playing().next().cloned();
                if let Some(id) = playing {
                    self.minimized_for = Some(id);
                    window.minimize_window();
                }
            }
            crate::tray_hide::OnLaunch::HideToTray => {
                let playing: Vec<GameId> =
                    models(cx).statuses.read(cx).playing().cloned().collect();
                if playing.is_empty() {
                    return;
                }
                // The window opens again where it is now, even if it moved
                // within the last second.
                self.save_placement_now(window, cx);
                crate::tray_hide::note(playing, route, cx);
                window.remove_window();
            }
        }
    }

    fn on_sessions(
        &mut self,
        sessions: &gpui_kit::Entity<models::SessionModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exited: Vec<_> = sessions.update(cx, |s, _| s.exited.drain(..).collect());
        let route = navigator(cx).read(cx).current().clone();
        for exit in exited {
            let activate = should_activate_on_exit(self.minimized_for.as_ref(), &exit.id, &route);
            if self.minimized_for.as_ref() == Some(&exit.id) {
                self.minimized_for = None;
            }
            if activate {
                window.activate_window();
                irori_ui::state::run_infallible(cx, irori_services::power::activate_window())
                    .detach();
            }
            if exit.crashed {
                crate::crash_toast::notify_crash(exit.id, exit.exit_code, window, cx);
            } else if let Some(note) = crate::playing::session_note(&exit.id, exit.seconds, cx) {
                window.push_notification(note, cx);
            }
        }
    }

    /// Run the title bar's play-time ticker exactly while a game is playing,
    /// so an idle launcher keeps using no CPU.
    fn sync_playing_ticker(&mut self, cx: &mut Context<Self>) {
        let playing = models(cx).statuses.read(cx).playing().next().is_some();
        if !playing {
            self.playing_ticker = None;
        } else if self.playing_ticker.is_none() {
            self.playing_ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(crate::playing::TICK).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    /// Bring the window's translucency in line with the preference, the route
    /// and fullscreen. Cheap when nothing changed, which is nearly always: it
    /// runs on every settings change, navigation and resize.
    fn sync_glass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let glass = if window.is_fullscreen() {
            Glass::Opaque
        } else {
            initial_glass(navigator(cx).read(cx).current(), cx)
        };
        if self.glass == Some(glass) {
            glass::refit(window, cx);
        } else if glass::apply(glass, window, cx) {
            self.glass = Some(glass);
        }
    }

    /// Whether the window is too narrow for the full sidebar beside the page.
    fn is_narrow(window: &Window) -> bool {
        irori_ui::style::visible_size(window).width / window.rem_size() < sidebar::NARROW_WINDOW_REM
    }

    /// Whether the sidebar should auto-collapse right now (narrow window or a
    /// route that carries its own inner navigation rail).
    fn auto_collapse_sidebar(window: &Window, cx: &App) -> bool {
        Self::is_narrow(window) || sidebar::route_has_inner_nav(navigator(cx).read(cx).current())
    }

    /// Whether the sidebar shows collapsed right now: the saved choice, except
    /// in narrow windows or inner-nav routes, where it collapses unless opened
    /// by hand.
    fn sidebar_collapsed_now(&self, window: &Window, cx: &App) -> bool {
        if Self::auto_collapse_sidebar(window, cx) {
            !self.narrow_expanded
        } else {
            self.sidebar_collapsed
        }
    }

    /// Ctrl+B and the sidebar button. In a narrow window or inner-nav route
    /// this only opens the sidebar for now; the saved preference stays for
    /// primary views.
    fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
        if Self::auto_collapse_sidebar(window, cx) {
            self.narrow_expanded = !self.narrow_expanded;
            cx.notify();
        } else {
            let c = !self.sidebar_collapsed;
            self.set_sidebar_collapsed(c, cx);
        }
    }

    /// Save where the window is, a second after it stopped moving, so it
    /// reopens there (`crate::placement`).
    fn save_placement(&mut self, window: &Window, cx: &mut Context<Self>) {
        let previous = crate::placement::Saved::from_prefs(&models(cx).settings.read(cx).app.ui);
        let Some(saved) = crate::placement::current(window, &previous, cx) else {
            return;
        };
        *self.pending_placement.lock() = Some(saved.clone());
        let pending = self.pending_placement.clone();
        let backend = irori_ui::backend(cx);
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_secs(1));
        self.placement_save = Some(cx.background_spawn(async move {
            timer.await;
            let to_save = {
                let mut guard = pending.lock();
                if guard.as_ref() == Some(&saved) {
                    guard.take()
                } else {
                    None
                }
            };
            if let Some(saved) = to_save {
                let current = crate::placement::Saved::from_prefs(&backend.settings.app().ui);
                if current != saved {
                    backend
                        .settings
                        .update_app(|s| crate::placement::store(&saved, &mut s.ui));
                }
            }
        }));
    }

    /// Save the window's place at once, for a window about to close.
    fn save_placement_now(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.placement_save = None;
        self.pending_placement.lock().take();
        let previous = crate::placement::Saved::from_prefs(&models(cx).settings.read(cx).app.ui);
        let Some(saved) = crate::placement::current(window, &previous, cx) else {
            return;
        };
        if saved == previous {
            return;
        }
        let backend = irori_ui::backend(cx);
        cx.background_spawn(async move {
            backend
                .settings
                .update_app(|s| crate::placement::store(&saved, &mut s.ui));
        })
        .detach();
    }

    fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.sidebar_collapsed = collapsed;
        let b = irori_ui::backend(cx);
        b.settings
            .update_app(|s| s.ui.sidebar_collapsed = collapsed);
        cx.notify();
    }

    fn render_title_bar(
        &self,
        show_sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chrome_bg = glass::chrome(cx.theme().title_bar, cx);
        let collapsed = self.sidebar_collapsed_now(window, cx);
        let is_client_decorated = matches!(window.window_decorations(), Decorations::Client { .. });
        let desktop = crate::title_bar::desktop_layout(cx, is_client_decorated);
        let left_buttons = desktop
            .as_ref()
            .map(|layout| crate::title_bar::shown(&layout.left, window.window_controls()).len())
            .unwrap_or(0);
        let rem_px = f32::from(window.rem_size());
        let left_inset_px = crate::title_bar::title_bar_left_inset_px(
            cfg!(target_os = "macos"),
            window.is_fullscreen(),
            desktop.is_none(),
            left_buttons,
            rem_px,
        );
        let rail = crate::title_bar::RailConfig {
            show: show_sidebar,
            collapsed,
            left_inset_px,
        };
        let on_toggle_sidebar = cx.listener(|this, _, window, cx| {
            this.toggle_sidebar(window, cx);
        });
        let open_palette = cx.listener(|this, _, window, cx| {
            this.palette.open(window, cx);
        });
        let content = crate::title_bar::content(
            window,
            cx,
            rail,
            on_toggle_sidebar,
            open_palette,
            self.downloads_pill.clone().into_any_element(),
        );
        if let Some(layout) = desktop {
            return crate::title_bar::DesktopTitleBar::new(layout, content)
                .flat(chrome_bg)
                .into_any_element();
        }
        let show_right_divider = crate::title_bar::has_kit_right_controls(
            cfg!(target_os = "macos"),
            cfg!(target_os = "linux"),
            is_client_decorated,
        );
        let mut title_bar = TitleBar::new()
            .h(rems(crate::title_bar::BAR_HEIGHT_REM))
            .min_h(gpui_kit::component::TITLE_BAR_HEIGHT)
            .bg(chrome_bg);
        if !cfg!(target_os = "macos") || window.is_fullscreen() {
            title_bar = title_bar.pl_0();
        }
        title_bar
            .child(content)
            .when(show_right_divider, |bar| {
                bar.child(crate::title_bar::vertical_divider(cx))
            })
            .into_any_element()
    }

    fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = navigator(cx).read(cx).current().section();
        let downloads = {
            let d = models(cx).downloads.read(cx);
            d.queue.active.len() + d.web.active.len()
        };
        let updates = models(cx).library.read(cx).updates.len()
            + models(cx).components.read(cx).report.pending().count()
            + usize::from(models(cx).app_update.read(cx).status.has_update());
        let collapsed = self.sidebar_collapsed_now(window, cx);
        self.getting_started_badge
            .update(cx, |b, _| b.set_collapsed(collapsed));
        let accounts_expired = models(cx).accounts.read(cx).any_expired();
        let theme = cx.theme();
        let item = |id, label: &'static str, icon, key: &str, route, suffix, cx: &App| {
            sidebar::nav_item(
                sidebar::NavItem {
                    id,
                    label: t(label),
                    icon,
                    route,
                    active: section == key,
                    suffix,
                },
                collapsed,
                cx,
            )
        };
        // Active download percent, else queue count, else pending updates count.
        let download_count =
            (downloads > 0 || updates > 0).then(|| self.downloads_badge.clone().into_any_element());
        let stores_dot = accounts_expired.then(|| {
            div()
                .flex_none()
                .size_2()
                .rounded_full()
                .bg(theme.warning)
                .into_any_element()
        });

        v_flex()
            .id("main-sidebar")
            .debug_selector(|| "main-sidebar".into())
            .track_focus(&self.sidebar_focus)
            .relative()
            .h_full()
            .w(rems(if collapsed {
                sidebar::COLLAPSED_REM
            } else {
                sidebar::WIDTH_REM
            }))
            .flex_shrink_0()
            .px_2p5()
            .py_3()
            .gap_1()
            .bg(glass::chrome(theme.sidebar, cx))
            .child(item(
                "nav-library",
                "shell.nav.library",
                IconName::LibraryBig,
                "library",
                Route::Library,
                None,
                cx,
            ))
            .child(item(
                "nav-downloads",
                "shell.nav.downloads",
                IconName::Download,
                "downloads",
                Route::Downloads,
                download_count,
                cx,
            ))
            .child(item(
                "nav-stores",
                "shell.nav.stores",
                IconName::Store,
                "stores",
                Route::Stores,
                stores_dot,
                cx,
            ))
            .child(item(
                "nav-stats",
                "shell.nav.stats",
                IconName::ChartColumn,
                "stats",
                Route::Stats,
                None,
                cx,
            ))
            .when(!collapsed, |d| {
                d.child(
                    v_flex()
                        .id("sidebar-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(self.saved_views.clone())
                        .child(self.recent.clone()),
                )
            })
            .when(collapsed, |d| d.child(div().flex_1()))
            .child(self.getting_started_badge.clone())
            .child(item(
                "nav-settings",
                "shell.nav.settings",
                IconName::Settings,
                "settings",
                Route::Settings("general".into()),
                None,
                cx,
            ))
            .child(
                div()
                    .mt_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .child(
                        h_flex()
                            .relative()
                            .w_full()
                            .child(sidebar::big_picture_button(collapsed, cx))
                            .child(irori_ui::tour::mark(irori_ui::tour::anchors::BIG_PICTURE)),
                    ),
            )
            .child(irori_ui::tour::mark(irori_ui::tour::anchors::SIDEBAR))
    }
}

/// Names the notice of a countdown to sleeping or powering off, so it can be
/// taken away when the countdown ends.
struct PowerCountdownNote;
struct LastCrashNote;
struct LoginsLockedNote;

type OpenCrashSheet = std::rc::Rc<dyn Fn(std::path::PathBuf, &mut Window, &mut App)>;

/// Build the startup crash-report toast. `Notification::on_click` already
/// dismisses the toast inside its entity update, so callers must not invoke
/// `window.remove_notification` there (re-entrant read of `Notification`), and
/// the action button must stop propagation so the sheet opens once.
fn last_crash_notification(path: std::path::PathBuf, open_sheet: OpenCrashSheet) -> Notification {
    let click_path = path.clone();
    let click_open = open_sheet.clone();
    let action_path = path;
    Notification::warning(t("shell.notice.crashed_last_time_message"))
        .title(t("shell.notice.crashed_last_time"))
        .id::<LastCrashNote>()
        .autohide(false)
        .on_click(move |_, window, cx| {
            click_open(click_path.clone(), window, cx);
        })
        .action(move |_, _, cx| {
            let action_path = action_path.clone();
            let action_open = open_sheet.clone();
            Button::new("crash-review-report")
                .small()
                .primary()
                .label(t("shell.notice.crashed_review_action"))
                .debug_selector(|| "crash-review-report".into())
                .on_click(cx.listener(move |note, _, window, cx| {
                    cx.stop_propagation();
                    action_open(action_path.clone(), window, cx);
                    note.dismiss(window, cx);
                }))
        })
}

/// The notice the backend raises when saved logins could not be opened because
/// the system keyring was locked or unavailable.
fn is_logins_locked(n: &irori_core::Notice) -> bool {
    n.title_key == Some(irori_services::LOGINS_LOCKED_NOTICE)
}

/// The notice the backend raises when a finished queue starts counting down
/// (not the ones saying the computer was left on).
fn is_power_countdown(n: &irori_core::Notice) -> bool {
    n.title_key == Some(irori_services::DOWNLOADS_FINISHED_NOTICE)
        && matches!(
            n.message_key,
            Some("shell.notice.sleep_soon" | "shell.notice.power_off_soon")
        )
}

/// Whether `n` reports an in-place Wine/Proton component update that saved a
/// rollback build, so the toast can offer a direct shortcut to Wine Manager.
fn has_wine_rollback_shortcut(n: &irori_core::Notice) -> bool {
    n.title_key == Some("shell.notice.component_updated")
        && n.args
            .iter()
            .any(|(k, v)| *k == irori_services::COMPONENT_ROLLBACK_ARG && !v.is_empty())
}

impl Focusable for AppShell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Bind hardware mouse back/forward buttons to window navigation history.
fn bind_mouse_navigation<E: InteractiveElement>(el: E, enabled: bool) -> E {
    if !enabled {
        return el;
    }
    el.on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Back),
        |_, _, cx| {
            nav::go_back(cx);
            cx.stop_propagation();
        },
    )
    .on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Forward),
        |_, _, cx| {
            nav::go_forward(cx);
            cx.stop_propagation();
        },
    )
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !Self::auto_collapse_sidebar(window, cx) {
            self.narrow_expanded = false;
        }
        let route = navigator(cx).read(cx).current().clone();
        let onboarding = matches!(route, Route::Onboarding);
        let fullscreen_mode = matches!(route, Route::BigPicture);
        let show_sidebar = !matches!(
            route,
            Route::BigPicture | Route::Onboarding | Route::YearInReview(_)
        );
        // Clear any stale sub-navigation zone (e.g. Settings category rail)
        // before the active page renders and registers its own zones.
        irori_ui::focus_zones::clear_sub_nav(window, cx);
        if show_sidebar {
            irori_ui::focus_zones::register_zone(
                irori_ui::focus_zones::ZoneSlot::Sidebar,
                &self.sidebar_focus,
                window,
                cx,
            );
        }
        irori_ui::focus_zones::register_zone(
            irori_ui::focus_zones::ZoneSlot::Content,
            &self.content_focus,
            window,
            cx,
        );
        let content = self.pages.view(&route, window, cx);
        // Each new page settles in from just below; its id changes with the route.
        let content = irori_ui::motion::rise_in(
            page_transition_key(&route),
            div().size_full().child(content),
            PAGE_RISE_PX,
        );
        let modal_dim = irori_ui::theme::modal_dim(window, cx);
        // Big Picture has its own scrolling and no pointer to speak of.
        let middle_scroll =
            !fullscreen_mode && models(cx).settings.read(cx).app.ui.middle_click_scroll;

        v_flex()
            .image_cache(self.images.clone())
            .id("irori-shell")
            .key_context(SHELL_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            // Translucent, the shell leaves the window clear and each region
            // paints its own surface over the backdrop.
            .when(!glass::current(cx).is_translucent(), |this| {
                this.bg(cx.theme().sidebar)
            })
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|_, _: &GoBack, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::go_back(cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoForward, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::go_forward(cx);
                }
            }))
            .map(|this| bind_mouse_navigation(this, !fullscreen_mode && !onboarding))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    this.palette.open(window, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoLibrary, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::Library, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoDownloads, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::Downloads, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoStores, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::Stores, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoStats, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::Stats, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoWine, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::WineManager, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoEmulators, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::Emulators, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoAccounts, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    irori_manage::request_stores_tab("stores", cx);
                    nav::navigate(Route::Stores, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &GoSettings, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::Settings("general".into()), cx);
                }
            }))
            .on_action(
                cx.listener(|_, _: &RefreshLibrary, _, cx| models::refresh_library(false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)),
            )
            .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| window.toggle_fullscreen()))
            .on_action(cx.listener(|_, _: &EnterBigPicture, _, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    nav::navigate(Route::BigPicture, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &PickRandomGame, window, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    irori_library::open_random_game(window, cx);
                }
            }))
            .when(!fullscreen_mode, |this| {
                this.child(self.render_title_bar(show_sidebar, window, cx))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .when(show_sidebar, |this| {
                        this.child(self.render_sidebar(window, cx))
                    })
                    .child(
                        div()
                            .track_focus(&self.content_focus)
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(show_sidebar, |d| {
                                d.rounded_tl(rems(0.95))
                                    .overflow_hidden()
                                    .border_t_1()
                                    .border_l_1()
                                    .border_color(irori_ui::surface::hairline_strong(cx))
                            })
                            .bg(gpui_kit::linear_gradient(
                                180.,
                                gpui_kit::linear_color_stop(
                                    glass::page(cx.theme().secondary, cx),
                                    0.,
                                ),
                                gpui_kit::linear_color_stop(
                                    glass::page(cx.theme().background, cx),
                                    0.45,
                                ),
                            ))
                            .child(content),
                    ),
            )
            .when_some(modal_dim, |this, dim| {
                this.child(div().absolute().inset_0().bg(dim))
            })
            .child(self.hold_hint.clone())
            .child(self.middle_scroll.element(middle_scroll))
            .when(irori_ui::tour::running(cx), |this| {
                this.child(irori_ui::tour::tour(cx))
            })
    }
}

/// The glass the window should have on `route`, fullscreen aside. Big Picture
/// covers the screen with its own art, so it is opaque.
pub fn initial_glass(route: &Route, cx: &App) -> Glass {
    if matches!(route, Route::BigPicture) {
        Glass::Opaque
    } else {
        glass::resolve(models(cx).settings.read(cx).app.ui.translucency, cx)
    }
}

/// Launch a game, reporting failures as a notification.
pub fn launch_game(id: GameId, window: &mut Window, cx: &mut App) {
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
    let launch_id = id.clone();
    let task = irori_ui::run(
        cx,
        async move { b.launch(&launch_id, None, Vec::new()).await },
    );
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    if irori_ui::save_conflict::resolve_launch_error(
                        &id,
                        Default::default(),
                        &e,
                        window,
                        cx,
                    ) {
                        return;
                    }
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("shell.launch_failed")),
                        cx,
                    );
                });
            }
        })
        .detach();
}

/// Default route at startup: the welcome flow until the user finished or
/// skipped it, else the library.
pub fn initial_route(cx: &App) -> Route {
    if wants_onboarding(cx) {
        Route::Onboarding
    } else {
        Route::Library
    }
}

fn wants_onboarding(cx: &App) -> bool {
    let has_sideload = models(cx).library.read(cx).snapshot.count(Runner::Sideload) > 0;
    irori_manage::should_show_onboarding(cx) && !has_sideload
}

/// Whether a game exiting should bring Irori's window to the front: when
/// this game minimized it on launch, or while Big Picture is open.
fn should_activate_on_exit(minimized_for: Option<&GameId>, exited: &GameId, route: &Route) -> bool {
    minimized_for == Some(exited) || *route == Route::BigPicture
}

/// Key for the page entrance animation. Switching between sections inside
/// Settings reuses one key so the Settings sidebar stays steady.
fn page_transition_key(route: &Route) -> SharedString {
    if route.section() == "settings" {
        "page:settings".into()
    } else {
        format!("page:{route:?}").into()
    }
}

/// Where to go once the stores have loaded, if not where the user is.
fn route_once_loaded(current: &Route, wants_onboarding: bool) -> Option<Route> {
    (*current == Route::Onboarding && !wants_onboarding).then_some(Route::Library)
}

#[cfg(test)]
mod start_tests;

/// The title bar row laid out in a real window, so a change to the flex tracks
/// is measured where it ships.
#[cfg(test)]
pub(crate) mod title_bar_tests {
    use std::sync::{Arc, Mutex, Once};
    use std::time::{Duration, Instant};

    use super::*;
    use gpui_kit::{Bounds, Pixels, TestAppContext, VisualTestContext, px, size};
    use irori_core::{Paths, StatusKind};
    use irori_services::Backend;
    use irori_sideload::{SideloadApp, SideloadPlatform, SideloadStore};

    /// Long enough for the playing pill to reach its own truncation limit.
    const GAME_TITLE: &str = "A Deliberately Long Game Title, Part Two: The Return";

    /// Horizontal padding (`px_3`) on each side of `title-bar-content` at the
    /// default 16 px root size.
    const CONTENT_PADDING_PX: f32 = crate::title_bar::CONTENT_PADDING_REM * 16.;

    /// Serializes title-bar UI tests that render `tour::mark` or drive the
    /// process-global `irori_ui::tour` state so concurrent test threads cannot
    /// overwrite each other's anchor bounds or active flag.
    pub(crate) fn lock_tour_test() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    struct TitleBarHarness {
        downloads: Entity<irori_manage::DownloadsPill>,
        rail: crate::title_bar::RailConfig,
    }

    impl Render for TitleBarHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            h_flex().size_full().child(crate::title_bar::content(
                window,
                cx,
                self.rail,
                |_, _, _| {},
                |_, _, _| {},
                self.downloads.clone().into_any_element(),
            ))
        }
    }

    struct BarLayout {
        rail: Option<Bounds<Pixels>>,
        nav_back: Option<Bounds<Pixels>>,
        row: Bounds<Pixels>,
        search: Bounds<Pixels>,
        status: Bounds<Pixels>,
        pill: Option<Bounds<Pixels>>,
        downloads: Bounds<Pixels>,
    }

    /// Keep every file the backend writes in a private temporary directory.
    fn isolate_paths() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let root = tempfile::tempdir()
                .expect("a private test directory")
                .keep();
            // Another test in this binary must not have touched the real paths
            // first: this backend would then write to the user's own files.
            assert!(
                Paths::init(Paths::under(&root)),
                "the title bar test claims the paths first"
            );
        });
    }

    /// A real backend over a shelf with one manually added (browser) app.
    pub(crate) fn start(cx: &mut TestAppContext) -> (Backend, Arc<SideloadStore>) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static NEXT_STORE: AtomicUsize = AtomicUsize::new(0);
        isolate_paths();
        cx.executor().allow_parking();
        let store_dir = Paths::get()
            .store_config_dir(irori_core::Runner::Sideload)
            .join(format!(
                "test-{}",
                NEXT_STORE.fetch_add(1, Ordering::Relaxed)
            ));
        let made: Arc<Mutex<Option<Arc<SideloadStore>>>> = Arc::default();
        let slot = made.clone();
        let backend = Backend::start_for_tests(move |bus, settings| {
            let store = SideloadStore::with_config_dir(bus, settings, store_dir);
            *slot.lock().expect("the store slot") = Some(store.clone());
            vec![store]
        })
        .expect("the backend starts");
        let store = made
            .lock()
            .expect("the store slot")
            .clone()
            .expect("the store is built");
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend.clone(), cx);
            // main.rs does this; without it the shell's keys render as keys.
            irori_ui::i18n::register(crate::strings::CATALOGS);
            irori_settings::init(cx);
        });
        (backend, store)
    }

    /// Add a browser sideload game with `title` and wait for the library model.
    pub(crate) fn add_titled_game(
        cx: &mut TestAppContext,
        backend: &Backend,
        store: &SideloadStore,
        title: &str,
    ) -> GameId {
        let id = backend
            .runtime()
            .block_on(store.add_app(SideloadApp {
                title: title.into(),
                platform: SideloadPlatform::Browser,
                browser_url: Some("https://example.test/a-long-game".into()),
                ..Default::default()
            }))
            .expect("the app is added");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if cx.read(|cx| models(cx).library.read(cx).snapshot.get(&id).is_some()) {
                return id;
            }
            assert!(
                Instant::now() < deadline,
                "the library never listed the added app"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Add the game whose title the pill shows, and wait for the library model.
    pub(crate) fn add_game(
        cx: &mut TestAppContext,
        backend: &Backend,
        store: &SideloadStore,
    ) -> GameId {
        add_titled_game(cx, backend, store, GAME_TITLE)
    }

    /// Wait until the status model shows (or stops showing) `id` as playing.
    pub(crate) fn wait_for_status(cx: &mut TestAppContext, id: &GameId, playing: bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if cx.read(|cx| models(cx).statuses.read(cx).is_playing(id)) == playing {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the status model never caught up"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Draw the production title bar row in a window `width` wide and report
    /// what the layout engine placed.
    fn measure(cx: &mut TestAppContext, width: f32, collapsed: bool) -> BarLayout {
        let rail = crate::title_bar::RailConfig {
            show: true,
            collapsed,
            left_inset_px: 0.,
        };
        let window = cx.open_window(size(px(width), px(34.)), |_, cx| TitleBarHarness {
            downloads: cx.new(irori_manage::DownloadsPill::new),
            rail,
        });
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        cx.run_until_parked();
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| -> Bounds<Pixels> {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"))
        };
        let rail = cx.debug_bounds("title-bar-brand-rail");
        let nav_back = cx.debug_bounds("nav-back");
        let row = bounds(&mut cx, "title-bar-content");
        let search = bounds(&mut cx, "open-palette");
        let status = bounds(&mut cx, "title-bar-status");
        let downloads = bounds(&mut cx, "title-downloads");
        let pill = cx.debug_bounds("playing-pill");
        BarLayout {
            rail,
            nav_back,
            row,
            search,
            status,
            pill,
            downloads,
        }
    }

    fn assert_same_place(before: Bounds<Pixels>, after: Bounds<Pixels>) {
        assert!(
            (before.left().as_f32() - after.left().as_f32()).abs() < 0.01
                && (before.size.width.as_f32() - after.size.width.as_f32()).abs() < 0.01,
            "the search button moved: {before:?} → {after:?}"
        );
    }

    #[gpui_kit::test]
    fn the_search_button_keeps_its_place_when_the_playing_pill_appears(cx: &mut TestAppContext) {
        let _tour_guard = lock_tour_test();
        let (backend, store) = start(cx);
        let id = add_game(cx, &backend, &store);

        // The reported width: adding the pill used to drag the search button
        // half the pill's width to the left. With the integrated brand rail,
        // the search pill stays centred over the content area (`title-bar-content`).
        let wide_before = measure(cx, 2000., false);
        assert!(wide_before.pill.is_none(), "nothing plays yet");
        let rail = wide_before.rail.expect("brand rail is drawn");
        assert!(
            (rail.size.width.as_f32() - sidebar::WIDTH_REM * 16.).abs() < 0.5,
            "expanded brand rail matches sidebar width: {rail:?}"
        );
        let nav_back = wide_before.nav_back.expect("back arrow is drawn");
        assert!(
            nav_back.left() >= rail.right(),
            "navigation arrows sit after the brand rail boundary: {nav_back:?} vs {rail:?}"
        );
        assert!(
            (wide_before.search.center().x.as_f32() - wide_before.row.center().x.as_f32()).abs()
                < 0.5,
            "the search pill is centred over the content area: {:?} in {:?}",
            wide_before.search,
            wide_before.row
        );

        backend.statuses.set(&id, StatusKind::Playing);
        wait_for_status(cx, &id, true);
        let wide_after = measure(cx, 2000., false);
        assert!(wide_after.pill.is_some(), "the pill names the game");
        assert_same_place(wide_before.search, wide_after.search);

        // Narrow window with collapsed sidebar: the tracks share the bar, so the
        // search pill shortens instead of the groups overlapping each other.
        backend.statuses.clear(&id);
        wait_for_status(cx, &id, false);
        let narrow_before = measure(cx, 800., true);
        let collapsed_rail = narrow_before.rail.expect("collapsed brand rail is drawn");
        assert!(
            (collapsed_rail.size.width.as_f32() - sidebar::COLLAPSED_REM * 16.).abs() < 0.5,
            "collapsed brand rail matches collapsed sidebar width: {collapsed_rail:?}"
        );
        backend.statuses.set(&id, StatusKind::Playing);
        wait_for_status(cx, &id, true);
        let narrow_after = measure(cx, 800., true);

        assert_same_place(narrow_before.search, narrow_after.search);
        let pill = narrow_after
            .pill
            .expect("the pill is drawn in a narrow bar");
        assert!(
            pill.left() >= narrow_after.search.right(),
            "the pill stays clear of the search button: {pill:?} vs {:?}",
            narrow_after.search
        );
        let flush = |edge: Pixels| {
            (narrow_after.row.right().as_f32() - edge.as_f32() - CONTENT_PADDING_PX).abs() < 0.5
        };
        assert!(
            flush(narrow_after.status.right()),
            "the status group ends at the bar's content edge: {:?} in {:?}",
            narrow_after.status,
            narrow_after.row
        );
        assert!(
            flush(narrow_after.downloads.right()),
            "the downloads button stays inside the bar: {:?} in {:?}",
            narrow_after.downloads,
            narrow_after.row
        );
        assert!(
            narrow_after.search.size.width > px(120.),
            "the search button stays usable: {:?}",
            narrow_after.search
        );
    }

    struct IntegratedChromeHarness {
        downloads: Entity<irori_manage::DownloadsPill>,
        collapsed: bool,
        layout: gpui_kit::WindowButtonLayout,
    }

    impl Render for IntegratedChromeHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let left_buttons =
                crate::title_bar::shown(&self.layout.left, window.window_controls()).len();
            let rem_px = f32::from(window.rem_size());
            let left_inset_px = crate::title_bar::title_bar_left_inset_px(
                false,
                false,
                false,
                left_buttons,
                rem_px,
            );
            let rail = crate::title_bar::RailConfig {
                show: true,
                collapsed: self.collapsed,
                left_inset_px,
            };
            let on_toggle = cx.listener(|this, _, _, cx| {
                this.collapsed = !this.collapsed;
                cx.notify();
            });
            let content = crate::title_bar::content(
                window,
                cx,
                rail,
                on_toggle,
                |_, _, _| {},
                self.downloads.clone().into_any_element(),
            );
            let theme = cx.theme();
            v_flex()
                .relative()
                .size_full()
                .child(crate::title_bar::DesktopTitleBar::new(self.layout, content))
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .child(
                            v_flex()
                                .id("main-sidebar")
                                .debug_selector(|| "main-sidebar".into())
                                .relative()
                                .h_full()
                                .w(rems(if self.collapsed {
                                    sidebar::COLLAPSED_REM
                                } else {
                                    sidebar::WIDTH_REM
                                }))
                                .px_3()
                                .py_3()
                                .border_r_1()
                                .border_color(theme.sidebar_border)
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .mt_2()
                                        .pt_3()
                                        .border_t_1()
                                        .border_color(theme.sidebar_border)
                                        .child(
                                            h_flex()
                                                .relative()
                                                .w_full()
                                                .child(sidebar::big_picture_button(
                                                    self.collapsed,
                                                    cx,
                                                ))
                                                .child(irori_ui::tour::mark(
                                                    irori_ui::tour::anchors::BIG_PICTURE,
                                                )),
                                        ),
                                )
                                .child(irori_ui::tour::mark(irori_ui::tour::anchors::SIDEBAR)),
                        )
                        .child(div().flex_1().h_full()),
                )
                .when(irori_ui::tour::running(cx), |this| {
                    this.child(irori_ui::tour::tour(cx))
                })
        }
    }

    #[gpui_kit::test]
    fn integrated_topbar_brand_rail_toggles_and_respects_left_window_buttons(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{WindowButton, WindowButtonLayout};

        let _tour_guard = lock_tour_test();
        let _ = start(cx);
        let right_layout = WindowButtonLayout {
            left: [None; 3],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ],
        };
        let left_layout = WindowButtonLayout {
            left: [
                Some(WindowButton::Close),
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
            ],
            right: [None; 3],
        };

        let window = cx.open_window(size(px(1200.), px(700.)), |_, cx| IntegratedChromeHarness {
            downloads: cx.new(irori_manage::DownloadsPill::new),
            collapsed: false,
            layout: right_layout,
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        let draw = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        };
        draw(&mut vcx);

        // Right-side buttons: divider present, rail and sidebar align, Big Picture spans full inner width.
        assert!(
            vcx.debug_bounds("title-bar-controls-divider").is_some(),
            "vertical divider separates app controls from right window buttons"
        );
        assert!(
            vcx.debug_bounds("open-palette-kbd").is_some(),
            "search pill renders the shortcut badge"
        );
        let rail = vcx
            .debug_bounds("title-bar-brand-rail")
            .expect("expanded rail");
        let sidebar_bounds = vcx.debug_bounds("main-sidebar").expect("expanded sidebar");
        assert!(
            (rail.right().as_f32() - sidebar_bounds.right().as_f32()).abs() < 0.5,
            "expanded brand rail aligns with sidebar edge: {rail:?} vs {sidebar_bounds:?}"
        );
        let bp = vcx.debug_bounds("big-picture").expect("big picture button");
        // Sidebar has px_3 (12 px each side) + 1 px right border; Big Picture takes the full remaining width.
        assert!(
            (bp.size.width.as_f32() - (sidebar_bounds.size.width.as_f32() - 25.)).abs() < 1.5,
            "Big Picture occupies full footer width: {bp:?} inside {sidebar_bounds:?}"
        );

        // Click the collapse trigger in the brand rail -> switches to Option B collapsed rail.
        let toggle = vcx
            .debug_bounds("toggle-sidebar")
            .expect("collapse trigger in rail");
        vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::none());
        draw(&mut vcx);
        let collapsed_rail = vcx
            .debug_bounds("title-bar-brand-rail")
            .expect("collapsed rail");
        let collapsed_sidebar = vcx.debug_bounds("main-sidebar").expect("collapsed sidebar");
        assert!(
            (collapsed_rail.right().as_f32() - collapsed_sidebar.right().as_f32()).abs() < 0.5,
            "collapsed brand rail aligns with collapsed sidebar: {collapsed_rail:?} vs {collapsed_sidebar:?}"
        );
        assert!(
            vcx.debug_bounds("collapsed-brand-mark").is_some()
                && vcx.debug_bounds("collapsed-expand-icon").is_some(),
            "collapsed rail renders Option B bonfire + hover expand icon"
        );

        // Clicking the collapsed bonfire rail expands the sidebar back.
        let collapsed_toggle = vcx
            .debug_bounds("toggle-sidebar")
            .expect("collapsed expand button");
        vcx.simulate_click(collapsed_toggle.center(), gpui_kit::Modifiers::none());
        draw(&mut vcx);
        let reopened_sidebar = vcx.debug_bounds("main-sidebar").expect("reopened sidebar");
        assert!(
            (reopened_sidebar.size.width.as_f32() - sidebar::WIDTH_REM * 16.).abs() < 0.5,
            "clicking collapsed brand rail expands sidebar: {reopened_sidebar:?}"
        );

        // Switch to GNOME left-side window buttons: right divider disappears and
        // expanded brand rail still terminates right on the sidebar edge.
        window
            .update(&mut vcx, |view, _, cx| {
                view.layout = left_layout;
                cx.notify();
            })
            .expect("switch to left window buttons");
        draw(&mut vcx);
        assert!(
            vcx.debug_bounds("title-bar-controls-divider").is_none(),
            "no orphan right divider when window controls are on the left"
        );
        let left_rail = vcx
            .debug_bounds("title-bar-brand-rail")
            .expect("left-layout expanded rail");
        let left_sidebar = vcx
            .debug_bounds("main-sidebar")
            .expect("left-layout expanded sidebar");
        let expected_left_rail = crate::title_bar::brand_rail_width(
            false,
            3. * f32::from(gpui_kit::component::TITLE_BAR_HEIGHT),
            16.,
        );
        assert!(
            (left_rail.size.width.as_f32() - f32::from(expected_left_rail)).abs() < 0.5
                && left_rail.right() >= left_sidebar.right(),
            "left-buttons expanded rail respects minimum non-clipping width: {left_rail:?} vs {left_sidebar:?}"
        );

        // Quick Tour anchors (`SIDEBAR`, `PALETTE`, `BIG_PICTURE`) remain active and
        // highlight the redesigned regions accurately.
        vcx.update(|window, cx| {
            irori_ui::tour::start(window, cx);
        });
        draw(&mut vcx);
        draw(&mut vcx);
        let sidebar_highlight = vcx
            .debug_bounds("tour-highlight")
            .expect("tour highlights sidebar on step 1");
        assert!(
            sidebar_highlight.size.width >= left_sidebar.size.width,
            "sidebar tour highlight wraps sidebar: {sidebar_highlight:?} vs {left_sidebar:?}"
        );
        // Step 1 -> 2 (header) -> 3 (games) -> 4 (palette).
        for _ in 0..3 {
            vcx.simulate_keystrokes("right");
            draw(&mut vcx);
        }
        let search_bounds = vcx.debug_bounds("open-palette").expect("search pill");
        let palette_highlight = vcx
            .debug_bounds("tour-highlight")
            .expect("tour highlights search pill on step 4");
        assert!(
            (palette_highlight.center().x.as_f32() - search_bounds.center().x.as_f32()).abs() < 1.5,
            "palette tour highlight centres on open-palette: {palette_highlight:?} vs {search_bounds:?}"
        );
        // Step 4 -> 5 (Big Picture).
        vcx.simulate_keystrokes("right");
        draw(&mut vcx);
        let bp_bounds = vcx.debug_bounds("big-picture").expect("big picture button");
        let bp_highlight = vcx
            .debug_bounds("tour-highlight")
            .expect("tour highlights Big Picture on step 5");
        assert!(
            (bp_highlight.center().x.as_f32() - bp_bounds.center().x.as_f32()).abs() < 1.5,
            "Big Picture tour highlight centres on full-width footer button: {bp_highlight:?} vs {bp_bounds:?}"
        );
        // Clean up global tour state.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert!(!vcx.read(irori_ui::tour::running));
    }

    #[gpui_kit::test]
    fn title_bar_controls_do_not_trigger_drag_or_zoom_and_handle_sidebarless_routes(
        cx: &mut TestAppContext,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct DragProbeHarness {
            downloads: Entity<irori_manage::DownloadsPill>,
            rail: crate::title_bar::RailConfig,
            bubbled_downs: Arc<AtomicUsize>,
        }

        impl Render for DragProbeHarness {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let bubbled = self.bubbled_downs.clone();
                h_flex()
                    .size_full()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        bubbled.fetch_add(1, Ordering::SeqCst);
                    })
                    .child(crate::title_bar::content(
                        window,
                        cx,
                        self.rail,
                        |_, _, _| {},
                        |_, _, _| {},
                        self.downloads.clone().into_any_element(),
                    ))
            }
        }

        let _tour_guard = lock_tour_test();
        let _ = start(cx);
        let bubbled_downs = Arc::new(AtomicUsize::new(0));
        let window = cx.open_window(size(px(1100.), px(34.)), |window, cx| {
            let body = cx.new(|cx| DragProbeHarness {
                downloads: cx.new(irori_manage::DownloadsPill::new),
                rail: crate::title_bar::RailConfig {
                    show: true,
                    collapsed: false,
                    left_inset_px: 0.,
                },
                bubbled_downs: bubbled_downs.clone(),
            });
            gpui_kit::component::Root::new(body, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        let draw = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        };

        // Build 3-step history: Library -> Downloads -> Stores.
        vcx.update(|_, cx| {
            nav::navigate(Route::Library, cx);
            nav::navigate(Route::Downloads, cx);
            nav::navigate(Route::Stores, cx);
        });
        draw(&mut vcx);

        // Interactive title-bar controls must absorb left mouse-down so pressing
        // or rapidly double-clicking them never starts a window drag or zoom.
        let back = vcx.debug_bounds("nav-back").expect("nav-back rendered");
        let toggle = vcx
            .debug_bounds("toggle-sidebar")
            .expect("toggle-sidebar rendered");
        let search = vcx
            .debug_bounds("open-palette")
            .expect("open-palette rendered");
        let downloads = vcx
            .debug_bounds("title-downloads")
            .expect("title-downloads rendered");
        vcx.simulate_click(back.center(), gpui_kit::Modifiers::none());
        vcx.simulate_click(back.center(), gpui_kit::Modifiers::none());
        vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::none());
        vcx.simulate_click(search.center(), gpui_kit::Modifiers::none());
        vcx.simulate_click(downloads.center(), gpui_kit::Modifiers::none());
        draw(&mut vcx);
        vcx.update(|window, cx| {
            assert!(
                window.has_active_dialog(cx),
                "clicking the idle downloads button should open the Add Download dialog directly"
            );
            window.close_all_dialogs(cx);
        });
        draw(&mut vcx);
        assert_eq!(
            vcx.read(|cx| navigator(cx).read(cx).current().clone()),
            Route::Library,
            "double-clicking nav-back should step back through history"
        );
        assert_eq!(
            bubbled_downs.load(Ordering::SeqCst),
            0,
            "interactive title-bar controls must not bubble left mouse-down to drag/zoom handlers"
        );

        // Empty space between nav arrows and search pill stays draggable.
        let forward = vcx
            .debug_bounds("nav-forward")
            .expect("nav-forward rendered");
        let drag_x = px((forward.right().as_f32() + search.left().as_f32()) * 0.5);
        vcx.simulate_mouse_down(
            gpui_kit::point(drag_x, search.center().y),
            MouseButton::Left,
            gpui_kit::Modifiers::none(),
        );
        vcx.run_until_parked();
        assert_eq!(
            bubbled_downs.load(Ordering::SeqCst),
            1,
            "empty title bar space must remain draggable"
        );

        // Sidebarless routes: Onboarding hides brand rail, nav arrows, and search pill;
        // YearInReview hides only the brand rail while keeping nav arrows and search pill.
        let rail_hidden = crate::title_bar::RailConfig {
            show: false,
            collapsed: false,
            left_inset_px: 0.,
        };
        let bar_window = cx.open_window(size(px(1000.), px(34.)), |_, cx| TitleBarHarness {
            downloads: cx.new(irori_manage::DownloadsPill::new),
            rail: rail_hidden,
        });
        let mut bar_vcx = VisualTestContext::from_window(bar_window.into(), cx);
        bar_vcx.update(|_, cx| nav::navigate(Route::Onboarding, cx));
        draw(&mut bar_vcx);
        assert!(bar_vcx.debug_bounds("title-bar-brand-rail").is_none());
        assert!(bar_vcx.debug_bounds("nav-back").is_none());
        assert!(bar_vcx.debug_bounds("open-palette").is_none());
        assert!(bar_vcx.debug_bounds("title-downloads").is_some());

        bar_vcx.update(|_, cx| nav::navigate(Route::YearInReview(Some(2025)), cx));
        draw(&mut bar_vcx);
        assert!(bar_vcx.debug_bounds("title-bar-brand-rail").is_none());
        assert!(bar_vcx.debug_bounds("nav-back").is_some());
        let search = bar_vcx
            .debug_bounds("open-palette")
            .expect("search pill stays visible on YearInReview");
        let row = bar_vcx
            .debug_bounds("title-bar-content")
            .expect("title-bar-content");
        assert!(
            (search.center().x.as_f32() - row.center().x.as_f32()).abs() < 0.5,
            "search pill remains centred on sidebarless routes: {search:?} in {row:?}"
        );

        // Restore Library route so subsequent tests see the default route.
        bar_vcx.update(|_, cx| nav::navigate(Route::Library, cx));
    }

    struct MouseNavHarness {
        enabled: bool,
        occluded: bool,
    }

    impl Render for MouseNavHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            bind_mouse_navigation(
                div().id("mouse-nav-root").relative().size_full(),
                self.enabled,
            )
            .when(self.occluded, |this| {
                this.child(
                    div()
                        .id("mouse-nav-occluder")
                        .absolute()
                        .inset_0()
                        .occlude(),
                )
            })
        }
    }

    #[gpui_kit::test]
    fn mouse_side_buttons_navigate_history_unless_occluded_or_disabled(cx: &mut TestAppContext) {
        let _ = start(cx);
        let window = cx.open_window(size(px(400.), px(300.)), |_, _| MouseNavHarness {
            enabled: true,
            occluded: false,
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            nav::navigate(Route::Downloads, cx);
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let pos = gpui_kit::point(px(100.), px(100.));
        let mods = gpui_kit::Modifiers::default();

        vcx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Back), mods);
        vcx.run_until_parked();
        assert_eq!(
            vcx.read(|cx| navigator(cx).read(cx).current().clone()),
            Route::Library
        );

        vcx.simulate_mouse_down(
            pos,
            MouseButton::Navigate(NavigationDirection::Forward),
            mods,
        );
        vcx.run_until_parked();
        assert_eq!(
            vcx.read(|cx| navigator(cx).read(cx).current().clone()),
            Route::Downloads
        );

        // An occluded overlay (dialog, sheet, palette) must absorb pointer clicks.
        window
            .update(&mut vcx, |view, _, cx| {
                view.occluded = true;
                cx.notify();
            })
            .expect("update mouse nav harness");
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        vcx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Back), mods);
        vcx.run_until_parked();
        assert_eq!(
            vcx.read(|cx| navigator(cx).read(cx).current().clone()),
            Route::Downloads
        );

        // Disabled (Big Picture mode) ignores mouse side buttons.
        window
            .update(&mut vcx, |view, _, cx| {
                view.occluded = false;
                view.enabled = false;
                cx.notify();
            })
            .expect("disable mouse nav harness");
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        vcx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Back), mods);
        vcx.run_until_parked();
        assert_eq!(
            vcx.read(|cx| navigator(cx).read(cx).current().clone()),
            Route::Downloads
        );
    }

    struct TourOccludeHarness {
        title_clicks: Arc<std::sync::atomic::AtomicUsize>,
        body_clicks: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Render for TourOccludeHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let title_clicks = self.title_clicks.clone();
            let body_clicks = self.body_clicks.clone();
            v_flex()
                .id("tour-harness-shell")
                .relative()
                .size_full()
                .child(
                    h_flex()
                        .id("tour-harness-title-bar")
                        .debug_selector(|| "tour-harness-title-bar".into())
                        .h(gpui_kit::component::TITLE_BAR_HEIGHT)
                        .w_full()
                        .items_center()
                        .child(
                            Button::new("tour-harness-title-btn")
                                .debug_selector(|| "tour-harness-title-btn".into())
                                .small()
                                .label("Close")
                                .on_click(move |_, _, _| {
                                    title_clicks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                                }),
                        ),
                )
                .child(
                    div().flex_1().w_full().p_4().child(
                        Button::new("tour-harness-body-btn")
                            .debug_selector(|| "tour-harness-body-btn".into())
                            .small()
                            .label("Body")
                            .on_click(move |_, _, _| {
                                body_clicks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            }),
                    ),
                )
                .when(irori_ui::tour::running(cx), |this| {
                    this.child(irori_ui::tour::tour(cx))
                })
        }
    }

    #[gpui_kit::test]
    fn tour_occlude_starts_below_title_bar_and_keeps_title_bar_clickable(cx: &mut TestAppContext) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let _tour_guard = lock_tour_test();
        let _ = start(cx);
        let title_clicks = Arc::new(AtomicUsize::new(0));
        let body_clicks = Arc::new(AtomicUsize::new(0));
        let window = cx.open_window(size(px(1000.), px(700.)), |_, _| TourOccludeHarness {
            title_clicks: title_clicks.clone(),
            body_clicks: body_clicks.clone(),
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            irori_ui::tour::start(window, cx);
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let title_bar = vcx
            .debug_bounds("tour-harness-title-bar")
            .expect("title bar rendered");
        let occlude = vcx
            .debug_bounds("tour-occlude")
            .expect("tour occlude scrim rendered");
        assert!(
            occlude.top() >= title_bar.bottom(),
            "tour occlude ({occlude:?}) must start at or below title bar ({title_bar:?})"
        );

        let title_btn = vcx
            .debug_bounds("tour-harness-title-btn")
            .expect("title button rendered");
        vcx.simulate_click(title_btn.center(), gpui_kit::Modifiers::none());
        vcx.run_until_parked();
        assert_eq!(
            title_clicks.load(Ordering::SeqCst),
            1,
            "title bar controls must stay clickable during Quick Tour"
        );

        let body_btn = vcx
            .debug_bounds("tour-harness-body-btn")
            .expect("body button rendered");
        vcx.simulate_click(body_btn.center(), gpui_kit::Modifiers::none());
        vcx.run_until_parked();
        assert_eq!(
            body_clicks.load(Ordering::SeqCst),
            0,
            "body controls below the title bar must remain occluded during Quick Tour"
        );

        // Dismiss the tour so global tour state stays clean for other tests.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert!(!vcx.read(irori_ui::tour::running));
    }

    #[gpui_kit::test]
    fn title_bar_pills_keep_vertical_clearance_inside_bar(cx: &mut TestAppContext) {
        let _tour_guard = lock_tour_test();
        struct ClearanceHarness {
            downloads: Entity<irori_manage::DownloadsPill>,
            layout: gpui_kit::WindowButtonLayout,
        }
        impl Render for ClearanceHarness {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let rail = crate::title_bar::RailConfig {
                    show: true,
                    collapsed: false,
                    left_inset_px: 0.,
                };
                let content = crate::title_bar::content(
                    window,
                    cx,
                    rail,
                    |_, _, _| {},
                    |_, _, _| {},
                    self.downloads.clone().into_any_element(),
                );
                v_flex()
                    .size_full()
                    .child(crate::title_bar::DesktopTitleBar::new(self.layout, content))
            }
        }

        let _ = start(cx);
        let layout = gpui_kit::WindowButtonLayout {
            left: [None; 3],
            right: [
                Some(gpui_kit::WindowButton::Minimize),
                Some(gpui_kit::WindowButton::Maximize),
                Some(gpui_kit::WindowButton::Close),
            ],
        };
        let window = cx.open_window(size(px(1200.), px(64.)), |_, cx| ClearanceHarness {
            downloads: cx.new(irori_manage::DownloadsPill::new),
            layout,
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let bar = vcx
            .debug_bounds("title-bar-content")
            .expect("title bar rendered");
        let search = vcx.debug_bounds("open-palette").expect("search pill");
        let downloads = vcx.debug_bounds("title-downloads").expect("downloads pill");

        for (name, pill) in [("search", search), ("downloads", downloads)] {
            let top_gap = f32::from(pill.top() - bar.top());
            let bottom_gap = f32::from(bar.bottom() - pill.bottom());
            assert!(
                top_gap >= 4.0 && bottom_gap >= 4.0,
                "{name} pill lacks vertical clearance in title bar: top={top_gap:.1}px bottom={bottom_gap:.1}px ({pill:?} in {bar:?})"
            );
        }
    }

    #[gpui_kit::test]
    fn crash_notification_review_action_and_body_click_do_not_panic_or_double_open(
        cx: &mut TestAppContext,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct EmptyBody;
        impl Render for EmptyBody {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full()
            }
        }

        let _tour_guard = lock_tour_test();
        let _ = start(cx);
        let window = cx.open_window(size(px(1000.), px(700.)), |window, cx| {
            let body = cx.new(|_| EmptyBody);
            gpui_kit::component::Root::new(body, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);

        let opens = Arc::new(AtomicUsize::new(0));
        let path = std::path::PathBuf::from("crash-test.txt");

        // 1. Clicking "Review & report" must not panic and must open the sheet once.
        let opens_action = opens.clone();
        vcx.update(|window, cx| {
            let note = last_crash_notification(
                path.clone(),
                std::rc::Rc::new(move |_, _, _| {
                    opens_action.fetch_add(1, Ordering::SeqCst);
                }),
            );
            window.push_notification(note, cx);
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.background_executor
            .advance_clock(Duration::from_millis(500));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });

        let action_btn = vcx
            .debug_bounds("crash-review-report")
            .expect("Review & report button rendered");
        vcx.simulate_click(action_btn.center(), gpui_kit::Modifiers::none());
        vcx.run_until_parked();
        assert_eq!(
            opens.load(Ordering::SeqCst),
            1,
            "clicking Review & report must open the crash sheet exactly once"
        );

        vcx.background_executor
            .advance_clock(Duration::from_millis(400));
        vcx.run_until_parked();

        // 2. Clicking the notification body must also dismiss cleanly without panic.
        let opens_body = opens.clone();
        vcx.update(|window, cx| {
            let note = last_crash_notification(
                path.clone(),
                std::rc::Rc::new(move |_, _, _| {
                    opens_body.fetch_add(1, Ordering::SeqCst);
                }),
            );
            window.push_notification(note, cx);
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.background_executor
            .advance_clock(Duration::from_millis(500));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });

        let action_btn = vcx
            .debug_bounds("crash-review-report")
            .expect("Review & report button rendered for body click");
        let body_point = gpui_kit::point(action_btn.left() - px(40.), action_btn.center().y);
        vcx.simulate_click(body_point, gpui_kit::Modifiers::none());
        vcx.run_until_parked();
        assert_eq!(
            opens.load(Ordering::SeqCst),
            2,
            "clicking the crash notification body must open the crash sheet once"
        );
    }
}
