//! Capsule input/select controls, tonal status banner card, and responsive
//! page header shared across feature crates.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectDelegate, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Entity, Focusable as _, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Rems, SharedString, Styled as _, Window, div, px, rems,
};

use super::PageHeader;
use crate::style::{TEXT_CONTRAST, UiColors, legible};
use crate::surface::icon_halo;

fn capsule_field_shell(focused: bool, h: Rems, cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .h(h)
        .items_center()
        .rounded_full()
        .bg(c.secondary.opacity(0.45))
        .border_1()
        .border_color(if focused {
            c.primary.opacity(0.65)
        } else {
            c.hairline
        })
}

/// Clean tonal capsule input (`appearance(false)`) with a hairline border that
/// shifts to accent on focus without clipped rectangular rings.
pub fn capsule_input(
    state: &Entity<InputState>,
    prefix: Option<AnyElement>,
    small: bool,
    cleanable: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let input = Input::new(state)
        .appearance(false)
        .cleanable(cleanable)
        .when(small, |i| i.small());
    capsule_field_shell(
        state.focus_handle(cx).is_focused(window),
        if small { rems(1.9) } else { rems(2.35) },
        cx,
    )
    .w_full()
    .px_3()
    .gap_2()
    .children(prefix)
    .child(div().flex_1().min_w_0().child(input))
    .into_any_element()
}

/// Capsule input with a leading muted icon prefix.
pub fn icon_capsule(
    state: &Entity<InputState>,
    icon: IconName,
    small: bool,
    cleanable: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let prefix = Icon::new(icon)
        .xsmall()
        .text_color(UiColors::of(cx).muted)
        .into_any_element();
    capsule_input(state, Some(prefix), small, cleanable, window, cx)
}

/// Clean tonal capsule select (`appearance(false)`) with a leading icon and
/// hairline border that shifts to accent on focus without clipped rectangles.
pub fn capsule_select<D>(
    state: &Entity<SelectState<D>>,
    icon: IconName,
    width: Option<Rems>,
    window: &Window,
    cx: &App,
) -> AnyElement
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    capsule_field_shell(state.focus_handle(cx).is_focused(window), rems(1.95), cx)
        .when_some(width, |el, w| el.w(w))
        .when(width.is_none(), |el| el.w_full())
        .px_2p5()
        .gap_1p5()
        .child(
            Icon::new(icon)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div().flex_1().min_w_0().child(
                Select::new(state)
                    .small()
                    .appearance(false)
                    .menu_max_h(crate::style::clamped_dropdown_max_h(20.0, window)),
            ),
        )
        .into_any_element()
}

/// Translucent tonal status banner with a circular [`icon_halo`], optional
/// title, wrapped message, and optional trailing action.
pub fn status_banner_card(
    id: &'static str,
    icon: IconName,
    tone: Hsla,
    title: Option<SharedString>,
    message: SharedString,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let title_fg = legible(tone, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let has_title = title.is_some();
    h_flex()
        .id(id)
        .w_full()
        .flex_wrap()
        .gap_2p5()
        .px_3()
        .py_1p5()
        .rounded(cx.theme().radius_lg)
        .bg(tone.opacity(0.10))
        .border_1()
        .border_color(tone.opacity(0.32))
        .when(crate::surface::is_night(cx), |d| {
            d.border_0()
                .border_l_2()
                .border_color(title_fg)
                .rounded(cx.theme().radius)
        })
        .items_center()
        .child(icon_halo(icon, tone, rems(1.45), cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .when_some(title, |col, title| {
                    col.child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(title_fg)
                            .child(title),
                    )
                })
                .child(
                    div()
                        .text_xs()
                        .when(!has_title, |el| el.font_medium())
                        .text_color(if has_title { c.muted } else { title_fg })
                        .child(message),
                ),
        )
        .children(trailing)
        .into_any_element()
}

/// Responsive page header that keeps `actions` inline when `width` is at least
/// `min_inline_rem` and wraps them cleanly onto a second row on narrow windows.
pub fn responsive_page_header(
    width: Pixels,
    min_inline_rem: f32,
    header: PageHeader,
    actions: AnyElement,
    window: &Window,
) -> AnyElement {
    if width > px(0.) && width / window.rem_size() < min_inline_rem {
        v_flex()
            .w_full()
            .gap_2()
            .child(header)
            .child(actions)
            .into_any_element()
    } else {
        header.action(actions).into_any_element()
    }
}
