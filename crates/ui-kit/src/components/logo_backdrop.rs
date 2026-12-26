//! Contrast-aware backdrop shells for transparent game logos.
//!
//! Logos that already contrast well with the active surface pass through
//! untouched; dark logos over dark themes receive a subtle frosted-light halo
//! and light logos over light themes receive a subtle smoked-glass scrim so
//! wordmarks stay legible without boxing every logo.

use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, BoxShadow, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    linear_color_stop, linear_gradient, point, px, rems,
};

/// Adaptive contrast backing drawn behind a transparent game logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogoBackdrop {
    /// No backing needed (logo contrasts naturally with the surface).
    #[default]
    None,
    /// Soft frosted-light halo behind predominantly dark logos on dark surfaces.
    LightHalo,
    /// Subtle smoked-glass scrim behind predominantly light logos on light surfaces.
    DarkScrim,
}

/// Wrap `content` in the requested [`LogoBackdrop`] shell, or return `content`
/// unchanged when `backdrop` is [`LogoBackdrop::None`].
pub fn logo_backdrop_shell(backdrop: LogoBackdrop, content: AnyElement) -> AnyElement {
    match backdrop {
        LogoBackdrop::None => content,
        LogoBackdrop::LightHalo => h_flex()
            .debug_selector(|| "logo-backdrop-light-halo".into())
            .items_center()
            .max_w_full()
            .px_3()
            .py_1p5()
            .rounded(rems(0.85))
            .bg(linear_gradient(
                180.,
                linear_color_stop(gpui_kit::white().opacity(0.64), 0.),
                linear_color_stop(gpui_kit::white().opacity(0.76), 1.),
            ))
            .border_1()
            .border_color(gpui_kit::white().opacity(0.28))
            .shadow(vec![BoxShadow {
                color: gpui_kit::white().opacity(0.18),
                offset: point(px(0.), px(2.)),
                blur_radius: px(18.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(content)
            .into_any_element(),
        LogoBackdrop::DarkScrim => h_flex()
            .debug_selector(|| "logo-backdrop-dark-scrim".into())
            .items_center()
            .max_w_full()
            .px_3()
            .py_1p5()
            .rounded(rems(0.85))
            .bg(linear_gradient(
                180.,
                linear_color_stop(gpui_kit::black().opacity(0.52), 0.),
                linear_color_stop(gpui_kit::black().opacity(0.64), 1.),
            ))
            .border_1()
            .border_color(gpui_kit::white().opacity(0.14))
            .shadow(vec![BoxShadow {
                color: gpui_kit::black().opacity(0.18),
                offset: point(px(0.), px(3.)),
                blur_radius: px(16.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(content)
            .into_any_element(),
    }
}
