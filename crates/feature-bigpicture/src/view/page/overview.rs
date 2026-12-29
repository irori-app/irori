//! Hero Game Page `Overview` tab: full-width single-column vertical flow with
//! expandable About + Steam tags, side-by-side clickable Achievements card and
//! 3-segment HowLongToBeat bar, gameplay screenshots strip, "More like this",
//! and full-height borderless screenshot lightbox.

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
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui_bigpicture::page_loads::{Section, Status};

use super::PageLayout;
use super::header::genres;
use super::preview::{card_box, col, trunc};
use crate::layout::Metrics;
use crate::model::GameState;
use crate::text;
use crate::view::row_helpers::bp_subtext;
use crate::view::tab_rail::{bp_neutral_pill, bp_section_cap};
use crate::view::{BigPictureView, Colors, HeroZone, PageView};

/// Maximum screenshots shown inline in the Hero strip (lightbox browses up to 8).
pub(crate) const STRIP_SHOTS_WIDE: usize = 5;
const STRIP_SHOTS_NARROW: usize = 4;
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
    fn render_shots_strip(
        &self,
        shots: &[String],
        shot_focus: bool,
        c: Colors,
        m: Metrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if shots.is_empty() {
            return None;
        }
        let strip_limit = if PageLayout::of(m.width) == PageLayout::Wide {
            STRIP_SHOTS_WIDE
        } else {
            STRIP_SHOTS_NARROW
        };
        let active_shot = self.page.as_ref().map_or(0, |p| p.screenshot_ix);
        let shown = shots.len().min(strip_limit);
        let avail_w = (m.width - 2.0 * m.gutter).min(super::HERO_MAX_W);
        let gap_rem = 0.75;
        let card_w = if shown == 1 {
            28.0_f32.min(avail_w)
        } else {
            ((avail_w - gap_rem * (shown.saturating_sub(1) as f32)) / (shown as f32)).max(8.0)
        };
        let card_h = (card_w * 9.0 / 16.0).clamp(7.5, 16.5);
        let width_px = physical_width(rems(card_w), window);
        let extra_count = shots.len().saturating_sub(strip_limit);
        Some(
            h_flex()
                .id("bp-hero-shots")
                .w_full()
                .min_w_0()
                .gap_3()
                .children(
                    shots
                        .iter()
                        .take(strip_limit)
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
                            let show_more = ix + 1 == strip_limit && extra_count > 0;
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
                .into_any_element(),
        )
    }

    fn render_about_card(
        &self,
        desc: Option<String>,
        tags: Vec<SharedString>,
        about_focused: bool,
        compact: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if desc.is_none() && tags.is_empty() {
            return None;
        }
        let about_expanded = self.page.as_ref().is_some_and(|p| p.about_expanded);
        let has_long_desc = desc.as_ref().is_some_and(|d| d.chars().count() > 210);
        Some(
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
                            t_div.line_clamp(if compact { 3 } else { 4 })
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
                .into_any_element(),
        )
    }

    fn render_related_section(
        &self,
        related: &[irori_services::related::Related],
        rel_focus: bool,
        active_rel: usize,
        compact: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if related.is_empty() {
            return None;
        }
        let cover_rem = if compact { 5.4 } else { 6.6 };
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
                    RelatedReason::Tags(xs) | RelatedReason::Genres(xs) => SharedString::from(
                        xs.iter().take(2).cloned().collect::<Vec<_>>().join(" · "),
                    ),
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

        Some(
            col()
                .gap_2()
                .child(
                    bp_section_cap(t("bigpicture.page.more_like_this"), c.muted_foreground).px_1(),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2p5()
                        .overflow_hidden()
                        .children(tiles),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_hero_overview(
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

        let about_card = self.render_about_card(
            hero_description(game, extra),
            tags,
            active_hero && zone == HeroZone::About,
            m.compact,
            c,
            cx,
        );
        let ach_card = self.render_hero_achievements_card(
            active_hero && zone == HeroZone::AchievementsCard,
            c,
            window,
            cx,
        );
        let wide = PageLayout::of(m.width) == PageLayout::Wide;
        let hltb_el = page_ref
            .and_then(|p| p.extras.hltb)
            .and_then(|h| hltb_card(h, minutes, wide && ach_card.is_none(), c, cx));
        let summary_row: Option<AnyElement> = match (PageLayout::of(m.width), ach_card, hltb_el) {
            (PageLayout::Wide, Some(ach), Some(hltb)) => Some(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_stretch()
                    .gap_4()
                    .child(div().flex_1().min_w_0().child(ach))
                    .child(div().flex_1().min_w_0().child(hltb))
                    .into_any_element(),
            ),
            (_, ach, hltb) if ach.is_some() || hltb.is_some() => Some(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_4()
                    .when_some(ach, |d, el| d.child(el))
                    .when_some(hltb, |d, el| d.child(el))
                    .into_any_element(),
            ),
            _ => None,
        };
        let shots = overview_screenshots(game, extra);
        let shots_strip = self.render_shots_strip(
            &shots,
            active_hero && zone == HeroZone::Screenshots,
            c,
            m,
            window,
            cx,
        );
        let related = page_ref.map(|p| p.extras.related.as_slice()).unwrap_or(&[]);
        let related_section = self
            .render_related_section(
                related,
                active_hero && zone == HeroZone::Related,
                page_ref.map_or(0, |p| p.related_ix),
                m.compact,
                c,
                cx,
            )
            .or_else(|| {
                (self.catalog.0.games.len() > 1).then(|| {
                    let label = if page_ref
                        .is_some_and(|p| p.loads.status(Section::Related) == Some(Status::Ready))
                    {
                        "bigpicture.page.related_empty"
                    } else {
                        "bigpicture.page.more_like_this"
                    };
                    focusable_hero_card(
                        "bp-related-open",
                        active_hero && zone == HeroZone::Related,
                        c,
                    )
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

        // Full-width single-column Overview flow:
        // About + Tags -> Achievements + HowLongToBeat -> Screenshots -> More like this.
        v_flex()
            .id("bp-hero-overview")
            .w_full()
            .min_w_0()
            .gap_4()
            .when_some(about_card, |d, el| d.child(el))
            .when_some(summary_row, |d, el| d.child(el))
            .when_some(shots_strip, |d, el| d.child(el))
            .when_some(related_section, |d, el| d.child(el))
            .into_any_element()
    }
}
