//! Compact overlay elements drawn on library cover tiles (primary tag chips and
//! store/launcher marks).

use gpui_kit::component::{StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, div, px, rems,
};
use irori_core::GameId;
use irori_ui::components::{BadgeMark, StoreBadge, StoreLogo};

/// The primary tags shown on a cover: the first two Steam store tags
/// (falling back to store genres), keeping the strip compact.
pub(super) const COVER_TAGS: usize = 2;

/// A game's primary Steam tags (or fallback genres) as compact chips.
pub(super) fn tag_chips_row(names: &[&str], scrim: Hsla, fg: Hsla) -> AnyElement {
    h_flex()
        .w_full()
        .gap_1()
        .min_w_0()
        .overflow_hidden()
        .children(names.iter().take(COVER_TAGS).map(|&name| {
            div()
                .min_w_0()
                .px_1p5()
                .py_0p5()
                .rounded_md()
                .bg(scrim)
                .text_xs()
                .font_medium()
                .text_color(fg)
                .truncate()
                .child(name.to_owned())
        }))
        .into_any_element()
}

/// Positioned tag chips used when a generated placeholder cover puts the title
/// at its foot, so tags sit along the top edge instead.
pub(super) fn tag_chips_overlay(
    names: &[&str],
    at_foot: bool,
    scrim: Hsla,
    fg: Hsla,
) -> AnyElement {
    div()
        .absolute()
        .map(|el| if at_foot { el.bottom_2() } else { el.top_2() })
        .left_2()
        .right_2()
        .child(tag_chips_row(names, scrim, fg))
        .into_any_element()
}

/// Render a store or launcher mark over cover art: SVG marks draw directly at
/// 20 px (`1.25 rem`) in white on a transparent background with a subtle
/// silhouette drop shadow for legibility over light or dark art; text-only
/// marks (`Amazon`, `ZOOM`, emulators) keep a compact pill.
pub(super) fn cover_store_mark(mark: BadgeMark, scrim: Hsla) -> AnyElement {
    let logo = match &mark {
        BadgeMark::Store(runner) => StoreLogo::of_runner(runner),
        BadgeMark::Launcher(id) => StoreLogo::of_launcher(id),
        BadgeMark::Emulator { .. } => None,
    };
    let Some(logo) = logo else {
        return div()
            .rounded_md()
            .bg(scrim)
            .child(StoreBadge::mark(mark))
            .into_any_element();
    };
    let size = rems(1.25);
    let halo = |dx: f32, dy: f32, alpha: f32| {
        div().absolute().top(px(dy)).left(px(dx)).child(
            logo.icon()
                .size(size)
                .text_color(gpui_kit::black().opacity(alpha)),
        )
    };
    div()
        .relative()
        .size(size)
        .flex_shrink_0()
        .child(halo(0., 1.25, 0.65))
        .child(halo(-0.75, 0., 0.35))
        .child(halo(0.75, 0., 0.35))
        .child(halo(0., -0.75, 0.35))
        .child(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .child(logo.icon().size(size).text_color(gpui_kit::white())),
        )
        .into_any_element()
}

/// Cached `game_card_badge` elements for a cover tile (empty in Focus thumbnails).
pub(super) fn tile_ext_badges(id: &GameId, focus_view: bool, cx: &App) -> Vec<AnyElement> {
    if focus_view {
        Vec::new()
    } else {
        irori_ui::hooks::addons::game_card_badges(id, cx)
    }
}

/// Inline `game_card_badge` pill strip for list rows (`None` when empty).
pub(super) fn list_ext_badges(id: &GameId, cx: &App) -> Option<AnyElement> {
    let badges = irori_ui::hooks::addons::game_card_badges(id, cx);
    if badges.is_empty() {
        return None;
    }
    let key = id.key();
    Some(
        h_flex()
            .debug_selector(move || format!("row-ext-badges:{key}"))
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .children(badges)
            .into_any_element(),
    )
}
