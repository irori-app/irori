//! Reusable bottom controller button-hint strip shared across desktop screens.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, div,
};

use crate::style::{TEXT_CONTRAST, UiColors, legible};

/// One controller button glyph and its contextual label.
#[derive(Clone)]
pub struct ControllerHintItem {
    pub key: SharedString,
    pub label: SharedString,
    pub accent: Hsla,
}

/// Render a bottom-pinned controller button-hint bar over the current page.
pub fn controller_hint_bar(
    id: impl Into<ElementId>,
    debug_sel: &'static str,
    items: Vec<ControllerHintItem>,
    cx: &App,
) -> AnyElement {
    let (c, th) = (UiColors::of(cx), cx.theme());
    let mut bar = h_flex()
        .id(id)
        .debug_selector(move || debug_sel.into())
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .px_8()
        .py_2()
        .gap_4()
        .flex_wrap()
        .bg(th.sidebar)
        .border_t_1()
        .border_color(c.hairline);
    for item in items {
        let key_fg = legible(item.accent, &[c.secondary], TEXT_CONTRAST, cx);
        let badge = div()
            .text_xs()
            .text_color(key_fg)
            .px_1p5()
            .py_0p5()
            .rounded(th.radius)
            .bg(c.secondary)
            .border_1()
            .border_color(item.accent)
            .font_bold()
            .child(item.key);
        let label = div()
            .text_xs()
            .text_color(c.fg)
            .font_medium()
            .child(item.label);
        bar = bar.child(h_flex().items_center().gap_1p5().child(badge).child(label));
    }
    bar.into_any_element()
}

/// Render the contextual desktop shell hint strip for routes without a
/// dedicated per-page hint bar (Library, Settings, Downloads, Stores).
/// `labels` are `[select, back, search, tabs, scroll]`.
pub fn desktop_hint_bar(
    glyphs: [&'static str; 6],
    right_stick: &'static str,
    show_tabs: bool,
    labels: [SharedString; 5],
    cx: &App,
) -> AnyElement {
    let [ok, back, _x, y, lb, rb] = glyphs;
    let [select, back_lbl, search, tabs, scroll] = labels;
    let c = UiColors::of(cx);
    let mut items = vec![
        ControllerHintItem {
            key: ok.into(),
            label: select,
            accent: c.success,
        },
        ControllerHintItem {
            key: back.into(),
            label: back_lbl,
            accent: c.danger,
        },
        ControllerHintItem {
            key: y.into(),
            label: search,
            accent: c.warning,
        },
    ];
    if show_tabs {
        items.push(ControllerHintItem {
            key: format!("{lb} / {rb}").into(),
            label: tabs,
            accent: c.info,
        });
    }
    items.push(ControllerHintItem {
        key: right_stick.into(),
        label: scroll,
        accent: c.muted,
    });
    controller_hint_bar(
        "desktop-controller-hints",
        "desktop-controller-hints",
        items,
        cx,
    )
}
