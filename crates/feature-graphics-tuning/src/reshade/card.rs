//! Common heading and row geometry for the three Shaders & HDR tools.
use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Div, Hsla, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    div, rems,
};
use irori_ui::surface::icon_halo;

pub(crate) fn row() -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .px_4()
        .py_3()
        .min_h(rems(3.35))
}

pub(crate) fn header(
    icon: IconName,
    tone: Hsla,
    title: SharedString,
    actions: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    row()
        .min_h(rems(3.55))
        .child(
            h_flex()
                .gap_2p5()
                .min_w_0()
                .child(icon_halo(icon, tone, rems(1.9), cx).rounded_lg())
                .child(div().text_size(rems(0.95)).font_semibold().child(title)),
        )
        .child(h_flex().flex_wrap().gap_2().min_w_0().children(actions))
        .into_any_element()
}
