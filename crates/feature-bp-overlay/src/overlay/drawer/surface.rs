//! Surface window options and compositor eligibility for the Linux in-game
//! overlay drawer (Wayland `wlr-layer-shell` and X11 / `gamescope -e` popup).

#[cfg(target_os = "linux")]
use gpui_kit::{App, WindowKind, WindowOptions, px};
#[cfg(target_os = "linux")]
use irori_core::settings::OverlaySide;

#[cfg(target_os = "linux")]
use super::super::window::passive_window_options;
#[cfg(target_os = "linux")]
use super::metrics::DisplayMetrics;

#[cfg(target_os = "linux")]
const DRAWER_NAMESPACE: &str = "irori-overlay-drawer";

/// Decide whether the overlay drawer should attempt to open a floating surface
/// in the current compositor, or fall back immediately to full Big Picture.
///
/// - Wayland (outside `gamescope`): eligible via `wlr-layer-shell` (GNOME
///   Wayland rejects layer-shell at window creation and falls back cleanly).
/// - X11 (desktop): eligible via a docked transparent `WindowKind::PopUp`.
/// - `gamescope`: only eligible on X11 when `gamescope -e` integration mode is
///   active in the current session so the window can be tagged with
///   `STEAM_OVERLAY` / `GAMESCOPE_EXTERNAL_OVERLAY`. Plain `gamescope` without
///   `-e` falls back cleanly to Big Picture.
pub(crate) fn can_open_drawer_in_compositor(
    compositor_name: &str,
    in_gamescope: bool,
    gamescope_integration_env: bool,
) -> bool {
    match compositor_name {
        "Wayland" => !in_gamescope,
        "X11" => !in_gamescope || gamescope_integration_env,
        _ => false,
    }
}

/// Whether the running process was launched with `IRORI_GAMESCOPE_INTEGRATION`
/// enabled (`gamescope -e` active in the current session).
#[cfg(target_os = "linux")]
pub(crate) fn current_session_has_gamescope_integration() -> bool {
    std::env::var("IRORI_GAMESCOPE_INTEGRATION").is_ok_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// Extract the native X11 window ID from a live GPUI window handle on Linux.
#[cfg(target_os = "linux")]
pub(crate) fn x11_window_id(window: &gpui_kit::Window) -> Option<u32> {
    irori_ui::glass::x11_window_id(window)
}

/// Build `WindowOptions` for the Linux Wayland `wlr-layer-shell` overlay drawer.
#[cfg(target_os = "linux")]
pub(super) fn wayland_drawer_options(
    side: OverlaySide,
    physical_keyboard: bool,
    metrics: DisplayMetrics,
) -> WindowOptions {
    use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
    let anchor = match side {
        OverlaySide::Right | OverlaySide::Center => Anchor::TOP | Anchor::BOTTOM | Anchor::RIGHT,
        OverlaySide::Left => Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT,
    };
    let interactivity = if physical_keyboard {
        KeyboardInteractivity::OnDemand
    } else {
        KeyboardInteractivity::None
    };
    let kind = WindowKind::LayerShell(LayerShellOptions {
        namespace: DRAWER_NAMESPACE.into(),
        layer: Layer::Overlay,
        anchor,
        exclusive_zone: Some(px(-1.0)),
        keyboard_interactivity: interactivity,
        ..LayerShellOptions::default()
    });
    WindowOptions {
        display_id: metrics.id,
        focus: physical_keyboard,
        ..passive_window_options(kind, metrics.drawer(side))
    }
}

/// X11 takes root-relative logical bounds. A RandR monitor ID is not an X
/// screen index, so never pass it through GPUI's display_id.
#[cfg(target_os = "linux")]
pub(super) fn x11_drawer_options(
    side: OverlaySide,
    physical_keyboard: bool,
    metrics: DisplayMetrics,
) -> WindowOptions {
    WindowOptions {
        focus: physical_keyboard,
        ..passive_window_options(WindowKind::PopUp, metrics.drawer(side))
    }
}

/// Build compositor-appropriate `WindowOptions` for Wayland (`LayerShell`) or
/// X11 / `gamescope -e` (`PopUp`).
#[cfg(target_os = "linux")]
pub(super) fn drawer_window_options(
    side: OverlaySide,
    physical_keyboard: bool,
    metrics: DisplayMetrics,
    cx: &App,
) -> Option<WindowOptions> {
    if cx.compositor_name() == "Wayland" {
        Some(wayland_drawer_options(side, physical_keyboard, metrics))
    } else if cx.compositor_name() == "X11" {
        Some(x11_drawer_options(side, physical_keyboard, metrics))
    } else {
        None
    }
}
