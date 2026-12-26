//! The age-rating card under the primary action: the rating of the user's
//! region's board as a text badge ("PEGI" over "16"), its content
//! descriptors as the store wrote them, and the other boards' ratings.
//! Board names and ratings are never translated, and no board's logo is
//! drawn: the logos are the boards' trademarks.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use irori_core::{AgeRating, GameInfo, age_rating};
use irori_ui::i18n::t;

use super::GamePage;

/// What the page knows of a game's ratings: the store page's, then the
/// boards only the library data names.
pub(super) fn ratings(game: &GameInfo, page: Option<&[AgeRating]>) -> Vec<AgeRating> {
    let mut all = page.map(<[AgeRating]>::to_vec).unwrap_or_default();
    age_rating::merge(&mut all, &game.age_ratings);
    all
}

/// Content descriptors shown for `rating` in `ui_language`. Single-language
/// regional boards (ClassInd, USK, CERO, GRAC, CSRR) omit their descriptors
/// when the interface uses another language; the badge still shows.
pub(super) fn visible_descriptors<'a>(rating: &'a AgeRating, ui_language: &str) -> &'a [String] {
    if rating.system.descriptors_match_language(ui_language) {
        &rating.descriptors
    } else {
        &[]
    }
}

impl GamePage {
    /// Compact inline age-rating badge + other regional ratings for Details.
    pub(super) fn render_age_rating_inline(
        &self,
        game: &GameInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !irori_ui::age_rating::shown(cx) {
            return None;
        }
        let all = ratings(game, self.extra.ready().map(|e| e.age_ratings.as_slice()));
        let preferred = irori_ui::age_rating::preferred_systems(cx);
        let (first, others) = irori_ui::age_rating::arrange(&all, &preferred)?;
        let ink = self.ink;
        let theme = cx.theme();
        let mut badge = h_flex().flex_shrink_0().items_center().gap_1();
        badge = badge.px_2().py_0p5().rounded(theme.radius).border_1();
        badge = badge.border_color(ink.text).text_color(ink.text);
        badge = badge.child(div().text_xs().font_semibold().child(first.system.name()));
        badge = badge.child(div().text_xs().font_extrabold().child(first.rating.clone()));
        let ui_language = irori_ui::i18n::language();
        let shown_descriptors = visible_descriptors(first, &ui_language);
        let descriptors = (!shown_descriptors.is_empty()).then(|| {
            let mut d = div().text_xs().text_color(ink.panel_muted).line_clamp(3);
            d = d.child(shown_descriptors.join(&t("game.age_rating.separator")));
            d
        });
        let also = (!others.is_empty()).then(|| {
            let list: Vec<String> = others.iter().map(|r| r.title()).collect();
            let mut d = div().min_w_0().text_xs().text_color(ink.panel_muted);
            d = d.truncate().child(list.join(" · "));
            d
        });
        let mut top = h_flex().w_full().min_w_0().items_center().gap_2();
        top = top.flex_wrap().child(badge).children(also);
        let col = v_flex().w_full().min_w_0().gap_1().child(top);
        Some(col.children(descriptors).into_any_element())
    }
}

#[cfg(test)]
#[path = "age_rating_tests.rs"]
mod tests;
