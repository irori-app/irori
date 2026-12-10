//! Shared chip, facet-pill, status-pill, and equal-width segmented-bar widgets
//! for the library Filters popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems, transparent_black,
};
use irori_services::EffectiveStatus;
use irori_ui::play_status;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};

pub(super) fn section(title: SharedString, cx: &App) -> impl IntoElement {
    div()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(title)
}

/// Readable primary accent colour on the Filters popover surface.
pub(super) fn active_accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    legible(theme.primary, &[theme.popover], TEXT_CONTRAST, cx)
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
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.42);
    let hover_bg = irori_ui::surface::hover_wash(cx);

    let id: SharedString = id.into();
    let debug_id = id.to_string();
    h_flex()
        .id(id)
        .debug_selector(move || debug_id.clone())
        .when(fill_width, |el| el.flex_1().w_0().justify_center())
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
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
            el.bg(primary.opacity(0.16))
                .border_color(primary.opacity(0.65))
                .text_color(active_fg)
                .font_semibold()
        })
        .when(!selected, |el| {
            el.bg(idle_bg)
                .border_color(border)
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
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
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.42);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let is_neutral = matches!(status, EffectiveStatus::Played | EffectiveStatus::NotPlayed);
    let tone = if is_neutral {
        theme.primary
    } else {
        play_status::color(status, cx)
    };
    let active_fg = legible(tone, &[theme.popover], TEXT_CONTRAST, cx);
    let icon_color = if selected {
        active_fg
    } else if is_neutral {
        muted
    } else {
        legible(
            play_status::color(status, cx),
            &[theme.popover],
            ICON_CONTRAST,
            cx,
        )
    };

    let id: SharedString = id.into();
    let debug_id = id.to_string();
    h_flex()
        .id(id)
        .debug_selector(move || debug_id.clone())
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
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
            el.bg(idle_bg)
                .border_color(border)
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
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
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.42);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let mono = theme.mono_font_family.clone();
    let active = active_count > 0;
    let glyph_color = if active {
        active_fg
    } else {
        legible(icon_tint, &[theme.popover], ICON_CONTRAST, cx)
    };

    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .text_xs()
        .when(active, |el| {
            el.bg(primary.opacity(0.16))
                .border_color(primary.opacity(0.65))
                .text_color(active_fg)
                .font_semibold()
        })
        .when(!active, |el| {
            el.bg(idle_bg)
                .border_color(border)
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        .child(
            Icon::new(icon)
                .xsmall()
                .flex_shrink_0()
                .text_color(glyph_color),
        )
        .child(div().truncate().child(label))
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
        .when(!active, |el| {
            el.child(
                Icon::new(IconName::ChevronRight)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(muted.opacity(0.7)),
            )
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

type SegmentClick = Box<dyn Fn(&mut Window, &mut App)>;

pub(super) struct FilterSegment {
    id: SharedString,
    icon: Option<IconName>,
    label: SharedString,
    selected: bool,
    on_click: SegmentClick,
}

impl FilterSegment {
    pub(super) fn new(
        id: impl Into<SharedString>,
        icon: Option<IconName>,
        label: impl Into<SharedString>,
        selected: bool,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            selected,
            on_click: Box::new(on_click),
        }
    }
}

/// Equal-width single-choice segmented bar with subtle hairline rail and accent
/// styling on the active segment (`flex_1().w_0()` guarantees exact equal slices).
pub(super) fn segmented_filter_bar(
    segments: impl IntoIterator<Item = FilterSegment>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let rail_bg = theme.secondary.opacity(0.45);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let border = irori_ui::surface::hairline_color(cx);

    h_flex()
        .w_full()
        .p_0p5()
        .gap_0p5()
        .rounded_full()
        .bg(rail_bg)
        .border_1()
        .border_color(border)
        .children(segments.into_iter().map(move |seg| {
            let on_click = seg.on_click;
            let debug_id = seg.id.to_string();
            h_flex()
                .id(seg.id)
                .debug_selector(move || debug_id.clone())
                .flex_1()
                .w_0()
                .min_w_0()
                .justify_center()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .text_xs()
                .when(seg.selected, |el| {
                    el.bg(primary.opacity(0.16))
                        .border_color(primary.opacity(0.65))
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!seg.selected, |el| {
                    el.border_color(transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .when_some(seg.icon, |el, glyph| {
                    el.child(Icon::new(glyph).xsmall().flex_shrink_0())
                })
                .child(div().min_w_0().truncate().child(seg.label))
                .on_click(move |_, window, cx| on_click(window, cx))
        }))
        .into_any_element()
}
