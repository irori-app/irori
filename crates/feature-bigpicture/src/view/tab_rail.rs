//! Non-generic Big Picture 10-foot chrome helpers shared across Performance
//! Studio, Mod Hub, Game Page Overview, and Options: controller-navigated
//! `LB`/`RB` tab rail, toolbar chips, focusable cards, and semantic pills.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::components::RowClickFn;

use crate::gamepad::{ControllerKind, GamepadInput};
use crate::view::Colors;
use crate::view::glyphs::glyph;

/// One tab entry rendered inside [`render_tab_rail`].
pub(crate) struct TabRailItem {
    pub(crate) id: SharedString,
    pub(crate) label: SharedString,
    pub(crate) icon: Option<IconName>,
    pub(crate) badge: Option<SharedString>,
    pub(crate) active: bool,
    pub(crate) on_click: RowClickFn,
}

/// Non-generic controller-navigated `LB`/`RB` tab rail used by Performance
/// Studio and Mod Hub.
pub(crate) fn render_tab_rail(
    id: &'static str,
    items: Vec<TabRailItem>,
    height_rems: f32,
    rail_bg: Hsla,
    kind: Option<ControllerKind>,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let is_dark = c.background.l < 0.5;
    h_flex()
        .id(id)
        .role(Role::TabList)
        .w_full()
        .p_1()
        .gap_1()
        .items_center()
        .rounded(rems(0.8))
        .bg(rail_bg)
        .border_1()
        .border_color(c.foreground.opacity(0.09))
        .child(
            div()
                .px_1p5()
                .flex_shrink_0()
                .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
        )
        .children(items.into_iter().map(|item| {
            let active = item.active;
            let on_click = item.on_click;
            h_flex()
                .id(item.id)
                .role(Role::Tab)
                .aria_selected(active)
                .flex_1()
                .w_0()
                .h(rems(height_rems))
                .px_2p5()
                .gap_1p5()
                .justify_center()
                .items_center()
                .rounded(rems(0.6))
                .border_1()
                .cursor_pointer()
                .text_sm()
                .map(|d| {
                    if active {
                        d.bg(c.primary.opacity(if is_dark { 0.23 } else { 0.17 }))
                            .border_color(c.primary.opacity(0.68))
                            .font_bold()
                            .text_color(c.foreground)
                    } else {
                        d.border_color(gpui_kit::transparent_black())
                            .font_semibold()
                            .text_color(c.muted_foreground)
                            .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
                    }
                })
                .when_some(item.icon, |d, ic| {
                    d.child(Icon::new(ic).xsmall().text_color(if active {
                        c.primary
                    } else {
                        c.muted_foreground
                    }))
                })
                .child(div().min_w_0().truncate().child(item.label))
                .when_some(item.badge, |d, badge| {
                    d.child(
                        div()
                            .px_1p5()
                            .rounded(rems(0.4))
                            .bg(c.primary.opacity(0.24))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.foreground)
                            .child(badge),
                    )
                })
                .on_click(move |ev, window, cx| on_click(ev, window, cx))
        }))
        .child(
            div()
                .px_1p5()
                .flex_shrink_0()
                .child(glyph(GamepadInput::NextPage, kind, c, cx)),
        )
        .into_any_element()
}

/// Non-generic 10-foot toolbar chip button (`>= 2.1 rem` tall for Steam Deck).
pub(crate) fn bp_toolbar_chip(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    active: bool,
    glyph_el: Option<AnyElement>,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    h_flex()
        .id(id)
        .role(Role::Button)
        .h(rems(2.1))
        .px_2p5()
        .gap_1p5()
        .items_center()
        .rounded(rems(0.6))
        .bg(if active {
            c.primary.opacity(0.22)
        } else {
            c.foreground.opacity(0.07)
        })
        .border_1()
        .border_color(if active {
            c.primary.opacity(0.65)
        } else {
            c.foreground.opacity(0.10)
        })
        .cursor_pointer()
        .hover(|s| s.bg(c.foreground.opacity(0.12)))
        .text_xs()
        .font_semibold()
        .text_color(c.foreground)
        .when_some(glyph_el, |d, g| d.child(g))
        .child(Icon::new(icon).xsmall())
        .child(label)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

/// Translucent tonal capsule pill for Big Picture cards and badges.
pub(crate) fn bp_pill(label: SharedString, tone: Hsla) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(tone.opacity(0.16))
        .text_xs()
        .font_bold()
        .text_color(tone)
        .child(label)
}

/// Neutral frosted capsule pill for tags and secondary metadata in Big Picture.
pub(crate) fn bp_neutral_pill(label: SharedString, c: Colors) -> Div {
    div()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(c.foreground.opacity(0.08))
        .border_1()
        .border_color(c.foreground.opacity(0.10))
        .text_xs()
        .font_semibold()
        .text_color(c.foreground.opacity(0.80))
        .child(label)
}
