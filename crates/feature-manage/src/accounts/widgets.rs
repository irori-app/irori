//! Shared non-generic UI builders for the Stores & Accounts Hub.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div,
    linear_color_stop, linear_gradient, rems, transparent_black,
};
use irori_ui::components::{CapsuleBtn, PillTone, RowClickFn, ToggleFn};
use irori_ui::i18n::t;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, hover_wash, icon_halo};
use irori_ui::theme::UiColors;

use crate::common::{cap_icon_btn, info_tip, plain_tooltip};

/// Match the source rail while keeping nested panels slightly tighter.
pub(super) const PANEL_RADIUS_REM: f32 = 0.9;
pub(super) const INSET_RADIUS_REM: f32 = 0.68;

pub(super) fn card(cx: &App) -> Div {
    crate::common::card(cx).rounded(rems(PANEL_RADIUS_REM))
}

/// Keep the main content wider, letting either column use the full line when stacked.
pub(crate) fn source_columns(main: impl IntoElement, aside: impl IntoElement) -> Div {
    let column = |weight| {
        v_flex()
            .flex_basis(rems(23.))
            .flex_grow(weight)
            .min_w_0()
            .gap_4()
    };
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_4()
        .items_start()
        .child(column(3.).child(main))
        .child(column(1.).child(aside))
}

/// Header bar inside a Stores Hub detail card.
pub(super) fn card_header(leading: AnyElement, trailing: Option<AnyElement>) -> AnyElement {
    h_flex()
        .w_full()
        .min_h(rems(1.6))
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(leading)
        .children(trailing)
        .into_any_element()
}

/// Card section title with optional `(i)` tooltip.
pub(super) fn card_title(
    title: SharedString,
    tip: Option<(SharedString, SharedString)>,
    cx: &App,
) -> AnyElement {
    let label = div()
        .text_base()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .min_w_0()
        .truncate()
        .child(title);
    match tip {
        Some((id, text)) => h_flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(label)
            .child(info_tip(id, text, cx))
            .into_any_element(),
        None => label.into_any_element(),
    }
}

/// Hairline-bordered vertical inner surface container inside a detail card.
pub(super) fn inner_box(cx: &App) -> Div {
    let c = UiColors::of(cx);
    v_flex()
        .w_full()
        .flex_1()
        .overflow_hidden()
        .rounded(rems(INSET_RADIUS_REM))
        .border_1()
        .border_color(c.hairline)
        .bg(c.bg)
}

/// Hairline-bordered single horizontal inner row inside a detail card.
pub(super) fn inner_row(cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3p5()
        .py_3()
        .rounded(rems(INSET_RADIUS_REM))
        .bg(c.bg)
        .border_1()
        .border_color(c.hairline)
}

/// Settings toggle row (`label + info_tip` on the left, `Switch` on the right).
pub(super) fn toggle_row(
    (switch_id, tip_id): (&'static str, &'static str),
    (title, tip): (SharedString, SharedString),
    checked: bool,
    (small_text, boxed): (bool, bool),
    on_toggle: ToggleFn,
    cx: &App,
) -> AnyElement {
    let label = div()
        .font_medium()
        .when(small_text, |d| d.text_xs())
        .when(!small_text, |d| d.text_sm())
        .child(title);
    let sw = div()
        .debug_selector(move || switch_id.into())
        .flex_shrink_0()
        .child(
            Switch::new(switch_id)
                .checked(checked)
                .on_click(move |checked, window, cx| on_toggle(checked, window, cx)),
        );
    let row = if boxed {
        inner_row(cx).flex_nowrap()
    } else {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_3()
    };
    row.child(
        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .child(label)
            .child(info_tip(tip_id, tip, cx)),
    )
    .child(sw)
    .into_any_element()
}

/// Shared props for a folder display + open/change/reset card.
pub(super) struct FolderCardProps {
    pub id: SharedString,
    pub debug_id: Option<SharedString>,
    pub title: SharedString,
    pub display_path: String,
    pub subtitle: SharedString,
    pub reveal_path: PathBuf,
    pub open_id: SharedString,
    pub change_id: SharedString,
    pub reset_id: Option<SharedString>,
    pub on_change: RowClickFn,
    pub on_reset: Option<RowClickFn>,
    pub medium_actions: bool,
}

/// Render a standard folder card (used for store install folder and RomM download folder).
pub(super) fn render_folder_card(props: FolderCardProps, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let btn_size = if props.medium_actions {
        Size::Medium
    } else {
        Size::Small
    };
    let reveal_path = props.reveal_path;
    let full_path: SharedString = reveal_path.display().to_string().into();
    let open_btn = cap_icon_btn(
        ElementId::Name(props.open_id),
        Size::Small,
        IconName::FolderOpen,
        t("manage.accounts.folder.open"),
        move |_, _, cx| cx.reveal_path(&reveal_path),
    );
    let change_btn = CapsuleBtn {
        size: btn_size,
        debug_id: Some(props.change_id.clone()),
        icon: Some(IconName::FolderSearch),
        label: Some(t("manage.accounts.folder.change")),
        on_click: Some(props.on_change),
        ..CapsuleBtn::new(
            ElementId::Name(props.change_id),
            irori_ui::components::CapsuleBtnVariant::Outline,
        )
    };
    let reset_btn = props
        .reset_id
        .zip(props.on_reset)
        .map(|(rid, on_reset)| CapsuleBtn {
            size: btn_size,
            debug_id: Some(rid.clone()),
            icon: Some(IconName::RotateCcw),
            label: Some(t("manage.accounts.folder.reset")),
            on_click: Some(on_reset),
            ..CapsuleBtn::new(
                ElementId::Name(rid),
                irori_ui::components::CapsuleBtnVariant::Ghost,
            )
        });

    let debug_id = props.debug_id;
    card(cx)
        .id(ElementId::Name(props.id))
        .when_some(debug_id, |el, sel| {
            el.debug_selector(move || sel.to_string())
        })
        .w_full()
        .p_4()
        .gap_3()
        .child(card_header(card_title(props.title, None, cx), None))
        .child(
            inner_row(cx)
                .child(
                    v_flex()
                        .id("folder-location")
                        .tooltip(move |window, cx| plain_tooltip(full_path.clone(), window, cx))
                        .flex_1()
                        .min_w(rems(12.))
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .min_w_0()
                                .truncate()
                                .child(props.display_path),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .min_w_0()
                                .truncate()
                                .child(props.subtitle),
                        ),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .max_w_full()
                        .child(open_btn)
                        .child(change_btn)
                        .children(reset_btn),
                ),
        )
        .into_any_element()
}

/// Shared props for ambient source hero cards (Stores and RomM).
pub(crate) struct SourceHeroSpec {
    pub id: SharedString,
    pub debug_id: SharedString,
    pub icon: Icon,
    pub title: SharedString,
    pub accent: Hsla,
    pub is_connected: bool,
    pub state_pill: AnyElement,
    pub tip_id: Option<SharedString>,
    pub blurb: SharedString,
    pub actions: Vec<AnyElement>,
    pub backdrop: Option<AnyElement>,
    pub caption: Option<AnyElement>,
    pub caps_row: Option<AnyElement>,
    pub kpi_cells: Option<Vec<(SharedString, SharedString)>>,
}

/// Render an ambient brand-tinted hero card with icon medallion, title, badge,
/// tooltip, actions, optional capability pills, and optional KPI strip.
pub(crate) fn render_source_hero(spec: SourceHeroSpec, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let theme = cx.theme();
    let (radius_lg, radius) = (theme.radius_lg, theme.radius);
    let mono = theme.mono_font_family.clone();
    let accent = spec.accent;
    let accent_icon = legible(accent, &[c.bg, c.secondary], ICON_CONTRAST, cx);
    let connected = spec.is_connected;

    let ambient = linear_gradient(
        135.,
        linear_color_stop(accent.opacity(if connected { 0.22 } else { 0.06 }), 0.0),
        linear_color_stop(c.secondary, if connected { 0.55 } else { 0.45 }),
    );

    let kpi_strip = spec.kpi_cells.map(|cells| {
        h_flex()
            .flex_1()
            .min_w(rems(16.))
            .flex_wrap()
            .gap_2()
            .children(cells.into_iter().enumerate().map(|(i, (val, lbl))| {
                let is_text = val.chars().count() > 5;
                v_flex()
                    .flex_1()
                    .min_w(rems(if is_text { 9.5 } else { 5.5 }))
                    .px_2()
                    .gap_0p5()
                    .when(i > 0, |d| d.border_l_1().border_color(c.fg.opacity(0.22)))
                    .child(
                        div()
                            .font_family(mono.clone())
                            .when_else(is_text, |d| d.text_base(), |d| d.text_xl())
                            .font_bold()
                            .min_w_0()
                            .truncate()
                            .child(val),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .min_w_0()
                            .truncate()
                            .child(lbl),
                    )
            }))
    });

    let has_art = spec.backdrop.is_some();
    let inline = spec.tip_id.is_none().then(|| {
        div()
            .flex_1()
            .min_w(rems(14.))
            .text_sm()
            .text_color(c.muted)
            .child(spec.blurb.clone())
    });
    let (metrics, summary) = if kpi_strip.is_some() {
        (spec.caption, None)
    } else {
        (None, spec.caption)
    };
    let debug_id = spec.debug_id;
    v_flex()
        .id(ElementId::Name(spec.id))
        .debug_selector(move || debug_id.to_string())
        .w_full()
        .p_4()
        .gap_3()
        .rounded(radius_lg)
        .relative()
        .overflow_hidden()
        .bg(ambient)
        .children(spec.backdrop)
        .border_1()
        .border_color(hairline_strong(cx))
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(14.))
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w_11()
                                .h_11()
                                .rounded_full()
                                .bg(if connected {
                                    accent.opacity(0.18)
                                } else {
                                    c.bg.opacity(0.6)
                                })
                                .border_1()
                                .border_color(if connected {
                                    accent.opacity(0.48)
                                } else {
                                    c.hairline
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(spec.icon.size(rems(1.35)).text_color(if connected {
                                    accent_icon
                                } else {
                                    c.muted
                                })),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xl()
                                        .font_bold()
                                        .min_w_0()
                                        .truncate()
                                        .child(spec.title),
                                )
                                .child(spec.state_pill)
                                .children(spec.tip_id.map(|id| info_tip(id, spec.blurb, cx))),
                        ),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .when(has_art, |d| d.rounded(radius).p_1().bg(c.bg.opacity(0.85)))
                        .children(spec.actions),
                ),
        )
        .when_some(inline, |d, description| {
            d.child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(description)
                    .children(summary),
            )
        })
        .children(spec.caps_row)
        .when_some(kpi_strip, |d, strip| {
            d.child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .when(has_art, |row| row.min_h(rems(4.5)))
                    .child(strip)
                    .children(metrics),
            )
        })
        .into_any_element()
}

/// Shared props for a selectable Stores Hub left-rail row.
pub(super) struct RailRowProps {
    pub id: SharedString,
    pub icon: Icon,
    pub halo_tone: Option<Hsla>,
    pub label: SharedString,
    pub selected: bool,
    pub active: bool,
    pub muted_label: bool,
    pub leading: Option<AnyElement>,
    pub dot: Option<Hsla>,
    pub count: Option<usize>,
    pub trailing: Option<AnyElement>,
    pub on_click: RowClickFn,
}

/// Circular icon medallion used in left rail rows.
pub(super) fn rail_icon_halo(icon: Icon, active_tone: Option<Hsla>, cx: &App) -> Div {
    let theme = cx.theme();
    let (bg, fg) = match active_tone {
        Some(tone) => (
            tone.opacity(0.16),
            legible(tone, &[theme.group_box, theme.secondary], ICON_CONTRAST, cx),
        ),
        None => (theme.muted.opacity(0.5), theme.muted_foreground),
    };
    div()
        .size(rems(1.65))
        .rounded_full()
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(icon.xsmall().text_color(fg))
}

/// Render a selectable capsule row in the left source rail.
pub(super) fn rail_row(props: RailRowProps, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (muted, accent) = (theme.muted_foreground, theme.primary);
    let active_fg = legible(
        accent,
        &[theme.group_box, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    let (row_bg, row_hover, row_border) = if props.selected {
        (
            accent.opacity(0.16),
            accent.opacity(0.22),
            accent.opacity(0.55),
        )
    } else {
        (transparent_black(), hover_wash(cx), transparent_black())
    };
    let label_fg = if props.selected {
        active_fg
    } else if props.muted_label {
        muted
    } else {
        theme.foreground
    };
    let selector = props.id.clone();
    let on_click = props.on_click;
    h_flex()
        .id(ElementId::Name(props.id))
        .debug_selector(move || selector.to_string())
        .keyboard_focusable(cx)
        .w_full()
        .items_center()
        .gap_2()
        .px_2p5()
        .py_2()
        .rounded_full()
        .bg(row_bg)
        .border_1()
        .border_color(row_border)
        .cursor_pointer()
        .hover(move |s| s.bg(row_hover))
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .children(props.leading)
        .child(rail_icon_halo(props.icon, props.halo_tone, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .when(props.selected, |d| d.font_semibold())
                .when(!props.selected && props.active, |d| d.font_medium())
                .text_color(label_fg)
                .truncate()
                .child(props.label),
        )
        .when_some(props.dot, |row, dot| {
            row.child(div().w_1p5().h_1p5().rounded_full().bg(dot).flex_shrink_0())
        })
        .when_some(props.count.filter(|&n| n > 0), |row, n| {
            row.child(
                div()
                    .text_xs()
                    .text_color(if props.selected { active_fg } else { muted })
                    .flex_shrink_0()
                    .child(n.to_string()),
            )
        })
        .children(props.trailing)
}

/// Tooltip-wrapped button helper preserving `id` on the tooltip host.
pub(super) fn tip_wrap(
    tip_id: SharedString,
    tip_text: SharedString,
    child: AnyElement,
) -> AnyElement {
    div()
        .id(ElementId::Name(tip_id))
        .tooltip(move |window, cx| plain_tooltip(tip_text.clone(), window, cx))
        .child(child)
        .into_any_element()
}

/// Props for [`tone_alert_box`].
pub(super) struct ToneAlertSpec {
    pub id: &'static str,
    pub icon: IconName,
    pub tone: PillTone,
    pub title: SharedString,
    pub body: SharedString,
    pub mono_lines: Vec<SharedString>,
    pub actions: Vec<AnyElement>,
}

/// Tonal confirmation/alert box with icon halo, title, body, optional mono lines, and actions.
pub(super) fn tone_alert_box(spec: ToneAlertSpec, cx: &App) -> AnyElement {
    let ToneAlertSpec {
        id,
        icon,
        tone,
        title,
        body,
        mono_lines,
        actions,
    } = spec;
    let theme = cx.theme();
    let accent = tone.accent(cx).unwrap_or(theme.warning);
    let title_fg = legible(
        accent,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    let mono = theme.mono_font_family.clone();
    v_flex()
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .gap_2()
        .p_3()
        .rounded(rems(INSET_RADIUS_REM))
        .bg(accent.opacity(0.10))
        .border_1()
        .border_color(accent.opacity(0.40))
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(icon_halo(icon, accent, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .text_color(title_fg)
                        .truncate()
                        .child(title),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(body),
        )
        .children(mono_lines.into_iter().map(|line| {
            div()
                .font_family(mono.clone())
                .text_xs()
                .min_w_0()
                .truncate()
                .child(line)
        }))
        .when(!actions.is_empty(), |col| {
            col.child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(actions),
            )
        })
        .into_any_element()
}
