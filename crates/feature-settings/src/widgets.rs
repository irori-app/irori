//! Presentational pieces shared by the settings screens.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, rems, transparent_black,
};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

/// Full-capsule corner radius used across settings chips, segmented options, and action buttons.
pub(crate) const CAPSULE_RADIUS: Pixels = px(999.);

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
    let hover_tip = tip.clone();
    let muted = cx.theme().muted_foreground;
    h_flex()
        .id(ElementId::Name(format!("tip-{key}").into()))
        .flex_shrink_0()
        .items_center()
        .tooltip(move |window, cx| plain_tooltip(hover_tip.clone(), window, cx))
        .child(
            Button::new(ElementId::Name(format!("tip-icon-{key}").into()))
                .ghost()
                .xsmall()
                .compact()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Info)
                .text_color(muted)
                .accessibility_label(tip),
        )
        .into_any_element()
}

/// Capsule hairline shell for `Input::appearance(false)` and `Select::appearance(false)`.
pub(crate) fn capsule_input_shell(cx: &App) -> Div {
    div()
        .px_2()
        .rounded_full()
        .bg(cx.theme().background)
        .border_1()
        .border_color(irori_ui::surface::hairline_strong(cx))
}

/// Translucent semantic capsule pill tag (no stark solid fill).
pub(crate) fn semantic_pill_tag(
    label: impl Into<SharedString>,
    tone: gpui_kit::Hsla,
    cx: &App,
) -> Tag {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.secondary, theme.background],
        TEXT_CONTRAST,
        cx,
    );
    Tag::custom(tone.opacity(0.14), fg, tone.opacity(0.35))
        .xsmall()
        .rounded_full()
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(label.into())
}

/// Neutral hairline capsule qualifier tag (e.g. `Epic`, `Not set`).
pub(crate) fn neutral_pill_tag(label: impl Into<SharedString>, cx: &App) -> Tag {
    let theme = cx.theme();
    Tag::custom(
        theme.background,
        theme.muted_foreground,
        irori_ui::surface::hairline_color(cx),
    )
    .xsmall()
    .rounded_full()
    .flex_shrink_0()
    .whitespace_nowrap()
    .child(label.into())
}

/// A labelled settings row: label, qualifiers and help on the leading side,
/// the control on the trailing side (or below for stacked editors).
pub(crate) fn field_row(state: RowState, control: AnyElement, cx: &App) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let danger = theme.danger;
    let warning = theme.warning;
    let info = theme.info;
    let label = h_flex()
        .gap_2()
        .items_center()
        .flex_wrap()
        .child(label_with_tooltip(state.label, state.tooltip, muted))
        .when_some(state.tag, |this, tag| this.child(neutral_pill_tag(tag, cx)))
        .when_some(state.status, |this, status| this.child(status))
        .when(
            state.reset.is_some() && !state.changed_from_default && !state.hide_overridden_pill,
            |this| this.child(semantic_pill_tag(t("settings.field.overridden"), info, cx)),
        );
    let text = v_flex()
        .gap_0p5()
        .min_w_0()
        .flex_1()
        .child(label)
        .when(!state.help.is_empty(), |this| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .text_color(muted)
                    .debug_selector(|| "field-row-help".into())
                    .child(state.help),
            )
        })
        .when_some(state.help_link, |this, link| {
            this.child(h_flex().w_full().min_w_0().items_center().child(link))
        })
        .when_some(state.disabled_reason, |this, reason| {
            this.child(
                h_flex()
                    .gap_1()
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(IconName::Info).xsmall())
                    .child(reason),
            )
        });
    let error = state.error.map(|e| {
        h_flex()
            .gap_1()
            .text_xs()
            .text_color(danger)
            .child(Icon::new(IconName::CircleAlert).xsmall())
            .child(e)
    });
    let trailing = h_flex()
        .gap_2()
        .flex_shrink_0()
        .when_some(state.reset, |this, reset| this.child(reset));
    let row = if state.stacked {
        v_flex()
            .w_full()
            .gap_2()
            .px_4()
            .py_2()
            .child(h_flex().gap_4().items_start().child(text).child(trailing))
            .child(control)
            .children(error)
    } else {
        v_flex()
            .w_full()
            .gap_1()
            .px_4()
            .py_2()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_x_4()
                    .gap_y_2()
                    .justify_between()
                    .child(text.min_w(rems(12.)))
                    .child(trailing.child(div().flex_shrink_0().child(control))),
            )
            .children(error)
    };
    row.when(state.changed_from_default, |d| {
        d.bg(warning.opacity(0.08))
            .border_l_2()
            .border_color(warning)
    })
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
pub(crate) fn paired_field_row(pair: PairedRow, cx: &App) -> Div {
    let theme = cx.theme();
    let muted_fg = theme.muted_foreground;
    let danger = theme.danger;
    let warning = theme.warning;
    let text = v_flex()
        .gap_0p5()
        .min_w_0()
        .flex_1()
        .child(label_with_tooltip(pair.label, pair.tooltip, muted_fg))
        .when(!pair.help.is_empty(), |this| {
            this.child(div().text_xs().text_color(muted_fg).child(pair.help))
        });
    let labeled = |sublabel: SharedString, ctrl: AnyElement| {
        v_flex()
            .gap_0p5()
            .child(div().text_xs().text_color(muted_fg).child(sublabel))
            .child(ctrl)
    };
    let controls = h_flex()
        .gap_2()
        .items_end()
        .flex_shrink_0()
        .flex_wrap()
        .when_some(pair.reset, |row, reset| row.child(reset))
        .child(labeled(pair.first_sublabel, pair.first_ctrl))
        .when_some(pair.separator, |row, sep| {
            row.child(div().pb_1p5().text_sm().text_color(muted_fg).child(sep))
        })
        .child(labeled(pair.second_sublabel, pair.second_ctrl));
    let error = pair.error.map(|e| {
        h_flex()
            .gap_1()
            .text_xs()
            .text_color(danger)
            .child(Icon::new(IconName::CircleAlert).xsmall())
            .child(e)
    });
    v_flex()
        .w_full()
        .gap_1()
        .px_4()
        .py_2()
        .when(pair.changed_from_default, |d| {
            d.bg(warning.opacity(0.08))
                .border_l_2()
                .border_color(warning)
        })
        .child(
            h_flex()
                .w_full()
                .gap_x_4()
                .gap_y_2()
                .flex_wrap()
                .justify_between()
                .child(text)
                .child(controls),
        )
        .children(error)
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
    let on_confirm = std::rc::Rc::new(on_confirm);
    let width = window.rem_size() * 28.;
    window.open_dialog(cx, move |dialog, _, cx| {
        let theme = cx.theme();
        let tone = if spec.danger {
            theme.danger
        } else {
            theme.primary
        };
        let muted_fg = theme.muted_foreground;
        let on_confirm = on_confirm.clone();
        let title_el = h_flex()
            .items_center()
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .size(rems(1.9))
                    .rounded_full()
                    .bg(tone.opacity(0.14))
                    .border_1()
                    .border_color(tone.opacity(0.35))
                    .child(Icon::new(spec.icon).small().text_color(tone)),
            )
            .child(spec.title.clone());
        let cancel_id = ElementId::Name(format!("{}-cancel", spec.id_prefix).into());
        let confirm_id = ElementId::Name(format!("{}-confirm", spec.id_prefix).into());
        let confirm_btn = Button::new(confirm_id)
            .rounded(CAPSULE_RADIUS)
            .icon(spec.icon)
            .label(spec.confirm_label.clone())
            .when(spec.danger, |b| b.danger())
            .when(!spec.danger, |b| b.primary())
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let cb = on_confirm.clone();
                window.defer(cx, move |window, cx| cb(window, cx));
            });
        dialog.title(title_el).w(width).child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted_fg)
                        .child(spec.description.clone()),
                )
                .child(
                    DialogFooter::new()
                        .child(
                            Button::new(cancel_id)
                                .ghost()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(confirm_btn),
                )
                .into_any_element(),
        )
    });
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
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let hover = irori_ui::surface::hover_wash(cx);
    let muted_fg = theme.muted_foreground;
    let fg = theme.foreground;
    let chevron = if expanded {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    };
    h_flex()
        .id(id)
        .keyboard_focusable(cx)
        .w_full()
        .px_4()
        .py_2p5()
        .items_center()
        .justify_between()
        .gap_3()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(on_click)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .when_some(icon, |row, ic| {
                    row.child(Icon::new(ic).small().flex_shrink_0().text_color(muted_fg))
                })
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .font_medium()
                        .text_color(fg)
                        .truncate()
                        .child(label.into()),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .when_some(summary, |row, sum| {
                    row.child(div().text_xs().text_color(muted_fg).child(sum))
                })
                .child(Icon::new(chevron).small().text_color(muted_fg)),
        )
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
    let label = label.into();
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
        .on_click(on_click)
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
