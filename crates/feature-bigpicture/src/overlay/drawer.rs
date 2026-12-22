//! Interactive Linux in-game Quick Access overlay drawer (`wlr-layer-shell`).
//!
//! Creates a transparent GPUI `WindowKind::LayerShell` surface (`Layer::Overlay`,
//! anchored to the right or left edge at ~30 rem width, `KeyboardInteractivity::None`
//! by default so the running game never loses focus or minimizes) and destroys it
//! completely on close (0% idle CPU and 0 MB idle GPU).
//!
//! Controller input is isolated from the game through [`InGameInputRouter`]
//! (`EVIOCGRAB` lease), transferred atomically when opening or closing the
//! inline on-screen keyboard (`OverlayDrawer <-> LiveOsk`) so no button events
//! leak to the game during transitions.

#[cfg(not(any(target_os = "linux", test)))]
mod stub {
    use gpui_kit::App;
    use irori_core::GameId;

    use crate::gamepad::GamepadInput;

    pub(crate) fn is_open(_cx: &App) -> bool {
        false
    }

    pub(crate) fn close(_cx: &mut App) {}

    pub(crate) fn dispatch_input(_input: GamepadInput, _cx: &mut App) -> bool {
        false
    }

    pub(crate) fn toggle_or_try_open(_game: GameId, _cx: &mut App) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "linux", test)))]
pub(crate) use stub::{close, dispatch_input, is_open, toggle_or_try_open};

#[cfg(any(target_os = "linux", test))]
mod game_panes;
#[cfg(any(target_os = "linux", test))]
mod perf_pane;
#[cfg(any(target_os = "linux", test))]
mod render;
#[cfg(any(target_os = "linux", test))]
mod rows;
#[cfg(any(target_os = "linux", test))]
pub(crate) mod state;
#[cfg(any(target_os = "linux", test))]
mod system_panes;
#[cfg(test)]
mod tests;

#[cfg(any(target_os = "linux", test))]
use std::cell::RefCell;
#[cfg(any(target_os = "linux", test))]
use std::rc::Rc;

#[cfg(any(target_os = "linux", test))]
use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, FocusHandle, Global, IntoElement, KeyDownEvent, Render,
    ScrollHandle, SharedString, Subscription, Window, point, px,
};
#[cfg(any(target_os = "linux", test))]
use irori_core::settings::OverlaySide;
#[cfg(any(target_os = "linux", test))]
use irori_core::{Achievement, GameId, GameSettings};
#[cfg(any(target_os = "linux", test))]
use irori_services::audio::{AudioOutput, GameAudio};
#[cfg(any(target_os = "linux", test))]
use irori_services::displays::Display;
#[cfg(any(target_os = "linux", test))]
use irori_services::gamescope_atoms::GamescopeLiveState;
#[cfg(any(target_os = "linux", test))]
use irori_services::journal::JournalEntry;
#[cfg(any(target_os = "linux", test))]
use irori_services::screenshots::Screenshot;
#[cfg(any(target_os = "linux", test))]
use irori_ui::art::LruImageCache;
#[cfg(any(target_os = "linux", test))]
use irori_ui::models;

#[cfg(any(target_os = "linux", test))]
use super::PendingBpDest;
#[cfg(any(target_os = "linux", test))]
use crate::gamepad::{GamepadInput, InputLease, InputOwner};
#[cfg(any(target_os = "linux", test))]
use crate::osk::OskState;
#[cfg(any(target_os = "linux", test))]
pub(crate) use state::{DrawerItem, DrawerPane, DrawerRow, DrawerStack, DrawerTab};

#[cfg(target_os = "linux")]
const DRAWER_NAMESPACE: &str = "irori-overlay-drawer";
#[cfg(target_os = "linux")]
const DEFAULT_REM_PX: f32 = 16.0;
#[cfg(any(target_os = "linux", test))]
const SCROLL_STEP_PX: f32 = 88.0;

#[cfg(any(target_os = "linux", test))]
pub(crate) type LeaseOwnerHook = Rc<dyn Fn(InputOwner)>;
#[cfg(any(target_os = "linux", test))]
pub(crate) type CloseHook = Rc<dyn Fn(&mut App)>;
#[cfg(any(target_os = "linux", test))]
pub(crate) type KeyboardModeHook = Rc<dyn Fn(bool, &mut App)>;
#[cfg(any(target_os = "linux", test))]
pub(crate) type SideChangeHook = Rc<dyn Fn(OverlaySide, &mut App)>;
#[cfg(any(target_os = "linux", test))]
pub(crate) type PromoteBpHook = Rc<dyn Fn(PendingBpDest, &mut App)>;

#[cfg(any(target_os = "linux", test))]
pub(crate) struct DrawerHooks {
    pub on_lease_owner: LeaseOwnerHook,
    pub on_close: CloseHook,
    pub on_keyboard_mode: KeyboardModeHook,
    pub on_side_change: SideChangeHook,
    pub on_promote_bp: PromoteBpHook,
}

#[cfg(any(target_os = "linux", test))]
struct OpenDrawer {
    window: AnyWindowHandle,
    view: Entity<OverlayDrawerView>,
    lease: Rc<RefCell<Option<InputLease>>>,
    #[cfg(target_os = "linux")]
    game_id: GameId,
    #[cfg(target_os = "linux")]
    side: OverlaySide,
    #[cfg(target_os = "linux")]
    physical_keyboard: bool,
    _closed_sub: Subscription,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct DrawerGlobal {
    open: Option<OpenDrawer>,
}

#[cfg(any(target_os = "linux", test))]
impl Global for DrawerGlobal {}

#[cfg(any(target_os = "linux", test))]
fn global_state(cx: &mut App) -> &mut DrawerGlobal {
    cx.default_global::<DrawerGlobal>()
}

/// Register `window` as the active overlay drawer and automatically release its
/// `InputLease` (`EVIOCGRAB`) if the compositor closes the surface externally.
#[cfg(any(target_os = "linux", test))]
fn install_open_drawer(
    #[cfg(target_os = "linux")] game_id: GameId,
    window: AnyWindowHandle,
    view: Entity<OverlayDrawerView>,
    lease: Rc<RefCell<Option<InputLease>>>,
    #[cfg(target_os = "linux")] side: OverlaySide,
    #[cfg(target_os = "linux")] physical_keyboard: bool,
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
            notify_gamescope_overlay(&open.game_id, false, cx);
        }
    });
    global_state(cx).open = Some(OpenDrawer {
        window,
        view,
        lease,
        #[cfg(target_os = "linux")]
        game_id,
        #[cfg(target_os = "linux")]
        side,
        #[cfg(target_os = "linux")]
        physical_keyboard,
        _closed_sub: closed_sub,
    });
}

/// Whether the interactive in-game overlay drawer is currently open.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn is_open(cx: &App) -> bool {
    cx.try_global::<DrawerGlobal>()
        .is_some_and(|g| g.open.is_some())
}

/// Close and destroy the overlay drawer window, releasing its `InputLease`
/// (`EVIOCGRAB`) and freeing all GPU/CPU resources.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn close(cx: &mut App) {
    let Some(open) = global_state(cx).open.take() else {
        return;
    };
    if let Err(err) = open.window.update(cx, |_, window, _| {
        window.remove_window();
    }) {
        tracing::debug!(?err, "overlay drawer window already closed");
    }
    open.lease.borrow_mut().take();
    #[cfg(target_os = "linux")]
    notify_gamescope_overlay(&open.game_id, false, cx);
}

#[cfg(target_os = "linux")]
fn notify_gamescope_overlay(game: &GameId, active: bool, cx: &App) {
    if !irori_core::platform::in_gamescope_session() {
        return;
    }
    let b = irori_ui::backend(cx);
    let b_task = b.clone();
    let id = game.clone();
    b.spawn(async move {
        let updated = b_task.set_gamescope_overlay_active(&id, active).await;
        tracing::debug!(active, updated, "updated Gamescope overlay plane");
    });
}

/// Deliver one controller input directly to the open overlay drawer (which runs
/// with `KeyboardInteractivity::None` so `cx.active_window()` is `None`).
#[cfg(any(target_os = "linux", test))]
pub(crate) fn dispatch_input(input: GamepadInput, cx: &mut App) -> bool {
    let Some(view) = cx
        .try_global::<DrawerGlobal>()
        .and_then(|g| g.open.as_ref().map(|o| o.view.clone()))
    else {
        return false;
    };
    view.update(cx, |drawer, cx| drawer.on_gamepad_input(input, cx));
    true
}

/// Attempt to open the interactive LayerShell overlay drawer for `game`.
///
/// Returns `true` if the LayerShell surface opened (or was already open), and
/// `false` if this environment lacks `wlr-layer-shell` support (GNOME Wayland,
/// X11, Windows, macOS) so the caller falls back to full Big Picture.
#[cfg(all(not(target_os = "linux"), test))]
pub(crate) fn try_open(_game: GameId, _cx: &mut App) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub(crate) fn try_open(game: GameId, cx: &mut App) -> bool {
    use gpui_kit::AppContext as _;
    if is_open(cx) {
        return true;
    }
    if cx.compositor_name() != "Wayland" {
        return false;
    }
    let side = super::prefs(cx).side;
    let lease_slot: Rc<RefCell<Option<InputLease>>> = Rc::new(RefCell::new(
        irori_ui::gamepad::input_router(cx).map(|router| router.acquire(InputOwner::OverlayDrawer)),
    ));
    let Some(options) = wayland_drawer_options(side, false, cx) else {
        lease_slot.borrow_mut().take();
        return false;
    };
    let lease_for_view = Rc::clone(&lease_slot);
    let game_for_view = game.clone();
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| OverlayDrawerView::new_live(game_for_view, lease_for_view, window, cx))
    });
    match opened {
        Ok((window, view)) => {
            notify_gamescope_overlay(&game, true, cx);
            install_open_drawer(game, window, view, lease_slot, side, false, cx);
            true
        }
        Err(err) => {
            tracing::info!(
                "LayerShell overlay drawer unavailable ({err:#}); falling back to Big Picture"
            );
            lease_slot.borrow_mut().take();
            false
        }
    }
}

/// Toggle the LayerShell overlay drawer; returns `true` when handled in-place
/// (either closed or opened via LayerShell), or `false` when fallback to Big
/// Picture is needed.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn toggle_or_try_open(game: GameId, cx: &mut App) -> bool {
    if is_open(cx) {
        close(cx);
        return true;
    }
    try_open(game, cx)
}

#[cfg(target_os = "linux")]
fn reconfigure_layer_surface(next_side: Option<OverlaySide>, next_kb: Option<bool>, cx: &mut App) {
    let (target_side, target_kb, existing_view, game_id, lease) = {
        let Some(current) = global_state(cx).open.as_ref() else {
            return;
        };
        let target_side = next_side.unwrap_or(current.side);
        let target_kb = next_kb.unwrap_or(current.physical_keyboard);
        if target_side == current.side && target_kb == current.physical_keyboard {
            return;
        }
        (
            target_side,
            target_kb,
            current.view.clone(),
            current.game_id.clone(),
            Rc::clone(&current.lease),
        )
    };
    let Some(options) = wayland_drawer_options(target_side, target_kb, cx) else {
        return;
    };
    match gpui_kit::open_window(options, cx, move |window, cx| {
        if target_kb {
            window.activate_window();
            existing_view.update(cx, |v, cx| v.focus.focus(window, cx));
        }
        existing_view
    }) {
        Ok((new_window, view)) => {
            let prev = global_state(cx).open.take();
            install_open_drawer(game_id, new_window, view, lease, target_side, target_kb, cx);
            if let Some(prev) = prev
                && let Err(err) = prev.window.update(cx, |_, window, _| {
                    window.remove_window();
                })
            {
                tracing::debug!(?err, "previous overlay drawer surface already closed");
            }
        }
        Err(err) => {
            tracing::warn!("reconfiguring overlay drawer LayerShell surface failed: {err:#}");
        }
    }
}

#[cfg(target_os = "linux")]
fn set_layer_keyboard_interactivity(enable: bool, cx: &mut App) {
    reconfigure_layer_surface(None, Some(enable), cx);
}

#[cfg(target_os = "linux")]
fn set_layer_side(side: OverlaySide, cx: &mut App) {
    reconfigure_layer_surface(Some(side), None, cx);
}

/// Build `WindowOptions` for the Linux Wayland `wlr-layer-shell` overlay drawer.
#[cfg(target_os = "linux")]
pub(crate) fn wayland_drawer_options(
    side: OverlaySide,
    physical_keyboard: bool,
    cx: &App,
) -> Option<gpui_kit::WindowOptions> {
    use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
    use gpui_kit::{
        Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, size,
    };
    let anchor = match side {
        OverlaySide::Right | OverlaySide::Center => Anchor::TOP | Anchor::BOTTOM | Anchor::RIGHT,
        OverlaySide::Left => Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT,
    };
    let interactivity = if physical_keyboard {
        KeyboardInteractivity::OnDemand
    } else {
        KeyboardInteractivity::None
    };
    // Match `exclusive_zone = -1` (cover full display height over fullscreen
    // games without being pushed around by desktop panels/taskbars).
    let height = cx
        .primary_display()
        .map(|d| d.bounds().size.height)
        .unwrap_or_else(|| px(900.0));
    let width = px(render::DRAWER_WIDTH_REM * DEFAULT_REM_PX);
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(width, height));
    Some(WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: physical_keyboard,
        show: true,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: DRAWER_NAMESPACE.into(),
            layer: Layer::Overlay,
            anchor,
            exclusive_zone: Some(px(-1.0)),
            keyboard_interactivity: interactivity,
            ..LayerShellOptions::default()
        }),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("irori".into()),
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(gpui_kit::WindowDecorations::Client),
        ..WindowOptions::default()
    })
}

/// Interactive in-game Quick Access drawer view rendered inside the transparent
/// `LayerShell` surface (and directly in GPUI tests).
#[cfg(any(target_os = "linux", test))]
pub struct OverlayDrawerView {
    pub(super) game_id: GameId,
    pub(super) game_title: String,
    pub(super) side: OverlaySide,
    pub(super) stack: DrawerStack,
    pub(super) scroll: ScrollHandle,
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
    pub(super) mode_confirm: Option<crate::view::system_hub::display_modes::DisplayModeConfirm>,
    pub(super) mode_revert_task: Option<gpui_kit::Task<()>>,
    pub(super) mode_confirm_gen: u64,
    pub(super) gamescope_live: GamescopeLiveState,
    pub(super) gamescope_integration: bool,
    pub(super) achievements: Vec<Achievement>,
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

#[cfg(any(target_os = "linux", test))]
impl OverlayDrawerView {
    #[cfg(target_os = "linux")]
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
        let on_close: CloseHook = Rc::new(close);
        let on_keyboard_mode: KeyboardModeHook = Rc::new(set_layer_keyboard_interactivity);
        let on_side_change: SideChangeHook = Rc::new(set_layer_side);
        let promote_game = game_id.clone();
        let on_promote_bp: PromoteBpHook = Rc::new(move |dest, cx| {
            close(cx);
            super::promote_to_big_picture(promote_game.clone(), dest, cx);
        });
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
        crate::register_catalogs();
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
            achievements: Vec::new(),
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

#[cfg(any(target_os = "linux", test))]
impl Render for OverlayDrawerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_drawer(window, cx)
    }
}
