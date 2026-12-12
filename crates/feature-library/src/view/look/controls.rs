//! Shared capsule, hairline, segmented-rail, and semantic-pill controls for the
//! library `View` popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, transparent_black,
};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};

/// Readable primary accent text colour on the popover surface.
pub(in crate::view) fn active_accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    legible(theme.primary, &[theme.popover], TEXT_CONTRAST, cx)
}

/// Readable semantic icon colour on the popover surface.
pub(in crate::view) fn semantic_icon_color(tint: Hsla, cx: &App) -> Hsla {
    legible(tint, &[cx.theme().popover], ICON_CONTRAST, cx)
}

pub(in crate::view) fn control_label(label: SharedString, cx: &App) -> AnyElement {
    div()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .into_any_element()
}

pub(in crate::view) fn control_label_with_icon(
    icon: IconName,
    tint: Hsla,
    label: SharedString,
    cx: &App,
) -> AnyElement {
    let icon_color = semantic_icon_color(tint, cx);
    h_flex()
        .items_center()
        .gap_1p5()
        .child(
            Icon::new(icon)
                .xsmall()
                .flex_shrink_0()
                .text_color(icon_color),
        )
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .into_any_element()
}

pub(in crate::view) fn separator(cx: &App) -> AnyElement {
    irori_ui::surface::hairline(cx).into_any_element()
}

/// Flat section group inside Display studio tabs (separated by hairlines in the
/// popover body instead of nested card-in-card boxes).
pub(in crate::view) fn surface_card(
    children: impl IntoIterator<Item = AnyElement>,
    _cx: &App,
) -> AnyElement {
    v_flex()
        .w_full()
        .gap_2p5()
        .children(children)
        .into_any_element()
}

type SegmentClick = Box<dyn Fn(&mut Window, &mut App)>;

/// One segment inside [`segmented_bar`].
pub(in crate::view) struct Segment {
    id: &'static str,
    label: SharedString,
    leading: Option<AnyElement>,
    selected: bool,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: SegmentClick,
}

impl Segment {
    pub(in crate::view) fn new(
        id: &'static str,
        label: SharedString,
        selected: bool,
        on_click: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            id,
            label,
            leading: None,
            selected,
            disabled: false,
            tooltip: None,
            on_click: Box::new(move |_, cx| on_click(cx)),
        }
    }

    pub(in crate::view) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(in crate::view) fn tooltip(mut self, tip: Option<SharedString>) -> Self {
        self.tooltip = tip;
        self
    }

    pub(in crate::view) fn with_leading(mut self, leading: AnyElement) -> Self {
        self.leading = Some(leading);
        self
    }

    pub(in crate::view) fn with_icon(self, icon: IconName, tint: Hsla, cx: &App) -> Self {
        let color = if self.selected {
            semantic_icon_color(tint, cx)
        } else {
            semantic_icon_color(tint, cx).opacity(0.85)
        };
        self.with_leading(
            Icon::new(icon)
                .xsmall()
                .flex_shrink_0()
                .text_color(color)
                .into_any_element(),
        )
    }
}

/// Equal-width single-line segmented control with hairline pill rail and
/// translucent accent active state.
pub(in crate::view) fn segmented_bar(
    segments: impl IntoIterator<Item = Segment>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let rail_bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.50 } else { 0.65 });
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
            let debug_id = seg.id;
            h_flex()
                .id(seg.id)
                .debug_selector(move || debug_id.into())
                .flex_1()
                .w_0()
                .min_w_0()
                .justify_center()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .when(seg.disabled, |el| {
                    el.cursor_default()
                        .border_color(transparent_black())
                        .text_color(muted)
                        .opacity(0.4)
                })
                .when(!seg.disabled, |el| {
                    el.cursor_pointer()
                        .keyboard_focusable(cx)
                        .when(seg.selected, |el| {
                            el.bg(primary.opacity(0.16))
                                .border_color(primary.opacity(0.62))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!seg.selected, |el| {
                            el.border_color(transparent_black())
                                .text_color(muted)
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                        })
                        .on_click(move |_, window, cx| on_click(window, cx))
                })
                .when_some(seg.tooltip, |el, tip| {
                    el.tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                })
                .when_some(seg.leading, |el, lead| el.child(lead))
                .child(div().min_w_0().truncate().child(seg.label))
        }))
        .into_any_element()
}

/// Multi-select capsule pill with a semantic coloured icon (for cover badges
/// and list columns, matching `Sort & Group`).
pub(in crate::view) fn semantic_toggle_pill(
    id: impl Into<SharedString>,
    icon: Option<IconName>,
    tint: Hsla,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.42);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let glyph_color = semantic_icon_color(tint, cx);
    let id: SharedString = id.into();
    let debug_id = id.to_string();

    h_flex()
        .id(id)
        .debug_selector(move || debug_id.clone())
        .max_w_full()
        .min_w_0()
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
            el.bg(tint.opacity(0.16))
                .border_color(tint.opacity(0.58))
                .text_color(fg)
                .font_semibold()
        })
        .when(!selected, |el| {
            el.bg(idle_bg)
                .border_color(border)
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        .when_some(icon, |el, ic| {
            el.child(
                Icon::new(ic)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(glyph_color),
            )
        })
        .child(div().min_w_0().truncate().child(label))
        .on_click(move |_, _, cx| on_click(cx))
        .into_any_element()
}
