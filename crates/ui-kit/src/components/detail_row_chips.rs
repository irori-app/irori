//! Reusable toggleable capsule-chip grid primitive for multi-row visibility
//! pickers (global default Details rows in Settings and per-game Details rows).

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};

use super::layout::muted_xs;
use crate::style::KeyboardFocusable as _;
use crate::surface::{hairline_color, hover_wash};

/// Click callback fired when a toggle chip is activated.
pub type DetailChipClickFn = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Specification for one toggleable capsule chip inside [`detail_row_chip_group`].
pub struct DetailChipItem {
    pub id: SharedString,
    pub label: SharedString,
    pub active: bool,
    pub on_click: DetailChipClickFn,
}

/// Render an optional bold caption above a wrapping row of toggleable capsule
/// checkboxes (`Role::CheckBox`).
pub fn detail_row_chip_group(
    title: Option<SharedString>,
    items: Vec<DetailChipItem>,
    cx: &App,
) -> AnyElement {
    let th = cx.theme();
    let dark = th.mode.is_dark();
    let primary = th.primary;
    let fg = th.foreground;
    let muted = th.muted_foreground;
    let secondary = th.secondary;
    let hairline = hairline_color(cx);
    let active_bg = primary.opacity(if dark { 0.16 } else { 0.11 });
    let active_border = primary.opacity(0.55);
    let hover = hover_wash(cx);

    let chips = items.into_iter().map(|item| {
        let on = item.active;
        let id = item.id;
        let selector_id = id.clone();
        let label = item.label;
        let on_click = item.on_click;
        h_flex()
            .id(id)
            .debug_selector(move || selector_id.to_string())
            .role(Role::CheckBox)
            .aria_label(label.clone())
            .keyboard_focusable(cx)
            .cursor_pointer()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_1()
            .rounded_full()
            .border_1()
            .text_xs()
            .font_medium()
            .map(|el| {
                if on {
                    el.bg(active_bg)
                        .border_color(active_border)
                        .text_color(fg)
                        .font_semibold()
                } else {
                    el.bg(secondary.opacity(0.55))
                        .border_color(hairline)
                        .text_color(muted)
                        .hover(move |s| s.bg(hover).text_color(fg))
                }
            })
            .children(on.then(|| Icon::new(IconName::Check).xsmall().text_color(primary)))
            .child(label)
            .on_click(move |ev, window, cx| on_click(ev, window, cx))
    });

    v_flex()
        .w_full()
        .gap_2()
        .when_some(title, |col, t| col.child(muted_xs(t, cx).font_bold()))
        .child(h_flex().w_full().flex_wrap().gap_1p5().children(chips))
        .into_any_element()
}
