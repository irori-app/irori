//! Card rendering and Lead Story selection for `Stores -> News -> Gaming news`.

use gpui_kit::assets::IconName;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
};
use irori_services::FeedArticle;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hairline_strong;

use super::my_games::format_date;
use super::{NewsSection, tonal_badge};
use crate::common::card;

/// Fixed uniform card height (in rem) for virtualized Gaming news rows.
pub(super) const ARTICLE_CARD_HEIGHT_REM: f32 = 20.5;
/// Freshness window (48 hours) for picking a library-matching Lead Story.
const LEAD_STORY_WINDOW_SECS: u64 = 48 * 3600;

/// Pick the featured Lead Story (Option 1): most recent article within 48h that
/// has a cover image and mentions a game in the user's library (title >= 4 chars),
/// falling back to the most recent article with a cover image.
pub(super) fn pick_lead_article(
    articles: &[FeedArticle],
    filtered: &[usize],
    library_titles: &[String],
    now_ts: u64,
) -> Option<usize> {
    if filtered.len() < 2 {
        return None;
    }
    if !library_titles.is_empty() {
        for &idx in filtered {
            let Some(a) = articles.get(idx) else { continue };
            if a.image_url.is_none() {
                continue;
            }
            if a.published_at > 0 && now_ts.saturating_sub(a.published_at) > LEAD_STORY_WINDOW_SECS
            {
                continue;
            }
            let hay_title = a.title.to_lowercase();
            let hay_summary = a.summary.to_lowercase();
            if library_titles
                .iter()
                .any(|t| hay_title.contains(t.as_str()) || hay_summary.contains(t.as_str()))
            {
                return Some(idx);
            }
        }
    }
    filtered
        .iter()
        .copied()
        .find(|&idx| articles.get(idx).is_some_and(|a| a.image_url.is_some()))
}

impl NewsSection {
    pub(super) fn render_lead_story_card(
        &self,
        article: &FeedArticle,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let hover_border = hairline_strong(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let date = if article.published_at > 0 {
            format_date(article.published_at, now_ts)
        } else {
            String::new()
        };
        let cover: AnyElement = match article
            .image_url
            .as_deref()
            .map(|url| art_image(url, 720, false, cx))
        {
            Some(ArtImage::Ready(img)) => img
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new().size_full().into_any_element(),
            Some(ArtImage::Missing) | None => h_flex()
                .size_full()
                .items_center()
                .justify_center()
                .bg(placeholder_bg)
                .child(
                    Icon::new(IconName::Newspaper)
                        .size(rems(2.2))
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        let clicked = article.clone();
        card(cx)
            .id(ElementId::Name(
                format!("gaming-lead-card-{}", article.id).into(),
            ))
            .debug_selector(|| "gaming-lead-story".into())
            .w_full()
            .h(rems(ARTICLE_CARD_HEIGHT_REM))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .hover(move |s| s.border_color(hover_border))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_gaming_article(clicked.clone(), window, cx);
            }))
            .child(
                h_flex()
                    .size_full()
                    .items_stretch()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(cover),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .justify_between()
                            .p_5()
                            .gap_3()
                            .child(
                                v_flex()
                                    .gap_2p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(tonal_badge(
                                                article.source_name.clone(),
                                                primary,
                                                cx,
                                            ))
                                            .when(!date.is_empty(), |r| {
                                                r.child(
                                                    div().text_xs().text_color(muted).child(date),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xl()
                                            .font_semibold()
                                            .line_clamp(3)
                                            .child(article.title.clone()),
                                    )
                                    .when(!article.summary.is_empty(), |v| {
                                        v.child(
                                            div()
                                                .text_sm()
                                                .text_color(muted)
                                                .line_clamp(4)
                                                .child(article.summary.clone()),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(primary)
                                    .child(Icon::new(IconName::ArrowRight).xsmall()),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_article_card(
        &self,
        article: &FeedArticle,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let hover_border = hairline_strong(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let date = if article.published_at > 0 {
            format_date(article.published_at, now_ts)
        } else {
            String::new()
        };
        let cover: AnyElement = match article
            .image_url
            .as_deref()
            .map(|url| art_image(url, 480, false, cx))
        {
            Some(ArtImage::Ready(img)) => img
                .w_full()
                .h(rems(10.))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new().w_full().h(rems(10.)).into_any_element(),
            Some(ArtImage::Missing) | None => h_flex()
                .w_full()
                .h(rems(10.))
                .items_center()
                .justify_center()
                .bg(placeholder_bg)
                .child(
                    Icon::new(IconName::Newspaper)
                        .size(rems(1.8))
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        let clicked = article.clone();
        card(cx)
            .id(ElementId::Name(
                format!("gaming-card-{}", article.id).into(),
            ))
            .h(rems(ARTICLE_CARD_HEIGHT_REM))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .hover(move |s| s.border_color(hover_border))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_gaming_article(clicked.clone(), window, cx);
            }))
            .child(cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .p_3p5()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().min_w_0().overflow_hidden().child(
                                tonal_badge(article.source_name.clone(), primary, cx).truncate(),
                            ))
                            .when(!date.is_empty(), |r| {
                                r.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(date),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .line_clamp(2)
                            .child(article.title.clone()),
                    )
                    .when(!article.summary.is_empty(), |v| {
                        v.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .line_clamp(3)
                                .child(article.summary.clone()),
                        )
                    }),
            )
            .into_any_element()
    }
}
