//! Cloud-copy, device, conflict, and sideload row widgets shared by Settings > Sync.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, relative, rems,
};

use super::super::pill::{CAPSULE_RADIUS, Pill, PillTone, pill_div};
use super::super::settings_widgets::{
    ClickHandler, SegmentedOption, capsule_choice, group_panel, muted,
};
use crate::style::caption;
use crate::surface::hairline_color;
use crate::tooltip::{info_tip, plain as plain_tooltip};

/// Section header row for Sync subsections (`Cloud copies`, `Devices`, `Conflicts`).
pub fn sync_section_header(
    title: SharedString,
    tip_id: &'static str,
    tip: SharedString,
    action: AnyElement,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .pt_4()
        .pb_1()
        .gap_2()
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(caption(title, cx))
                .child(info_tip(tip_id, tip, cx)),
        )
        .child(action)
}

/// Stacked storage breakdown bar and legend for cloud copies.
pub fn sync_copies_bar(slices: &[(f32, SharedString)], cx: &App) -> Div {
    let th = cx.theme();
    let colors = [th.chart_1, th.chart_2, th.chart_3];
    let bar = h_flex()
        .w_full()
        .h(rems(0.45))
        .rounded_full()
        .overflow_hidden()
        .bg(th.muted)
        .children(
            slices
                .iter()
                .zip(colors)
                .map(|((frac, _), color)| div().h_full().w(relative(*frac)).bg(color)),
        );
    let legend = h_flex()
        .flex_wrap()
        .gap_x_4()
        .gap_y_1()
        .text_xs()
        .text_color(th.muted_foreground)
        .children(slices.iter().zip(colors).map(|((_, label), color)| {
            h_flex()
                .gap_1p5()
                .child(div().size_2p5().rounded_full().bg(color))
                .child(label.clone())
        }));
    v_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_1p5()
        .child(bar)
        .child(legend)
}

/// Single cloud-copy row (label, optional setup button, size/last status, mode pills).
pub fn sync_copy_row(
    label: SharedString,
    setup_btn: Option<AnyElement>,
    size: Option<SharedString>,
    last: Option<SharedString>,
    mode_items: Vec<SegmentedOption>,
    cx: &App,
) -> Div {
    let muted_fg = cx.theme().muted_foreground;
    h_flex()
        .w_full()
        .px_4()
        .py_2p5()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(div().text_sm().font_medium().truncate().child(label))
                        .children(setup_btn),
                )
                .when_some(size, |col, s| {
                    col.child(div().text_xs().text_color(muted_fg).child(s))
                })
                .when_some(last, |col, l| {
                    col.child(div().text_xs().text_color(muted_fg).child(l))
                }),
        )
        .child(capsule_choice(mode_items, false, cx))
}

/// Single synced device row inside the Devices card.
pub fn sync_device_row(
    first: bool,
    name: SharedString,
    seen: SharedString,
    trailing: AnyElement,
    cx: &App,
) -> Div {
    let muted_fg = cx.theme().muted_foreground;
    let hairline = hairline_color(cx);
    h_flex()
        .w_full()
        .px_4()
        .py_2p5()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
        .when(!first, |r| r.border_t_1().border_color(hairline))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2p5()
                .items_center()
                .child(Icon::new(IconName::Monitor).text_color(muted_fg))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().text_sm().font_medium().truncate().child(name))
                        .child(div().text_xs().text_color(muted_fg).truncate().child(seen)),
                ),
        )
        .child(trailing)
}

/// Conflicts log card with warning icons and hairline dividers.
pub fn sync_conflicts_card(lines: Vec<SharedString>, warn_fg: Hsla, cx: &App) -> Div {
    let hairline = hairline_color(cx);
    let mut card = group_panel(cx);
    for (ix, text) in lines.into_iter().enumerate() {
        card = card.child(
            h_flex()
                .w_full()
                .px_4()
                .py_2p5()
                .gap_2()
                .items_start()
                .when(ix > 0, |r| r.border_t_1().border_color(hairline))
                .child(
                    Icon::new(IconName::CircleAlert)
                        .text_color(warn_fg)
                        .mt_0p5(),
                )
                .child(div().flex_1().min_w_0().text_sm().child(text)),
        );
    }
    card
}

/// One remote sideload row inside the Sync sideloads card.
pub fn sync_sideload_row(
    row_ix: usize,
    title: SharedString,
    platform_badge: SharedString,
    on_device: SharedString,
    hint: Option<(SharedString, SharedString)>,
    trailing: AnyElement,
    cx: &App,
) -> Div {
    let t = cx.theme();
    let hairline = hairline_color(cx);
    let mut left = v_flex().flex_1().min_w_0().gap_0p5().child(
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_medium()
                    .child(title),
            )
            .child(Pill::neutral(platform_badge))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(t.muted_foreground)
                    .child(on_device),
            ),
    );
    if let Some((path, tip)) = hint {
        left = left.child(
            div()
                .id(("sync-sideload-hint", row_ix))
                .w_full()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_family(t.mono_font_family.clone())
                .text_color(t.muted_foreground)
                .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                .child(path),
        );
    }
    h_flex()
        .w_full()
        .px_4()
        .py_2p5()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
        .when(row_ix > 0, |r| r.border_t_1().border_color(hairline))
        .child(left)
        .child(trailing)
}

/// Top header row of the Sync connection card (status + `Sync now` button).
pub fn sync_connection_top_row(
    left: AnyElement,
    sync_label: SharedString,
    incomplete: bool,
    busy: bool,
    on_sync: ClickHandler,
) -> Div {
    h_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(left)
        .child(
            Button::new("sync-now")
                .debug_selector(|| "sync-now".into())
                .when(!incomplete, |b| b.primary())
                .when(incomplete, |b| b.outline())
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RefreshCw)
                .label(sync_label)
                .loading(busy)
                .disabled(busy || incomplete)
                .on_click(on_sync),
        )
}

/// Warning banner inside the Sync connection card when a remote device runs a newer Irori.
pub fn sync_newer_version_banner(
    message: SharedString,
    warn_fg: Hsla,
    warn_bg: Hsla,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .px_4()
        .py_2p5()
        .gap_2()
        .items_start()
        .border_t_1()
        .border_color(hairline_color(cx))
        .bg(warn_bg)
        .child(
            Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(warn_fg)
                .mt_0p5(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(warn_fg)
                .child(message),
        )
}

/// Muted notice row inside the Sync connection card (e.g. skipped unreadable files).
pub fn sync_muted_notice(message: SharedString, cx: &App) -> Div {
    div()
        .px_4()
        .py_2()
        .border_t_1()
        .border_color(hairline_color(cx))
        .child(muted(message, cx))
}

/// Pending sideload trailing buttons (`Add` + icon-only `Hide`).
pub fn sync_sideload_pending_actions(
    row_ix: usize,
    add_label: SharedString,
    hide_label: SharedString,
    is_adding: bool,
    busy: bool,
    on_add: ClickHandler,
    on_hide: ClickHandler,
) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .gap_1()
        .items_center()
        .child(
            Button::new(("sync-sideload-add", row_ix))
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Plus)
                .label(add_label)
                .loading(is_adding)
                .disabled(busy)
                .on_click(on_add),
        )
        .child(
            Button::new(("sync-sideload-hide", row_ix))
                .ghost()
                .xsmall()
                .compact()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::X)
                .accessibility_label(hide_label.clone())
                .tooltip(hide_label)
                .disabled(busy)
                .on_click(on_hide),
        )
        .into_any_element()
}

/// Added sideload trailing pill (`Added`) + `Open` button.
pub fn sync_sideload_added_actions(
    row_ix: usize,
    added_label: SharedString,
    open_label: SharedString,
    on_open: ClickHandler,
    cx: &App,
) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .gap_1p5()
        .items_center()
        .child(pill_div(
            added_label,
            PillTone::Success,
            Some(IconName::Check),
            false,
            cx,
        ))
        .child(
            Button::new(("sync-sideload-open", row_ix))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::ArrowRight)
                .label(open_label)
                .on_click(on_open),
        )
        .into_any_element()
}
