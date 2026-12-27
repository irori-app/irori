//! Shared layout for per-game emulator tools.
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Div, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div};

pub(super) fn engine_label(id: &str, serial: Option<&str>) -> SharedString {
    let mut name = irori_engines::engine(id)
        .map(|engine| engine.name.clone())
        .unwrap_or_else(|| id.to_owned());
    if let Some(s) = serial.filter(|s| !s.is_empty()) {
        name.push_str(" · ");
        name.push_str(s);
    }
    name.into()
}

pub(super) fn columns(window: &Window, left: impl IntoElement, right: impl IntoElement) -> Div {
    let wide = f32::from(irori_ui::style::visible_size(window).width)
        >= 76. * f32::from(window.rem_size());
    let row = if wide {
        h_flex().items_start()
    } else {
        v_flex()
    };
    row.w_full()
        .gap_3p5()
        .children(
            [left.into_any_element(), right.into_any_element()].map(|item| {
                div()
                    .w_full()
                    .min_w_0()
                    .when(wide, |d| d.flex_1())
                    .child(item)
            }),
        )
}

pub(super) fn card(icon: IconName, title: SharedString, body: impl IntoElement, cx: &App) -> Div {
    v_flex()
        .w_full()
        .gap_3()
        .p_3p5()
        .border_1()
        .border_color(cx.theme().border)
        .rounded_lg()
        .bg(cx.theme().secondary.opacity(0.45))
        .child(
            h_flex()
                .gap_2()
                .font_semibold()
                .child(Icon::new(icon).small().text_color(cx.theme().primary))
                .child(title),
        )
        .child(body)
}
