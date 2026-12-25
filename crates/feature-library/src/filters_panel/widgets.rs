//! Shared chip, facet-pill, status-pill, and equal-width segmented-bar widgets
//! for the library Filters popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_services::EffectiveStatus;
use irori_ui::play_status;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

/// Labelled wrapped chip/pill section inside the Filters popover.
pub(super) fn chip_section(
    debug_id: Option<&'static str>,
    title: SharedString,
    pills: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> AnyElement {
    section(
        debug_id,
        title,
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_1p5()
            .children(pills),
        cx,
    )
}

pub(super) fn section(
    debug_id: Option<&'static str>,
    title: SharedString,
    content: impl IntoElement,
    cx: &App,
) -> AnyElement {
    v_flex()
        .when_some(debug_id, |el, id| el.debug_selector(move || id.into()))
        .w_full()
        .min_w_0()
        .py_0p5()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(title),
        )
        .child(content)
        .into_any_element()
}

/// Bounded vertical scroll container shared by Filters sections, search results, and drill-downs.
pub(super) fn scroll_box(max_h: Pixels, content: AnyElement) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .max_h(max_h)
        .child(
            v_flex()
                .flex_1()
                .overflow_hidden()
                .child(div().flex_1().overflow_hidden().child(content)),
        )
        .into_any_element()
}

/// Readable primary accent colour on the Filters popover surface.
pub(super) fn active_accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    legible(theme.primary, &[theme.popover], TEXT_CONTRAST, cx)
}

fn pill_shell(
    id: impl Into<SharedString>,
    tone: Hsla,
    active_fg: Hsla,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let id: SharedString = id.into();
    let debug_id = id.to_string();
    h_flex()
        .id(id)
        .debug_selector(move || debug_id.clone())
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .text_xs()
        .when(selected, |el| {
            el.bg(tone.opacity(0.16))
                .border_color(tone.opacity(0.65))
                .text_color(active_fg)
                .font_semibold()
        })
        .when(!selected, |el| {
            let hover_bg = irori_ui::surface::hover_wash(cx);
            el.bg(c.secondary.opacity(0.42))
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
        })
}

/// Accent-highlighted toggle chip with an arbitrary leading element (icon or
/// brand SVG mark) that caps its width to the popover so long labels truncate.
pub(super) fn filter_chip_with_leading(
    id: impl Into<SharedString>,
    leading: Option<AnyElement>,
    label: impl Into<SharedString>,
    selected: bool,
    fill_width: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    pill_shell(id, cx.theme().primary, active_accent(cx), selected, cx)
        .when(fill_width, |el| el.flex_1().w_0().justify_center())
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .children(leading)
        .child(div().max_w_full().min_w_0().truncate().child(label.into()))
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

/// Accent-highlighted toggle chip with an optional Lucide icon.
pub(super) fn filter_chip(
    id: impl Into<SharedString>,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    filter_chip_with_leading(
        id,
        icon.map(|glyph| Icon::new(glyph).xsmall().flex_shrink_0().into_any_element()),
        label,
        selected,
        false,
        on_click,
        cx,
    )
}

/// Playful semantic pill for a play status: carries its coloured status icon
/// (`play_status::icon` + `play_status::color`) and highlights with its own
/// tone when selected.
pub(super) fn status_filter_chip(
    id: impl Into<SharedString>,
    status: EffectiveStatus,
    selected: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_neutral = matches!(status, EffectiveStatus::Played | EffectiveStatus::NotPlayed);
    let status_color = play_status::color(status, cx);
    let tone = if is_neutral {
        theme.primary
    } else {
        status_color
    };
    let active_fg = legible(tone, &[theme.popover], TEXT_CONTRAST, cx);
    let icon_color = if selected {
        active_fg
    } else if is_neutral {
        theme.muted_foreground
    } else {
        legible(status_color, &[theme.popover], ICON_CONTRAST, cx)
    };
    pill_shell(id, tone, active_fg, selected, cx)
        .when(!selected, |el| {
            el.text_color(theme.popover_foreground.opacity(0.85))
        })
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .child(
            Icon::new(play_status::icon(status))
                .xsmall()
                .flex_shrink_0()
                .text_color(icon_color),
        )
        .child(
            div()
                .max_w_full()
                .min_w_0()
                .truncate()
                .child(play_status::label(status)),
        )
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

/// Interactive facet pill (`Store ›`, `Collection ›`, `Tags ›`, `Developer ›`,
/// `Release year ›`, `System ›`) that drills into its dedicated picker view.
pub(super) fn facet_pill(
    id: &'static str,
    icon: IconName,
    icon_tint: Hsla,
    label: SharedString,
    active_count: usize,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let muted = theme.muted_foreground;
    let active_fg = active_accent(cx);
    let mono = theme.mono_font_family.clone();
    let active = active_count > 0;
    let glyph_color = if active {
        active_fg
    } else {
        legible(icon_tint, &[theme.popover], ICON_CONTRAST, cx)
    };

    pill_shell(id, primary, active_fg, active, cx)
        .min_w_0()
        .rounded(rems(0.7))
        .min_h(rems(1.9))
        .when(!active, |el| {
            el.text_color(theme.popover_foreground.opacity(0.85))
        })
        .child(
            Icon::new(icon)
                .xsmall()
                .flex_shrink_0()
                .text_color(glyph_color),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when(active, |el| {
            el.child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py(px(0.5))
                    .rounded_full()
                    .bg(primary.opacity(0.2))
                    .font_family(mono)
                    .text_size(rems(0.68))
                    .font_semibold()
                    .text_color(active_fg)
                    .child(active_count.to_string()),
            )
        })
        .child(
            Icon::new(IconName::ChevronRight)
                .xsmall()
                .flex_shrink_0()
                .text_color(if active { active_fg } else { muted }),
        )
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}
