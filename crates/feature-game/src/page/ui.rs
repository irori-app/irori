//! Shared visual helpers used across multiple `page/` panels: loading
//! skeletons, retryable load-error blocks, progress bars, filter pills,
//! truncated text helpers, and compact capsule buttons.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Rems, SharedString, Stateful, Styled as _,
    StyledImage as _, Window, div, relative, rems,
};
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtImage, art_image, art_loading, art_missing};
use irori_ui::surface::{hairline_color, hover_wash};
use irori_ui::theme::UiColors;

/// Plain `text_xs` label in `color`.
pub(super) fn xs(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_xs().text_color(color).child(text.into())
}

/// Plain `text_sm` label in `color`.
pub(super) fn sm(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_sm().text_color(color).child(text.into())
}

/// A small uppercase label over the page ("SCREENSHOTS", "DETAILS"), in
/// `color`: the backdrop's or a panel's muted ink.
pub(crate) fn caption(text: impl Into<SharedString>, color: Hsla) -> Div {
    let text: SharedString = text.into();
    div()
        .text_xs()
        .font_bold()
        .text_color(color)
        .child(SharedString::from(text.to_uppercase()))
}

/// A flat hairline-bordered tonal panel matching the page backdrop, reserving
/// elevation shadows for floating sheets and menus.
pub(super) fn panel(bg: Hsla, cx: &App) -> Div {
    v_flex()
        .relative()
        .overflow_hidden()
        .w_full()
        .rounded(cx.theme().radius_lg)
        .bg(bg)
        .border_1()
        .border_color(hairline_color(cx))
}

/// The heading of a section of the page ("Screenshots", "Details"), in
/// `color`: the backdrop's or a panel's text ink.
pub(crate) fn section_title(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .text_lg()
        .font_semibold()
        .text_color(color)
        .child(text.into())
}

/// Truncated `text_xs` label with `min_w_0`.
pub(super) fn trunc_xs(text: impl Into<SharedString>, color: Hsla) -> Div {
    xs(text, color).min_w_0().truncate()
}

/// Truncated `text_sm` label with `min_w_0`.
pub(super) fn trunc_sm(text: impl Into<SharedString>, color: Hsla) -> Div {
    sm(text, color).min_w_0().truncate()
}

/// Compact xsmall rounded pill `Tag`.
pub(super) fn tag_pill(tag: Tag, label: impl Into<SharedString>) -> Tag {
    tag.xsmall().rounded_full().child(label.into())
}

/// Compact xsmall ghost rounded icon button with matching aria label and tooltip.
pub(super) fn ghost_icon_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    tip: SharedString,
) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .rounded_full()
        .icon(icon)
        .accessibility_label(tip.clone())
        .tooltip(tip)
}

/// Full-width horizontal row with centered items and `justify_between` + `gap_2`.
pub(super) fn between_row() -> Div {
    h_flex().w_full().items_center().justify_between().gap_2()
}

/// Full-bleed absolutely positioned overlay layer (`top_0().left_0().size_full()`).
pub(super) fn fill_layer() -> Div {
    div().absolute().top_0().left_0().size_full()
}

/// Rounded capsule container with background and 1 px border.
pub(super) fn pill_shell(bg: Hsla, border: Hsla) -> Div {
    h_flex()
        .items_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
}

/// Vertical stack of loading skeleton bars (`None` width = full width, `Some(r)` = `rems(r)`).
pub(super) fn skeleton_lines(widths: &[Option<f32>], height: Rems) -> AnyElement {
    v_flex()
        .w_full()
        .gap_2()
        .children(widths.iter().map(|w| {
            let s = Skeleton::new().h(height);
            match w {
                Some(r) => s.w(rems(*r)),
                None => s.w_full(),
            }
        }))
        .into_any_element()
}

/// Compact error message + outline retry button shared by lazy-loaded tabs.
pub(super) fn load_failed(
    id: &'static str,
    title: Option<SharedString>,
    detail: SharedString,
    retry_label: SharedString,
    icon: Option<IconName>,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let has_title = title.is_some();
    v_flex()
        .gap_2()
        .items_start()
        .when_some(title, |col, t| col.child(div().text_sm().child(t)))
        .child(
            div()
                .when_else(has_title, |d| d.text_xs(), |d| d.text_sm())
                .text_color(muted)
                .child(detail),
        )
        .child(
            Button::new(id)
                .small()
                .outline()
                .rounded_full()
                .when_some(icon, |b, ic| b.icon(ic))
                .label(retry_label)
                .on_click(on_retry),
        )
        .into_any_element()
}

/// Horizontal rounded progress bar track + filled bar.
pub(super) fn progress_bar(fraction: f32, height: Rems, track_bg: Hsla, fill_bg: Hsla) -> Div {
    div()
        .h(height)
        .rounded_full()
        .bg(track_bg)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(fill_bg),
        )
}

/// Compact xsmall outline capsule chip button.
pub(super) fn chip_btn(
    id: impl Into<ElementId>,
    icon: Option<IconName>,
    label: SharedString,
) -> Button {
    Button::new(id)
        .xsmall()
        .outline()
        .rounded_full()
        .when_some(icon, |b, ic| b.icon(ic))
        .label(label)
}

/// Base interactive filter/toggle pill with active accent tint and inactive hover wash.
pub(super) fn filter_chip(
    id: impl Into<ElementId>,
    active: bool,
    accent: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let dark = cx.theme().mode.is_dark();
    let hover = hover_wash(cx);
    div()
        .id(id)
        .cursor_pointer()
        .rounded_full()
        .border_1()
        .when_else(
            active,
            |d| {
                d.bg(accent.opacity(if dark { 0.20 } else { 0.14 }))
                    .border_color(accent.opacity(0.55))
                    .text_color(c.fg)
            },
            |d| {
                d.bg(c.secondary.opacity(0.5))
                    .border_color(c.hairline)
                    .text_color(c.muted)
                    .hover(move |s| s.bg(hover).text_color(c.fg))
            },
        )
}

/// Render a cached cover-fit image or its loading/missing placeholder.
pub(super) fn art_cover_tile(
    url: &str,
    width: u32,
    cache: &Entity<LruImageCache>,
    cx: &mut App,
) -> AnyElement {
    match art_image(url, width, false, cx) {
        ArtImage::Ready(img) => img
            .image_cache(cache)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        ArtImage::Loading => art_loading(),
        ArtImage::Missing => art_missing(cx),
    }
}
