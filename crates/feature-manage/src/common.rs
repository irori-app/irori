//! Small helpers shared by the management screens.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectDelegate, SelectItem, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, ClickEvent, Div, ElementId, Entity, FocusHandle, Focusable as _,
    Hsla, InteractiveElement as _, IntoElement as _, KeyDownEvent, ParentElement as _, Pixels,
    Rems, SharedString, Stateful, Styled as _, Window, canvas, div, linear_color_stop,
    linear_gradient, px, rems, transparent_black,
};
use irori_services::Backend;
use irori_ui::backend;
use irori_ui::components::{
    CAPSULE_RADIUS, CapsuleBtn, CapsuleBtnVariant, PageHeader, divided_stack,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{
    hairline_color, hairline_strong, hover_wash, icon_halo, surface, surface_box,
};
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;

/// Pill/capsule border radius for buttons and chips across management screens.
pub(crate) const PILL: Pixels = CAPSULE_RADIUS;

/// Gap between cards in a [`card_grid`] (`gap_4`), in rem.
const CARD_GAP_REM: f32 = 1.;
/// Columns a [`card_grid`] uses before its width is known.
const DEFAULT_COLUMNS: u16 = 3;

/// Run a synchronous queue/settings mutation of the backend in strict FIFO
/// order on its blocking pool (they persist state files), never on the UI
/// thread.
pub(crate) fn backend_op(cx: &App, f: impl FnOnce(&Backend) + Send + 'static) {
    let b = backend(cx);
    let worker = b.clone();
    irori_ui::state::enqueue(cx, async move {
        let _ = b.spawn_blocking(move || f(&worker)).await;
    });
}

/// Show an operation failure: what failed, and the error the backend gave.
pub(crate) fn notify_error(
    title: impl Into<SharedString>,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    if irori_ui::aurelia_auth_problem::resolve_with_title(title.clone(), error, window, cx) {
        return;
    }
    Toast::error(format!("{error:#}"))
        .title(title)
        .push(window, cx);
}

/// Show a success message whose result is not otherwise visible.
pub(crate) fn notify_success(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    Toast::success(message).push(window, cx);
}

/// Show an informational toast notification.
pub(crate) fn notify_info(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    Toast::info(message).push(window, cx);
}

/// Show a warning toast notification.
pub(crate) fn notify_warning(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    Toast::warning(message).push(window, cx);
}

fn capsule_field_shell(focused: bool, h: Rems, cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .h(h)
        .items_center()
        .rounded_full()
        .bg(c.secondary.opacity(0.45))
        .border_1()
        .border_color(if focused {
            c.primary.opacity(0.65)
        } else {
            c.hairline
        })
}

/// Clean tonal capsule input (`appearance(false)`) with a hairline border that
/// shifts to accent on focus without clipped rectangular rings.
pub(crate) fn capsule_input(
    state: &Entity<InputState>,
    prefix: Option<AnyElement>,
    small: bool,
    cleanable: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let input = Input::new(state)
        .appearance(false)
        .cleanable(cleanable)
        .when(small, |i| i.small());
    capsule_field_shell(
        state.focus_handle(cx).is_focused(window),
        if small { rems(1.9) } else { rems(2.35) },
        cx,
    )
    .w_full()
    .px_3()
    .gap_2()
    .children(prefix)
    .child(div().flex_1().min_w_0().child(input))
    .into_any_element()
}

/// Clean tonal capsule select (`appearance(false)`) with a leading icon and
/// hairline border that shifts to accent on focus without clipped rectangles.
pub(crate) fn capsule_select<D>(
    state: &Entity<SelectState<D>>,
    icon: IconName,
    width: Option<Rems>,
    window: &Window,
    cx: &App,
) -> AnyElement
where
    D: SelectDelegate + 'static,
    <D::Item as SelectItem>::Value: PartialEq + Clone,
{
    capsule_field_shell(state.focus_handle(cx).is_focused(window), rems(1.95), cx)
        .when_some(width, |el, w| el.w(w))
        .when(width.is_none(), |el| el.w_full())
        .px_2p5()
        .gap_1p5()
        .child(
            Icon::new(icon)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Select::new(state).small().appearance(false)),
        )
        .into_any_element()
}

fn pill_surface(
    id: impl Into<ElementId>,
    active: bool,
    tone: Hsla,
    idle_bg: Hsla,
    idle_border: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let active_fg = legible(tone, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let hover = hover_wash(cx);
    h_flex()
        .id(id)
        .items_center()
        .justify_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .when(active, |el| {
            el.bg(tone.opacity(0.16))
                .border_color(tone.opacity(0.55))
                .font_semibold()
                .text_color(active_fg)
        })
        .when(!active, |el| {
            el.bg(idle_bg)
                .border_color(idle_border)
                .font_medium()
                .text_color(c.muted)
                .hover(move |s| s.bg(hover).text_color(c.fg))
        })
}

/// Interactive standalone capsule pill using translucent tonal active fills
/// (`tone.opacity(0.16)` fill, `tone.opacity(0.55)` border, legible ink)
/// instead of solid inverted blocks.
pub(crate) fn tonal_pill_surface(
    id: impl Into<ElementId>,
    active: bool,
    tone: Hsla,
    cx: &App,
) -> Stateful<Div> {
    pill_surface(
        id,
        active,
        tone,
        cx.theme().secondary.opacity(0.45),
        hairline_color(cx),
        cx,
    )
}

/// Hairline-bordered capsule track for grouped segmented controls.
pub(crate) fn segmented_track(cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .flex_shrink_0()
        .items_center()
        .p(rems(0.16))
        .gap(rems(0.14))
        .rounded_full()
        .bg(c.secondary.opacity(0.55))
        .border_1()
        .border_color(c.hairline)
}

/// Interactive capsule item inside a [`segmented_track`] using translucent
/// tonal active fills (`tone.opacity(0.16)` fill, `tone.opacity(0.55)` border,
/// legible ink) and transparent idle chrome.
pub(crate) fn segmented_pill(
    id: impl Into<ElementId>,
    active: bool,
    tone: Hsla,
    cx: &App,
) -> Stateful<Div> {
    pill_surface(
        id,
        active,
        tone,
        transparent_black(),
        transparent_black(),
        cx,
    )
}

/// Navigate directly to the GitHub API token setting under Settings -> System -> Advanced.
pub(crate) fn open_github_token_settings(cx: &mut App) {
    irori_ui::navigate(irori_ui::Route::Settings("field:githubApiToken".into()), cx);
}

/// Translucent tonal status banner with a circular [`icon_halo`], optional
/// title, wrapped message, and optional trailing action.
pub(crate) fn status_banner_card(
    id: &'static str,
    icon: IconName,
    tone: Hsla,
    title: Option<SharedString>,
    message: SharedString,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let title_fg = legible(tone, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let has_title = title.is_some();
    h_flex()
        .id(id)
        .w_full()
        .flex_wrap()
        .gap_2p5()
        .px_3()
        .py_1p5()
        .rounded(cx.theme().radius_lg)
        .bg(tone.opacity(0.10))
        .border_1()
        .border_color(tone.opacity(0.32))
        .items_center()
        .child(icon_halo(icon, tone, rems(1.45), cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .when_some(title, |col, title| {
                    col.child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(title_fg)
                            .child(title),
                    )
                })
                .child(
                    div()
                        .text_xs()
                        .when(!has_title, |el| el.font_medium())
                        .text_color(if has_title { c.muted } else { title_fg })
                        .child(message),
                ),
        )
        .children(trailing)
        .into_any_element()
}

/// Surface-bordered vertical list with 1 px hairline dividers between rows.
pub(crate) fn divided_list(rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    surface_box(cx)
        .w_full()
        .overflow_hidden()
        .child(divided_stack(rows, cx))
        .into_any_element()
}

/// Responsive page header that keeps `actions` inline when `width` is at least
/// `min_inline_rem` and wraps them cleanly onto a second row on narrow windows.
pub(crate) fn responsive_page_header(
    width: Pixels,
    min_inline_rem: f32,
    header: PageHeader,
    actions: AnyElement,
    window: &Window,
) -> AnyElement {
    if width > px(0.) && width / window.rem_size() < min_inline_rem {
        v_flex()
            .w_full()
            .gap_2()
            .child(header)
            .child(actions)
            .into_any_element()
    } else {
        header.action(actions).into_any_element()
    }
}

/// Shared hairline-bordered tonal filter toolbar strip.
pub(crate) fn filter_toolbar_bar(cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius_lg)
        .bg(c.secondary.opacity(0.60))
        .border_1()
        .border_color(c.hairline)
}

/// Warning banner for GitHub release-check rate limits with a 1-click shortcut
/// to add a personal GitHub API token in Settings.
pub(crate) fn github_rate_limit_banner(
    id: &'static str,
    title: Option<SharedString>,
    message: SharedString,
    cx: &App,
) -> AnyElement {
    let btn = cap_btn_xs(
        ElementId::Name(format!("{id}-add-token").into()),
        CapsuleBtnVariant::Outline,
        Some(IconName::KeyRound),
        t("manage.github.add_token"),
        |_, _, cx| open_github_token_settings(cx),
    )
    .into_any_element();
    status_banner_card(
        id,
        IconName::Clock,
        cx.theme().warning,
        title,
        message,
        Some(btn),
        cx,
    )
}

/// Render [`github_rate_limit_banner`] only when `limited_until` is still in
/// the future.
pub(crate) fn github_rate_limit_banner_for_reset(
    id: &'static str,
    limited_until: Option<u64>,
    title: Option<SharedString>,
    cx: &App,
) -> Option<AnyElement> {
    let now = irori_core::util::unix_now();
    let reset = limited_until.filter(|&r| r > now)?;
    let minutes = irori_core::github_releases::RateLimited { reset }.minutes_left(now);
    let message = t_args(
        "manage.wine.rate_limited",
        &[("minutes", &minutes.to_string())],
    );
    Some(github_rate_limit_banner(id, title, message, cx))
}

/// Wrapped plain-language tooltip built lazily on hover.
pub(crate) fn wrapped_tooltip(
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    irori_ui::tooltip::plain(text, window, cx)
}

/// A flat hairline-bordered tonal surface for one object (a store, deal card,
/// or active download), reserving elevation shadows for floating overlays.
pub(crate) fn card(cx: &App) -> Div {
    surface(cx).relative().overflow_hidden()
}

/// Full-width horizontal flex row with centered items and space-between layout.
pub(crate) fn row_between() -> Div {
    h_flex().w_full().items_center().justify_between()
}

/// Extra-small muted text element.
pub(crate) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Small muted text element.
pub(crate) fn muted_sm(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Extra-small semibold muted section heading.
pub(crate) fn heading_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    muted_xs(text, cx).font_semibold()
}

/// Small semibold truncated title text.
pub(crate) fn title_sm(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .font_semibold()
        .truncate()
        .child(text.into())
}

/// Full-bleed directional linear gradient scrim overlay from stop `0.0` to `stop_end`.
pub(crate) fn scrim_overlay(angle: f32, from: Hsla, to: Hsla, stop_end: f32) -> Div {
    div().absolute().inset_0().bg(linear_gradient(
        angle,
        linear_color_stop(from, 0.),
        linear_color_stop(to, stop_end),
    ))
}

/// Concise [`CapsuleBtn`] builder (default `Size::Small`).
pub(crate) fn cap_btn(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    icon: Option<IconName>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        icon,
        label: Some(label),
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), variant)
    }
}

/// Concise extra-small [`CapsuleBtn`] builder.
pub(crate) fn cap_btn_xs(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    icon: Option<IconName>,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size: Size::XSmall,
        ..cap_btn(id, variant, icon, label, on_click)
    }
}

/// Medium dialog close button (`Primary` for Done, `Outline` for Cancel).
pub(crate) fn modal_close_btn(id: &'static str, label: SharedString, primary: bool) -> AnyElement {
    let variant = if primary {
        CapsuleBtnVariant::Primary
    } else {
        CapsuleBtnVariant::Outline
    };
    CapsuleBtn {
        size: Size::Medium,
        ..cap_btn(id, variant, None, label, |_, w, cx| w.close_dialog(cx))
    }
    .into_any_element()
}

/// Small tonal secondary capsule [`Button`] with strong hairline border (for dropdowns & actions).
pub(crate) fn tonal_secondary_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    label: SharedString,
    bg_alpha: f32,
    cx: &App,
) -> Button {
    let t = cx.theme();
    let variant = ButtonCustomVariant::new(cx)
        .color(t.secondary.opacity(bg_alpha))
        .foreground(t.foreground)
        .hover(t.secondary_hover)
        .active(t.secondary_active);
    Button::new(id)
        .small()
        .custom(variant)
        .border_1()
        .border_color(hairline_strong(cx))
        .rounded_full()
        .icon(icon)
        .label(label)
}

/// Concise icon-only ghost [`CapsuleBtn`] with tooltip and accessibility label.
pub(crate) fn cap_icon_btn(
    id: impl Into<ElementId>,
    size: Size,
    icon: IconName,
    tip: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size,
        icon: Some(icon),
        tooltip: Some(tip.clone()),
        a11y_label: Some(tip),
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), CapsuleBtnVariant::Ghost)
    }
}

/// Wrapped plain-language tooltip built lazily on hover.
pub(crate) fn plain_tooltip(text: SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    irori_ui::tooltip::plain(text, window, cx)
}

/// Compact info icon button that shows `text` in a wrapped hover tooltip.
pub(crate) fn info_tip(id: impl Into<SharedString>, text: SharedString, cx: &App) -> AnyElement {
    irori_ui::tooltip::info_tip(id, text, cx)
}

/// Columns of tiles at least `min_item` rem wide with `gap_rem` between them
/// that fit inside `available` rem, clamped to `[1, max_columns]`.
pub(crate) fn grid_columns(available: f32, min_item: f32, gap_rem: f32, max_columns: u16) -> u16 {
    let cap = max_columns.max(1);
    let fit = ((available + gap_rem) / (min_item + gap_rem)).floor();
    fit.clamp(1., f32::from(cap)) as u16
}

/// Columns of cards at least `min_card` rem wide that fit `available` rem,
/// clamped to `[1, max_columns]`.
fn card_columns(available: f32, min_card: f32, max_columns: u16) -> u16 {
    grid_columns(available, min_card, CARD_GAP_REM, max_columns)
}

/// Cards in equal columns that fill the width, with every row as tall as the
/// tallest card, so cards line up whatever their text. `width` keeps the
/// grid's last laid-out width; the grid renders again when it changes.
pub(crate) fn card_grid(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    cards: Vec<AnyElement>,
    window: &Window,
) -> Div {
    card_grid_capped(width, min_card, u16::MAX, cards, window)
}

/// Like [`card_grid`], but caps the column count at `max_columns` so cards stay
/// comfortable on wide monitors.
pub(crate) fn card_grid_capped(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    cards: Vec<AnyElement>,
    window: &Window,
) -> Div {
    card_grid_inner(width, min_card, max_columns, cards, true, window)
}

/// Like [`card_grid_capped`], but sizes each row to its own tallest card so a
/// tall card in one row does not leave empty space in other rows.
pub(crate) fn card_grid_natural_rows(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    cards: Vec<AnyElement>,
    window: &Window,
) -> Div {
    card_grid_inner(width, min_card, max_columns, cards, false, window)
}

/// Current column count for a card grid backed by `width`.
pub(crate) fn card_grid_columns(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    window: &Window,
) -> usize {
    let cap = max_columns.max(1);
    let measured = width.get();
    let cols = if measured > px(0.) {
        card_columns(measured / window.rem_size(), min_card, cap)
    } else {
        DEFAULT_COLUMNS.min(cap)
    };
    usize::from(cols.max(1))
}

/// Attach 2D arrow-key focus navigation across `handles` laid out in `cols`
/// columns. Leaves outer edges (such as `Left` on column 0) unhandled so
/// [`irori_ui::focus_zones`] can jump to an adjacent column.
pub(crate) fn with_grid_arrows(
    el: Div,
    handles: Vec<FocusHandle>,
    cols: usize,
    focus_first_child: bool,
) -> Div {
    el.on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.modifiers.modified() {
            return;
        }
        if irori_ui::focus_zones::handle_grid_arrow(
            &event.keystroke.key,
            &handles,
            cols,
            focus_first_child,
            window,
            cx,
        ) {
            cx.stop_propagation();
        }
    })
}

/// Layout parameters for [`responsive_grid`].
#[derive(Clone, Copy)]
pub(crate) struct GridSpec {
    pub min_item: f32,
    pub gap_rem: f32,
    pub default_columns: u16,
    pub max_columns: u16,
    pub equal_rows: bool,
}

/// Responsive self-measuring grid supporting configurable gap, fallback column
/// count, and equal vs natural row heights.
pub(crate) fn responsive_grid(
    width: &Rc<Cell<Pixels>>,
    spec: GridSpec,
    items: Vec<AnyElement>,
    window: &Window,
) -> Div {
    let cap = spec.max_columns.max(1);
    let measured = width.get();
    let columns = if measured > px(0.) {
        grid_columns(
            measured / window.rem_size(),
            spec.min_item,
            spec.gap_rem,
            cap,
        )
    } else {
        spec.default_columns.min(cap)
    };
    let rows = items.len().div_ceil(usize::from(columns)).max(1);
    let row_count = u16::try_from(rows).unwrap_or(u16::MAX);
    let width = width.clone();
    let mut grid = div()
        .w_full()
        .grid()
        .grid_cols(columns)
        .gap(rems(spec.gap_rem));
    grid = if spec.equal_rows {
        // Fractional rows share the tallest card's height.
        grid.grid_rows_min_content(row_count)
    } else {
        grid.grid_rows_max_content(row_count).items_start()
    };
    div()
        .relative()
        .w_full()
        .child(
            canvas(
                move |bounds, window, _| {
                    // Columns are picked while rendering, so render again once
                    // the width changed.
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
        .child(grid.children(items))
}

fn card_grid_inner(
    width: &Rc<Cell<Pixels>>,
    min_card: f32,
    max_columns: u16,
    cards: Vec<AnyElement>,
    equal_rows: bool,
    window: &Window,
) -> Div {
    responsive_grid(
        width,
        GridSpec {
            min_item: min_card,
            gap_rem: CARD_GAP_REM,
            default_columns: DEFAULT_COLUMNS,
            max_columns,
            equal_rows,
        },
        cards,
        window,
    )
}

#[cfg(test)]
mod tests {
    use super::card_columns;

    #[test]
    fn card_columns_fill_the_width() {
        assert_eq!(card_columns(0., 17., u16::MAX), 1);
        assert_eq!(card_columns(17., 17., u16::MAX), 1);
        assert_eq!(card_columns(35., 17., u16::MAX), 2);
        assert_eq!(card_columns(89., 17., u16::MAX), 5);
        assert_eq!(card_columns(61.9, 20., u16::MAX), 2);
        assert_eq!(card_columns(62., 20., u16::MAX), 3);
        assert_eq!(card_columns(120., 20., 3), 3);
        assert_eq!(card_columns(120., 22., 2), 2);
    }
}
