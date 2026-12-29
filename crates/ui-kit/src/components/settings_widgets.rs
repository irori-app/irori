//! Backend-free settings form primitives shared across Desktop settings and
//! tuning satellites (`feature-settings`, `feature-hud`, `feature-graphics-tuning`,
//! `feature-controller`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::SelectItem;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems, transparent_black,
};

use super::pill::{CAPSULE_RADIUS, PillTone, pill_div};
use super::setting_row::DisclosureRow;
use crate::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, caption, legible};
use crate::surface::{hairline_color, hairline_strong, surface_box};

/// Click callback stored by [`SegmentedOption`] and [`HighlightChangedBtnSpec`].
pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Switch toggle callback used by non-generic row helpers.
pub type ToggleHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// Select item: a stable key and a display label.
#[derive(Debug, Clone)]
pub struct ChoiceItem {
    pub key: SharedString,
    pub label: SharedString,
}

impl ChoiceItem {
    pub fn new(key: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
        }
    }
}

impl SelectItem for ChoiceItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.key
    }
}

/// Wrapped label with an optional focusable `(i)` tooltip cluster shared by
/// `field_row`, `paired_field_row`, and custom settings cards.
pub fn settings_label_with_tooltip(
    label: SharedString,
    tooltip: Option<(SharedString, SharedString)>,
    muted: Hsla,
) -> AnyElement {
    let Some((key, tip)) = tooltip.filter(|(_, tip)| !tip.is_empty()) else {
        return div()
            .text_sm()
            .font_medium()
            .child(label)
            .into_any_element();
    };
    let hover_tip = tip.clone();
    let tip_id = ElementId::Name(format!("tip-{key}").into());
    let icon_id = ElementId::Name(format!("tip-icon-{key}").into());
    let icon = Button::new(icon_id)
        .ghost()
        .xsmall()
        .compact()
        .rounded(CAPSULE_RADIUS)
        .flex_shrink_0()
        .icon(IconName::Info)
        .text_color(muted)
        .accessibility_label(tip);
    h_flex()
        .id(tip_id)
        .min_w_0()
        .gap_1()
        .items_center()
        .tooltip(move |window, cx| crate::tooltip::plain(hover_tip.clone(), window, cx))
        .child(div().min_w_0().text_sm().font_medium().child(label))
        .child(icon)
        .into_any_element()
}

/// Translucent semantic capsule pill tag (no stark solid fill).
pub fn semantic_pill_tag(label: impl Into<SharedString>, tone: Hsla, cx: &App) -> Div {
    pill_div(label.into(), PillTone::Custom(tone), None, false, cx)
}

/// Neutral hairline capsule qualifier tag (e.g. `Epic`, `Not set`).
pub fn neutral_pill_tag(label: impl Into<SharedString>, cx: &App) -> Div {
    pill_div(label.into(), PillTone::Neutral, None, false, cx)
}

/// Compact sub-heading inside a section, with an optional one-line summary.
pub fn group_header(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    first: bool,
    cx: &App,
) -> Div {
    v_flex()
        .when(first, |d| d.pt_2())
        .when(!first, |d| d.pt_4())
        .pb_1()
        .gap_0p5()
        .child(crate::surface::section_rule(caption(title, cx), cx))
        .when_some(description, |d, desc| {
            d.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(desc),
            )
        })
}

/// Sub-heading inside a section.
pub fn group_heading(title: impl Into<SharedString>, cx: &App) -> Div {
    group_header(title, None, false, cx)
}

/// Subtle group caption inside the settings navigation sidebar.
pub fn sidebar_section_label(title: impl Into<SharedString>, first: bool, cx: &App) -> Div {
    div()
        .px_2()
        .when(!first, |d| d.pt_3())
        .when(first, |d| d.pt_1())
        .pb_0p5()
        .child(crate::surface::section_rule(caption(title, cx), cx))
}

/// The surface holding one group's rows; rows after the first get a divider.
pub fn group_panel(cx: &App) -> Div {
    surface_box(cx).flex().flex_col().w_full().overflow_hidden()
}

/// Clickable progressive-disclosure row (icon + title + optional summary +
/// chevron) for collapsing secondary or advanced settings.
pub fn disclosure_row(
    id: impl Into<ElementId>,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    summary: Option<SharedString>,
    expanded: bool,
    _cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    DisclosureRow::new(id.into(), label.into(), expanded, Box::new(on_click))
        .opt_icon(icon)
        .opt_summary(summary)
        .into_any_element()
}

/// Heading of a section when several sections are listed.
pub fn section_heading(title: impl Into<SharedString>) -> Div {
    div().pt_6().text_lg().font_semibold().child(title.into())
}

/// Trailing operational status indicator on a sidebar navigation item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavStatus {
    /// Panel is active/enabled for this game (`IconName::Check` in `theme.success`).
    ActiveIcon(SharedString),
    /// Actionable configuration conflict (`IconName::TriangleAlert` in `theme.warning`).
    WarningIcon(SharedString),
    /// Plain color dot for callers without a secondary override dot.
    Dot(Hsla),
}

/// A row in a section navigation column.
pub fn nav_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    nav_button_with_status(id, icon, label, selected, (None, false), cx, on_click)
}

/// A row in a section navigation column with a tinted circular icon halo when
/// selected and an optional status dot at the end.
pub fn nav_button_with_dot(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    dot: Option<Hsla>,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    nav_button_with_status(
        id,
        icon,
        label,
        selected,
        (dot.map(NavStatus::Dot), false),
        cx,
        on_click,
    )
}

/// A row in a section navigation column with an optional operational status
/// indicator and an optional trailing amber dot for "Highlight changed".
pub fn nav_button_with_status(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    indicators: (Option<NavStatus>, bool),
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    render_nav_button(
        id.into(),
        icon,
        label.into(),
        selected,
        indicators,
        cx,
        Box::new(on_click),
    )
}

fn render_nav_button(
    id: ElementId,
    icon: IconName,
    label: SharedString,
    selected: bool,
    (status, changed_dot): (Option<NavStatus>, bool),
    cx: &App,
    on_click: ClickHandler,
) -> Button {
    let theme = cx.theme();
    let halo_bg = theme
        .primary
        .opacity(if theme.mode.is_dark() { 0.18 } else { 0.14 });
    let halo_fg = legible(
        theme.primary,
        &[theme.sidebar, theme.sidebar_accent],
        ICON_CONTRAST,
        cx,
    );
    let idle_icon = theme.muted_foreground;
    let success = theme.success;
    let warning = theme.warning;
    let status_key = format!("{id:?}");
    let icon_badge = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size_6()
        .rounded_full()
        .when(selected, |d| d.bg(halo_bg))
        .when(selected && crate::surface::is_night(cx), |d| {
            d.rounded_md().border_l_2().border_color(halo_fg)
        })
        .child(
            Icon::new(icon)
                .small()
                .text_color(if selected { halo_fg } else { idle_icon }),
        );
    let status_el = status.map(|st| match st {
        NavStatus::ActiveIcon(tip) => div()
            .id(ElementId::Name(format!("nav-status-{status_key}").into()))
            .flex_none()
            .flex()
            .items_center()
            .tooltip(move |w, cx| crate::tooltip::plain(tip.clone(), w, cx))
            .child(Icon::new(IconName::Check).xsmall().text_color(success))
            .into_any_element(),
        NavStatus::WarningIcon(tip) => div()
            .id(ElementId::Name(format!("nav-status-{status_key}").into()))
            .flex_none()
            .flex()
            .items_center()
            .tooltip(move |w, cx| crate::tooltip::plain(tip.clone(), w, cx))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .xsmall()
                    .text_color(warning),
            )
            .into_any_element(),
        NavStatus::Dot(colour) => div()
            .flex_none()
            .size_2()
            .rounded_full()
            .bg(colour)
            .into_any_element(),
    });
    let changed_el = changed_dot.then(|| {
        div()
            .debug_selector(move || format!("nav-changed-dot-{status_key}"))
            .flex_none()
            .size_2()
            .rounded_full()
            .bg(warning)
            .into_any_element()
    });
    let nav_selector = match &id {
        ElementId::Name(name) => Some(name.clone()),
        _ => None,
    };
    let label_selector = nav_selector.as_ref().map(|name| format!("{name}-label"));
    let has_trailing = status_el.is_some() || changed_el.is_some();
    Button::new(id)
        .when_some(nav_selector, |b, sel| {
            b.debug_selector(move || sel.to_string())
        })
        .ghost()
        .large()
        .h_9()
        .w_full()
        .rounded(CAPSULE_RADIUS)
        .accessibility_label(label.clone())
        .tooltip(label.clone())
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(icon_badge)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when_some(label_selector, |d, sel| {
                            d.debug_selector(move || sel.clone())
                        })
                        .child(label),
                )
                .when(has_trailing, |row| {
                    row.child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap_1p5()
                            .children(status_el)
                            .children(changed_el),
                    )
                }),
        )
        .selected(selected)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
}

/// Configuration for the shared 3-state "Highlight changed" sidebar footer button.
pub struct HighlightChangedBtnSpec {
    pub id: &'static str,
    pub label: SharedString,
    pub tooltip: SharedString,
    pub checked: bool,
    pub has_changes: bool,
    pub count_badge: Option<usize>,
    pub on_click: ClickHandler,
}

/// Shared 3-state "Highlight changed" sidebar footer toggle button.
pub fn highlight_changed_button(spec: HighlightChangedBtnSpec, cx: &App) -> Button {
    let theme = cx.theme();
    let warning = theme.warning;
    let muted_fg = theme.muted_foreground;
    let quiet_fill = theme.secondary.opacity(0.55);
    let dot = if spec.checked {
        div().flex_none().size_2().rounded_full().bg(warning)
    } else {
        div()
            .flex_none()
            .size_2()
            .rounded_full()
            .border_1()
            .border_color(muted_fg)
    };
    let selector = spec.id;
    let on_click = spec.on_click;
    Button::new(spec.id)
        .debug_selector(move || selector.into())
        .outline()
        .small()
        .h_8()
        .rounded(CAPSULE_RADIUS)
        .flex_1()
        .min_w_0()
        .accessibility_label(spec.label.clone())
        .tooltip(spec.tooltip)
        .when(spec.checked && spec.has_changes, |b| {
            b.bg(warning.opacity(0.14))
                .border_color(warning.opacity(0.55))
        })
        .when(spec.checked && !spec.has_changes, |b| b.bg(quiet_fill))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(dot)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .debug_selector(move || format!("{selector}-label"))
                        .text_xs()
                        .child(spec.label),
                )
                .when_some(spec.count_badge.filter(|&n| n > 0), |row, count| {
                    row.child(
                        div()
                            .flex_none()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(warning.opacity(0.2))
                            .text_xs()
                            .child(count.to_string()),
                    )
                }),
        )
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
}

/// Bordered list surface for row editors and panels.
pub fn panel(cx: &App) -> Div {
    v_flex()
        .w_full()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(hairline_color(cx))
}

/// Muted explanatory line.
pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// One option in [`segmented_choice`] / [`capsule_choice`].
pub struct SegmentedOption {
    pub id: ElementId,
    pub debug_id: String,
    pub label: SharedString,
    pub tooltip: Option<SharedString>,
    pub selected: bool,
    pub on_click: ClickHandler,
}

/// Compact one-click segmented capsule rail for short choice settings.
pub fn segmented_choice(
    options: impl IntoIterator<Item = SegmentedOption>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    capsule_choice(options, disabled, cx)
}

/// Pill-shaped capsule rail for compact multi-mode settings.
pub fn capsule_choice(
    options: impl IntoIterator<Item = SegmentedOption>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    capsule_choice_gated(options.into_iter().map(|opt| (opt, false)), disabled, cx)
}

/// Like [`capsule_choice`], with per-option disabled gating.
pub fn capsule_choice_gated(
    options: impl IntoIterator<Item = (SegmentedOption, bool)>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    render_capsule_choice_gated(options.into_iter().collect(), disabled, false, cx)
}

fn render_capsule_choice_gated(
    options: Vec<(SegmentedOption, bool)>,
    disabled: bool,
    compact: bool,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let (bg, secondary, fg, muted_fg, primary, hover_bg) = (
        t.background,
        t.secondary,
        t.foreground,
        t.muted_foreground,
        t.primary,
        t.secondary_hover,
    );
    let border = hairline_strong(cx);
    let active_fg = legible(primary, &[bg, secondary], TEXT_CONTRAST, cx);

    h_flex()
        .max_w_full()
        .min_w_0()
        .p_1()
        .rounded(rems(1.1))
        .gap_1()
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex_wrap()
        .when(disabled, |d| d.opacity(0.5))
        .children(options.into_iter().map(move |(opt, opt_disabled)| {
            let item_disabled = disabled || opt_disabled;
            let on_click = opt.on_click;
            let debug_id = opt.debug_id;
            let numeric_cap = compact && opt.label.bytes().all(|b| b.is_ascii_digit());
            h_flex()
                .id(opt.id)
                .debug_selector(move || debug_id.clone())
                .items_center()
                .justify_center()
                .min_w(rems(if numeric_cap { 2.125 } else { 2.5 }))
                .when(!compact, |d| d.px_3())
                .when(compact && !numeric_cap, |d| d.px_2().flex_shrink_0())
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .whitespace_nowrap()
                .when(opt_disabled && !disabled, |d| d.opacity(0.42))
                .when(!item_disabled, |d| {
                    d.cursor_pointer().keyboard_focusable(cx)
                })
                .when(opt.selected && !opt_disabled, |d| {
                    d.bg(primary.opacity(0.18))
                        .border_color(primary)
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!opt.selected || opt_disabled, |d| {
                    d.border_color(transparent_black())
                        .text_color(muted_fg)
                        .when(!item_disabled, |d| {
                            d.hover(move |s| s.bg(hover_bg).text_color(fg))
                        })
                })
                .child(opt.label)
                .when_some(opt.tooltip, |d, tip| {
                    d.tooltip(move |window, cx| crate::tooltip::plain(tip.clone(), window, cx))
                })
                .when(!item_disabled, |d| {
                    d.on_click(move |event, window, cx| on_click(event, window, cx))
                })
        }))
        .into_any_element()
}
pub fn cap_choice(options: impl IntoIterator<Item = SegmentedOption>, cx: &App) -> AnyElement {
    render_capsule_choice_gated(
        options.into_iter().map(|opt| (opt, false)).collect(),
        false,
        true,
        cx,
    )
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext as _, Context, Render, TestAppContext, VisualTestContext, Window, WindowBounds,
        WindowOptions, px, size,
    };

    use super::*;

    struct NarrowNavRail;

    impl Render for NarrowNavRail {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .w(rems(9.))
                .gap_1()
                .p_2()
                .child(nav_button(
                    "narrow-nav-long",
                    IconName::Settings,
                    "Predefiniti dei giochi e configurazione avanzata",
                    true,
                    cx,
                    |_, _, _| {},
                ))
                .child(highlight_changed_button(
                    HighlightChangedBtnSpec {
                        id: "narrow-highlight-long",
                        label: SharedString::new_static(
                            "Evidenzia tutte le impostazioni modificate",
                        ),
                        tooltip: SharedString::new_static("Tooltip"),
                        checked: true,
                        has_changes: true,
                        count_badge: Some(3),
                        on_click: Box::new(|_, _, _| {}),
                    },
                    cx,
                ))
        }
    }

    #[gpui_kit::test]
    fn nav_and_highlight_labels_truncate_single_line_without_vertical_clip(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(400.), px(240.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| NarrowNavRail))
                .expect("open test window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let rem = vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
            w.rem_size()
        });
        vcx.run_until_parked();

        for (btn_sel, label_sel) in [
            ("narrow-nav-long", "narrow-nav-long-label"),
            ("narrow-highlight-long", "narrow-highlight-long-label"),
        ] {
            let btn = vcx
                .debug_bounds(btn_sel)
                .unwrap_or_else(|| panic!("missing button {btn_sel}"));
            let label = vcx
                .debug_bounds(label_sel)
                .unwrap_or_else(|| panic!("missing label {label_sel}"));
            assert!(
                label.size.height > px(0.) && label.size.height <= btn.size.height,
                "{label_sel} height {:?} must fit inside button height {:?}",
                label.size.height,
                btn.size.height
            );
            // Single line of text must not wrap to 2+ lines inside the fixed-height button.
            assert!(
                label.size.height <= rem * 1.6,
                "{label_sel} wrapped vertically: height {:?} > 1.6 rem ({:?})",
                label.size.height,
                rem * 1.6
            );
            assert!(
                label.left() >= btn.left() && label.right() <= btn.right(),
                "{label_sel} horizontal bounds {:?}..{:?} overflow button {:?}..{:?}",
                label.left(),
                label.right(),
                btn.left(),
                btn.right()
            );
        }

        // Hover the nav button so the button tooltip path executes cleanly.
        let nav_bounds = vcx
            .debug_bounds("narrow-nav-long")
            .expect("narrow-nav-long bounds");
        vcx.simulate_mouse_move(nav_bounds.center(), None, gpui_kit::Modifiers::default());
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
    }
}
