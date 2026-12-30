//! GPUI rendering for ProtonDB and Steam Deck compatibility badges on library
//! covers, focus rows, and the List view's "On Linux" column.
//!
//! The headless cache/queue model lives in
//! [`irori_ui_dialogs::library_model::compat_badges`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement as _, ParentElement as _, Styled as _, div, rems,
};
use irori_extras::wiki::ProtonDbTier;
#[cfg(test)]
use {
    irori_core::{GameId, Runner},
    irori_extras::wiki::{SteamCompat, SteamDeckCompat},
};

pub use irori_ui_dialogs::library_model::compat_badges::*;

/// Official ProtonDB tier colour (from `irori_ui::components::protondb_tier_accent`).
pub(crate) fn tier_color(tier: ProtonDbTier, cx: &App) -> Hsla {
    match tier {
        ProtonDbTier::Pending | ProtonDbTier::Unknown => cx.theme().muted_foreground,
        _ => irori_ui::components::protondb_tier_accent(tier.label(), cx),
    }
}

/// Render the bottom-left ProtonDB compatibility pill on a cover tile,
/// returning `None` when the badge carries no ProtonDB tier.
pub(crate) fn render_cover_pill(badge: CompatBadge, scrim: Hsla, cx: &App) -> Option<AnyElement> {
    badge
        .tier
        .is_some()
        .then(|| render_cover_pill_sized(badge, scrim, false, cx))
}

fn tier_pill(tier: ProtonDbTier, bg: Hsla, compact: bool, cx: &App) -> AnyElement {
    let accent = tier_color(tier, cx);
    let fg = irori_ui::components::protondb_tier_fg(tier.label(), &[bg], cx);
    h_flex()
        .gap_1()
        .when_else(compact, |el| el.px_1(), |el| el.px_1p5())
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(accent.opacity(0.45))
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .items_center()
        .child(
            irori_ui::components::protondb_icon()
                .size(rems(0.75))
                .flex_shrink_0()
                .text_color(fg),
        )
        .when(!compact, |el| el.child(tier.label()))
        .into_any_element()
}

fn deck_pill(bg: Hsla, icon_only: bool, cx: &App) -> AnyElement {
    h_flex()
        .gap_1()
        .when_else(icon_only, |el| el.px_1(), |el| el.px_1p5())
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .items_center()
        .child(
            Icon::new(IconName::CircleCheck)
                .xsmall()
                .flex_shrink_0()
                .text_color(cx.theme().success),
        )
        .when(!icon_only, |el| el.child("Steam Deck"))
        .into_any_element()
}

/// Compact ProtonDB badge pill for Focus-list rows (with atom SVG mark and
/// official tier colour).
pub(crate) fn render_focus_pill(tier: ProtonDbTier, bg: Hsla, cx: &App) -> AnyElement {
    let accent = tier_color(tier, cx);
    let fg = irori_ui::components::protondb_tier_fg(tier.label(), &[bg], cx);
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(accent.opacity(0.45))
        .text_size(rems(0.66))
        .font_semibold()
        .text_color(fg)
        .child(
            irori_ui::components::protondb_icon()
                .size(rems(0.68))
                .flex_shrink_0()
                .text_color(fg),
        )
        .child(tier.label())
        .into_any_element()
}

/// Render the bottom-left ProtonDB compatibility pill on a cover tile.
/// When `compact` is `true`, renders only the coloured ProtonDB icon so narrow
/// covers keep it on the same bottom row as playtime without clipping.
pub(crate) fn render_cover_pill_sized(
    badge: CompatBadge,
    scrim: Hsla,
    compact: bool,
    cx: &App,
) -> AnyElement {
    h_flex()
        .gap_1()
        .items_center()
        .when_some(badge.tier, |el, tier| {
            el.child(tier_pill(tier, scrim, compact, cx))
        })
        .into_any_element()
}

/// Render the "On Linux" cell in the List layout.
pub(crate) fn render_list_cell(badge: Option<CompatBadge>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let Some(badge) = badge else {
        return div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child("—")
            .into_any_element();
    };
    let (chip_bg, success) = (theme.secondary, theme.success);
    h_flex()
        .gap_1()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .when_some(badge.tier, |el, tier| {
            el.child(tier_pill(tier, chip_bg, false, cx))
        })
        .when(badge.deck_verified && badge.tier.is_none(), |el| {
            el.child(deck_pill(chip_bg, false, cx))
        })
        .when(badge.deck_verified && badge.tier.is_some(), |el| {
            el.child(Icon::new(IconName::Check).xsmall().text_color(success))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests;
