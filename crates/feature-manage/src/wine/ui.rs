//! Shared low-glare UI primitives for the Wine manager views.

use std::cell::Cell;
use std::fmt::Display;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, canvas, div, px,
    transparent_black,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::wine_installs::OpLive;

use super::WineManagerView;
use crate::format;

/// Gap between capsules in a [`capsule_grid`] (`gap_2p5`), in rem.
const CAPSULE_GAP_REM: f32 = 0.625;
/// Fallback column count before the grid's first layout measurement.
const DEFAULT_CAPSULE_COLUMNS: u16 = 2;

#[derive(Clone, Copy)]
pub(super) enum PillTone {
    Accent,
    Success,
    Info,
    Warning,
    Muted,
}

fn tone_colors(tone: PillTone, cx: &App) -> (Hsla, Hsla, Hsla) {
    let t = cx.theme();
    match tone {
        PillTone::Accent => (t.primary, t.primary.opacity(0.14), t.primary.opacity(0.36)),
        PillTone::Success => (t.success, t.success.opacity(0.13), t.success.opacity(0.32)),
        PillTone::Info => (t.info, t.info.opacity(0.13), t.info.opacity(0.32)),
        PillTone::Warning => (t.warning, t.warning.opacity(0.14), t.warning.opacity(0.34)),
        PillTone::Muted => (
            muted_color(cx),
            t.muted.opacity(0.55),
            irori_ui::surface::hairline_color(cx),
        ),
    }
}

pub(super) fn eid(prefix: &str, suffix: impl Display) -> ElementId {
    ElementId::Name(format!("{prefix}-{suffix}").into())
}

/// Secondary text colour held to WCAG AA contrast against the Wine manager's
/// card and page surfaces in both dark and light themes.
pub(super) fn muted_color(cx: &App) -> Hsla {
    let t = cx.theme();
    legible(
        t.muted_foreground,
        &[t.group_box, t.background],
        TEXT_CONTRAST,
        cx,
    )
}

pub(super) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(muted_color(cx))
        .truncate()
        .child(text.into())
}

pub(super) fn pill(label: SharedString, tone: PillTone, dot: bool, cx: &App) -> Div {
    let (fg, bg, border) = tone_colors(tone, cx);
    h_flex()
        .items_center()
        .gap_1p5()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_medium()
        .text_color(fg)
        .flex_shrink_0()
        .when(dot, |p| {
            p.child(div().w_1p5().h_1p5().rounded_full().bg(fg))
        })
        .child(label)
}

pub(super) fn icon_tile(icon: IconName, tone: Option<PillTone>, cx: &App) -> Div {
    let t = cx.theme();
    let (fg, bg, border) = tone.map_or(
        (
            muted_color(cx),
            t.background,
            irori_ui::surface::hairline_color(cx),
        ),
        |tone| tone_colors(tone, cx),
    );
    h_flex()
        .w_8()
        .h_8()
        .items_center()
        .justify_center()
        .rounded(t.radius)
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex_shrink_0()
        .child(Icon::new(icon).small().text_color(fg))
}

/// Bordered rounded capsule card used for quick settings, installed builds,
/// and downloadable version items.
pub(super) fn capsule_card(highlighted: bool, cx: &App) -> Div {
    let t = cx.theme();
    let (bg, border) = if highlighted {
        (t.primary.opacity(0.09), t.primary.opacity(0.42))
    } else {
        (t.background, irori_ui::surface::hairline_color(cx))
    };
    v_flex()
        .w_full()
        .min_w_0()
        .p_3()
        .gap_2()
        .rounded(gpui_kit::rems(0.8))
        .bg(bg)
        .border_1()
        .border_color(border)
}

pub(super) fn seg_group(cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .p_1()
        .gap_1()
        .rounded_full()
        .bg(t.background)
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
}

pub(super) fn seg_button(
    id: impl Into<ElementId>,
    active: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = cx.theme();
    let (fg, muted, border, box_bg) = (
        t.foreground,
        muted_color(cx),
        irori_ui::surface::hairline_color(cx),
        t.group_box,
    );
    let el = h_flex()
        .id(id)
        .cursor_pointer()
        .px_3()
        .py_1()
        .gap_1p5()
        .rounded_full()
        .border_1()
        .items_center()
        .justify_center()
        .text_xs()
        .font_semibold()
        .on_click(on_click);
    if active {
        el.bg(box_bg).border_color(border).text_color(fg)
    } else {
        el.border_color(transparent_black())
            .text_color(muted)
            .hover(move |s| s.text_color(fg))
    }
}

pub(super) fn choice_pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = cx.theme();
    let (fg, muted, border, primary) = (
        t.foreground,
        muted_color(cx),
        irori_ui::surface::hairline_color(cx),
        t.primary,
    );
    let el = div()
        .id(id)
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded_full()
        .border_1()
        .text_xs()
        .on_click(on_click)
        .child(label.into());
    if active {
        el.bg(primary.opacity(0.14))
            .border_color(primary.opacity(0.42))
            .text_color(primary)
            .font_semibold()
    } else {
        el.bg(t.background.opacity(0.65))
            .border_color(border)
            .text_color(muted)
            .hover(move |s| s.text_color(fg).border_color(primary.opacity(0.32)))
    }
}

pub(super) fn pane_shell(
    id: &'static str,
    scroll: &'static str,
    inner_scroll: bool,
    header: Div,
    pinned: Option<AnyElement>,
    body: AnyElement,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let border = irori_ui::surface::hairline_color(cx);
    let sheen = if t.mode.is_dark() {
        gpui_kit::white().opacity(0.06)
    } else {
        gpui_kit::white().opacity(0.45)
    };
    let scroll_content = v_flex()
        .w_full()
        .when_some(pinned, |col, top| {
            col.child(
                div()
                    .w_full()
                    .px_3p5()
                    .py_3()
                    .border_b_1()
                    .border_color(border)
                    .bg(t.background.opacity(0.35))
                    .child(top),
            )
        })
        .child(body);
    let body_region: AnyElement = if inner_scroll {
        div()
            .debug_selector(move || scroll.into())
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id(scroll)
                    .size_full()
                    .overflow_y_scrollbar()
                    .id(scroll)
                    .child(scroll_content),
            )
            .into_any_element()
    } else {
        div()
            .id(scroll)
            .debug_selector(move || scroll.into())
            .w_full()
            .child(scroll_content)
            .into_any_element()
    };
    v_flex()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .w_full()
        .when(inner_scroll, |shell| shell.h_full().min_h_0())
        .rounded(gpui_kit::rems(0.9))
        .border_1()
        .border_color(border)
        .bg(t.group_box)
        .shadow(irori_ui::surface::elevation_shadow(cx))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(1.))
                .bg(sheen),
        )
        .child(
            header
                .w_full()
                .flex_shrink_0()
                .p_4()
                .gap_3()
                .border_b_1()
                .border_color(border),
        )
        .child(body_region)
        .into_any_element()
}

pub(super) fn page_scroll_wrap(id: &'static str, content: impl IntoElement) -> AnyElement {
    div()
        .debug_selector(move || id.into())
        .w_full()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scrollbar()
                .id(id)
                .child(content),
        )
        .into_any_element()
}

/// Inline progress of a running install.
pub(super) fn render_op(live: &OpLive, cx: &App) -> impl IntoElement {
    let progress = live.progress.unwrap_or_default();
    let extracting = live.extracting();
    let detail = if extracting {
        t("manage.wine.progress.extracting").to_string()
    } else {
        [
            progress.percent.map(|p| {
                t_args(
                    "manage.wine.progress.percent",
                    &[("percent", &format!("{p:.0}"))],
                )
                .to_string()
            }),
            Some(format::rate(progress.download_speed)).filter(|s| s != "—"),
            progress.eta_secs.filter(|e| *e > 0).map(|e| {
                t_args(
                    "manage.wine.progress.time_left",
                    &[("time", &format::eta(Some(e)))],
                )
                .to_string()
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    };
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(
            Progress::new("wine-progress")
                .value(progress.percent.unwrap_or(0.0))
                .loading(extracting || progress.percent.is_none()),
        )
        .child(
            div()
                .text_xs()
                .text_color(muted_color(cx))
                .truncate()
                .child(if detail.is_empty() {
                    t("manage.wine.progress.starting").to_string()
                } else {
                    detail
                }),
        )
}

pub(super) fn control_switch_capsule(
    id: &'static str,
    checked: bool,
    title: SharedString,
    subtitle: SharedString,
    info: Option<AnyElement>,
    cx: &App,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Div {
    let t = cx.theme();
    let (fg, bg, border) = if checked {
        (
            t.foreground,
            t.primary.opacity(0.08),
            t.primary.opacity(0.38),
        )
    } else {
        (
            t.foreground,
            t.group_box,
            irori_ui::surface::hairline_color(cx),
        )
    };
    h_flex()
        .w_full()
        .min_w_0()
        .px_3p5()
        .py_3()
        .gap_3()
        .items_center()
        .rounded(t.radius_lg)
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(
            div()
                .flex_shrink_0()
                .child(Switch::new(id).checked(checked).on_change(on_change)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .min_w_0()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(fg)
                                .truncate()
                                .child(title),
                        )
                        .children(info),
                )
                .child(muted_xs(subtitle, cx)),
        )
}

pub(super) fn ellipsis_menu(
    id: ElementId,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .accessibility_label(t("manage.wine.action.more"))
        .dropdown_menu(build)
        .into_any_element()
}

pub(super) fn view_menu_item(
    label: SharedString,
    icon: IconName,
    view: WeakEntity<WineManagerView>,
    action: impl Fn(&mut WineManagerView, &mut Window, &mut Context<WineManagerView>) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(icon)
        .on_click(move |_, win, cx| {
            let _ = view.update(cx, |this, cx| action(this, win, cx));
        })
}

pub(super) fn section_heading(title: SharedString, count: usize, cx: &App) -> Div {
    h_flex()
        .w_full()
        .px_1()
        .pt_1()
        .items_center()
        .justify_between()
        .child(muted_xs(title, cx).font_semibold())
        .child(muted_xs(count.to_string(), cx))
}

/// Number of equal-width capsule columns that fit inside `available` rem,
/// clamped to `[1, max_columns]`.
pub(super) fn capsule_columns(available: f32, min_capsule: f32, max_columns: u16) -> u16 {
    let cap = max_columns.max(1);
    let fit = ((available + CAPSULE_GAP_REM) / (min_capsule + CAPSULE_GAP_REM)).floor();
    fit.clamp(1., f32::from(cap)) as u16
}

/// Responsive capsule grid that measures its own laid-out width and reflows
/// automatically across compact, 16:9, 21:9, and 32:9 viewports.
pub(super) fn capsule_grid(
    width: &Rc<Cell<Pixels>>,
    min_capsule: f32,
    max_columns: u16,
    items: Vec<AnyElement>,
    window: &Window,
) -> Div {
    let cap = max_columns.max(1);
    let measured = width.get();
    let columns = if measured > px(0.) {
        capsule_columns(measured / window.rem_size(), min_capsule, cap)
    } else {
        DEFAULT_CAPSULE_COLUMNS.min(cap)
    };
    let rows = items.len().div_ceil(usize::from(columns)).max(1);
    let row_count = u16::try_from(rows).unwrap_or(u16::MAX);
    let width = width.clone();
    div()
        .relative()
        .w_full()
        .child(
            canvas(
                move |bounds, window, _| {
                    if width.replace(bounds.size.width) != bounds.size.width {
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(
            div()
                .w_full()
                .grid()
                .grid_cols(columns)
                .grid_rows_min_content(row_count)
                .gap_2p5()
                .children(items),
        )
}

#[cfg(test)]
mod tests {
    use super::capsule_columns;

    #[test]
    fn capsule_columns_adapt_across_screen_formats() {
        assert_eq!(capsule_columns(28., 19.5, 5), 1);
        assert_eq!(capsule_columns(42., 19.5, 5), 2);
        assert_eq!(capsule_columns(64., 19.5, 5), 3);
        assert_eq!(capsule_columns(88., 19.5, 5), 4);
        assert_eq!(capsule_columns(120., 19.5, 5), 5);
        assert_eq!(capsule_columns(180., 19.5, 5), 5);
    }
}
