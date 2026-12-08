//! Shared chip and segmented-bar widgets for the library Filters popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems, transparent_black,
};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

pub(super) fn section(title: SharedString, cx: &App) -> impl IntoElement {
    div()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(title)
}

/// Subtle tonal card grouping related filter controls inside the Filters popover.
pub(super) fn filter_card(children: impl IntoIterator<Item = AnyElement>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.30 } else { 0.55 });
    v_flex()
        .w_full()
        .min_w_0()
        .p_2p5()
        .gap_2()
        .rounded(rems(0.7))
        .bg(bg)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .children(children)
        .into_any_element()
}

/// Compact collapsible header for long filter sections (Play status, Genre,
/// Steam tags, System, Release year) with an active count badge shown only
/// while filters in that section are active.
pub(super) fn collapsible_section_header(
    id: &'static str,
    title: SharedString,
    active_count: usize,
    expanded: bool,
    on_toggle: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let active_fg = active_accent(cx);
    let border = irori_ui::surface::hairline_color(cx);
    let hover = irori_ui::surface::hover_wash(cx);
    let theme = cx.theme();
    let primary = theme.primary;
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let bg = theme.secondary.opacity(0.32);
    let mono = theme.mono_font_family.clone();
    let has_active = active_count > 0;

    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .rounded(rems(0.65))
        .border_1()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .when(has_active, |el| {
            el.bg(primary.opacity(0.10))
                .border_color(primary.opacity(0.4))
                .text_color(active_fg)
        })
        .when(!has_active, |el| {
            el.bg(bg)
                .border_color(border)
                .text_color(muted)
                .hover(move |s| s.bg(hover).text_color(fg))
        })
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(div().text_xs().font_semibold().truncate().child(title))
                .when(has_active, |el| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .font_family(mono)
                            .text_xs()
                            .font_medium()
                            .bg(primary.opacity(0.18))
                            .text_color(active_fg)
                            .child(active_count.to_string()),
                    )
                }),
        )
        .child(
            Icon::new(if expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .xsmall()
            .flex_shrink_0(),
        )
        .on_click(move |_, _, cx| on_toggle(cx))
        .into_any_element()
}

/// Readable primary accent colour on the Filters popover surface.
pub(super) fn active_accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    legible(theme.primary, &[theme.popover], TEXT_CONTRAST, cx)
}

/// Accent-highlighted toggle chip that caps its width to the popover so long
/// metadata labels (e.g. genre and Steam tag names) truncate cleanly.
pub(super) fn filter_chip(
    id: impl Into<SharedString>,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    selected: bool,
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
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap_1()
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
        .when_some(icon, |el, glyph| {
            el.child(Icon::new(glyph).xsmall().flex_shrink_0())
        })
        .child(div().max_w_full().min_w_0().truncate().child(label.into()))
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

/// Single-choice segmented bar with subtle hairline rail and accent styling on
/// the active segment.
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
        .gap_1()
        .rounded(rems(0.75))
        .bg(rail_bg)
        .border_1()
        .border_color(border)
        .children(segments.into_iter().map(move |seg| {
            let on_click = seg.on_click;
            let debug_id = seg.id.to_string();
            h_flex()
                .id(seg.id)
                .debug_selector(move || debug_id.clone())
                .flex_auto()
                .min_w_0()
                .justify_center()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_1()
                .rounded(rems(0.55))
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
