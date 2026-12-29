//! Night's lead banner shares the normal card's focus, menus and commands.
//! Keep information and controls solid while only the background art arrives.

use std::time::Duration;

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Img, IntoElement, ObjectFit,
    ParentElement as _, Styled as _, StyledImage as _, div, img, rems,
};
use irori_core::GameInfo;
use irori_ui::theme::UiColors;

/// Promote the selected recent game in place. Only the two visible slots
/// swap. Never move an unrelated game into the Continue playing section.
pub(in crate::view) fn night_slot(position: usize, lead: usize) -> usize {
    match position {
        0 => lead,
        ix if ix == lead => 0,
        ix => ix,
    }
}

/// Redistribute existing slots, without hiding any game or changing row height.
/// Keep room for the two circular actions on each secondary card.
pub(in crate::view) fn balance_night_cards(widths: &mut [f32]) {
    let Some((lead, rest)) = widths.split_first_mut() else {
        return;
    };
    if rest.is_empty() {
        return;
    }
    let total = *lead + rest.iter().sum::<f32>();
    let count = rest.len() as f32;
    // At the three-card breakpoint the original shoulders are 10.985 rem.
    // Clamp after taking the existing weight into account, in both directions.
    *lead = (*lead).max(total * 0.51).min(total - count * 11.0);
    rest.fill((total - *lead) / count);
}

pub(super) fn banner(image: Img, key: &str, active: bool, cx: &App) -> AnyElement {
    let artwork = div()
        .absolute()
        .inset_0()
        .size_full()
        .child(image.size_full().object_fit(ObjectFit::Cover));
    if !active || irori_ui::style::reduce_motion(cx) {
        return artwork.into_any_element();
    }
    artwork
        .with_animation(
            ElementId::Name(format!("night-art:{key}").into()),
            Animation::new(Duration::from_millis(160)).with_easing(irori_ui::motion::enter_curve()),
            |el, t| el.opacity(0.56 + 0.44 * t),
        )
        .into_any_element()
}

pub(super) fn stand_in(game: &GameInfo, width: f32, cx: &App) -> AnyElement {
    let thumb = game
        .cover_art()
        .and_then(|url| irori_ui::art::cached_thumbnail(url, cx));
    div()
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(rems((width * 0.42).min(12.0)))
        .when(thumb.is_none(), |d| {
            d.child(irori_ui::surface::imprint(
                &game.title,
                (width * 0.14).min(4.2),
                gpui_kit::white().opacity(0.18),
            ))
        })
        .children(thumb.map(|path| img(path).size_full().object_fit(ObjectFit::Contain)))
        .into_any_element()
}

pub(super) fn lead_content(
    game: &GameInfo,
    width: f32,
    c: UiColors,
    meta: Option<AnyElement>,
    primary: Option<AnyElement>,
    more: AnyElement,
) -> AnyElement {
    v_flex()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .p(rems(0.8))
        .gap(rems(0.55))
        .items_start()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .flex_shrink_0()
                        .w(rems(0.18))
                        .h(rems(1.3))
                        .bg(c.primary),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .line_height(rems(1.9))
                        .font_extrabold()
                        .text_color(gpui_kit::white())
                        .text_size(rems(if width >= 21.0 { 1.6 } else { 1.1 }))
                        .child(game.title.clone()),
                ),
        )
        .children(meta)
        .child(
            h_flex()
                .h(rems(2.35))
                .items_center()
                .gap_2()
                .children(primary)
                .child(more),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
