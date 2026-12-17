//! Shared tactile popover controls for `Deals` and `Recomp`:
//! geometric wireframe layout miniatures, semantic-icon sort rows, and
//! switch-based filter rows.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems, transparent_black,
};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::surface::hover_wash;
use irori_ui::theme::UiColors;

/// Geometric wireframe miniature style for layout selector popovers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutPreviewKind {
    Cover,
    Wide,
    List,
}

/// Compact capsule `Button` trigger for a `Popover` (optional text label +
/// trailing chevron), using translucent tonal styling when `active`.
pub(crate) fn popover_trigger_pill(
    id: impl Into<ElementId>,
    icon: IconName,
    label: Option<SharedString>,
    active: bool,
    cx: &App,
) -> Button {
    let c = UiColors::of(cx);
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let mut btn = Button::new(id).small().rounded_full();
    if let Some(lbl) = label {
        btn = btn.icon(icon).label(lbl).dropdown_caret(true);
    } else {
        // Avoid gpui_kit's fixed-square icon-only sizing when pairing an icon
        // with a dropdown caret so the chevron never clips on the right edge.
        btn = btn.px_2p5().child(
            h_flex()
                .items_center()
                .gap_1()
                .child(Icon::new(icon).small())
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        );
    }
    if active {
        btn.custom(
            ButtonCustomVariant::new(cx)
                .color(c.primary.opacity(0.16))
                .foreground(active_fg)
                .hover(c.primary.opacity(0.24))
                .active(c.primary.opacity(0.30)),
        )
        .border_1()
        .border_color(c.primary.opacity(0.55))
    } else {
        btn.outline()
    }
}

/// Playful geometric wireframe miniature card for layout popovers (`Cover grid`,
/// `Grid view`, `Wide banner`, `List view`).
pub(crate) fn wireframe_layout_card(
    id: &'static str,
    kind: LayoutPreviewKind,
    label: SharedString,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let hover = hover_wash(cx);
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);

    let (tile_bg, tile_border, bar_color) = if active {
        (
            c.primary.opacity(0.24),
            c.primary.opacity(0.45),
            active_fg.opacity(0.65),
        )
    } else {
        (
            c.muted.opacity(0.20),
            c.muted.opacity(0.22),
            c.muted.opacity(0.45),
        )
    };

    let tile = |w_flex: bool, bar_w: f32| {
        let mut el = v_flex()
            .justify_end()
            .p(rems(0.16))
            .rounded(rems(0.22))
            .bg(tile_bg)
            .border_1()
            .border_color(tile_border)
            .child(
                div()
                    .h(rems(0.16))
                    .w(gpui_kit::relative(bar_w))
                    .rounded_full()
                    .bg(bar_color),
            );
        if w_flex {
            el = el.flex_1().h_full();
        }
        el
    };

    let wireframe: AnyElement = match kind {
        LayoutPreviewKind::Cover => h_flex()
            .size_full()
            .gap(rems(0.22))
            .child(tile(true, 0.72))
            .child(tile(true, 0.60))
            .child(tile(true, 0.78))
            .into_any_element(),
        LayoutPreviewKind::Wide => v_flex()
            .size_full()
            .gap(rems(0.22))
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .gap(rems(0.22))
                    .child(tile(true, 0.70))
                    .child(tile(true, 0.56)),
            )
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .gap(rems(0.22))
                    .child(tile(true, 0.64))
                    .child(tile(true, 0.76)),
            )
            .into_any_element(),
        LayoutPreviewKind::List => {
            let row = |bar_w: f32| {
                h_flex()
                    .flex_1()
                    .w_full()
                    .items_center()
                    .gap(rems(0.24))
                    .px(rems(0.2))
                    .rounded(rems(0.2))
                    .bg(tile_bg)
                    .child(
                        div()
                            .w(rems(0.85))
                            .h(rems(0.45))
                            .rounded(rems(0.14))
                            .bg(bar_color),
                    )
                    .child(
                        div()
                            .h(rems(0.16))
                            .w(gpui_kit::relative(bar_w))
                            .rounded_full()
                            .bg(bar_color),
                    )
            };
            v_flex()
                .size_full()
                .gap(rems(0.2))
                .child(row(0.55))
                .child(row(0.42))
                .child(row(0.60))
                .into_any_element()
        }
    };

    v_flex()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_1()
        .min_w(rems(5.8))
        .p_2()
        .gap_1p5()
        .items_center()
        .rounded(cx.theme().radius)
        .border_1()
        .cursor_pointer()
        .when(active, |el| {
            el.bg(c.primary.opacity(0.13))
                .border_color(c.primary.opacity(0.58))
                .text_color(active_fg)
        })
        .when(!active, |el| {
            el.bg(c.secondary.opacity(0.6))
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover).text_color(c.fg))
        })
        .on_click(on_click)
        .child(
            div()
                .w_full()
                .h(rems(3.2))
                .p(rems(0.3))
                .rounded(rems(0.42))
                .bg(c.bg.opacity(0.8))
                .border_1()
                .border_color(c.hairline)
                .child(wireframe),
        )
        .child(div().text_xs().font_semibold().truncate().child(label))
        .into_any_element()
}

/// Clickable row inside a Sort popover with a semantic colored icon and active
/// checkmark.
pub(crate) fn sort_popover_row(
    id: impl Into<ElementId>,
    icon: IconName,
    tone: Hsla,
    label: SharedString,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let hover = hover_wash(cx);
    let popover = cx.theme().popover;
    let icon_fg = legible(tone, &[popover, c.secondary], ICON_CONTRAST, cx);
    let active_fg = legible(c.primary, &[popover, c.secondary], TEXT_CONTRAST, cx);

    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .rounded(cx.theme().radius)
        .border_1()
        .text_xs()
        .cursor_pointer()
        .when(active, |el| {
            el.bg(c.primary.opacity(0.14))
                .border_color(c.primary.opacity(0.45))
                .font_semibold()
                .text_color(active_fg)
        })
        .when(!active, |el| {
            el.bg(transparent_black())
                .border_color(transparent_black())
                .font_medium()
                .text_color(c.fg)
                .hover(move |s| s.bg(hover))
        })
        .on_click(on_click)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).xsmall().text_color(icon_fg))
                .child(label),
        )
        .when(active, |el| {
            el.child(Icon::new(IconName::Check).xsmall().text_color(active_fg))
        })
        .into_any_element()
}

/// Hairline tonal toggle row using `Switch` inside unified Filters popovers.
pub(crate) fn popover_switch_row(
    id: impl Into<ElementId>,
    switch_id: &'static str,
    label: SharedString,
    checked: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .px_2p5()
        .py_1p5()
        .rounded(cx.theme().radius)
        .bg(c.secondary.opacity(0.55))
        .border_1()
        .border_color(c.hairline)
        .child(div().text_xs().font_medium().child(label))
        .child(
            div().debug_selector(move || switch_id.to_string()).child(
                Switch::new(switch_id)
                    .small()
                    .checked(checked)
                    .on_click(on_toggle),
            ),
        )
        .into_any_element()
}
