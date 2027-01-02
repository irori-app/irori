//! Domain-aware toast helpers built on [`irori_ui_kit::toast`].

use gpui_kit::{App, Global, SharedString, Window};

pub use irori_ui_kit::toast::{Toast, ToastTone};

type ErrorResolver = fn(SharedString, &anyhow::Error, &mut Window, &mut App) -> bool;

#[derive(Default)]
struct ErrorResolvers(Vec<ErrorResolver>);

impl Global for ErrorResolvers {}

/// Register an actionable error resolver consulted by [`notify_error`] before
/// falling back to a plain error toast.
pub fn register_error_resolver(
    resolver: fn(SharedString, &anyhow::Error, &mut Window, &mut App) -> bool,
    cx: &mut App,
) {
    if !cx.has_global::<ErrorResolvers>() {
        cx.set_global(ErrorResolvers::default());
    }
    let resolvers = &mut cx.global_mut::<ErrorResolvers>().0;
    if !resolvers.contains(&resolver) {
        resolvers.push(resolver);
    }
}

/// Show an operation failure toast, consulting registered actionable error
/// resolvers first.
pub fn notify_error(
    title: impl Into<SharedString>,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    let resolvers = cx
        .try_global::<ErrorResolvers>()
        .map(|r| r.0.clone())
        .unwrap_or_default();
    for resolve in resolvers {
        if resolve(title.clone(), error, window, cx) {
            return;
        }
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
