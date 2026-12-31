//! In-game Quick Access drawer. The GPUI view, its inline keyboard and input
//! routing survive changes to the underlying native surface. Closing the
//! surface releases the lease and drops the view and its subscriptions.

mod audio;
mod chrome;
mod dashboard;
mod display;
mod favorites;
mod game_panes;
mod live;
mod metrics;
mod monitor;
#[cfg(any(windows, target_os = "linux"))]
pub(super) mod native;
// Other targets compile the interactive drawer only in headless view tests.
#[cfg(not(any(windows, target_os = "linux")))]
mod native {
    use super::{App, Context, GameId, OverlayDrawerView};
    pub(super) fn released(_: &mut App) {}
    pub(super) fn failed(_: &GameId, _: &App) -> bool {
        false
    }
    pub(super) fn watch(
        view: &mut OverlayDrawerView,
        enabled: bool,
        _: &mut Context<OverlayDrawerView>,
    ) {
        if !enabled && view.sampling {
            view.reset_samples()
        }
        view.sampling = enabled;
    }
}
mod navigation;
pub(super) mod panel;
mod perf_pane;
mod perf_quick;
mod profiles;
mod render;
mod rows;
mod session_profile;
mod shortcuts;
pub(crate) mod state;
mod studio;
#[cfg(any(target_os = "linux", test))]
mod surface;
mod system_panes;
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
mod tracking;
mod visuals;
#[cfg(windows)]
mod windows;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, FocusHandle, Global, IntoElement, KeyDownEvent, Render,
    ScrollHandle, SharedString, Subscription, Window,
};
use irori_core::{Achievement, GameId};
use irori_services::audio::{AudioOutput, GameAudio};
use irori_services::displays::Display;
use irori_services::gamescope_atoms::GamescopeLiveState;
use irori_services::journal::JournalEntry;
use irori_services::screenshots::Screenshot;
use irori_settings_schema::{GameSettings, settings::OverlaySide};
use irori_ui::art::LruImageCache;
use irori_ui::models;

use super::PendingBpDest;
use crate::gamepad::{GamepadInput, InputLease, InputOwner};
use irori_ui_bigpicture::osk::OskState;
pub(crate) use state::{DrawerItem, DrawerPane, DrawerRow, DrawerStack, DrawerTab};

#[cfg(all(target_os = "linux", test))]
use surface::wayland_drawer_options;
const SCROLL_STEP_PX: f32 = 88.0;

pub(crate) type LeaseOwnerHook = Rc<dyn Fn(InputOwner)>;
pub(crate) type CloseHook = Rc<dyn Fn(&mut App)>;
pub(crate) type KeyboardModeHook = Rc<dyn Fn(bool, &mut App)>;
pub(crate) type SideChangeHook = Rc<dyn Fn(OverlaySide, &mut App)>;
pub(crate) type PromoteBpHook = Rc<dyn Fn(PendingBpDest, &mut App)>;

pub(crate) struct DrawerHooks {
    pub on_lease_owner: LeaseOwnerHook,
    pub on_close: CloseHook,
    pub on_keyboard_mode: KeyboardModeHook,
    pub on_side_change: SideChangeHook,
    pub on_promote_bp: PromoteBpHook,
}

#[cfg(target_os = "linux")]
struct DrawerSurfaceMeta {
    game_id: GameId,
    side: OverlaySide,
    physical_keyboard: bool,
    x11_window: Option<u32>,
    metrics: metrics::DisplayMetrics,
}

struct OpenDrawer {
    window: AnyWindowHandle,
    view: Entity<OverlayDrawerView>,
    lease: Rc<RefCell<Option<InputLease>>>,
    #[cfg(target_os = "linux")]
    meta: DrawerSurfaceMeta,
    _closed_sub: Subscription,
    #[cfg(target_os = "linux")]
    tracking: Option<tracking::Tracking>,
    #[cfg(windows)]
    native: Option<windows::Surface>,
}

#[derive(Default)]
struct DrawerGlobal {
    open: Option<OpenDrawer>,
    #[cfg(windows)]
    pending: Option<gpui_kit::Task<()>>,
}

impl Global for DrawerGlobal {}

fn global_state(cx: &mut App) -> &mut DrawerGlobal {
    cx.default_global::<DrawerGlobal>()
}

/// Register the drawer and release its lease on external close.
fn install_open_drawer(
    window: AnyWindowHandle,
    view: Entity<OverlayDrawerView>,
    lease: Rc<RefCell<Option<InputLease>>>,
    #[cfg(target_os = "linux")] mut meta: DrawerSurfaceMeta,
    cx: &mut App,
) {
    let window_id = window.window_id();
    let closed_sub = cx.on_window_closed(move |cx, closed_id| {
        if closed_id != window_id {
            return;
        }
        let matches = cx
            .try_global::<DrawerGlobal>()
            .and_then(|g| g.open.as_ref())
            .is_some_and(|o| o.window.window_id() == closed_id);
        if matches && let Some(open) = global_state(cx).open.take() {
            open.lease.borrow_mut().take();
            #[cfg(target_os = "linux")]
            notify_gamescope_overlay(&open.meta.game_id, open.meta.x11_window, false, cx);
        }
    });
    #[cfg(target_os = "linux")]
    let tracking = tracking::attach(window, &view, &mut meta, cx);
    global_state(cx).open = Some(OpenDrawer {
        window,
        view,
        lease,
        #[cfg(target_os = "linux")]
        meta,
        _closed_sub: closed_sub,
        #[cfg(target_os = "linux")]
        tracking,
        #[cfg(windows)]
        native: None,
    });
}

/// Whether the interactive in-game overlay drawer is currently open.
pub(crate) fn is_open(cx: &App) -> bool {
    cx.try_global::<DrawerGlobal>()
        .is_some_and(|g| g.open.is_some())
}

#[cfg(windows)]
pub(crate) use windows::close;

/// Close the native window and release the input lease.
#[cfg(not(windows))]
pub(crate) fn close(cx: &mut App) {
    let Some(open) = global_state(cx).open.take() else {
        return;
    };
    // A pointer click can be handling a frame on this same window.
    let handle = open.window;
    cx.defer(move |cx| remove_window(handle, cx));
    open.lease.borrow_mut().take();
    #[cfg(target_os = "linux")]
    notify_gamescope_overlay(&open.meta.game_id, open.meta.x11_window, false, cx);
}

fn remove_window(handle: AnyWindowHandle, cx: &mut App) {
    if let Err(err) = handle.update(cx, |_, window, _| window.remove_window()) {
        tracing::debug!(?err, "overlay drawer window already closed");
    }
}

#[cfg(target_os = "linux")]
fn notify_gamescope_overlay(game: &GameId, x11_window: Option<u32>, active: bool, cx: &App) {
    if x11_window.is_none() || !irori_core::platform::in_gamescope_session() {
        return;
    }
    let b = irori_ui::backend(cx);
    let b_task = b.clone();
    let id = game.clone();
    b.spawn(async move {
        let updated = b_task
            .set_gamescope_overlay_active(&id, x11_window, active)
            .await;
        tracing::debug!(
            active,
            updated,
            ?x11_window,
            "updated Gamescope overlay plane"
        );
    });
}

/// Route directly to the drawer even when the compositor gives it no keyboard focus.
pub(crate) fn dispatch_input(input: GamepadInput, cx: &mut App) -> bool {
    let Some(open) = cx
        .try_global::<DrawerGlobal>()
        .and_then(|g| g.open.as_ref())
    else {
        return false;
    };
    #[cfg(windows)]
    if !windows::has_focus(open, cx) {
        windows::dismiss(cx);
        return false;
    }
    let view = open.view.clone();
    view.update(cx, |drawer, cx| drawer.on_gamepad_input(input, cx));
    true
}

#[cfg(target_os = "linux")]
fn acquire_input(cx: &App) -> Rc<RefCell<Option<InputLease>>> {
    Rc::new(RefCell::new(
        irori_ui::gamepad::input_router(cx).map(|router| router.acquire(InputOwner::OverlayDrawer)),
    ))
}

#[cfg(any(target_os = "linux", windows))]
fn live_view(
    game: GameId,
    lease: &Rc<RefCell<Option<InputLease>>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<OverlayDrawerView> {
    use gpui_kit::AppContext as _;
    cx.new(|cx| OverlayDrawerView::new_live(game, Rc::clone(lease), window, cx))
}

#[cfg(target_os = "linux")]
use surface::try_open;
#[cfg(windows)]
use windows::try_open;

#[cfg(all(not(any(target_os = "linux", windows)), test))]
fn try_open(_game: GameId, _cx: &mut App) -> bool {
    false
}

/// Return false when the caller should switch to Big Picture.
pub(crate) fn toggle_or_try_open(game: GameId, cx: &mut App) -> bool {
    if is_open(cx) {
        close(cx);
        return true;
    }
    try_open(game, cx)
}

/// Shared view for the native drawer and headless GPUI tests.
pub struct OverlayDrawerView {
    pub(super) game_id: GameId,
    pub(super) game_title: String,
    sample: irori_services_media_tuning::performance::SystemSample,
    sampling: bool,
    draft: profiles::Draft,
    history: monitor::History,
    sample_fps: u32,
    simulate_off: bool,
    favorites: Vec<favorites::Favorite>,
    quick: shortcuts::Selection,
    pub(super) side: OverlaySide,
    pub(super) stack: DrawerStack,
    pub(super) scroll: ScrollHandle,
    last_layout: Option<(gpui_kit::Size<gpui_kit::Pixels>, gpui_kit::Pixels)>,
    pub(super) focus: FocusHandle,
    launch: std::sync::Arc<irori_services_media_tuning::performance::LaunchPerformance>,
    layers: Option<irori_services::frame_gen::FrameGenToolStatus>,
    layer_probe: Option<gpui_kit::Task<()>>,
    edited_slots: studio::EditedSlots,
    hud_preview: Option<bool>,
    pub(super) osk: OskState,
    pub(super) osk_text: String,
    pub(super) physical_keyboard: bool,
    pub(super) status_banner: Option<(SharedString, bool)>,
    pub(super) game_settings: GameSettings,
    devices: audio::DeviceState,
    pub(super) game_audio: GameAudio,
    pub(super) audio_outputs: Vec<AudioOutput>,
    pub(super) brightness: Option<u8>,
    pub(super) displays: Vec<Display>,
    pub(super) mode_confirm: Option<irori_ui_bigpicture::display_modes::DisplayModeConfirm>,
    pub(super) mode_revert_task: Option<gpui_kit::Task<()>>,
    pub(super) mode_confirm_gen: u64,
    live: live::LiveControls,
    steam_hud: perf_pane::SteamHudProbe,
    session_launched: bool,
    hud_active_at_open: bool,
    pub(super) gamescope_live: GamescopeLiveState,
    pub(super) gamescope_integration: bool,
    pub(super) achievements: std::sync::Arc<Vec<Achievement>>,
    achievement_interest: Option<irori_services::achievements::AchievementInterest>,
    achievement_revision: u64,
    pub(super) achievements_loaded: bool,
    pub(super) notes: Vec<(chrono::NaiveDate, JournalEntry)>,
    pub(super) captures: Vec<Screenshot>,
    pub(super) image_cache: Entity<LruImageCache>,
    pub(super) on_lease_owner: LeaseOwnerHook,
    pub(super) on_close: CloseHook,
    pub(super) on_keyboard_mode: KeyboardModeHook,
    pub(super) on_side_change: SideChangeHook,
    pub(super) on_promote_bp: PromoteBpHook,
    _subscriptions: Vec<Subscription>,
}

impl OverlayDrawerView {
    #[cfg(any(target_os = "linux", windows))]
    fn new_live(
        game_id: GameId,
        lease: Rc<RefCell<Option<InputLease>>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let on_lease_owner: LeaseOwnerHook = Rc::new(move |owner| {
            if let Some(active) = lease.borrow_mut().as_mut() {
                active.transfer_to(owner);
            }
        });
        #[cfg(target_os = "linux")]
        let on_close: CloseHook = Rc::new(close);
        #[cfg(windows)]
        let on_close: CloseHook = windows::close_hook(_window.window_handle());
        #[cfg(target_os = "linux")]
        let on_keyboard_mode: KeyboardModeHook =
            Rc::new(|value, cx| cx.defer(move |cx| tracking::keyboard(value, cx)));
        #[cfg(windows)]
        let on_keyboard_mode: KeyboardModeHook = Rc::new(|_, _| {});
        #[cfg(target_os = "linux")]
        let on_side_change: SideChangeHook =
            Rc::new(|value, cx| cx.defer(move |cx| tracking::side(value, cx)));
        #[cfg(windows)]
        let on_side_change: SideChangeHook = Rc::new(windows::side);
        #[cfg(target_os = "linux")]
        let on_promote_bp: PromoteBpHook = {
            let promote_game = game_id.clone();
            Rc::new(move |dest, cx| {
                close(cx);
                super::promote_to_big_picture(promote_game.clone(), dest, cx);
            })
        };
        #[cfg(windows)]
        let on_promote_bp: PromoteBpHook = {
            let handle = _window.window_handle();
            Rc::new(move |dest, cx| windows::promote(handle, dest, cx))
        };
        Self::new_with_hooks(
            game_id,
            DrawerHooks {
                on_lease_owner,
                on_close,
                on_keyboard_mode,
                on_side_change,
                on_promote_bp,
            },
            cx,
        )
    }

    pub(crate) fn new_with_hooks(
        game_id: GameId,
        hooks: DrawerHooks,
        cx: &mut Context<Self>,
    ) -> Self {
        let DrawerHooks {
            on_lease_owner,
            on_close,
            on_keyboard_mode,
            on_side_change,
            on_promote_bp,
        } = hooks;
        crate::i18n::register();
        let backend = irori_ui::backend(cx);
        let game = backend.game(&game_id);
        let game_title = game
            .map(|g| g.title.clone())
            .unwrap_or_else(|| game_id.app_name.to_string());
        let app = models(cx).settings.read(cx).app.clone();
        let side = app.overlay.side;
        let game_settings = live::profile(&game_id, cx);
        let live = live::LiveControls::new(backend.session_started(&game_id));
        let mut subs = vec![cx.on_release(|_, cx| native::released(cx))];
        if let Some(art) = irori_ui::art::try_art_store(cx) {
            subs.push(cx.observe(&art, |_, _, cx| cx.notify()));
        }
        let (settings_model, now_playing_model, statuses_model) = {
            let m = models(cx);
            (
                m.settings.clone(),
                m.now_playing.clone(),
                m.statuses.clone(),
            )
        };
        subs.push(cx.observe(&settings_model, |this, settings, cx| {
            let next_side = settings.read(cx).app.overlay.side;
            if next_side != this.side {
                this.side = next_side;
                (this.on_side_change)(next_side, cx);
            }
            cx.notify();
        }));
        subs.push(cx.observe(&now_playing_model, |_, _, cx| cx.notify()));
        let library = models(cx).library.clone();
        subs.push(cx.observe(&library, |this, library, cx| {
            if this.stack.current() == DrawerPane::Achievements
                && library.read(cx).achievement_revision(&this.game_id) != this.achievement_revision
            {
                this.refresh_achievements(cx);
            }
        }));
        let watched_game = game_id.clone();
        subs.push(cx.observe(&statuses_model, move |this, statuses, cx| {
            let still_playing = statuses.read(cx).playing().any(|id| id == &watched_game);
            if !still_playing {
                (this.on_close)(cx);
            }
        }));
        if let Some(pad_model) = crate::gamepad::model(cx) {
            subs.push(cx.observe(&pad_model, |_, _, cx| cx.notify()));
        }
        let session_launched = backend.playing_for(&game_id).is_some();
        let launch =
            irori_services_media_tuning::performance::launch_performance(&backend, &game_id)
                .unwrap_or_else(|| {
                    std::sync::Arc::new(
                        irori_services_media_tuning::performance::LaunchPerformance::from(
                            &game_settings,
                        ),
                    )
                });
        let hud_active_at_open = launch.hud;
        let app = backend.settings.app();
        let prefs = &app.overlay;
        let favorites = favorites::Favorite::from_saved(
            prefs
                .game_favorites
                .get(&game_id.key())
                .or(prefs.favorites.as_ref())
                .map(Vec::as_slice),
        );
        let mut view = Self {
            game_id,
            game_title,
            favorites,
            quick: Default::default(),
            side,
            stack: DrawerStack::new(DrawerTab::Menu),
            scroll: ScrollHandle::new(),
            last_layout: None,
            focus: cx.focus_handle(),
            sample: Default::default(),
            sampling: false,
            draft: Default::default(),
            history: Default::default(),
            sample_fps: 30,
            simulate_off: false,
            launch,
            layers: None,
            layer_probe: None,
            edited_slots: Default::default(),
            hud_preview: None,
            osk: OskState::default(),
            osk_text: String::new(),
            physical_keyboard: false,
            status_banner: None,
            game_settings,
            devices: audio::DeviceState::default(),
            game_audio: GameAudio::default(),
            audio_outputs: Vec::new(),
            brightness: None,
            displays: Vec::new(),
            mode_confirm: None,
            mode_revert_task: None,
            mode_confirm_gen: 0,
            live,
            steam_hud: perf_pane::SteamHudProbe::NotApplicable,
            session_launched,
            hud_active_at_open,
            gamescope_live: GamescopeLiveState::default(),
            gamescope_integration: false,
            achievements: Default::default(),
            achievement_interest: None,
            achievement_revision: 0,
            achievements_loaded: false,
            notes: Vec::new(),
            captures: Vec::new(),
            image_cache: LruImageCache::new(16, cx),
            on_lease_owner,
            on_close,
            on_keyboard_mode,
            on_side_change,
            on_promote_bp,
            _subscriptions: subs,
        };
        cx.on_release(|this: &mut Self, cx| {
            this.mode_revert_task = None;
            if let Some(confirm) = this.mode_confirm.take() {
                let b = irori_ui::backend(cx);
                let b_task = b.clone();
                b.spawn(async move {
                    if let Err(err) = b_task
                        .hw
                        .revert_display_mode(confirm.connector, confirm.previous)
                        .await
                    {
                        tracing::warn!("reverted unconfirmed mode on drawer close failed: {err:#}");
                    }
                });
            }
        })
        .detach();
        view.refresh_notes(cx);
        view.refresh_captures(cx);
        view.refresh_audio(cx);
        view.refresh_brightness(cx);
        view.refresh_gamescope_live(cx);
        view.sync_session(None, cx);
        view.refresh_steam_hud_probe(cx);
        view.check_layers(cx);
        view.refresh_gamescope_integration(cx);
        view
    }

    pub(super) fn set_status(&mut self, msg: SharedString, is_error: bool, cx: &mut Context<Self>) {
        self.status_banner = Some((msg, is_error));
        cx.notify();
    }

    pub(super) fn set_physical_keyboard(&mut self, enable: bool, cx: &mut Context<Self>) {
        if self.physical_keyboard == enable {
            return;
        }
        self.physical_keyboard = enable;
        (self.on_keyboard_mode)(enable, cx);
        cx.notify();
    }

    #[cfg(any(windows, test))]
    fn navigate_by_key(&mut self, key: &gpui_kit::Keystroke, cx: &mut Context<Self>) -> bool {
        if key.modifiers.modified()
            || (self.stack.current().is_keyboard() && self.physical_keyboard)
        {
            return false;
        }
        let input = match key.key.as_str() {
            "pageup" => GamepadInput::PrevPage,
            "pagedown" => GamepadInput::NextPage,
            other => match crate::gamepad::keyboard_equivalent(other) {
                Some(input) => input,
                None => return false,
            },
        };
        self.on_gamepad_input(input, cx);
        true
    }

    pub(super) fn handle_physical_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.stack.current().is_keyboard() {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.close_keyboard(false, cx),
            "enter" => self.close_keyboard(true, cx),
            "backspace" => {
                if self.osk_text.pop().is_some() {
                    cx.notify();
                }
            }
            _ => {
                if let Some(ch) = event.keystroke.key_char.as_deref()
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.alt
                {
                    self.osk_text.push_str(ch);
                    cx.notify();
                }
            }
        }
    }
}

impl Render for OverlayDrawerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_drawer(window, cx)
    }
}
