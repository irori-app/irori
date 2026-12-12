use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};

use crate::widgets::CAPSULE_RADIUS;

pub(in crate::hud::panel) fn choice_button(
    id: &'static str,
    label: SharedString,
    active: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .outline()
        .selected(active)
        .small()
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
) -> Button {
    let btn = if active {
        Button::new(id)
            .outline()
            .selected(true)
            .icon(IconName::Check)
    } else {
        Button::new(id).outline()
    };
    btn.small()
        .rounded(CAPSULE_RADIUS)
        .label(label)
        .tooltip(help)
        .on_click(on_click)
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
