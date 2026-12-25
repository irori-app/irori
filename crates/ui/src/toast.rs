//! Domain-aware toast helpers built on [`irori_ui_kit::toast`].

use gpui_kit::{App, SharedString, Window};

pub use irori_ui_kit::toast::{Toast, ToastTone};

/// Show an operation failure toast, intercepting actionable Steam-switch and
/// Aurelia authentication errors first.
pub fn notify_error(
    title: impl Into<SharedString>,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    if crate::steam_switch_problem::resolve_with_title(title.clone(), error, window, cx) {
        return;
    }
    if crate::aurelia_auth_problem::resolve_with_title(title.clone(), error, window, cx) {
        return;
    }
    Toast::error(format!("{error:#}"))
        .title(title)
        .push(window, cx);
}

/// Show a success toast notification.
pub fn notify_success(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    Toast::success(message).push(window, cx);
}

/// Show an informational toast notification.
pub fn notify_info(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    Toast::info(message).push(window, cx);
}

/// Show a warning toast notification.
pub fn notify_warning(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    Toast::warning(message).push(window, cx);
}
