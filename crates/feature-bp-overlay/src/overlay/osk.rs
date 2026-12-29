//! In-game on-screen keyboard (`Guide + LB` by default).
//!
//! Two transport modes:
//! 1. **Live Overlay** (Linux Sway, KWin, Hyprland, X11): opens a floating,
//!    non-activating surface (`LayerShell` `Layer::Overlay` with
//!    `KeyboardInteractivity::None` on Wayland, `WindowKind::PopUp` on X11)
//!    anchored at the bottom or top of the display while holding `EVIOCGRAB`
//!    on controllers so game input never leaks. Every key injects directly
//!    into the focused game via `Backend::inject_game_key`.
//! 2. **Compose & Send** (`gamescope`, Windows, macOS, or when opened from
//!    Big Picture): switches cleanly into Big Picture's `Overlay::GameOsk`
//!    modal where the user composes text and sends it to the game.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div,
    point, px, rems, size,
};
use irori_services::text_inject::InjectedKey;
use irori_ui::i18n::t;

use crate::gamepad::{self, GamepadInput, PadButton};
use irori_ui_bigpicture::osk::{OskKey, OskLayer, OskOutcome, OskState};

const WIDTH: f32 = 860.;
const HEIGHT: f32 = 296.;
const MARGIN: f32 = 28.;

/// Active Live Overlay OSK window and its exclusive controller grab.
pub(super) struct LiveOsk {
    target: irori_core::activity::Entry,
    _session: gpui_kit::Subscription,
    window: AnyWindowHandle,
    view: Entity<LiveOskView>,
    _grab: Option<crate::gamepad::InputLease>,
    dock_top: bool,
}

/// Whether the Live Overlay OSK is currently open and capturing controller input.
pub(crate) fn is_open(cx: &App) -> bool {
    cx.try_global::<super::OverlayState>()
        .is_some_and(|s| s.live_osk.is_some())
}

/// Toggle the in-game OSK from a controller chord (`Guide + LB`).
pub(crate) fn toggle(cx: &mut App) {
    if is_open(cx) {
        close(cx);
        return;
    }
    let backend = irori_ui::backend(cx);
    if cx.active_window().is_none() && super::running_game(cx).is_none() {
        return;
    }
    if cx.active_window().is_none() && backend.supports_live_game_osk() {
        if let Err(err) = open_live(OskState::for_in_game(), false, cx) {
            tracing::warn!("live game OSK could not open, falling back to compose: {err:#}");
            open_compose_fallback(cx);
        }
        return;
    }
    open_compose_fallback(cx);
}

/// Close the Live Overlay OSK and immediately drop `EVIOCGRAB` so controllers
/// return to the game.
pub(crate) fn close(cx: &mut App) {
    if let Some(live) = super::state(cx).live_osk.take()
        && let Err(err) = live
            .window
            .update(cx, |_, window, _| window.remove_window())
    {
        tracing::debug!("closing live OSK window failed: {err:#}");
    }
}

/// Route a controller input to the active Live Overlay OSK.
pub(crate) fn handle_input(input: GamepadInput, cx: &mut App) {
    if active_target(cx).is_none() {
        close(cx);
        return;
    }
    match input {
        GamepadInput::Back | GamepadInput::Guide => {
            close(cx);
            return;
        }
        GamepadInput::NextPage => {
            toggle_dock_edge(cx);
            return;
        }
        _ => {}
    }
    let Some(view) = super::state(cx).live_osk.as_ref().map(|l| l.view.clone()) else {
        return;
    };
    let mut should_close = false;
    view.update(cx, |v, cx| {
        should_close = v.handle_gamepad(input, cx);
    });
    if should_close {
        close(cx);
    }
}

fn toggle_dock_edge(cx: &mut App) {
    let Some((view, dock_top)) = super::state(cx)
        .live_osk
        .as_ref()
        .map(|l| (l.view.clone(), !l.dock_top))
    else {
        return;
    };
    let osk_state = view.read(cx).osk;
    let prev = super::state(cx).live_osk.take();
    if let Some(live) = prev {
        if let Err(err) = live
            .window
            .update(cx, |_, window, _| window.remove_window())
        {
            tracing::debug!("removing previous live OSK window failed: {err:#}");
        }
        let grab = live._grab;
        match open_live_window(osk_state, dock_top, cx) {
            Ok((window, view)) => {
                super::state(cx).live_osk = Some(LiveOsk {
                    target: live.target,
                    _session: live._session,
                    window,
                    view,
                    _grab: grab,
                    dock_top,
                });
            }
            Err(err) => {
                tracing::warn!("live game OSK redock failed: {err:#}");
            }
        }
    }
}

fn open_compose_fallback(cx: &mut App) {
    super::request_compose_osk(cx);
    if cx.active_window().is_none()
        && let Some(game) = super::running_game(cx)
    {
        super::switch_to_big_picture_from_game(game, cx);
        return;
    }
    if cx.has_global::<irori_ui::nav::NavigatorHandle>() {
        irori_ui::nav::navigate(irori_ui::Route::BigPicture, cx);
    }
    for handle in cx.windows() {
        if let Err(err) = handle.update(cx, |_, window, _| window.refresh()) {
            tracing::debug!("refreshing window for compose OSK failed: {err:#}");
        }
    }
}

fn open_live(osk_state: OskState, dock_top: bool, cx: &mut App) -> anyhow::Result<()> {
    let Some(target) = irori_ui::backend(cx)
        .activity
        .snapshot()
        .unique_entry()
        .cloned()
    else {
        return Ok(());
    };
    if !irori_ui::activity::current(&target, cx) {
        return Ok(());
    }
    let (window, view) = open_live_window(osk_state, dock_top, cx)?;
    let statuses = irori_ui::models(cx).statuses.clone();
    let subscription = cx.observe(&statuses, |_, cx| {
        if active_target(cx).is_none() {
            close(cx);
        }
    });
    let grab = irori_ui::gamepad::input_router(cx)
        .map(|router| router.acquire(crate::gamepad::InputOwner::LiveOsk));
    super::state(cx).live_osk = Some(LiveOsk {
        target,
        _session: subscription,
        window,
        view,
        _grab: grab,
        dock_top,
    });
    Ok(())
}

fn window_options(kind: WindowKind, bounds: Bounds<gpui_kit::Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: true,
        kind,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("irori".into()),
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(gpui_kit::WindowDecorations::Client),
        ..WindowOptions::default()
    }
}

fn open_live_window(
    osk_state: OskState,
    dock_top: bool,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<LiveOskView>)> {
    let surface = size(px(WIDTH), px(HEIGHT));
    let build =
        move |_: &mut Window, cx: &mut App| cx.new(|_| LiveOskView::new(osk_state, dock_top));
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "Wayland" {
        use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let (anchor, margin) = if dock_top {
            (Anchor::TOP, Some((px(MARGIN), px(0.), px(0.), px(0.))))
        } else {
            (Anchor::BOTTOM, Some((px(0.), px(0.), px(MARGIN), px(0.))))
        };
        let kind = WindowKind::LayerShell(LayerShellOptions {
            namespace: "irori-osk".into(),
            layer: Layer::Overlay,
            anchor,
            margin,
            keyboard_interactivity: KeyboardInteractivity::None,
            ..LayerShellOptions::default()
        });
        let bounds = Bounds::new(point(px(0.), px(0.)), surface);
        return gpui_kit::open_window(window_options(kind, bounds), cx, build);
    }
    let screen = cx
        .primary_display()
        .map(|d| d.visible_bounds())
        .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.))));
    let x = screen.origin.x + ((screen.size.width - surface.width) / 2.).max(px(0.));
    let y = if dock_top {
        screen.origin.y + px(MARGIN)
    } else {
        screen.origin.y + (screen.size.height - surface.height - px(MARGIN)).max(px(0.))
    };
    let bounds = Bounds::new(point(x, y), surface);
    gpui_kit::open_window(window_options(WindowKind::PopUp, bounds), cx, build)
}

/// Floating glass in-game keyboard view.
struct LiveOskView {
    osk: OskState,
    dock_top: bool,
    preview: String,
}

impl LiveOskView {
    fn new(osk: OskState, dock_top: bool) -> Self {
        irori_ui_bigpicture::register_catalogs();
        Self {
            osk,
            dock_top,
            preview: String::new(),
        }
    }

    fn handle_gamepad(&mut self, input: GamepadInput, cx: &mut Context<Self>) -> bool {
        let mut scratch = String::new();
        let outcome = match input {
            GamepadInput::Confirm => {
                if let Some(key) = self.osk.focused_key() {
                    return self.activate_live_key(key, cx);
                }
                OskOutcome::None
            }
            GamepadInput::Alt => return self.activate_live_key(OskKey::Backspace, cx),
            GamepadInput::Search => return self.activate_live_key(OskKey::Space, cx),
            GamepadInput::PrevPage => {
                self.osk.toggle_layer();
                OskOutcome::LayerChanged
            }
            other => self.osk.handle_input(other, &mut scratch),
        };
        if matches!(
            outcome,
            OskOutcome::Moved | OskOutcome::LayerChanged | OskOutcome::QueryChanged
        ) {
            cx.notify();
        }
        matches!(outcome, OskOutcome::CloseToGrid)
    }

    fn activate_live_key(&mut self, key: OskKey, cx: &mut Context<Self>) -> bool {
        match key {
            OskKey::Char(ch) => {
                let text = if self.osk.layer == OskLayer::Alpha {
                    ch.to_lowercase()
                } else {
                    ch.to_owned()
                };
                self.push_preview(&text);
                inject(InjectedKey::Text(text), cx);
                cx.notify();
                false
            }
            OskKey::Space => {
                self.push_preview(" ");
                inject(InjectedKey::Text(" ".into()), cx);
                cx.notify();
                false
            }
            OskKey::Backspace => {
                self.preview.pop();
                inject(InjectedKey::Backspace, cx);
                cx.notify();
                false
            }
            OskKey::Enter => {
                self.preview.clear();
                inject(InjectedKey::Enter, cx);
                cx.notify();
                false
            }
            OskKey::Escape => {
                inject(InjectedKey::Escape, cx);
                false
            }
            OskKey::Clear => {
                let count = self.preview.chars().count();
                self.preview.clear();
                for _ in 0..count {
                    inject(InjectedKey::Backspace, cx);
                }
                cx.notify();
                false
            }
            OskKey::Shift => {
                self.osk.toggle_shift();
                cx.notify();
                false
            }
            OskKey::ToggleLayer => {
                self.osk.toggle_layer();
                cx.notify();
                false
            }
            OskKey::CycleLayout => {
                self.osk.layout = self.osk.layout.cycle();
                cx.notify();
                false
            }
            OskKey::Done => true,
        }
    }

    fn push_preview(&mut self, text: &str) {
        self.preview.push_str(text);
        const MAX_CHARS: usize = 36;
        let count = self.preview.chars().count();
        if count > MAX_CHARS {
            let trimmed: String = self.preview.chars().skip(count - MAX_CHARS).collect();
            self.preview = trimmed;
        }
    }
}

fn active_target(cx: &App) -> Option<&irori_core::activity::Entry> {
    let target = &cx
        .try_global::<super::OverlayState>()?
        .live_osk
        .as_ref()?
        .target;
    let b = irori_ui::backend(cx);
    (!b.concealed(&target.game) && b.activity.snapshot().unique_entry() == Some(target))
        .then_some(target)
}

fn inject(key: InjectedKey, cx: &App) {
    let Some(target) = active_target(cx).cloned() else {
        return;
    };
    let backend = irori_ui::backend(cx);
    let b = backend.clone();
    backend.spawn(async move {
        if b.activity.snapshot().unique_entry() != Some(&target) || b.concealed(&target.game) {
            return;
        }
        if let Err(err) = b.inject_game_key(key).await {
            tracing::debug!("live game OSK key injection failed: {err}");
        }
    });
}

impl LiveOskView {
    fn render_key_rows(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::Div> {
        let theme = cx.theme();
        let primary = theme.primary;
        let primary_fg = theme.primary_foreground;
        let fg = theme.foreground;
        let ring = theme.ring;

        let rows = self.osk.rows();
        let mut row_els = Vec::with_capacity(rows.len());
        for (ri, row) in rows.iter().enumerate() {
            let mut key_els = Vec::with_capacity(row.len());
            for (ci, &key) in row.iter().enumerate() {
                let focused = ri == self.osk.row && ci == self.osk.col;
                let (label, icon, is_char, is_done) =
                    live_osk_key_meta(key, self.osk.layout, self.osk.layer);
                let fixed_w = live_osk_fixed_width(key);
                key_els.push(
                    h_flex()
                        .id(SharedString::from(format!("live-osk-{ri}-{ci}")))
                        .role(Role::Button)
                        .map(|d| match fixed_w {
                            Some(w) => d.flex_shrink_0().w(rems(w)),
                            None => d.flex_1().min_w_0(),
                        })
                        .h(rems(2.55))
                        .px_1p5()
                        .gap_1()
                        .items_center()
                        .justify_center()
                        .rounded(rems(0.5))
                        .border_1()
                        .cursor_pointer()
                        .text_sm()
                        .font_semibold()
                        .map(|d| {
                            if focused {
                                d.bg(primary)
                                    .border_color(ring)
                                    .text_color(primary_fg)
                                    .shadow_md()
                            } else if is_done {
                                d.bg(primary.opacity(0.2))
                                    .border_color(primary.opacity(0.5))
                                    .text_color(fg)
                            } else if is_char {
                                d.bg(fg.opacity(0.09))
                                    .border_color(fg.opacity(0.14))
                                    .text_color(fg)
                            } else {
                                d.bg(fg.opacity(0.045))
                                    .border_color(fg.opacity(0.10))
                                    .text_color(fg.opacity(0.86))
                            }
                        })
                        .when_some(icon, |d, ic| d.child(Icon::new(ic).small()))
                        .when(!label.is_empty(), |d| d.child(label))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.osk.row = ri;
                            this.osk.col = ci;
                            if this.activate_live_key(key, cx) {
                                cx.defer(close);
                            }
                        }))
                        .into_any_element(),
                );
            }
            row_els.push(h_flex().w_full().gap(rems(0.35)).children(key_els));
        }
        row_els
    }
}

fn live_osk_key_meta(
    key: OskKey,
    layout: irori_ui_bigpicture::osk::OskLayout,
    layer: OskLayer,
) -> (SharedString, Option<IconName>, bool, bool) {
    match key {
        OskKey::Char(ch) => {
            let shown = if layer == OskLayer::Alpha {
                SharedString::from(ch.to_lowercase())
            } else {
                SharedString::new_static(ch)
            };
            (shown, None, true, false)
        }
        OskKey::Shift => (
            t("bigpicture.osk.shift"),
            Some(IconName::ArrowUp),
            false,
            false,
        ),
        OskKey::Backspace => (
            SharedString::default(),
            Some(IconName::ArrowLeft),
            false,
            false,
        ),
        OskKey::Space => (t("bigpicture.osk.space"), None, false, false),
        OskKey::Enter => (t("bigpicture.osk.enter"), None, false, false),
        OskKey::Escape => (t("bigpicture.osk.esc"), None, false, false),
        OskKey::Clear => (t("bigpicture.osk.clear"), None, false, false),
        OskKey::CycleLayout => (SharedString::new_static(layout.label()), None, false, false),
        OskKey::ToggleLayer => (
            t(match layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            }),
            None,
            false,
            false,
        ),
        OskKey::Done => (
            t("bigpicture.hint.done"),
            Some(IconName::Check),
            false,
            true,
        ),
    }
}

fn live_osk_fixed_width(key: OskKey) -> Option<f32> {
    match key {
        OskKey::Backspace | OskKey::Shift => Some(5.2),
        OskKey::CycleLayout => Some(5.4),
        OskKey::Char(".") => Some(3.4),
        OskKey::ToggleLayer | OskKey::Enter | OskKey::Escape => Some(5.0),
        OskKey::Clear => Some(4.6),
        OskKey::Done => Some(8.2),
        OskKey::Char(_) | OskKey::Space => None,
    }
}

impl Render for LiveOskView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let bg = theme.popover.opacity(0.94);
        let border = theme.foreground.opacity(0.16);
        let primary = theme.primary;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let success = theme.success;
        let kind = gamepad::model(cx).and_then(|m| m.read(cx).active_kind());
        let rb_label = kind.map_or("RB", |k| k.button_label(PadButton::RightShoulder));
        let lb_label = kind.map_or("LB", |k| k.button_label(PadButton::LeftShoulder));
        let back_label = kind.map_or("Esc", |k| k.button_label(PadButton::East));
        let guide_label = match kind {
            Some(gamepad::ControllerKind::PlayStation4 | gamepad::ControllerKind::PlayStation5) => {
                "PS"
            }
            Some(gamepad::ControllerKind::Nintendo) => "Home",
            _ => "Guide",
        };

        let dock_label = if self.dock_top {
            t("bigpicture.game_osk.dock_bottom")
        } else {
            t("bigpicture.game_osk.dock_top")
        };

        let row_els = self.render_key_rows(cx);

        v_flex()
            .id("irori-live-osk")
            .size_full()
            .p_3p5()
            .gap_2p5()
            .rounded(rems(1.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow_2xl()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(Icon::new(IconName::Keyboard).small().text_color(primary))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(t("bigpicture.game_osk.title")),
                            )
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_0p5()
                                    .gap_1()
                                    .items_center()
                                    .rounded(px(999.))
                                    .bg(success.opacity(0.16))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(success)
                                    .child(div().size_1p5().rounded_full().bg(success))
                                    .child(t("bigpicture.game_osk.live")),
                            )
                            .when(!self.preview.is_empty(), |d| {
                                d.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(rems(0.35))
                                        .bg(fg.opacity(0.08))
                                        .text_xs()
                                        .text_color(fg)
                                        .child(self.preview.clone()),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(rems(0.3))
                                            .bg(fg.opacity(0.10))
                                            .text_xs()
                                            .font_bold()
                                            .text_color(fg)
                                            .child(rb_label),
                                    )
                                    .child(dock_label),
                            )
                            .child("·")
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(rems(0.3))
                                            .bg(fg.opacity(0.10))
                                            .text_xs()
                                            .font_bold()
                                            .text_color(fg)
                                            .child(back_label),
                                    )
                                    .child(t("bigpicture.hint.close")),
                            )
                            .when(!irori_core::platform::in_steam_game_mode(), |d| {
                                d.child("·").child(format!("{guide_label} + {lb_label}"))
                            }),
                    ),
            )
            .child(v_flex().w_full().gap(rems(0.35)).children(row_els))
    }
}

#[cfg(test)]
#[path = "osk_tests.rs"]
mod tests;
