//! Editorial Bento (Hero + 2 source-diverse side cards), grid cards, and
//! word-boundary library matching for `Stores -> News -> Press` (`Gaming news`).

use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, div,
    hsla, px, relative, rems,
};
use irori_core::GameId;
use irori_services_discover::FeedArticle;
use irori_ui::components::status_dot;
use irori_ui::dates::relative_time;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;
use irori_ui::{Route, navigate};
use irori_ui_dialogs::rich_text::estimate_read_minutes;

use super::NewsSection;
use super::my_games::format_date;
use super::widgets::{
    art_box, bento_split, clear_filters_card, eid, hero_ink, join_meta, news_empty_card,
    overlay_pill, pill_btn,
};
use crate::common::{card, plain_tooltip, scrim_overlay};

const ARTICLE_CARD_HEIGHT_REM: f32 = 17.5;
const LEAD_STORY_WINDOW_SECS: u64 = 48 * 3600;
const SIDE_DIVERSITY_WINDOW_SECS: u64 = 24 * 3600;

pub(super) fn source_dot_color(source_id: &str) -> Hsla {
    match source_id {
        "eurogamer" => hsla(0. / 360., 0.84, 0.60, 1.0),
        "polygon" => hsla(271. / 360., 0.88, 0.66, 1.0),
        "rps" => hsla(142. / 360., 0.70, 0.48, 1.0),
        "pcgamesn" => hsla(217. / 360., 0.90, 0.62, 1.0),
        "gamingonlinux" => hsla(45. / 360., 0.90, 0.54, 1.0),
        other => {
            let mut hash: u32 = 2_166_136_261;
            for b in other.bytes() {
                hash = (hash ^ u32::from(b)).wrapping_mul(16_777_619);
            }
            hsla(f32::from((hash % 360) as u16) / 360.0, 0.72, 0.58, 1.0)
        }
    }
}

pub(super) fn format_press_time(published_at: u64, now_ts: u64) -> String {
    if published_at == 0 {
        String::new()
    } else if now_ts.saturating_sub(published_at) < 86_400 {
        relative_time(published_at, now_ts).to_string()
    } else {
        format_date(published_at, now_ts)
    }
}

pub(crate) fn contains_whole_phrase(haystack_lower: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() || haystack_lower.len() < needle_lower.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack_lower
        .get(start..)
        .and_then(|s| s.find(needle_lower))
    {
        let (abs, end) = (start + rel, start + rel + needle_lower.len());
        let before_ok = haystack_lower
            .get(..abs)
            .and_then(|s| s.chars().next_back())
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = haystack_lower
            .get(end..)
            .and_then(|s| s.chars().next())
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        start = abs
            + haystack_lower
                .get(abs..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
        if start >= haystack_lower.len() {
            break;
        }
    }
    false
}

pub(super) fn match_library_game(
    article: &FeedArticle,
    library_games: &[(GameId, String, String)],
) -> Option<(GameId, String)> {
    let (hay_title, hay_summary) = (article.title.to_lowercase(), article.summary.to_lowercase());
    library_games
        .iter()
        .find(|(_, _, lower)| {
            contains_whole_phrase(&hay_title, lower) || contains_whole_phrase(&hay_summary, lower)
        })
        .map(|(id, title, _)| (id.clone(), title.clone()))
}

pub(crate) fn pick_bento_articles(
    articles: &[FeedArticle],
    filtered: &[usize],
    library_matches: &HashMap<String, (GameId, String)>,
    now_ts: u64,
) -> Option<(usize, Vec<usize>)> {
    if filtered.len() < 4 {
        return None;
    }
    let lead_idx = filtered
        .iter()
        .copied()
        .find(|&idx| {
            articles.get(idx).is_some_and(|a| {
                a.image_url.is_some()
                    && (a.published_at == 0
                        || now_ts.saturating_sub(a.published_at) <= LEAD_STORY_WINDOW_SECS)
                    && library_matches.contains_key(&a.id)
            })
        })
        .or_else(|| {
            filtered
                .iter()
                .copied()
                .find(|&idx| articles.get(idx).is_some_and(|a| a.image_url.is_some()))
        })
        .or_else(|| filtered.first().copied())?;

    let mut side = Vec::with_capacity(2);
    let mut used_sources = HashSet::new();
    if let Some(lead) = articles.get(lead_idx) {
        used_sources.insert(lead.source_id.as_str());
    }
    for diverse_only in [true, false] {
        for &idx in filtered {
            if side.len() >= 2 {
                break;
            }
            if idx == lead_idx || side.contains(&idx) {
                continue;
            }
            if diverse_only {
                let Some(a) = articles.get(idx) else { continue };
                let fresh = a.published_at == 0
                    || now_ts.saturating_sub(a.published_at) <= SIDE_DIVERSITY_WINDOW_SECS;
                if !(fresh && used_sources.insert(a.source_id.as_str())) {
                    continue;
                }
            }
            side.push(idx);
        }
    }
    Some((lead_idx, side))
}

pub(super) fn render_library_pill(
    id: impl Into<ElementId>,
    game_id: GameId,
    game_title: String,
    over_dark_hero: bool,
    cx: &App,
) -> AnyElement {
    let tip = t("manage.news.gaming.in_library_tooltip");
    let fg = if over_dark_hero {
        hsla(0., 0., 0.94, 1.0)
    } else {
        UiColors::of(cx).muted
    };
    overlay_pill(over_dark_hero, cx)
        .id(id)
        .keyboard_focusable(cx)
        .cursor_pointer()
        .self_start()
        .max_w_full()
        .font_medium()
        .text_color(fg)
        .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            navigate(Route::Game(game_id.clone()), cx);
        })
        .child(Icon::new(IconName::Gamepad2).xsmall().text_color(fg))
        .child(div().min_w_0().truncate().child(game_title))
        .into_any_element()
}

pub(super) fn source_badge_pill(article: &FeedArticle, over_hero: bool, cx: &App) -> Div {
    let (fg, _) = hero_ink(over_hero, 0.82, cx);
    overlay_pill(over_hero, cx)
        .font_semibold()
        .text_color(fg)
        .child(status_dot(px(7.), source_dot_color(&article.source_id)))
        .max_w_full()
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(article.source_name.clone()),
        )
}

fn article_source_meta(article: &FeedArticle, time: String, split: bool, cx: &App) -> Div {
    let dot_and_name = h_flex()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .child(status_dot(px(7.), source_dot_color(&article.source_id)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(article.source_name.clone()),
        );
    h_flex()
        .items_center()
        .text_xs()
        .text_color(UiColors::of(cx).muted)
        .when(split, |r| r.w_full().justify_between().gap_2())
        .when(!split, |r| r.gap_1p5())
        .child(dot_and_name)
        .when(!time.is_empty(), |r| {
            r.when(!split, |r| r.child("·"))
                .child(div().flex_shrink_0().child(time))
        })
}

impl NewsSection {
    pub(super) fn render_article_lib_pill(
        &self,
        id: impl Into<ElementId>,
        article_id: &str,
        over_hero: bool,
        cx: &App,
    ) -> Option<AnyElement> {
        let (gid, title) = self.gaming.library_matches.get(article_id)?.clone();
        Some(render_library_pill(id, gid, title, over_hero, cx))
    }

    fn wire_article_card(
        el: Stateful<Div>,
        article: &FeedArticle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (hover_border, clicked, mid_url) = (
            hairline_strong(cx),
            article.clone(),
            irori_ui::web_url(&article.url),
        );
        let tip = join_meta(&[t("manage.news.gaming.read").as_ref(), &article.title]);
        el.relative()
            .keyboard_focusable(cx)
            .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
            .cursor_pointer()
            .hover(move |s| s.border_color(hover_border))
            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                if let Some(url) = &mid_url {
                    cx.open_url(url);
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_gaming_article(clicked.clone(), window, cx);
            }))
    }

    pub(super) fn render_press_bento(
        &self,
        lead: &FeedArticle,
        side: &[FeedArticle],
        now_ts: u64,
        wide: bool,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hero = self.render_lead_hero_card(lead, now_ts, height, cx);
        let side_stack = v_flex()
            .when(wide, |stack| stack.min_h(rems(height)).h_full())
            .flex_1()
            .min_w_0()
            .gap_2p5()
            .children(
                side.iter()
                    .map(|a| self.render_side_story_card(a, now_ts, cx)),
            )
            .into_any_element();
        bento_split(wide, 0.645, hero, side_stack)
    }

    fn render_lead_hero_card(
        &self,
        article: &FeedArticle,
        now_ts: u64,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let time = format_press_time(article.published_at, now_ts);
        let read_src = if article.body_html.is_empty() {
            &article.summary
        } else {
            &article.body_html
        };
        let read_label = t_args(
            "manage.news.gaming.read_minutes",
            &[("minutes", &estimate_read_minutes(read_src).to_string())],
        );
        let meta = join_meta(&[&time, read_label.as_ref()]);
        let scrim = hsla(220. / 360., 0.28, 0.05, 1.0);
        let cover = art_box(
            article.image_url.as_deref(),
            1600,
            Some(&self.images),
            None,
            true,
            cx,
        )
        .absolute()
        .inset_0()
        .size_full();
        let header_row = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(source_badge_pill(article, true, cx))
            .children(
                self.gaming
                    .relevance
                    .reason(&article.id)
                    .map(|label| overlay_pill(true, cx).child(label)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(hsla(0., 0., 0.96, 0.82))
                    .child(meta),
            );
        let lib_el = self
            .render_article_lib_pill(
                eid(format!("press-hero-lib-{}", article.id)),
                &article.id,
                true,
                cx,
            )
            .unwrap_or_else(|| div().into_any_element());
        let footer_row = h_flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .pt_1()
            .child(
                pill_btn(
                    "press-hero-read",
                    IconName::ArrowRight,
                    t("manage.news.gaming.read"),
                    true,
                )
                .on_click({
                    let target = article.clone();
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_gaming_article(target.clone(), window, cx);
                    })
                }),
            )
            .child(lib_el);

        let shell = div()
            .id(eid(format!("gaming-lead-card-{}", article.id)))
            .debug_selector(|| "gaming-lead-story".into())
            .relative()
            .w_full()
            .h_full()
            .min_h(rems(height))
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden();

        Self::wire_article_card(shell, article, cx)
            .child(cover)
            .child(scrim_overlay(
                180.,
                scrim.opacity(0.04),
                scrim.opacity(0.95),
                1.0,
            ))
            .child(
                v_flex()
                    .relative()
                    .size_full()
                    .justify_end()
                    .p_5()
                    .gap_2p5()
                    .child(header_row)
                    .child(
                        div()
                            .max_w(rems(42.))
                            .text_size(rems(1.85))
                            .font_bold()
                            .line_height(relative(1.24))
                            .text_color(hsla(0., 0., 1., 1.0))
                            .line_clamp(3)
                            .child(article.title.clone()),
                    )
                    .when(
                        article.image_url.is_none() && !article.summary.is_empty(),
                        |v| {
                            v.child(
                                div()
                                    .max_w(rems(42.))
                                    .text_sm()
                                    .text_color(hsla(0., 0., 0.94, 0.90))
                                    .line_clamp(2)
                                    .child(article.summary.clone()),
                            )
                        },
                    )
                    .child(footer_row),
            )
            .child(self.story_menu(article, cx))
            .into_any_element()
    }

    fn render_side_story_card(
        &self,
        article: &FeedArticle,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let time = format_press_time(article.published_at, now_ts);
        let has_art = article.image_url.is_some();
        let scrim = hsla(220. / 360., 0.28, 0.055, 1.);
        let (fg, sub) = hero_ink(has_art, 0.94, cx);
        let shell = div()
            .id(eid(format!("gaming-side-card-{}", article.id)))
            .relative()
            .flex_1()
            .min_h(rems(9.45))
            .w_full()
            .overflow_hidden()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(UiColors::of(cx).hairline)
            .bg(UiColors::of(cx).secondary.opacity(0.46));
        Self::wire_article_card(shell, article, cx)
            .when(has_art, |el| {
                el.child(
                    art_box(
                        article.image_url.as_deref(),
                        960,
                        Some(&self.images),
                        None,
                        true,
                        cx,
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
                .child(scrim_overlay(
                    180.,
                    scrim.opacity(0.03),
                    scrim.opacity(0.97),
                    1.,
                ))
            })
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .min_h(rems(9.45))
                    .h_full()
                    .justify_end()
                    .gap_1p5()
                    .p_4()
                    .child(
                        article_source_meta(article, time, false, cx)
                            .text_color(sub)
                            .text_sm(),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .line_height(relative(1.22))
                            .text_color(fg)
                            .line_clamp(2)
                            .child(article.title.clone()),
                    )
                    .when(!has_art && !article.summary.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .line_clamp(2)
                                .text_color(sub)
                                .child(article.summary.clone()),
                        )
                    }),
            )
            .child(self.story_menu(article, cx))
            .into_any_element()
    }

    pub(super) fn render_article_card(
        &self,
        article: &FeedArticle,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let time = format_press_time(article.published_at, now_ts);
        let lib_pill = self.render_article_lib_pill(
            eid(format!("press-card-lib-{}", article.id)),
            &article.id,
            false,
            cx,
        );
        let cover = article.image_url.as_ref().map(|_| {
            art_box(
                article.image_url.as_deref(),
                640,
                Some(&self.images),
                Some((IconName::Newspaper, rems(1.6))),
                true,
                cx,
            )
            .w_full()
            .h(rems(7.8))
        });
        let shell = card(cx)
            .id(eid(format!("gaming-card-{}", article.id)))
            .h(rems(ARTICLE_CARD_HEIGHT_REM))
            .p_0()
            .gap_0()
            .overflow_hidden();
        let excerpt = (cover.is_none() && !article.summary.trim().is_empty()).then(|| {
            div()
                .text_sm()
                .line_height(relative(1.5))
                .text_color(UiColors::of(cx).muted)
                .line_clamp(4)
                .child(article.summary.clone())
        });
        let top = v_flex()
            .gap_1p5()
            .child(article_source_meta(article, time, true, cx).when(cover.is_none(), |r| r.pr_8()))
            .child(
                div()
                    .text_base()
                    .font_bold()
                    .line_clamp(3)
                    .line_height(relative(1.25))
                    .child(article.title.clone()),
            )
            .children(excerpt);
        Self::wire_article_card(shell, article, cx)
            .children(cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .justify_between()
                    .p_3()
                    .gap_2()
                    .child(top)
                    .children(lib_pill),
            )
            .child(self.story_menu(article, cx))
            .into_any_element()
    }

    pub(super) fn render_gaming_empty(
        &self,
        filtered_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !filtered_only {
            let btn = pill_btn(
                "gaming-empty-sources",
                IconName::Radio,
                t("manage.news.gaming.sources"),
                false,
            )
            .tooltip(t("manage.news.gaming.sources_tip"))
            .on_click(cx.listener(|this, _, window, cx| this.open_sources_dialog(window, cx)));
            return news_empty_card(
                IconName::Radio,
                UiColors::of(cx).primary,
                t("manage.news.gaming.empty"),
                Some(t("manage.news.gaming.empty_hint")),
                btn,
                cx,
            );
        }
        clear_filters_card(
            "gaming-clear-filters",
            t("manage.news.gaming.no_match"),
            cx.listener(|this, _, window, cx| {
                this.gaming.library_only = false;
                this.gaming.selected_source = None;
                this.gaming.query.clear();
                this.gaming.reset_pagination();
                this.gaming_search
                    .update(cx, |input, cx| input.set_value("", window, cx));
                cx.notify();
            }),
            cx,
        )
    }
}
