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

pub(crate) use actions::{block_in_viewer_mode, report_launch_error};
pub use actions::{
    initial_glass, initial_route, install_game, launch_game, notify_viewer_mode_blocked,
};
use actions::{page_transition_key, route_once_loaded, should_activate_on_exit, wants_onboarding};

#[cfg(test)]
use irori_core::{NoticeLevel, Runner};
#[cfg(test)]
use keyring_notice::is_logins_locked;
pub(crate) use notices::with_dismiss_action;
use notices::{
    PowerCountdownNote, build_notice_toast, last_crash_notification, trial_recovery_notification,
};
#[cfg(test)]
use notices::{has_wine_rollback_shortcut, is_power_countdown, offers_installed_prepare_shortcut};
#[cfg(test)]
use render::bind_mouse_navigation;

use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement as _,
    ParentElement as _, Styled as _, Subscription, Task, Window, div,
};
use irori_core::GameId;
use irori_ui::animated_backdrop::{self as anim_art, BackdropPauseReason};
use irori_ui::components::{
    CapsuleBtn, ModalShellSpec, close_modal_button, modal_footer, open_modal_shell,
};
use irori_ui::glass::{self, Glass};
use irori_ui::i18n::t;
use irori_ui::models::{self, models};
use irori_ui::nav::{Route, navigator};

use crate::pages::Pages;
use crate::palette::Palette;
use crate::sidebar;

/// How far a newly shown page rises into place, in pixels.
const PAGE_RISE_PX: f32 = 4.0;

/// Debounced window placement waiting to be written to settings.
type PendingPlacement = std::sync::Arc<parking_lot::Mutex<Option<crate::placement::Saved>>>;

fn current_placement(window: &Window, cx: &App) -> Option<crate::placement::Saved> {
    let previous = crate::placement::Saved::from_prefs(&models(cx).settings.read(cx).app.ui);
    crate::placement::current(window, &previous, cx)
}

/// Persist `saved` window placement if it differs from settings.
fn persist_placement_if_changed(
    backend: &irori_services::Backend,
    saved: &crate::placement::Saved,
) {
    if crate::placement::Saved::from_prefs(&backend.settings.app().ui) != *saved {
        backend
            .settings
            .update_app(|s| crate::placement::store(saved, &mut s.ui));
    }
}

/// Persist any pending debounced window placement synchronously before close.
fn flush_pending_placement(pending: &PendingPlacement, cx: &App) {
    if let Some(saved) = pending.lock().take() {
        persist_placement_if_changed(&irori_ui::backend(cx), &saved);
    }
}

/// Guard window close when closing would quit the app (not hiding to the tray)
/// and transfers are active, offering Keep open, Minimize (when tray is
/// available), and Pause & quit.
fn install_close_guard(window: &mut Window, pending: PendingPlacement, cx: &App) {
    let allow_close = Rc::new(std::cell::Cell::new(false));
    window.on_window_should_close(cx, move |window, cx| {
        if allow_close.get()
            || crate::tray_hide::available(cx)
            || !irori_ui::backend(cx).has_active_transfers()
        {
            flush_pending_placement(&pending, cx);
            return true;
        }
        if window.has_active_dialog(cx) {
            return false;
        }
        let allow_quit = allow_close.clone();
        let pending_quit = pending.clone();
        let show_minimize = crate::tray_hide::tray_running(cx);
        let body = Rc::new(|_: &mut Window, cx: &mut App| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("shell.quit_downloads.body"))
                .into_any_element()
        });
        let footer = Rc::new(move |_: &mut Window, cx: &mut App| {
            let mut actions = vec![close_modal_button(
                "quit-downloads-keep",
                t("shell.quit_downloads.keep_open"),
            )];
            if show_minimize {
                let mut minimize = CapsuleBtn::outline(
                    "quit-downloads-minimize",
                    t("shell.quit_downloads.minimize"),
                );
                minimize.on_click = Some(Box::new(|_, window, cx| {
                    window.close_dialog(cx);
                    window.minimize_window();
                }));
                actions.push(minimize.into_any_element());
            }
            let (allow_quit, pending_quit) = (allow_quit.clone(), pending_quit.clone());
            let mut pause_quit = CapsuleBtn::danger(
                "quit-downloads-pause-quit",
                t("shell.quit_downloads.pause_and_quit"),
            );
            pause_quit.on_click = Some(Box::new(move |_, window, cx| {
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
            }));
            actions.push(pause_quit.into_any_element());
            modal_footer(None, actions, cx)
        });
        open_modal_shell(
            ModalShellSpec::new(t("shell.quit_downloads.title"), 30.0),
            body,
            Some(footer),
            window,
            cx,
        );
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
    rail_override: bool,
    /// Temporarily expanded while narrow; forgotten once wide again.
    narrow_expanded: bool,
    recent: Entity<sidebar::RecentGames>,
    saved_views: Entity<sidebar::SavedViewsNav>,
    media_pill: Entity<crate::title_bar_media::TitleBarMediaPill>,
    downloads_pill: Entity<irori_downloads::DownloadsPill>,
    downloads_badge: Entity<irori_downloads::DownloadsBadge>,
    getting_started_badge: Entity<irori_onboarding::GettingStartedBadge>,
    hold_hint: Entity<irori_bp_overlay::gamepad::HoldHintView>,
    autostart: (bool, bool),
    minimized_for: Option<GameId>,
    log_shown_for: Option<GameId>,
    playing_ticker: Option<Task<()>>,
    applied_ui: Option<irori_settings_schema::settings::UiPrefs>,
    glass: Option<Glass>,
    start_settled: bool,
    placement_save: Option<Task<()>>,
    pending_placement: PendingPlacement,
    start_maximized: bool,
    middle_scroll: irori_ui::middle_scroll::MiddleScroll,
    pointer_activity: irori_ui::pointer_activity::PointerActivity,
    /// Fallback LRU image cache so shell images never hit GPUI's unbounded cache.
    images: Entity<irori_ui::art::LruImageCache>,
    /// Follows library filters once the library view mounts so the top Library
    /// button avoids double-highlighting alongside an active pinned item.
    library_filters: Option<Subscription>,
    /// Floating `TrialBar` view mounted only while a Quick Peek or `TrialSession` is active.
    trial_bar: Option<gpui_kit::AnyView>,
    #[cfg(feature = "feature-extensions")]
    profiles: irori_extensions_ui::slots_prefs::ProfileRouter,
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
        let saved_views_model = irori_library::saved_views(cx);
        let mut subs = vec![
            cx.observe_in(&nav, window, |this, nav, window, cx| {
                let in_big_picture = *nav.read(cx).current() == Route::BigPicture;
                this.on_route_changed(in_big_picture, window, cx);
            }),
            cx.observe(&saved_views_model, |_, _, cx| cx.notify()),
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
                this.sync_playing_ticker(window, cx);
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
                this.on_settings_changed(&settings, window, cx);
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
                anim_art::set_paused_in(
                    BackdropPauseReason::WindowBlurred,
                    !window.is_window_active(),
                    window,
                    cx,
                );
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
                let hidden = visibility == gpui_kit::WindowVisibility::Hidden;
                anim_art::set_paused_in(BackdropPauseReason::HiddenToTray, hidden, window, cx);
                if hidden {
                    this.pages.evict_for_background(window, cx, "window_hidden");
                }
            }),
        ];
        if let Some(hints) = irori_ui::controller_hint::model(cx) {
            subs.push(cx.observe(&hints, |_, _, cx| cx.notify()));
        }
        #[cfg(feature = "feature-extensions")]
        {
            irori_extensions_ui::attach_ui_bridge(window, cx);
            let slot_host = irori_extensions_ui::slot_host::install_slot_host(cx);
            subs.push(cx.observe(&slot_host, |_, _, cx| cx.notify()));
            irori_extensions_ui::slot_host::desk_policy::trigger_moments(
                "boot", "desktop", window, cx,
            );
        }
        #[cfg(feature = "feature-extensions")]
        subs.push(Self::watch_profile_displays(window, cx));
        let pending_placement: PendingPlacement = Default::default();
        // The root view exists once this effect cycle ends, before the first
        // frame is drawn.
        cx.defer_in(window, |this, window, cx| this.sync_glass(window, cx));
        install_close_guard(window, pending_placement.clone(), cx);
        // Notices and sessions that ended while no window was open (started
        // in the tray, or closed to it).
        cx.defer_in(window, |this, window, cx| {
            this.settle_start(cx);
            #[cfg(feature = "feature-extensions")]
            this.observe_profile(window, cx);
            let m = models(cx).clone();
            this.show_notices(&m.notices, window, cx);
            this.on_sessions(&m.sessions, window, cx);
            crate::app_update::show(window, cx);
            this.show_last_crash(window, cx);
            this.show_trial_recovery_notice(window, cx);
            #[cfg(feature = "feature-extensions")]
            irori_extensions_ui::slot_host::ensure_sidebar_pages(cx);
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
        anim_art::sync_settings_in(reduce, initial_ui.animated_artwork, window, cx);
        anim_art::set_paused_in(BackdropPauseReason::HiddenToTray, false, window, cx);
        Self {
            focus: cx.focus_handle(),
            sidebar_focus: cx.focus_handle(),
            content_focus: cx.focus_handle(),
            palette: Palette::default(),
            pages: Pages::default(),
            sidebar_collapsed: collapsed,
            rail_override: false,
            narrow_expanded: false,
            recent: cx.new(sidebar::RecentGames::new),
            saved_views: cx.new(sidebar::SavedViewsNav::new),
            media_pill: cx.new(crate::title_bar_media::TitleBarMediaPill::new),
            downloads_pill: cx.new(irori_downloads::DownloadsPill::new),
            downloads_badge: cx.new(irori_downloads::DownloadsBadge::new),
            getting_started_badge: cx.new(irori_onboarding::GettingStartedBadge::new),
            hold_hint: irori_bp_overlay::gamepad::HoldHintView::new(window, cx),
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
            pointer_activity: Default::default(),
            images: irori_ui::art::LruImageCache::new(12, cx),
            library_filters: None,
            trial_bar: None,
            #[cfg(feature = "feature-extensions")]
            profiles: Default::default(),
            _subscriptions: subs,
        }
    }

    #[cfg(feature = "feature-extensions")]
    fn watch_profile_displays(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let handle = window.window_handle();
        let shell = cx.weak_entity();
        cx.observe_displays(move |_, cx| {
            let shell = shell.clone();
            cx.defer(move |cx| {
                if let Some(owner) = shell.upgrade()
                    && let Err(e) = handle.update(cx, |_, window, cx| {
                        owner.update(cx, |this, cx| this.observe_profile(window, cx))
                    })
                {
                    tracing::debug!("profile monitor window closed: {e:#}");
                }
            });
        })
    }

    #[cfg(feature = "feature-extensions")]
    fn observe_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let big = *navigator(cx).read(cx).current() == Route::BigPicture;
        self.profiles.observe(big, window, cx);
    }

    fn on_settings_changed(
        &mut self,
        settings: &Entity<models::SettingsModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = settings.read(cx).app.ui_language.clone();
        if lang != irori_ui::i18n::language() {
            irori_ui::i18n::set_language(&lang);
            window.refresh();
        }
        let prefs = settings.read(cx).app.ui.clone();
        if self.start_maximized && !prefs.start_maximized {
            self.placement_save = None;
            self.pending_placement.lock().take();
        }
        self.start_maximized = prefs.start_maximized;
        // GPUI holds every animation still while this is set.
        let reduce = irori_ui::style::reduce_motion(cx);
        cx.set_reduce_motion(reduce);
        anim_art::sync_settings_in(reduce, prefs.animated_artwork, window, cx);
        // Settings notify for every change; re-theme only when the
        // appearance preferences did.
        #[cfg(feature = "feature-extensions")]
        if self
            .applied_ui
            .as_ref()
            .is_some_and(|prev| prev.profile_policy.routes != prefs.profile_policy.routes)
        {
            let big = *navigator(cx).read(cx).current() == Route::BigPicture;
            self.profiles.rebase(big, &prefs.profile_policy, cx);
        }
        if self.applied_ui.as_ref() != Some(&prefs) {
            irori_ui::theme::apply(&prefs, Some(window), cx);
            self.applied_ui = Some(prefs);
        }
        self.sync_glass(window, cx);
        let app = &settings.read(cx).app;
        let autostart = (app.start_with_system, app.start_with_system_minimized);
        if autostart != self.autostart {
            self.autostart = autostart;
            crate::autostart::sync(autostart.0, autostart.1, crate::autostart::Trigger::Changed);
        }
        #[cfg(feature = "feature-extensions")]
        irori_extensions_ui::slot_host::ensure_sidebar_pages(cx);
        cx.notify();
    }

    /// Keep translucency, backdrop slots, and keyboard focus in sync when the
    /// active route changes so unmounted child controls never strand focus
    /// outside `AppShell`'s key context.
    fn on_route_changed(
        &mut self,
        in_big_picture: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "feature-extensions")]
        {
            self.profiles.observe(in_big_picture, window, cx);
            let route_str = navigator(cx).read(cx).current().section().to_owned();
            let is_dark = gpui_kit::component::ActiveTheme::theme(&**cx)
                .mode
                .is_dark();
            irori_extensions_ui::slot_host::desk_policy::update_live_desktop_state(
                cx,
                |st: &mut irori_extensions_ui::slot_host::desk_policy::LiveDesktopState| {
                    st.mode = if in_big_picture {
                        "bigpicture"
                    } else {
                        "desktop"
                    };
                    st.scheme = if is_dark { "dark" } else { "light" };
                    st.active_route = route_str;
                },
            );
            if in_big_picture {
                irori_extensions_ui::slot_host::desk_policy::trigger_moments(
                    "bigpicture_enter",
                    "bigpicture",
                    window,
                    cx,
                );
            }
        }
        sidebar::clear_active_addon_page(cx);
        self.sync_glass(window, cx);
        anim_art::evict_active_slots_in(window, cx);
        if !in_big_picture && !self.sidebar_focus.contains_focused(window, cx) {
            self.content_focus.focus(window, cx);
        }
        cx.notify();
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
        cx.defer(crate::tray_hide::schedule_startup_reclaim);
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

    fn show_trial_recovery_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(trial_id) = irori_ui::backend(cx).boot_guard.take_discarded_trial() else {
            return;
        };
        window.push_notification(trial_recovery_notification(&trial_id, cx), cx);
    }

    pub(super) fn sync_trial_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "feature-extensions")]
        if let Some(view) = &self.trial_bar
            && let Ok(bar) = view
                .clone()
                .downcast::<irori_extensions_ui::trial_bar::TrialBarView>()
            && !bar.read(cx).state().is_visible()
        {
            self.trial_bar = None;
        }
        if self.trial_bar.is_none() {
            self.trial_bar = irori_ui::hooks::addons::trial_bar_view(window, cx);
        }
    }

    fn show_notices(
        &mut self,
        notices: &gpui_kit::Entity<models::NoticeModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = notices.update(cx, |n, _| n.drain());
        for n in notices::batch_notices(pending) {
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
    fn sync_playing_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let playing = models(cx).statuses.read(cx).playing().next().is_some();
        anim_art::set_paused_in(BackdropPauseReason::GameRunning, playing, window, cx);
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
        Self::is_narrow(window)
            || (matches!(navigator(cx).read(cx).current(), Route::Library)
                && irori_ui::pack_theme::scene::dashboard(cx).is_some_and(|panel| {
                    panel.desk.stage.as_ref().is_some_and(|s| {
                        s.rail == irori_settings_schema::settings::widgets::Rail::Compact
                    })
                }))
            || (sidebar::active_addon_page(cx).is_none()
                && sidebar::route_has_inner_nav(navigator(cx).read(cx).current()))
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

    fn immersive_library(cx: &App) -> bool {
        matches!(navigator(cx).read(cx).current(), Route::Library)
            && irori_ui::pack_theme::scene::dashboard(cx)
                .is_some_and(|p| p.desk.shelf.console.is_some_and(|s| s.immersive))
    }

    /// Ctrl+B and the sidebar button. In a narrow window or inner-nav route
    /// this only opens the sidebar for now; the saved preference stays for
    /// primary views.
    pub(super) fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
        use irori_ui::pack_theme::scenes::Dock;
        if Self::immersive_library(cx)
            || matches!(sidebar::dock(window, cx), Dock::Top | Dock::Bottom)
        {
            self.rail_override = !self.rail_override;
            self.narrow_expanded = self.rail_override;
            cx.notify();
            return;
        }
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
        let Some(saved) = current_placement(window, cx) else {
            return;
        };
        *self.pending_placement.lock() = Some(saved.clone());
        let (pending, backend) = (self.pending_placement.clone(), irori_ui::backend(cx));
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_secs(1));
        self.placement_save = Some(cx.background_spawn(async move {
            timer.await;
            let to_save = {
                let mut guard = pending.lock();
                (guard.as_ref() == Some(&saved))
                    .then(|| guard.take())
                    .flatten()
            };
            if let Some(saved) = to_save {
                persist_placement_if_changed(&backend, &saved);
            }
        }));
    }

    /// Save the window's place at once, for a window about to close.
    fn save_placement_now(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.placement_save = None;
        self.pending_placement.lock().take();
        let Some(saved) = current_placement(window, cx) else {
            return;
        };
        let backend = irori_ui::backend(cx);
        cx.background_spawn(async move { persist_placement_if_changed(&backend, &saved) })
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
