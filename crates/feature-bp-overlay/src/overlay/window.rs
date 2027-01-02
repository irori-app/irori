//! Platform foreground, fullscreen, and passive overlay-window helpers shared
//! by in-game achievement toasts, volume indicators, and quick-launch windows.

use gpui_kit::{
    AnyWindowHandle, App, Bounds, Pixels, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
};

/// Open a frameless, transparent overlay window directly without
/// `gpui_kit::base::Root`.
///
/// `gpui_kit::open_window` wraps views in `base::Root`, whose `WindowState`
/// plugin paints an opaque `theme.tokens.background` across the entire surface
/// and wraps Linux client-decorated windows in `window_border()` (20 px shadow
/// padding, 1 px square frame, and `set_client_inset(20px)`, which also
/// inflates Wayland layer-shell geometry). Opening the overlay view directly
/// with zero client inset keeps the outer surface fully transparent and
/// symmetrically sized to the compositor output.
pub(super) fn open_overlay_window<V: gpui_kit::Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut gpui_kit::Window, &mut App) -> gpui_kit::Entity<V>,
) -> anyhow::Result<(AnyWindowHandle, gpui_kit::Entity<V>)> {
    let mut built = None;
    let handle = cx.open_window(options, |window, cx| {
        window.set_client_inset(gpui_kit::px(0.0));
        let view = build(window, cx);
        built = Some(view.clone());
        view
    })?;
    let view = built.ok_or_else(|| anyhow::anyhow!("overlay window builder did not run"))?;
    Ok((handle.into(), view))
}

/// Open a frameless, transparent, click-through passive HUD window (achievement
/// toasts and volume indicator). Sets an empty input region so pointer and
/// touch input passes straight through to the game underneath.
pub(super) fn open_passive_overlay_window<V: gpui_kit::Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut gpui_kit::Window, &mut App) -> gpui_kit::Entity<V>,
) -> anyhow::Result<(AnyWindowHandle, gpui_kit::Entity<V>)> {
    open_overlay_window(options, cx, |window, cx| {
        window.set_input_region(Some(&[]));
        build(window, cx)
    })
}

/// Build non-activating, transparent, non-resizable [`WindowOptions`] for
/// passive in-game overlays (achievement notices and volume indicator).
pub(super) fn passive_window_options(kind: WindowKind, bounds: Bounds<Pixels>) -> WindowOptions {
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

/// Non-interactive Wayland `wlr-layer-shell` overlay surface options.
#[cfg(target_os = "linux")]
pub(super) fn wayland_overlay_layer(
    namespace: &'static str,
    anchor: gpui_kit::layer_shell::Anchor,
    margin: (Pixels, Pixels, Pixels, Pixels),
) -> WindowKind {
    use gpui_kit::layer_shell::{KeyboardInteractivity, Layer, LayerShellOptions};
    WindowKind::LayerShell(LayerShellOptions {
        namespace: namespace.into(),
        layer: Layer::Overlay,
        anchor,
        margin: Some(margin),
        keyboard_interactivity: KeyboardInteractivity::None,
        ..LayerShellOptions::default()
    })
}

/// Whether a game in exclusive fullscreen holds the display, where no
/// non-activating surface can show above it (Windows only).
#[cfg(windows)]
pub(super) fn covered_by_exclusive_fullscreen() -> bool {
    exclusive_fullscreen().unwrap_or(false)
}

/// Passive notices are best effort. A failed query is insufficient evidence
/// for an interactive popup which would take the game's foreground.
#[cfg(windows)]
pub(super) fn exclusive_fullscreen() -> Option<bool> {
    use windows_sys::Win32::UI::Shell::{
        QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
    };
    let mut state = 0;
    // SAFETY: writes one integer to the local it is given.
    #[expect(unsafe_code, reason = "Win32 fullscreen/overlay window query FFI")]
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    (hr >= 0).then_some(state == QUNS_RUNNING_D3D_FULL_SCREEN)
}

#[cfg(not(windows))]
pub(super) fn covered_by_exclusive_fullscreen() -> bool {
    false
}

/// Bring `handle` to the foreground on Windows (where background processes
/// need `AttachThreadInput` for one call).
pub fn take_foreground(handle: AnyWindowHandle, cx: &mut App) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
        };
        let hwnd = handle.update(cx, |_, window, _| match window.window_handle() {
            Ok(h) => match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            },
            Err(_) => None,
        });
        if let Ok(Some(hwnd)) = hwnd {
            let window = hwnd as HWND;
            // SAFETY: attaches briefly to the foreground thread so Windows
            // permits raising `window`, then detaches immediately.
            #[expect(unsafe_code, reason = "Win32 fullscreen/overlay window query FFI")]
            unsafe {
                if SetForegroundWindow(window) != 0 {
                    return;
                }
                let front = GetForegroundWindow();
                let theirs = GetWindowThreadProcessId(front, std::ptr::null_mut());
                let ours = GetCurrentThreadId();
                if theirs == 0 || theirs == ours {
                    return;
                }
                AttachThreadInput(ours, theirs, 1);
                let _ = SetForegroundWindow(window);
                AttachThreadInput(ours, theirs, 0);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (handle, cx);
}

/// Only offer Big Picture to a launch still in front after creation or
/// activation failed. A user switch during the request cancels both paths.
#[cfg(any(windows, test))]
pub(super) fn needs_windows_fallback(
    owns_foreground: impl Fn() -> bool,
    exclusive: Option<bool>,
    open: impl FnOnce() -> bool,
) -> bool {
    if !owns_foreground() {
        return false;
    }
    if exclusive == Some(false) && open() {
        return false;
    }
    owns_foreground()
}

#[cfg(test)]
mod tests {
    use super::needs_windows_fallback;
    use std::cell::Cell;

    #[test]
    fn exclusive_and_unknown_use_the_shell_without_attempting_a_popup() {
        for exclusive in [Some(true), None] {
            assert!(needs_windows_fallback(
                || true,
                exclusive,
                || panic!("unexpected popup")
            ));
        }
    }

    #[test]
    fn refusal_falls_back_only_if_the_same_game_is_still_in_front() {
        for _ in 0..2 {
            assert!(!needs_windows_fallback(|| true, Some(false), || true));
            assert!(needs_windows_fallback(|| true, Some(false), || false));
            let current = Cell::new(true);
            assert!(!needs_windows_fallback(
                || current.get(),
                Some(false),
                || {
                    current.set(false); // user switched away during placement
                    false
                }
            ));
            assert!(!needs_windows_fallback(
                || current.get(),
                Some(false),
                || panic!("stale launch")
            ));
        }
    }
}
