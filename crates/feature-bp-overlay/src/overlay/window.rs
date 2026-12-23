//! Platform foreground, fullscreen, and passive overlay-window helpers shared
//! by in-game achievement toasts, volume indicators, and quick-launch windows.

use gpui_kit::{
    AnyWindowHandle, App, Bounds, Pixels, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
};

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
    use windows_sys::Win32::UI::Shell::{
        QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
    };
    let mut state = 0;
    // SAFETY: writes one integer to the local it is given.
    #[expect(unsafe_code, reason = "Win32 fullscreen/overlay window query FFI")]
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    hr >= 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN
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
