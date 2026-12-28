//! Hero Game Page lower scrollable canvas: 2-column (or 1-column on narrow
//! displays) layout with real gameplay screenshots, expandable About + Steam
//! tags, Latest news & patch notes summary card, "More like this", clickable
//! Achievements card, 3-segment HowLongToBeat bar, unified Details &
//! Compatibility block, and full-height borderless screenshot lightbox.

mod cards;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    rems,
};
use irori_core::{ExtraInfo, GameInfo};
use irori_services::related::RelatedReason;
use irori_ui::components::{ArtImage, GameCover, art_image, art_loading, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::rich_text::prepare_steam_news_cached;
use irori_ui_bigpicture::page_loads::{Section, Status};

use super::PageLayout;
use super::header::genres;
use super::news::kind_badge as news_kind_badge;
use super::preview::{card_box, col, trunc};
use crate::layout::Metrics;
use crate::model::GameState;
use crate::text;
use crate::view::row_helpers::{bp_muted, bp_muted_xs, bp_subtext};
use crate::view::tab_rail::{bp_icon_cap, bp_neutral_pill, bp_pill, bp_section_cap};
use crate::view::{BigPictureView, Colors, HeroZone, PageView};

/// Maximum screenshots shown inline in the Hero strip (lightbox browses up to 8).
const STRIP_SHOTS: usize = 4;
const MAX_SHOTS: usize = 8;

/// Real gameplay screenshot URLs loaded from store `ExtraInfo` (never falls
/// back to hero art or wide cover banners).
pub(crate) fn overview_screenshots(game: &GameInfo, extra: Option<&ExtraInfo>) -> Vec<String> {
    let source = extra
        .filter(|e| !e.screenshots.is_empty())
        .or(game.extra.as_ref());
    source
        .map(|e| {
            e.screenshots
                .iter()
                .filter(|s| !s.trim().is_empty())
                .take(MAX_SHOTS)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Plain-text synopsis preferring freshly loaded `ExtraInfo` over static game fields.
pub(crate) fn hero_description(game: &GameInfo, extra: Option<&ExtraInfo>) -> Option<String> {
    let from_extra = extra.and_then(|e| {
        [e.short_description.as_deref(), e.description.as_deref()]
            .into_iter()
            .flatten()
            .map(text::plain_text)
            .find(|s| !s.is_empty())
    });
    from_extra
        .or_else(|| text::description(game))
        .filter(|d| !d.trim().eq_ignore_ascii_case(game.title.trim()))
}

/// Up to 6 top Steam tags for `game`, falling back to store genres.
pub(crate) fn hero_tags(
    game: &GameInfo,
    extra: Option<&ExtraInfo>,
    store_tags: &[Arc<str>],
) -> Vec<SharedString> {
    if !store_tags.is_empty() {
        return store_tags
            .iter()
            .filter(|t| !t.trim().is_empty())
            .take(6)
            .map(|t| SharedString::from(t.to_string()))
            .collect();
    }
    genres(game, extra)
        .iter()
        .filter(|g| !g.trim().is_empty())
        .take(6)
        .map(|g| SharedString::from(g.clone()))
        .collect()
}

pub(crate) fn format_news_timestamp(ts: u64) -> SharedString {
    let Ok(secs) = i64::try_from(ts) else {
        return SharedString::new_static("");
    };
    let Some(dt) = chrono::DateTime::from_timestamp(secs, 0) else {
        return SharedString::new_static("");
    };
    let local = dt.with_timezone(&chrono::Local).date_naive();
    text::relative_day(local, chrono::Local::now().date_naive())
}

use cards::hltb_card;

pub(super) fn focusable_hero_card(
    id: &'static str,
    focused: bool,
    c: Colors,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    card_box(c)
        .id(id)
        .p_4()
        .border_2()
        .border_color(if focused {
            c.primary
        } else {
            c.foreground.opacity(0.10)
        })
        .when(focused, |d| d.shadow_lg())
}

impl BigPictureView {
    fn news_card(
        &self,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Stateful<gpui_kit::Div>> {
        let page_ref = self.page.as_ref();
        let show_news = models(cx).settings.read(cx).app.news;
        show_news
            .then(|| page_ref.and_then(|p| p.extras.news.as_ref()))
            .flatten()
            .filter(|res| !res.items.is_empty())
            .and_then(|res| {
                let first = res.items.first()?;
                let older = res.items.len().saturating_sub(1);
                let (kind_label, kind_color) = news_kind_badge(first.kind, c);
                let date = format_news_timestamp(first.date);
                let excerpt = prepare_steam_news_cached(&first.contents).excerpt.clone();
                let more_label = if older > 0 {
                    t_args(
                        "bigpicture.news.older_posts",
                        &[("count", &older.to_string())],
                    )
                } else {
                    t("bigpicture.news.read_full")
                };
                Some(
                    focusable_hero_card("bp-hero-news", focused, c)
                        .gap_2p5()
                        .cursor_pointer()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(bp_icon_cap(
                                    IconName::Megaphone,
                                    t("bigpicture.news.latest_heading"),
                                    c,
                                ))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(bp_pill(kind_label, kind_color))
                                        .when(!date.is_empty(), |d| d.child(bp_muted_xs(date, c))),
                                ),
                        )
                        .child(
                            div()
                                .text_base()
                                .font_bold()
                                .text_color(c.foreground)
                                .line_clamp(2)
                                .child(first.title.clone()),
                        )
                        .when(!excerpt.trim().is_empty(), |d| {
                            d.child(
                                bp_muted(excerpt.into(), c)
                                    .line_height(rems(1.4))
                                    .line_clamp(2),
                            )
                        })
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .pt_1()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.primary)
                                .child(more_label)
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .xsmall()
                                        .text_color(c.primary),
                                ),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(page) = &mut this.page {
                                page.enter_news();
                            }
                            this.sync_page_sections(cx);
                            this.focus.focus(window, cx);
                            cx.notify();
                        })),
                )
            })
            .or_else(|| {
                show_news.then(|| {
                    let label = if page_ref
                        .is_some_and(|p| p.loads.status(Section::News) == Some(Status::Ready))
                    {
                        "bigpicture.news.empty"
                    } else {
                        "bigpicture.news.latest_heading"
                    };
                    focusable_hero_card("bp-hero-news", focused, c)
                        .cursor_pointer()
                        .child(bp_icon_cap(IconName::Megaphone, t(label), c))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(p) = &mut this.page {
                                p.enter_news();
                            }
                            this.sync_page_sections(cx);
                            this.focus.focus(window, cx);
                            cx.notify();
                        }))
                })
            })
    }
    pub(super) fn render_hero_lower(
        &self,
        game: &Arc<GameInfo>,
        _state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page_ref = self.page.as_ref();
        let active_hero =
            self.overlay.is_none() && page_ref.is_some_and(|p| p.view == PageView::Hero);
        let zone = page_ref.map_or(HeroZone::ActionBar, |p| p.zone);
        let extra = page_ref.and_then(|p| p.extras.extra.as_ref());

        let (minutes, tags) = {
            let library = models(cx).library.read(cx);
            let id = game.id();
            let store_tags = library.snapshot.store_tags(game);
            (
                library.playtime_minutes(&id),
                hero_tags(game, extra, store_tags),
            )
        };

        // 1. Real gameplay screenshots strip.
        let shots = overview_screenshots(game, extra);
        let shot_focus = active_hero && zone == HeroZone::Screenshots;
        let active_shot = page_ref.map_or(0, |p| p.screenshot_ix);
        let shots_strip = (!shots.is_empty()).then(|| {
            let shown = shots.len().min(STRIP_SHOTS);
            let card_w = if shown == 1 { 22.0 } else { 15.0 };
            let card_h = card_w * 9.0 / 16.0;
            let width_px = physical_width(rems(card_w), window);
            let extra_count = shots.len().saturating_sub(STRIP_SHOTS);
            h_flex()
                .id("bp-hero-shots")
                .w_full()
                .min_w_0()
                .gap_3()
                .children(
                    shots
                        .iter()
                        .take(STRIP_SHOTS)
                        .enumerate()
                        .filter_map(|(ix, url)| {
                            let focused = shot_focus && ix == active_shot.min(shown - 1);
                            let inner: AnyElement = match art_image(url, width_px, false, cx) {
                                ArtImage::Ready(img) => img
                                    .image_cache(&self.image_cache)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                ArtImage::Loading => art_loading(),
                                ArtImage::Missing => return None,
                            };
                            let show_more = ix + 1 == STRIP_SHOTS && extra_count > 0;
                            Some(
                                div()
                                    .id(SharedString::from(format!("bp-hero-shot-{ix}")))
                                    .flex_1()
                                    .min_w_0()
                                    .h(rems(card_h))
                                    .relative()
                                    .rounded(rems(0.8))
                                    .overflow_hidden()
                                    .cursor_pointer()
                                    .bg(c.muted)
                                    .border_2()
                                    .border_color(if focused {
                                        c.primary
                                    } else {
                                        c.foreground.opacity(0.14)
                                    })
                                    .when(focused, |d| d.shadow_lg())
                                    .child(inner)
                                    .when(show_more, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .bottom_1p5()
                                                .right_1p5()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(gpui_kit::black().opacity(0.75))
                                                .text_xs()
                                                .font_bold()
                                                .text_color(gpui_kit::white())
                                                .child(format!("+{extra_count}")),
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(page) = &mut this.page {
                                            page.zone = HeroZone::Screenshots;
                                            page.screenshot_ix = ix;
                                            page.screenshot_lightbox = Some(ix);
                                        }
                                        this.sync_page_sections(cx);
                                        this.focus.focus(window, cx);
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            )
                        }),
                )
        });

        // 2. Expandable "About this game" + up to 6 Steam tags (hidden if both absent).
        let desc = hero_description(game, extra);
        let about_expanded = page_ref.is_some_and(|p| p.about_expanded);
        let about_focused = active_hero && zone == HeroZone::About;
        let has_long_desc = desc.as_ref().is_some_and(|d| d.chars().count() > 210);
        let about_card = (desc.is_some() || !tags.is_empty()).then(|| {
            focusable_hero_card("bp-hero-about", about_focused, c)
                .gap_3()
                .cursor_pointer()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(bp_section_cap(
                            t("bigpicture.page.about"),
                            c.muted_foreground,
                        ))
                        .when(has_long_desc, |d| {
                            d.child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.primary)
                                    .child(t(if about_expanded {
                                        "bigpicture.page.show_less"
                                    } else {
                                        "bigpicture.page.show_more"
                                    }))
                                    .child(
                                        Icon::new(if about_expanded {
                                            IconName::ChevronUp
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .xsmall()
                                        .text_color(c.primary),
                                    ),
                            )
                        }),
                )
                .when_some(desc, |d, body| {
                    let text_el = div()
                        .text_base()
                        .line_height(rems(1.55))
                        .text_color(c.foreground.opacity(0.90))
                        .when(!about_expanded, |t_div| {
                            t_div.line_clamp(if m.compact { 3 } else { 4 })
                        })
                        .child(body);
                    d.child(text_el)
                })
                .when(!tags.is_empty(), |d| {
                    d.child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(tags.into_iter().map(|tag| bp_neutral_pill(tag, c))),
                    )
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(page) = &mut this.page {
                        page.zone = HeroZone::About;
                        page.about_expanded = !page.about_expanded;
                    }
                    this.sync_page_sections(cx);
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
        });

        let news_card = self.news_card(active_hero && zone == HeroZone::NewsCard, c, cx);

        // 4. "More like this" library recommendations.
        let related = page_ref.map(|p| p.extras.related.as_slice()).unwrap_or(&[]);
        let rel_focus = active_hero && zone == HeroZone::Related;
        let active_rel = page_ref.map_or(0, |p| p.related_ix);
        let related_section = (!related.is_empty())
            .then(|| {
                let cover_rem = if m.compact { 5.4 } else { 6.6 };
                let tiles: Vec<AnyElement> = related
                    .iter()
                    .enumerate()
                    .map(|(ix, rel)| {
                        let focused = rel_focus && ix == active_rel.min(related.len() - 1);
                        let target_id = rel.game.id();
                        let reason: SharedString = match &rel.reason {
                            RelatedReason::Series => t("bigpicture.page.related_series"),
                            RelatedReason::Developer(name) | RelatedReason::Publisher(name) => {
                                SharedString::from(name.clone())
                            }
                            RelatedReason::Tags(xs) | RelatedReason::Genres(xs) => {
                                SharedString::from(
                                    xs.iter().take(2).cloned().collect::<Vec<_>>().join(" · "),
                                )
                            }
                        };
                        v_flex()
                            .id(SharedString::from(format!("bp-related-{ix}")))
                            .w(rems(cover_rem))
                            .flex_shrink_0()
                            .gap_1()
                            .p_1()
                            .rounded(rems(0.75))
                            .border_2()
                            .cursor_pointer()
                            .border_color(if focused {
                                c.primary
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .when(focused, |d| d.bg(c.primary.opacity(0.16)).shadow_md())
                            .child(
                                div()
                                    .rounded(rems(0.55))
                                    .overflow_hidden()
                                    .when(!rel.game.is_installed && !focused, |d| d.opacity(0.55))
                                    .child(
                                        GameCover::new(rel.game.clone())
                                            .width(rems(cover_rem - 0.5))
                                            .radius(px(8.0)),
                                    ),
                            )
                            .child(
                                trunc(rel.game.title.clone())
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.foreground),
                            )
                            .child(bp_subtext(reason, c.muted_foreground))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_page(target_id.clone(), cx);
                                this.focus.focus(window, cx);
                            }))
                            .into_any_element()
                    })
                    .collect();

                col()
                    .gap_2()
                    .child(
                        bp_section_cap(t("bigpicture.page.more_like_this"), c.muted_foreground)
                            .px_1(),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2p5()
                            .overflow_hidden()
                            .children(tiles),
                    )
                    .into_any_element()
            })
            .or_else(|| {
                (self.catalog.0.games.len() > 1).then(|| {
                    let label = if page_ref
                        .is_some_and(|p| p.loads.status(Section::Related) == Some(Status::Ready))
                    {
                        "bigpicture.page.related_empty"
                    } else {
                        "bigpicture.page.more_like_this"
                    };
                    focusable_hero_card("bp-related-open", rel_focus, c)
                        .cursor_pointer()
                        .child(bp_section_cap(t(label), c.muted_foreground))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(p) = &mut this.page {
                                p.zone = HeroZone::Related;
                            }
                            this.sync_page_sections(cx);
                            this.focus.focus(window, cx);
                            cx.notify();
                        }))
                        .into_any_element()
                })
            });

        // Right column: Clickable Achievements summary card, HLTB bar, unified Details & Compatibility.
        let ach_card = self.render_hero_achievements_card(
            active_hero && zone == HeroZone::AchievementsCard,
            c,
            window,
            cx,
        );
        let hltb_el = page_ref
            .and_then(|p| p.extras.hltb)
            .and_then(|h| hltb_card(h, minutes, c));
        let details_focused = active_hero && zone == HeroZone::Details;
        let details_card = focusable_hero_card("bp-hero-details", details_focused, c)
            .cursor_pointer()
            .child(self.render_details_compat_section(game, c, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(p) = &mut this.page {
                    p.zone = HeroZone::Details;
                }
                this.sync_page_sections(cx);
                cx.notify();
            }));

        let left_col = col()
            .gap_4()
            .when_some(shots_strip, |d, el| d.child(el))
            .when_some(about_card, |d, el| d.child(el))
            .when_some(news_card, |d, el| d.child(el))
            .when_some(related_section, |d, el| d.child(el));

        let right_col = col()
            .gap_4()
            .when_some(ach_card, |d, el| d.child(el))
            .when_some(hltb_el, |d, el| d.child(el))
            .child(details_card);

        match PageLayout::of(m.width) {
            PageLayout::Wide => h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_6()
                .child(div().flex_1().min_w_0().child(left_col))
                .child(div().w(rems(26.5)).flex_shrink_0().child(right_col))
                .into_any_element(),
            PageLayout::Narrow => v_flex()
                .w_full()
                .min_w_0()
                .gap_4()
                .child(left_col)
                .child(right_col)
                .into_any_element(),
        }
    }
}
