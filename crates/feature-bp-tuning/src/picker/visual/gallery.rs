//! Small proportional diagrams of Home. They follow the draft palette and
//! require no cover decoding, extra Home views or idle render ticks.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Div, InteractiveElement as _, ParentElement as _, Role, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui_bigpicture::{
    Colors,
    layout::{HomeLayout, layout_preview},
};

pub(super) fn card(
    layout: HomeLayout,
    ix: usize,
    focused: bool,
    c: Colors,
    compact: bool,
) -> Stateful<Div> {
    let label = layout.label();
    v_flex()
        .id(("bp-vpick-layout", ix))
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(focused)
        .when(focused, |el| {
            el.debug_selector(|| "bp-editor-choice-focused".into())
                .aria_active_descendant()
        })
        .flex_1()
        .w_0()
        .min_w_0()
        .gap_1()
        .p_1p5()
        .cursor_pointer()
        .rounded_xl()
        .border_2()
        .border_color(if focused {
            c.primary
        } else {
            c.foreground.opacity(0.10)
        })
        .bg(if focused {
            c.primary.opacity(0.15)
        } else {
            c.foreground.opacity(0.04)
        })
        .when(!focused, |el| {
            el.hover(move |s| {
                s.bg(c.foreground.opacity(0.11))
                    .border_color(c.foreground.opacity(0.36))
            })
        })
        .child(layout_preview(
            layout,
            c.background,
            c.primary,
            if compact { 2.9 } else { 4.0 },
        ))
        .child(
            h_flex()
                .items_center()
                .justify_center()
                .gap_1()
                .when(focused, |el| {
                    el.child(
                        div()
                            .w(rems(0.32))
                            .h(rems(0.75))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(c.primary),
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(label),
                ),
        )
}
