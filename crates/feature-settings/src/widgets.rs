//! Presentational pieces shared by the settings screens.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, rems, transparent_black,
};
use irori_ui::components::{
    ConfirmModalSpec, DisclosureRow, PairedSettingRow, PillTone, SettingRow, open_confirm_modal,
    pill_div,
};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

/// Full-capsule corner radius used across settings chips, segmented options, and action buttons.
pub(crate) use irori_ui::components::CAPSULE_RADIUS;
/// Capsule hairline shell for `Input::appearance(false)` and `Select::appearance(false)`.
pub(crate) use irori_ui::components::capsule_input_shell;

/// Decorations of one field row besides its control.
#[derive(Default)]
pub(crate) struct RowState {
    pub label: SharedString,
    pub help: SharedString,
    /// Optional link placed below the help line.
    pub help_link: Option<AnyElement>,
    /// `(id_key, text)` shown in a wrapped tooltip when hovering the label or its info icon.
    pub tooltip: Option<(SharedString, SharedString)>,
    pub tag: Option<SharedString>,
    /// Optional status pill placed next to the label (such as Configured / Not set).
    pub status: Option<AnyElement>,
    /// Shown as "Overridden" with this reset button next to the control.
    pub reset: Option<AnyElement>,
    /// True when the global "Highlight changed settings" mode is on and this
    /// row differs from Irori's default.
    pub changed_from_default: bool,
    /// Suppress the "Overridden" pill (e.g. inside the Changed overview where
    /// every row is overridden by definition).
    pub hide_overridden_pill: bool,
    pub disabled_reason: Option<SharedString>,
    pub error: Option<SharedString>,
    /// Lay the control out under the label (lists, wide editors).
    pub stacked: bool,
}

/// Wrapped plain-language tooltip built lazily on hover.
pub(crate) fn plain_tooltip(text: SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    irori_ui::tooltip::plain(text, window, cx)
}

/// Wrapped label with an optional focusable `(i)` tooltip cluster shared by
/// `field_row`, `paired_field_row`, and custom settings cards.
pub(crate) fn label_with_tooltip(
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
    // Hovering either the label or the `(i)` button triggers the single wrapped
    // tooltip on the parent cluster; the icon remains focusable for keyboards.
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
        .tooltip(move |window, cx| plain_tooltip(hover_tip.clone(), window, cx))
        .child(div().min_w_0().text_sm().font_medium().child(label))
        .child(icon)
        .into_any_element()
}

/// Standalone focusable `(i)` info icon button with wrapped `plain_tooltip`,
/// for pairing with uppercase section captions.
pub(crate) fn info_tip_icon(key: &'static str, tip: SharedString, cx: &App) -> AnyElement {
    irori_ui::tooltip::info_tip(key, tip, cx)
}

/// Translucent semantic capsule pill tag (no stark solid fill).
pub(crate) fn semantic_pill_tag(
    label: impl Into<SharedString>,
    tone: gpui_kit::Hsla,
    cx: &App,
) -> Div {
    pill_div(label.into(), PillTone::Custom(tone), None, false, cx)
}

/// Neutral hairline capsule qualifier tag (e.g. `Epic`, `Not set`).
pub(crate) fn neutral_pill_tag(label: impl Into<SharedString>, cx: &App) -> Div {
    pill_div(label.into(), PillTone::Neutral, None, false, cx)
}

/// A labelled settings row: label, qualifiers and help on the leading side,
/// the control on the trailing side (or below for stacked editors).
pub(crate) fn field_row(state: RowState, control: AnyElement, _cx: &App) -> Div {
    let row = SettingRow {
        id: None,
        debug_id: None,
        label: state.label,
        help: (!state.help.is_empty()).then_some(state.help),
        help_link: state.help_link,
        tooltip: state.tooltip,
        tag: state.tag,
        status: state.status,
        overridden_label: (!state.hide_overridden_pill).then(|| t("settings.field.overridden")),
        reset: state.reset,
        changed_from_default: state.changed_from_default,
        highlighted: false,
        disabled_reason: state.disabled_reason,
        error: state.error,
        stacked: state.stacked,
        control,
    };
    div().w_full().child(row)
}

/// Two closely related controls laid out side by side on a single row.
pub(crate) struct PairedRow {
    pub label: SharedString,
    pub help: SharedString,
    /// `(id_key, text)` shown in a wrapped tooltip when hovering the label or its info icon.
    pub tooltip: Option<(SharedString, SharedString)>,
    pub first_sublabel: SharedString,
    pub first_ctrl: AnyElement,
    pub separator: Option<&'static str>,
    pub second_sublabel: SharedString,
    pub second_ctrl: AnyElement,
    pub reset: Option<AnyElement>,
    pub changed_from_default: bool,
    pub error: Option<SharedString>,
}

/// Two closely related controls (such as width and height, or start and end
/// hours) laid out side by side on a single compact settings row.
pub(crate) fn paired_field_row(pair: PairedRow, _cx: &App) -> Div {
    let row = PairedSettingRow {
        label: pair.label,
        help: (!pair.help.is_empty()).then_some(pair.help),
        tooltip: pair.tooltip,
        first_sublabel: pair.first_sublabel,
        first_ctrl: pair.first_ctrl,
        separator: pair.separator,
        second_sublabel: pair.second_sublabel,
        second_ctrl: pair.second_ctrl,
        reset: pair.reset,
        changed_from_default: pair.changed_from_default,
        error: pair.error,
    };
    div().w_full().child(row)
}

/// Compact sub-heading inside a section, with an optional one-line summary.
pub(crate) fn group_header(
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
        .child(irori_ui::style::caption(title, cx))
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
pub(crate) fn group_heading(title: impl Into<SharedString>, cx: &App) -> Div {
    group_header(title, None, false, cx)
}

/// Subtle group caption inside the settings navigation sidebar.
pub(crate) fn sidebar_section_label(title: impl Into<SharedString>, first: bool, cx: &App) -> Div {
    div()
        .px_2()
        .when(!first, |d| d.pt_3())
        .when(first, |d| d.pt_1())
        .pb_0p5()
        .child(irori_ui::style::caption(title, cx))
}

/// The surface holding one group's rows; rows after the first get a divider.
pub(crate) fn group_panel(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .rounded(theme.radius_lg)
        .overflow_hidden()
        .bg(theme.secondary)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
}

/// Shared styled confirmation dialog with semantic circular icon halo and
/// capsule footer buttons (matches Game Settings confirmation modals).
pub(crate) struct ConfirmDialogSpec {
    pub id_prefix: &'static str,
    pub icon: IconName,
    pub title: SharedString,
    pub description: SharedString,
    pub confirm_label: SharedString,
    pub danger: bool,
}

pub(crate) fn open_confirm_dialog(
    spec: ConfirmDialogSpec,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_confirm_modal(
        ConfirmModalSpec::new(
            spec.id_prefix,
            spec.icon,
            spec.title,
            spec.description,
            t("settings.common.cancel"),
            spec.confirm_label,
        )
        .danger(spec.danger),
        Rc::new(on_confirm),
        window,
        cx,
    );
}

/// Clickable progressive-disclosure row (icon + title + optional summary +
/// chevron) for collapsing secondary or advanced settings without plain grey
/// accordions.
pub(crate) fn disclosure_row(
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

/// Heading of a section when several sections are listed (search results,
/// game defaults).
pub(crate) fn section_heading(title: impl Into<SharedString>) -> Div {
    div().pt_6().text_lg().font_semibold().child(title.into())
}

/// A row in a section navigation column.
pub(crate) fn nav_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    nav_button_with_dot(id, icon, label, selected, None, cx, on_click)
}

/// A row in a section navigation column with a tinted circular icon halo when
/// selected and an optional status dot at the end.
pub(crate) fn nav_button_with_dot(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    dot: Option<gpui_kit::Hsla>,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    render_nav_button(
        id.into(),
        icon,
        label.into(),
        selected,
        dot,
        cx,
        Box::new(on_click),
    )
}

fn render_nav_button(
    id: ElementId,
    icon: IconName,
    label: SharedString,
    selected: bool,
    dot: Option<gpui_kit::Hsla>,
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
        irori_ui::style::ICON_CONTRAST,
        cx,
    );
    let idle_icon = theme.muted_foreground;
    let icon_badge = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size_6()
        .rounded_full()
        .when(selected, |d| d.bg(halo_bg))
        .child(
            Icon::new(icon)
                .small()
                .text_color(if selected { halo_fg } else { idle_icon }),
        );
    // Button centres its content row, so the icon and label go in a child
    // that fills it and lines them up at the start.
    Button::new(id)
        .ghost()
        .large()
        .h_9()
        .w_full()
        .rounded(CAPSULE_RADIUS)
        .accessibility_label(label.clone())
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(icon_badge)
                .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                .when_some(dot, |row, colour| {
                    row.child(div().flex_none().size_2().rounded_full().bg(colour))
                }),
        )
        .selected(selected)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
}

/// Bordered list surface for row editors and panels.
pub(crate) fn panel(cx: &App) -> Div {
    v_flex()
        .w_full()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
}

/// Muted explanatory line.
pub(crate) fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Click callback stored by [`SegmentedOption`].
pub(crate) type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Switch toggle callback used by non-generic row helpers.
pub(crate) type ToggleHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// One option in [`segmented_choice`].
pub(crate) struct SegmentedOption {
    pub id: ElementId,
    pub debug_id: String,
    pub label: SharedString,
    pub tooltip: Option<SharedString>,
    pub selected: bool,
    pub on_click: ClickHandler,
}

/// Compact one-click segmented capsule rail for short choice settings.
pub(crate) fn segmented_choice(
    options: impl IntoIterator<Item = SegmentedOption>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    capsule_choice(options, disabled, cx)
}

/// Pill-shaped capsule rail for compact multi-mode settings.
pub(crate) fn capsule_choice(
    options: impl IntoIterator<Item = SegmentedOption>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    capsule_choice_gated(options.into_iter().map(|opt| (opt, false)), disabled, cx)
}

/// Like [`capsule_choice`], with per-option disabled gating so unavailable
/// backends stay visible with an explanatory tooltip instead of appearing active.
pub(crate) fn capsule_choice_gated(
    options: impl IntoIterator<Item = (SegmentedOption, bool)>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    render_capsule_choice_gated(options.into_iter().collect(), disabled, cx)
}

fn render_capsule_choice_gated(
    options: Vec<(SegmentedOption, bool)>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (primary, bg, fg, muted, hover_bg) = (
        theme.primary,
        theme.background,
        theme.foreground,
        theme.muted_foreground,
        theme.secondary_hover,
    );
    let border = irori_ui::surface::hairline_strong(cx);
    let active_fg = legible(primary, &[bg, theme.secondary], TEXT_CONTRAST, cx);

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
            h_flex()
                .id(opt.id)
                .debug_selector(move || debug_id.clone())
                .items_center()
                .justify_center()
                .min_w(rems(2.5))
                .px_3()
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
                        .text_color(muted)
                        .when(!item_disabled, |d| {
                            d.hover(move |s| s.bg(hover_bg).text_color(fg))
                        })
                })
                .child(opt.label)
                .when_some(opt.tooltip, |d, tip| {
                    d.tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                })
                .when(!item_disabled, |d| {
                    d.on_click(move |event, window, cx| on_click(event, window, cx))
                })
        }))
        .into_any_element()
}
