//! Shared low-glare UI primitives for the Wine & Proton manager.

use std::cell::Cell;
use std::fmt::Display;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectDelegate, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Rems, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, canvas, div, px, rems,
    transparent_black,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};
use irori_ui::wine_installs::OpLive;

use super::WineManagerView;
use crate::format;

/// Gap between tiles in a [`capsule_grid`] (`gap_2`), in rem.
const CAPSULE_GAP_REM: f32 = 0.5;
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
    let surfaces = [t.secondary, t.background];
    match tone {
        PillTone::Accent => (
            legible(t.primary, &surfaces, TEXT_CONTRAST, cx),
            t.primary.opacity(0.14),
            t.primary.opacity(0.35),
        ),
        PillTone::Success => (
            legible(t.success, &surfaces, TEXT_CONTRAST, cx),
            t.success.opacity(0.14),
            t.success.opacity(0.34),
        ),
        PillTone::Info => (
            legible(t.info, &surfaces, TEXT_CONTRAST, cx),
            t.info.opacity(0.14),
            t.info.opacity(0.34),
        ),
        PillTone::Warning => (
            legible(t.warning, &surfaces, TEXT_CONTRAST, cx),
            t.warning.opacity(0.15),
            t.warning.opacity(0.36),
        ),
        PillTone::Muted => (muted_color(cx), t.background, hairline_color(cx)),
    }
}

pub(super) fn eid(prefix: &str, suffix: impl Display) -> ElementId {
    ElementId::Name(format!("{prefix}-{suffix}").into())
}

/// Secondary text colour held to WCAG AA contrast against the Wine manager's
/// panel and page surfaces in both dark and light themes.
pub(super) fn muted_color(cx: &App) -> Hsla {
    let t = cx.theme();
    legible(
        t.muted_foreground,
        &[t.secondary, t.background],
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

/// Subtle recessed fill used for section strips and borderless release tiles.
pub(super) fn inset_fill(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.45 } else { 0.60 };
    theme.muted.opacity(alpha)
}

pub(super) fn pill(label: SharedString, tone: PillTone, dot: bool, cx: &App) -> Div {
    let (fg, bg, border) = tone_colors(tone, cx);
    h_flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .flex_shrink_0()
        .when(dot, |p| {
            p.child(div().w_1p5().h_1p5().rounded_full().bg(fg))
        })
        .child(label)
}

pub(super) fn pill_with_icon(
    icon: AnyElement,
    label: SharedString,
    tone: PillTone,
    cx: &App,
) -> Div {
    let (fg, bg, border) = tone_colors(tone, cx);
    h_flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .flex_shrink_0()
        .child(icon)
        .child(label)
}

/// Circular semantic icon halo matching Settings and modal headers.
pub(super) fn circle_halo(icon: IconName, tone: Option<PillTone>, diameter: Rems, cx: &App) -> Div {
    let t = cx.theme();
    let (fg, bg, border) = match tone {
        Some(PillTone::Accent) => (
            legible(t.primary, &[t.secondary, t.background], ICON_CONTRAST, cx),
            t.primary.opacity(0.15),
            t.primary.opacity(0.35),
        ),
        Some(PillTone::Warning) => (
            legible(t.warning, &[t.secondary, t.background], ICON_CONTRAST, cx),
            t.warning.opacity(0.15),
            t.warning.opacity(0.35),
        ),
        Some(PillTone::Info) => (
            legible(t.info, &[t.secondary, t.background], ICON_CONTRAST, cx),
            t.info.opacity(0.14),
            t.info.opacity(0.35),
        ),
        Some(PillTone::Success) => (
            legible(t.success, &[t.secondary, t.background], ICON_CONTRAST, cx),
            t.success.opacity(0.14),
            t.success.opacity(0.35),
        ),
        Some(PillTone::Muted) | None => (muted_color(cx), t.background, hairline_color(cx)),
    };
    let icon_size = diameter * 0.50;
    h_flex()
        .size(diameter)
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex_shrink_0()
        .child(Icon::new(icon).size(icon_size).text_color(fg))
}

/// Ghost danger capsule button for direct row actions such as prefix Trash.
pub(super) fn danger_ghost_button(id: impl Into<ElementId>, cx: &App) -> Button {
    let danger = cx.theme().danger;
    Button::new(id).small().rounded_full().custom(
        ButtonCustomVariant::new(cx)
            .color(transparent_black())
            .foreground(danger)
            .hover(danger.opacity(0.12))
            .active(danger.opacity(0.20)),
    )
}

/// Borderless tonal tile (`surface_inset`) for catalog release entries.
pub(super) fn release_tile(installed: bool, cx: &App) -> Div {
    let t = cx.theme();
    let bg = if installed {
        t.success
            .opacity(if t.mode.is_dark() { 0.06 } else { 0.07 })
    } else {
        inset_fill(cx)
    };
    let idle_border = if installed {
        t.success.opacity(0.32)
    } else {
        transparent_black()
    };
    let hover_border = if installed {
        t.success.opacity(0.52)
    } else {
        hairline_strong(cx)
    };
    v_flex()
        .w_full()
        .min_w_0()
        .px_3()
        .py_2p5()
        .gap_2()
        .rounded(t.radius)
        .bg(bg)
        .border_1()
        .border_color(idle_border)
        .hover(move |s| s.border_color(hover_border))
}

/// Flat hairline-divided row inside a pane (zero card-in-card nesting).
/// Highlighted (default) rows receive a subtle accent wash and a 3 px left bar.
pub(super) fn flat_list_row(highlighted: bool, first: bool, cx: &App) -> Div {
    let t = cx.theme();
    let hairline = hairline_color(cx);
    let hover = hover_wash(cx);
    let accent = t.primary;
    let bg = if highlighted {
        t.primary.opacity(0.07)
    } else {
        transparent_black()
    };
    v_flex()
        .relative()
        .w_full()
        .min_w_0()
        .px_3p5()
        .py_2p5()
        .gap_2()
        .bg(bg)
        .when(!first, |d| d.border_t_1().border_color(hairline))
        .hover(move |s| s.bg(hover))
        .when(highlighted, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(3.))
                    .bg(accent),
            )
        })
}

/// Recessed uppercase section bar inside the Installed pane.
pub(super) fn section_bar(
    title: SharedString,
    count: usize,
    extra: Option<AnyElement>,
    first: bool,
    cx: &App,
) -> Div {
    let hairline = hairline_color(cx);
    h_flex()
        .w_full()
        .px_3p5()
        .py_1p5()
        .gap_2()
        .items_center()
        .justify_between()
        .bg(inset_fill(cx))
        .when(!first, |d| d.border_t_1().border_color(hairline))
        .border_b_1()
        .border_color(hairline)
        .child(irori_ui::style::caption(title, cx))
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .children(extra)
                .child(muted_xs(count.to_string(), cx).font_semibold()),
        )
}

pub(super) fn seg_group(cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .p(rems(0.16))
        .gap(rems(0.14))
        .rounded_full()
        .bg(t.secondary)
        .border_1()
        .border_color(hairline_color(cx))
}

pub(super) fn seg_button(
    id: impl Into<ElementId>,
    active: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = cx.theme();
    let (fg, muted, hover) = (t.foreground, muted_color(cx), hover_wash(cx));
    let active_bg = t
        .primary
        .opacity(if t.mode.is_dark() { 0.18 } else { 0.12 });
    let active_border = t.primary.opacity(0.55);
    let el = h_flex()
        .id(id)
        .cursor_pointer()
        .keyboard_focusable(cx)
        .whitespace_nowrap()
        .px_3()
        .py_1()
        .gap_1p5()
        .rounded_full()
        .border_1()
        .items_center()
        .justify_center()
        .text_xs()
        .on_click(on_click);
    if active {
        el.bg(active_bg)
            .border_color(active_border)
            .text_color(fg)
            .font_semibold()
    } else {
        el.border_color(transparent_black())
            .text_color(muted)
            .font_medium()
            .hover(move |s| s.bg(hover).text_color(fg))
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
    let (fg, muted, border, strong) = (
        t.foreground,
        muted_color(cx),
        hairline_color(cx),
        hairline_strong(cx),
    );
    let active_bg = t
        .primary
        .opacity(if t.mode.is_dark() { 0.18 } else { 0.12 });
    let active_border = t.primary.opacity(0.55);
    let el = div()
        .id(id)
        .cursor_pointer()
        .keyboard_focusable(cx)
        .whitespace_nowrap()
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .text_xs()
        .on_click(on_click)
        .child(label.into());
    if active {
        el.bg(active_bg)
            .border_color(active_border)
            .text_color(fg)
            .font_semibold()
    } else {
        el.bg(t.background)
            .border_color(border)
            .text_color(muted)
            .font_medium()
            .hover(move |s| s.text_color(fg).border_color(strong))
    }
}

/// Capsule text/search input (`appearance(false)`) with recessed page-surface
/// fill and a hairline border that shifts to accent on focus.
pub(super) fn wine_capsule_input(
    state: &Entity<InputState>,
    search_icon: bool,
    cleanable: bool,
    mono: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = state.focus_handle(cx).is_focused(window);
    let theme = cx.theme();
    let border = if focused {
        theme.primary.opacity(0.65)
    } else {
        hairline_strong(cx)
    };
    let muted = muted_color(cx);
    let mono_font = theme.mono_font_family.clone();
    let input = Input::new(state)
        .small()
        .appearance(false)
        .cleanable(cleanable);
    h_flex()
        .w_full()
        .h(rems(2.0))
        .px_2p5()
        .gap_1p5()
        .items_center()
        .rounded_full()
        .bg(theme.background)
        .border_1()
        .border_color(border)
        .when(search_icon, |row| {
            row.child(Icon::new(IconName::Search).xsmall().text_color(muted))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .when(mono, |d| d.font_family(mono_font))
                .child(input),
        )
        .into_any_element()
}

/// Capsule select dropdown (`appearance(false)`) with a hairline border that
/// shifts to accent on focus.
pub(super) fn wine_capsule_select<D>(
    state: &Entity<SelectState<D>>,
    recessed: bool,
    window: &Window,
    cx: &App,
) -> AnyElement
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    let focused = state.focus_handle(cx).is_focused(window);
    let theme = cx.theme();
    let bg = if recessed {
        theme.background
    } else {
        theme.secondary
    };
    let border = if focused {
        theme.primary.opacity(0.65)
    } else {
        hairline_strong(cx)
    };
    h_flex()
        .w_full()
        .h(rems(2.05))
        .px_2p5()
        .items_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Select::new(state).small().appearance(false)),
        )
        .into_any_element()
}

/// Layout options for [`pane_shell`].
pub(super) struct PaneSpec {
    pub id: &'static str,
    pub scroll: &'static str,
    pub inner_scroll: bool,
    /// Use a quieter recessed surface for the local `Installed` rail in split view.
    pub recessed: bool,
}

/// Flat hairline-bordered tonal pane surface (zero shadow).
pub(super) fn pane_shell(
    spec: PaneSpec,
    header: Div,
    pinned: Option<AnyElement>,
    body: AnyElement,
    cx: &App,
) -> AnyElement {
    let PaneSpec {
        id,
        scroll,
        inner_scroll,
        recessed,
    } = spec;
    let t = cx.theme();
    let border = hairline_color(cx);
    let fill = if recessed { t.muted } else { t.secondary };
    let scroll_content = v_flex()
        .w_full()
        .when_some(pinned, |col, top| col.child(top))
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
        .w_full()
        .when(inner_scroll, |shell| shell.h_full().min_h_0())
        .rounded(t.radius_lg)
        .border_1()
        .border_color(border)
        .bg(fill)
        .overflow_hidden()
        .child(
            header
                .w_full()
                .flex_shrink_0()
                .px_3p5()
                .py_3()
                .gap_2p5()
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

pub(super) fn ellipsis_menu(
    id: ElementId,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .small()
        .rounded_full()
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

/// Number of equal-width columns that fit inside `available` rem, clamped to `[1, max_columns]`.
pub(super) fn capsule_columns(available: f32, min_capsule: f32, max_columns: u16) -> u16 {
    let cap = max_columns.max(1);
    let fit = ((available + CAPSULE_GAP_REM) / (min_capsule + CAPSULE_GAP_REM)).floor();
    fit.clamp(1., f32::from(cap)) as u16
}

/// Responsive tile grid that measures its own laid-out width and reflows
/// automatically across Steam Deck, 16:9, 21:9, and 32:9 viewports.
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
                .gap_2()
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
