//! The main window: title bar, sidebar navigation and the routed content area.

mod actions;
mod keyring_notice;
mod notices;
mod render;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
pub(crate) mod title_bar_tests;
#[cfg(test)]
mod viewer_mode_tests;

pub(crate) use actions::block_in_viewer_mode;
pub use actions::{
    initial_glass, initial_route, install_game, launch_game, notify_viewer_mode_blocked,
};
use actions::{page_transition_key, route_once_loaded, should_activate_on_exit, wants_onboarding};

#[cfg(test)]
use irori_core::{NoticeLevel, Runner};
#[cfg(test)]
use keyring_notice::is_logins_locked;
use notices::{PowerCountdownNote, build_notice_toast, last_crash_notification};
#[cfg(test)]
use notices::{has_wine_rollback_shortcut, is_power_countdown};
#[cfg(test)]
use render::bind_mouse_navigation;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, ParentElement as _, Styled as _,
    Subscription, Task, Window, div,
};
use irori_core::GameId;
use irori_ui::glass::{self, Glass};
use irori_ui::i18n::t;
use irori_ui::models::{self, models};
use irori_ui::nav::{Route, navigator};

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
    media_pill: Entity<crate::title_bar_media::TitleBarMediaPill>,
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
                this.pages.evict_idle_downloads(cx);
                cx.notify();
            }),
            cx.observe(&m.components, |this, _, cx| {
                this.pages.evict_idle_downloads(cx);
                cx.notify();
            }),
            cx.observe(&m.library, |this, _, cx| {
                this.settle_start(cx);
                cx.notify();
            }),
            cx.observe(&m.accounts, |this, _, cx| {
                this.settle_start(cx);
                cx.notify();
            }),
            cx.observe_in(&m.notices, window, |this, notices, window, cx| {
                this.show_notices(&notices, window, cx);
            }),
            cx.observe_in(&m.statuses, window, |this, _, window, cx| {
                this.show_log_on_launch(window, cx);
                let was_playing = this.playing_ticker.is_some();
                this.sync_playing_ticker(cx);
                if !was_playing && this.playing_ticker.is_some() {
                    this.pages.evict_for_background(window, cx, "game_launch");
                }
                this.minimize_on_launch(window, cx);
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
                cx.notify();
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
            // Catch up on external client installs (such as Steam) when returning
            // to Irori after an Install, Uninstall, or Verify handoff.
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    irori_ui::system_notify::came_to_front(cx);
                    let backend = irori_ui::backend(cx);
                    if backend.has_recent_client_action() {
                        irori_ui::state::run_infallible(cx, async move {
                            backend.rescan_after_client_action().await;
                        })
                        .detach();
                    }
                }
            }),
            cx.observe_window_visibility(window, |this, visibility, window, cx| {
                if visibility == gpui_kit::WindowVisibility::Hidden {
                    this.pages.evict_for_background(window, cx, "window_hidden");
                }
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
            media_pill: cx.new(crate::title_bar_media::TitleBarMediaPill::new),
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
            images: irori_ui::art::LruImageCache::new(12, cx),
            _subscriptions: subs,
        }
    }

    /// Correct the first route and sweep startup allocations once stores finish loading.
    fn settle_start(&mut self, cx: &mut Context<Self>) {
        let backend = irori_ui::backend(cx);
        let caught_up = models(cx).library.read(cx).snapshot.revision == backend.library().revision;
        if self.start_settled || !backend.stores_ready() || !caught_up {
            return;
        }
        self.start_settled = true;
        let nav = navigator(cx);
        if let Some(route) = route_once_loaded(nav.read(cx).current(), wants_onboarding(cx)) {
            nav.update(cx, |nav, cx| nav.replace(route, cx));
        }
        cx.defer(|cx| crate::tray_hide::sweep_executors(cx, "startup_settled"));
    }

    fn show_last_crash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = crate::crash::take_pending(cx) else {
            return;
        };
        let note = last_crash_notification(
            path,
            std::rc::Rc::new(irori_settings::open_crash_report_sheet),
            cx,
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
            let note = build_notice_toast(&n, cx);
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
            irori_game::open_diagnostics(id, window, cx);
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
    pub(super) fn auto_collapse_sidebar(window: &Window, cx: &App) -> bool {
        Self::is_narrow(window) || sidebar::route_has_inner_nav(navigator(cx).read(cx).current())
    }

    /// Whether the sidebar shows collapsed right now: the saved choice, except
    /// in narrow windows or inner-nav routes, where it collapses unless opened
    /// by hand.
    pub(super) fn sidebar_collapsed_now(&self, window: &Window, cx: &App) -> bool {
        if Self::auto_collapse_sidebar(window, cx) {
            !self.narrow_expanded
        } else {
            self.sidebar_collapsed
        }
    }

    /// Ctrl+B and the sidebar button. In a narrow window or inner-nav route
    /// this only opens the sidebar for now; the saved preference stays for
    /// primary views.
    pub(super) fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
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
        cx.background_spawn(async move {
            b.settings
                .update_app(|s| s.ui.sidebar_collapsed = collapsed);
        })
        .detach();
        cx.notify();
    }
}

impl Focusable for AppShell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
