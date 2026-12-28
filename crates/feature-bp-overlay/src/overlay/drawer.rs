//! In-game Quick Access drawer. The GPUI view, its inline keyboard and input
//! routing survive changes to the underlying native surface. Closing the
//! surface releases the lease and drops the view and its subscriptions.

mod game_panes;
mod metrics;
mod perf_pane;
mod render;
mod rows;
pub(crate) mod state;
#[cfg(any(target_os = "linux", test))]
mod surface;
mod system_panes;
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
mod tracking;
#[cfg(windows)]
mod windows;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, FocusHandle, Global, IntoElement, KeyDownEvent, Render,
    ScrollHandle, SharedString, Subscription, Window, point, px,
};
use irori_core::settings::OverlaySide;
use irori_core::{Achievement, GameId, GameSettings};
use irori_services::audio::{AudioOutput, GameAudio};
use irori_services::displays::Display;
use irori_services::gamescope_atoms::GamescopeLiveState;
use irori_services::journal::JournalEntry;
use irori_services::screenshots::Screenshot;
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
    remove_window(open.window, cx);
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
    pub(super) side: OverlaySide,
    pub(super) stack: DrawerStack,
    pub(super) scroll: ScrollHandle,
    last_layout: Option<(gpui_kit::Size<gpui_kit::Pixels>, gpui_kit::Pixels)>,
    pub(super) focus: FocusHandle,
    pub(super) restart_needed: bool,
    pub(super) osk: OskState,
    pub(super) osk_text: String,
    pub(super) physical_keyboard: bool,
    pub(super) status_banner: Option<(SharedString, bool)>,
    pub(super) game_settings: GameSettings,
    pub(super) game_audio: GameAudio,
    pub(super) audio_outputs: Vec<AudioOutput>,
    pub(super) brightness: Option<u8>,
    pub(super) displays: Vec<Display>,
    pub(super) mode_confirm: Option<irori_ui_bigpicture::display_modes::DisplayModeConfirm>,
    pub(super) mode_revert_task: Option<gpui_kit::Task<()>>,
    pub(super) mode_confirm_gen: u64,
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
        let on_keyboard_mode: KeyboardModeHook = Rc::new(tracking::keyboard);
        #[cfg(windows)]
        let on_keyboard_mode: KeyboardModeHook = Rc::new(|_, _| {});
        #[cfg(target_os = "linux")]
        let on_side_change: SideChangeHook = Rc::new(tracking::side);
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
        irori_ui_bigpicture::register_catalogs();
        let backend = irori_ui::backend(cx);
        let game_title = backend
            .game(&game_id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| game_id.app_name.to_string());
        let app = models(cx).settings.read(cx).app.clone();
        let side = app.overlay.side;
        let game_settings = backend
            .settings
            .cached_overrides(&game_id)
            .map(|o| o.apply(&app.game))
            .unwrap_or_else(|| app.game.clone());
        let mut subs = Vec::new();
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
        let mut view = Self {
            game_id,
            game_title,
            side,
            stack: DrawerStack::new(DrawerTab::Menu),
            scroll: ScrollHandle::new(),
            last_layout: None,
            focus: cx.focus_handle(),
            restart_needed: false,
            osk: OskState::default(),
            osk_text: String::new(),
            physical_keyboard: false,
            status_banner: None,
            game_settings,
            game_audio: GameAudio::default(),
            audio_outputs: Vec::new(),
            brightness: None,
            displays: Vec::new(),
            mode_confirm: None,
            mode_revert_task: None,
            mode_confirm_gen: 0,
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

    pub(crate) fn select_tab(&mut self, tab: DrawerTab, cx: &mut Context<Self>) {
        let was_keyboard = self.stack.current().is_keyboard();
        self.set_physical_keyboard(false, cx);
        if was_keyboard {
            (self.on_lease_owner)(InputOwner::OverlayDrawer);
        }
        self.achievement_interest = None;
        self.stack.set_root_tab(tab);
        self.scroll.scroll_to_item(0);
        if tab == DrawerTab::Audio {
            self.refresh_audio(cx);
        } else if tab == DrawerTab::Performance {
            self.refresh_gamescope_live(cx);
        } else if tab == DrawerTab::System {
            self.refresh_brightness(cx);
            self.refresh_displays(cx);
            self.refresh_gamescope_integration(cx);
        }
        cx.notify();
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.stack.current().is_keyboard() {
            self.close_keyboard(false, cx);
            return;
        }
        if self.mode_confirm.is_some() {
            self.revert_drawer_display_mode(false, cx);
            return;
        }
        if self.stack.pop() {
            self.achievement_interest = None;
            self.set_physical_keyboard(false, cx);
            self.scroll.scroll_to_item(self.stack.focused_row());
            cx.notify();
        } else {
            (self.on_close)(cx);
        }
    }

    pub(crate) fn current_items(&self, cx: &App) -> Vec<DrawerItem> {
        match self.stack.current() {
            DrawerPane::Root(DrawerTab::Menu) => self.menu_root_items(),
            DrawerPane::Root(DrawerTab::Performance) => self.perf_root_items(),
            DrawerPane::Root(DrawerTab::Audio) => self.audio_root_items(cx),
            DrawerPane::Root(DrawerTab::Controllers) => self.controllers_root_items(cx),
            DrawerPane::Root(DrawerTab::System) => self.system_root_items(),
            pane @ (DrawerPane::HudFps
            | DrawerPane::OptiScaler
            | DrawerPane::FrameGen
            | DrawerPane::PostFx) => self.perf_subpane_items(pane),
            DrawerPane::Notes => self.notes_subpane_items(),
            DrawerPane::Captures => self.captures_subpane_items(),
            DrawerPane::AudioOutputs => self.audio_outputs_items(),
            DrawerPane::DisplayModes => self.display_modes_items(),
            DrawerPane::Achievements | DrawerPane::Keyboard(_) => Vec::new(),
        }
    }

    fn scroll_pane_by(&self, delta_px: f32) {
        let cur = self.scroll.offset();
        let max_y = f32::from(self.scroll.max_offset().y).max(0.0);
        let next_y = (f32::from(cur.y) + delta_px).clamp(-max_y, 0.0);
        self.scroll.set_offset(point(cur.x, px(next_y)));
    }

    pub(crate) fn on_gamepad_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        if self.stack.current().is_keyboard() {
            self.handle_osk_input(input, cx);
            return;
        }
        let items = self.current_items(cx);
        self.stack.clamp_focus(items.len());
        match input {
            GamepadInput::Guide => {
                self.physical_keyboard = false;
                (self.on_close)(cx);
            }
            GamepadInput::Back => self.go_back(cx),
            GamepadInput::PrevPage if self.stack.current().is_root() => {
                let next = self.stack.root_tab().step(-1);
                self.select_tab(next, cx);
            }
            GamepadInput::NextPage if self.stack.current().is_root() => {
                let next = self.stack.root_tab().step(1);
                self.select_tab(next, cx);
            }
            GamepadInput::Up if items.is_empty() => {
                self.scroll_pane_by(SCROLL_STEP_PX);
                cx.notify();
            }
            GamepadInput::Down if items.is_empty() => {
                self.scroll_pane_by(-SCROLL_STEP_PX);
                cx.notify();
            }
            GamepadInput::Up if self.stack.move_focus(-1, items.len()) => {
                self.scroll.scroll_to_item(self.stack.focused_row());
                cx.notify();
            }
            GamepadInput::Down if self.stack.move_focus(1, items.len()) => {
                self.scroll.scroll_to_item(self.stack.focused_row());
                cx.notify();
            }
            GamepadInput::Left | GamepadInput::Right => {
                let step = if input == GamepadInput::Right { 1 } else { -1 };
                if let Some(item) = items.get(self.stack.focused_row()) {
                    let row = item.row.clone();
                    if !self.step_perf_row(&row, step, cx) {
                        self.step_system_or_audio_row(&row, step, cx);
                    }
                }
            }
            GamepadInput::Confirm => {
                if let Some(item) = items.get(self.stack.focused_row()) {
                    self.activate_row(item.row.clone(), cx);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn activate_row(&mut self, row: DrawerRow, cx: &mut Context<Self>) {
        if self.handle_menu_or_game_action(&row, cx) {
            return;
        }
        if self.handle_system_or_audio_activate(&row, cx) {
            return;
        }
        match row {
            DrawerRow::OpenHudFps => {
                self.stack.push(DrawerPane::HudFps);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::OpenOptiScaler => {
                self.stack.push(DrawerPane::OptiScaler);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::OpenFrameGen => {
                self.stack.push(DrawerPane::FrameGen);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::OpenPostFx => {
                self.stack.push(DrawerPane::PostFx);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::SaveAndRestart(_) => self.restart_current_game(cx),
            other => {
                self.step_perf_row(&other, 1, cx);
            }
        }
    }
}

impl Render for OverlayDrawerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_drawer(window, cx)
    }
}
