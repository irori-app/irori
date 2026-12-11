//! Shared capsule badges, hairline banners, and toast helpers for `mod_store`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};
use irori_ui::toast::Toast;

/// Push an untitled error toast backed by [`irori_ui::toast::Toast`].
pub(super) fn push_error_toast(error: &anyhow::Error, window: &mut Window, cx: &mut App) {
    Toast::error(format!("{error:#}")).push(window, cx);
}

/// Compact `rounded_full()` translucent tonal pill badge (`tone.opacity(0.15)`
/// fill, `tone.opacity(0.45)` border, contrast-checked ink).
pub(super) fn tonal_badge(
    label: impl Into<SharedString>,
    tone: Hsla,
    icon: Option<IconName>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(tone.opacity(0.15))
        .border_1()
        .border_color(tone.opacity(0.45))
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .when_some(icon, |row, name| {
            row.child(Icon::new(name).xsmall().text_color(fg))
        })
        .child(label.into())
}

/// Compact `rounded_full()` neutral hairline badge for versions, providers,
/// and secondary metadata.
pub(super) fn neutral_badge(
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    mono: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let family = theme.mono_font_family.clone();
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(theme.background.opacity(0.55))
        .border_1()
        .border_color(hairline_color(cx))
        .text_xs()
        .font_medium()
        .text_color(muted)
        .when(mono, |el| el.font_family(family))
        .when_some(icon, |row, name| {
            row.child(Icon::new(name).xsmall().text_color(muted))
        })
        .child(label.into())
}

/// Translucent hairline status banner with a circular [`icon_halo`] and
/// optional trailing action element, replacing legacy `Alert::*` boxes.
pub(super) fn status_banner(
    id: impl Into<ElementId>,
    icon: IconName,
    tone: Hsla,
    message: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3p5()
        .py_2p5()
        .rounded(theme.radius_lg)
        .bg(tone.opacity(0.10))
        .border_1()
        .border_color(tone.opacity(0.32))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .child(icon_halo(icon, tone, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_medium()
                        .text_color(fg)
                        .whitespace_normal()
                        .child(message.into()),
                ),
        )
        .children(trailing)
        .into_any_element()
}
