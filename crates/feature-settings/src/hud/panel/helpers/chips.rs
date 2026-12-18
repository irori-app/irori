use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_strong;

use crate::widgets::CAPSULE_RADIUS;

pub(in crate::hud::panel) fn active_accent_variant(cx: &App) -> ButtonCustomVariant {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = legible(
        primary,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    ButtonCustomVariant::new(cx)
        .color(primary.opacity(0.18))
        .foreground(active_fg)
        .hover(primary.opacity(0.26))
        .active(primary.opacity(0.32))
}

pub(in crate::hud::panel) fn choice_button(
    id: &'static str,
    label: SharedString,
    active: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Button {
    let btn = if active {
        Button::new(id)
            .custom(active_accent_variant(cx))
            .border_1()
            .border_color(cx.theme().primary)
            .selected(true)
    } else {
        Button::new(id).outline()
    };
    btn.small()
        .rounded(CAPSULE_RADIUS)
        .label(label)
        .on_click(on_click)
}

pub(in crate::hud::panel) fn metric_chip(
    id: &'static str,
    label: SharedString,
    help: SharedString,
    active: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let hover_bg = theme.secondary_hover;
    let inactive_border = hairline_strong(cx);
    let active_fg = legible(
        primary,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );

    h_flex()
        .id(id)
        .keyboard_focusable(cx)
        .max_w_full()
        .h_7()
        .px_2p5()
        .gap_1p5()
        .items_center()
        .rounded_full()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .when(active, |el| {
            el.border_color(primary)
                .bg(primary.opacity(0.18))
                .text_color(active_fg)
                .font_semibold()
                .hover(move |s| s.bg(primary.opacity(0.26)))
                .child(
                    Icon::new(IconName::Check)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(active_fg),
                )
        })
        .when(!active, |el| {
            el.border_color(inactive_border)
                .text_color(muted)
                .font_medium()
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        .child(div().min_w_0().truncate().child(label))
        .tooltip(move |window, cx| Tooltip::new(help.clone()).build(window, cx))
        .on_click(on_click)
        .into_any_element()
}

pub(in crate::hud::panel) fn locked_metric_chip(
    id: &'static str,
    label: SharedString,
    reason: SharedString,
    cx: &App,
) -> AnyElement {
    let (primary, fg) = {
        let theme = cx.theme();
        (theme.primary, theme.foreground)
    };
    h_flex()
        .id(id)
        .max_w_full()
        .h_7()
        .px_2p5()
        .gap_1p5()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(primary)
        .bg(primary.opacity(0.16))
        .text_xs()
        .font_medium()
        .text_color(fg)
        .cursor_default()
        .tooltip(move |window, cx| Tooltip::new(reason.clone()).build(window, cx))
        .child(Icon::new(IconName::Lock).xsmall().flex_shrink_0())
        .child(div().min_w_0().truncate().child(label))
        .into_any_element()
}

/// Focusable info icon that shows `help` in its tooltip.
pub(in crate::hud::panel) fn info_button(id: &'static str, help: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .rounded(CAPSULE_RADIUS)
        .icon(IconName::Info)
        .accessibility_label(help.clone())
        .tooltip(help)
}

/// Three small color samples (GPU, CPU, RAM) shown inside a palette button.
pub(in crate::hud::panel) fn palette_dots(colors: [Hsla; 3], border: Hsla) -> gpui_kit::Div {
    h_flex().gap_0p5().children(colors.into_iter().map(|color| {
        div()
            .size(rems(0.45))
            .rounded_full()
            .bg(color)
            .border_1()
            .border_color(border)
    }))
}
