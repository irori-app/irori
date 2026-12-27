//! Shared capsule, hairline, segmented-rail, and semantic-pill controls for
//! popovers (Display studio, Filters & Sort, and feature panels).

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, transparent_black,
};

use crate::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, UiColors, legible};

/// Readable primary accent text colour on the popover surface.
pub fn active_accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    legible(theme.primary, &[theme.popover], TEXT_CONTRAST, cx)
}

/// Readable semantic icon colour on the popover surface.
fn semantic_icon_color(tint: Hsla, cx: &App) -> Hsla {
    legible(tint, &[cx.theme().popover], ICON_CONTRAST, cx)
}

pub fn control_label(label: SharedString, cx: &App) -> AnyElement {
    div()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .into_any_element()
}

pub fn control_label_with_icon(
    icon: IconName,
    tint: Hsla,
    label: SharedString,
    cx: &App,
) -> AnyElement {
    h_flex()
        .items_center()
        .gap_1p5()
        .child(
            Icon::new(icon)
                .xsmall()
                .flex_shrink_0()
                .text_color(semantic_icon_color(tint, cx)),
        )
        .child(control_label(label, cx))
        .into_any_element()
}

pub fn separator(cx: &App) -> AnyElement {
    crate::surface::hairline(cx).into_any_element()
}

/// Flat section group inside popover studio tabs.
pub fn surface_card(children: impl IntoIterator<Item = AnyElement>, _cx: &App) -> AnyElement {
    v_flex()
        .w_full()
        .gap_2p5()
        .children(children)
        .into_any_element()
}

/// Labelled segmented bar section with optional debug selector.
pub fn labeled_bar(
    selector: Option<&'static str>,
    label: AnyElement,
    segments: impl IntoIterator<Item = Segment>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .when_some(selector, |d, sel| d.debug_selector(move || sel.into()))
        .w_full()
        .gap_1()
        .child(label)
        .child(segmented_bar(segments, cx))
        .into_any_element()
}

/// Labelled horizontal row of visual wireframe tiles with optional debug selector.
pub fn labeled_tiles(
    selector: Option<&'static str>,
    label: SharedString,
    tiles: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .when_some(selector, |d, sel| d.debug_selector(move || sel.into()))
        .gap_1p5()
        .child(control_label(label, cx))
        .child(h_flex().w_full().gap_1p5().children(tiles))
        .into_any_element()
}

type SegmentClick = Box<dyn Fn(&mut Window, &mut App)>;

/// One segment inside [`segmented_bar`].
pub struct Segment {
    id: SharedString,
    label: SharedString,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    selected: bool,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: SegmentClick,
}

impl Segment {
    pub fn new(
        id: impl Into<SharedString>,
        label: SharedString,
        selected: bool,
        on_click: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self::with_window(id, label, selected, move |_, cx| on_click(cx))
    }

    pub fn with_window(
        id: impl Into<SharedString>,
        label: SharedString,
        selected: bool,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label,
            leading: None,
            trailing: None,
            selected,
            disabled: false,
            tooltip: None,
            on_click: Box::new(on_click),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn tooltip(mut self, tip: Option<SharedString>) -> Self {
        self.tooltip = tip;
        self
    }

    pub fn with_leading(mut self, leading: AnyElement) -> Self {
        self.leading = Some(leading);
        self
    }

    pub fn with_trailing(mut self, trailing: Option<AnyElement>) -> Self {
        self.trailing = trailing;
        self
    }

    pub fn with_plain_icon(self, icon: Option<IconName>) -> Self {
        match icon {
            Some(glyph) => {
                self.with_leading(Icon::new(glyph).xsmall().flex_shrink_0().into_any_element())
            }
            None => self,
        }
    }

    pub fn with_icon(self, icon: IconName, tint: Hsla, cx: &App) -> Self {
        let base = semantic_icon_color(tint, cx);
        let color = if self.selected {
            base
        } else {
            base.opacity(0.85)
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
pub fn segmented_bar(segments: impl IntoIterator<Item = Segment>, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let active_fg = active_accent(cx);
    let hover_bg = crate::surface::hover_wash(cx);
    let rail_bg = c.secondary.opacity(if cx.theme().mode.is_dark() {
        0.50
    } else {
        0.65
    });

    h_flex()
        .w_full()
        .p_0p5()
        .gap_0p5()
        .rounded_full()
        .bg(rail_bg)
        .border_1()
        .border_color(c.hairline)
        .children(segments.into_iter().map(move |seg| {
            let (on_click, debug_id) = (seg.on_click, seg.id.clone());
            h_flex()
                .id(seg.id)
                .debug_selector(move || debug_id.to_string())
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
                        .text_color(c.muted)
                        .opacity(0.4)
                })
                .when(!seg.disabled, |el| {
                    el.cursor_pointer()
                        .keyboard_focusable(cx)
                        .when(seg.selected, |el| {
                            el.bg(c.primary.opacity(0.16))
                                .border_color(c.primary.opacity(0.62))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!seg.selected, |el| {
                            el.border_color(transparent_black())
                                .text_color(c.muted)
                                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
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
                .children(seg.trailing)
        }))
        .into_any_element()
}

/// Spec for [`underline_tab`].
pub struct UnderlineTab {
    pub id: &'static str,
    pub icon: IconName,
    pub icon_color: Option<Hsla>,
    pub label: SharedString,
    pub selected: bool,
    pub trailing: Option<AnyElement>,
}

/// Equal-width underlined editorial tab button shared by Display and Filters popovers.
pub fn underline_tab(
    tab: UnderlineTab,
    on_click: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .id(tab.id)
        .debug_selector(move || tab.id.into())
        .flex_1()
        .w_0()
        .min_w_0()
        .justify_center()
        .items_center()
        .gap_1p5()
        .pb_2()
        .pt_1()
        .border_b_2()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .text_xs()
        .when(tab.selected, |el| {
            el.border_color(c.primary).text_color(c.fg).font_semibold()
        })
        .when(!tab.selected, |el| {
            el.border_color(transparent_black())
                .text_color(c.muted)
                .hover(move |s| s.text_color(c.fg))
        })
        .child(
            Icon::new(tab.icon)
                .xsmall()
                .flex_shrink_0()
                .when_some(tab.icon_color, |ic, col| ic.text_color(col)),
        )
        .child(div().truncate().child(tab.label))
        .children(tab.trailing)
        .on_click(move |_, _, cx| on_click(cx))
        .into_any_element()
}

struct TogglePillSpec {
    id: SharedString,
    icon: Option<IconName>,
    tint: Hsla,
    label: SharedString,
    selected: bool,
    primary_active: bool,
}

fn render_toggle_pill(
    spec: TogglePillSpec,
    on_click: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let active_fg = active_accent(cx);
    let glyph_color = if spec.primary_active && spec.selected {
        active_fg
    } else {
        semantic_icon_color(spec.tint, cx)
    };
    let (sel_bg, sel_border, sel_fg) = if spec.primary_active {
        (c.primary.opacity(0.16), c.primary.opacity(0.65), active_fg)
    } else {
        (spec.tint.opacity(0.16), spec.tint.opacity(0.58), c.fg)
    };
    let debug_id = spec.id.to_string();

    h_flex()
        .id(spec.id)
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
        .when(spec.selected, |el| {
            el.bg(sel_bg)
                .border_color(sel_border)
                .text_color(sel_fg)
                .font_semibold()
        })
        .when(!spec.selected, |el| {
            let hover_bg = crate::surface::hover_wash(cx);
            el.bg(c.secondary.opacity(0.42))
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
        })
        .when_some(spec.icon, |el, ic| {
            el.child(
                Icon::new(ic)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(glyph_color),
            )
        })
        .when(spec.primary_active, |el| {
            let tip = spec.label.clone();
            el.rounded(gpui_kit::rems(0.7))
                .px_2()
                .gap_1()
                .min_h(gpui_kit::rems(1.9))
                .when(!spec.selected, |el| el.text_color(c.fg.opacity(0.85)))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                })
        })
        .child(
            div()
                .min_w_0()
                .when(spec.primary_active, |d| d.flex_1().line_clamp(2))
                .when(!spec.primary_active, |d| d.truncate())
                .child(spec.label),
        )
        .on_click(move |_, _, cx| on_click(cx))
        .into_any_element()
}

/// Primary-accent toggle pill with semantic icon (used by `Sort & Group`).
pub fn primary_toggle_pill(
    id: impl Into<SharedString>,
    icon: IconName,
    tint: Hsla,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    render_toggle_pill(
        TogglePillSpec {
            id: id.into(),
            icon: Some(icon),
            tint,
            label,
            selected,
            primary_active: true,
        },
        on_click,
        cx,
    )
}

/// Multi-select capsule pill with a semantic coloured icon (cover badges & list columns).
pub fn semantic_toggle_pill(
    id: impl Into<SharedString>,
    icon: Option<IconName>,
    tint: Hsla,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    render_toggle_pill(
        TogglePillSpec {
            id: id.into(),
            icon,
            tint,
            label,
            selected,
            primary_active: false,
        },
        on_click,
        cx,
    )
}
