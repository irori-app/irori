//! Card headers shared by compatibility and launch settings.
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{AnyElement, App, Div, ParentElement as _, SharedString, Styled as _, div, rems};
use irori_ui::components::divided_stack;
use irori_ui::surface::icon_halo;

pub(crate) fn card(
    title: SharedString,
    icon: IconName,
    first: bool,
    rows: Vec<AnyElement>,
    cx: &App,
) -> Div {
    card_with_action(title, icon, first, rows, None, cx)
}
pub(super) fn card_with_action(
    title: SharedString,
    icon: IconName,
    first: bool,
    rows: Vec<AnyElement>,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
    let th = cx.theme();
    let tone = match icon {
        IconName::Activity => th.green,
        IconName::Monitor | IconName::Scaling => th.blue,
        IconName::Package | IconName::ShieldCheck => th.cyan,
        _ => th.primary,
    };
    let header = h_flex()
        .w_full()
        .items_center()
        .gap_2p5()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .child(icon_halo(icon, tone, rems(2.), cx))
        .child(div().flex_1().text_base().font_semibold().child(title))
        .children(action);
    v_flex()
        .w_full()
        .min_w_0()
        .pt(if first { rems(0.) } else { rems(1.) })
        .child(
            crate::widgets::group_panel(cx)
                .rounded_xl()
                .overflow_hidden()
                .child(header)
                .child(divided_stack(rows, cx)),
        )
}
