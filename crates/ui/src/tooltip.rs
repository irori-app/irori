//! Unified hairline tooltips and `(i)` info balloons shared across Irori.
//!
//! Replaces per-crate `plain_tooltip` / `wrapped_tooltip` / `info_tip` copies
//! with one compact, wrapped, hairline-bordered tooltip style that supports
//! optional trailing shortcut badges.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, AnyView, App, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};

use crate::surface::hairline_strong;
use crate::theme::reduce_transparency;

/// Apply Irori's compact hairline styling to a [`Tooltip`].
fn styled_tooltip(tooltip: Tooltip, cx: &App) -> Tooltip {
    let theme = cx.theme();
    let solid = reduce_transparency(cx);
    let bg = if solid {
        theme.popover
    } else {
        theme
            .popover
            .opacity(if theme.mode.is_dark() { 0.96 } else { 0.98 })
    };
    tooltip
        .rounded(rems(0.65))
        .bg(bg)
        .border_1()
        .border_color(hairline_strong(cx))
        .py_1p5()
        .px_2p5()
        .text_xs()
}

/// Wrapped plain-language tooltip built lazily on hover.
pub fn plain(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> AnyView {
    let text: SharedString = text.into();
    let tip = Tooltip::element(move |_, cx| {
        div()
            .max_w(rems(20.))
            .text_xs()
            .text_color(cx.theme().popover_foreground)
            .whitespace_normal()
            .child(text.clone())
    });
    styled_tooltip(tip, cx).build(window, cx)
}

/// Compact tooltip pairing a short label with a monospace shortcut badge
/// (e.g. `"Command palette"` + `"Ctrl+K"`).
pub fn with_kbd(
    text: impl Into<SharedString>,
    shortcut: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let text: SharedString = text.into();
    let shortcut: SharedString = shortcut.into();
    let tip = Tooltip::element(move |_, cx| {
        let theme = cx.theme();
        let mono = theme.mono_font_family.clone();
        let badge_bg = theme
            .foreground
            .opacity(if theme.mode.is_dark() { 0.08 } else { 0.06 });
        let badge_border = hairline_strong(cx);
        let muted = theme.muted_foreground;
        let fg = theme.popover_foreground;
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(text.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(mono)
                    .text_xs()
                    .px_1p5()
                    .py_0p5()
                    .rounded(rems(0.35))
                    .bg(badge_bg)
                    .border_1()
                    .border_color(badge_border)
                    .text_color(muted)
                    .child(shortcut.clone()),
            )
    });
    styled_tooltip(tip, cx).build(window, cx)
}

/// Compact `(i)` info icon button that shows `text` in a wrapped hairline
/// hover tooltip and preserves an accessible label for screen readers.
pub fn info_tip(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let key = id.into();
    let text: SharedString = text.into();
    let tip_id = ElementId::Name(format!("info-tip-{key}").into());
    let icon_id = ElementId::Name(format!("info-icon-{key}").into());
    let hover_text = text.clone();
    div()
        .id(tip_id)
        .tooltip(move |window, cx| plain(hover_text.clone(), window, cx))
        .child(
            Button::new(icon_id)
                .ghost()
                .xsmall()
                .compact()
                .rounded_full()
                .icon(IconName::Info)
                .text_color(muted)
                .accessibility_label(text),
        )
        .into_any_element()
}
