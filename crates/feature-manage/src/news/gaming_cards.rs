//! Editorial Bento (Hero + 3 source-diverse side cards), grid cards, and
//! word-boundary library matching for `Stores -> News -> Press` (`Gaming news`).

use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, hsla, linear_color_stop, linear_gradient, px, relative, rems,
};
use irori_core::GameId;
use irori_services::FeedArticle;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::dates::relative_time;
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::estimate_read_minutes;
use irori_ui::style::{KeyboardFocusable as _, panel};
use irori_ui::surface::{hairline_color, hairline_strong, icon_halo};
use irori_ui::{Route, navigate};

use super::NewsSection;
use super::my_games::format_date;
use crate::common::{card, plain_tooltip};

/// Fixed uniform card height (in rem) for virtualized Press grid rows.
pub(super) const ARTICLE_CARD_HEIGHT_REM: f32 = 17.5;
/// Freshness window (48 hours) for picking a library-matching Lead Story.
const LEAD_STORY_WINDOW_SECS: u64 = 48 * 3600;
/// Freshness window (24 hours) for preferring distinct outlets in the 3 side slots.
const SIDE_DIVERSITY_WINDOW_SECS: u64 = 24 * 3600;

/// Semantic brand dot color for built-in Press presets and deterministic hue
/// for user-added custom RSS/Atom sources.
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
                hash ^= u32::from(b);
                hash = hash.wrapping_mul(16_777_619);
            }
            let hue = f32::from((hash % 360) as u16) / 360.0;
            hsla(hue, 0.72, 0.58, 1.0)
        }
    }
}

/// Format a single concise timestamp (`1h ago` for <24h, `Yesterday`, or `Oct 15`).
pub(super) fn format_press_time(published_at: u64, now_ts: u64) -> String {
    if published_at == 0 {
        return String::new();
    }
    if now_ts.saturating_sub(published_at) < 86_400 {
        relative_time(published_at, now_ts).to_string()
    } else {
        format_date(published_at, now_ts)
    }
}

/// True when `needle_lower` appears inside `haystack_lower` surrounded by
/// non-alphanumeric word boundaries, preventing false positives such as
/// `"control"` matching `"controller"` or `"rust"` matching `"trusted"`.
pub(crate) fn contains_whole_phrase(haystack_lower: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() || haystack_lower.len() < needle_lower.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack_lower[start..].find(needle_lower) {
        let abs = start + rel;
        let end = abs + needle_lower.len();
        let before_ok = haystack_lower[..abs]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = haystack_lower[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        let step = haystack_lower[abs..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        start = abs + step;
        if start >= haystack_lower.len() {
            break;
        }
    }
    false
}

/// Match an article's title/summary against the user's library (longest titles
/// checked first, word-boundary safe).
pub(super) fn match_library_game(
    article: &FeedArticle,
    library_games: &[(GameId, String, String)],
) -> Option<(GameId, String)> {
    let hay_title = article.title.to_lowercase();
    let hay_summary = article.summary.to_lowercase();
    library_games
        .iter()
        .find(|(_, _, lower)| {
            contains_whole_phrase(&hay_title, lower) || contains_whole_phrase(&hay_summary, lower)
        })
        .map(|(id, title, _)| (id.clone(), title.clone()))
}

/// Pick `(lead_idx, side_indices)` for the Press Top Bento (1 Hero + 3 side
/// cards). Side cards prefer distinct outlets within 24h so a single source
/// burst does not monopolize all 3 highlight slots.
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

    let mut side: Vec<usize> = Vec::with_capacity(3);
    let mut used_sources: HashSet<&str> = HashSet::new();
    if let Some(lead) = articles.get(lead_idx) {
        used_sources.insert(lead.source_id.as_str());
    }

    // Pass 1: fresh articles (<24h) from distinct outlets.
    for &idx in filtered {
        if side.len() >= 3 {
            break;
        }
        if idx == lead_idx {
            continue;
        }
        let Some(a) = articles.get(idx) else { continue };
        let fresh = a.published_at == 0
            || now_ts.saturating_sub(a.published_at) <= SIDE_DIVERSITY_WINDOW_SECS;
        if fresh && used_sources.insert(a.source_id.as_str()) {
            side.push(idx);
        }
    }

    // Pass 2: fill any remaining side slots chronologically.
    for &idx in filtered {
        if side.len() >= 3 {
            break;
        }
        if idx == lead_idx || side.contains(&idx) {
            continue;
        }
        side.push(idx);
    }

    Some((lead_idx, side))
}

/// Passive clickable pill showing `🎮 <Game>` when an article mentions a library game.
pub(super) fn render_library_pill(
    id: impl Into<ElementId>,
    game_id: GameId,
    game_title: String,
    over_dark_hero: bool,
    cx: &gpui_kit::App,
) -> AnyElement {
    let theme = cx.theme();
    let tip = t("manage.news.gaming.in_library_tooltip");
    let (bg, border, fg) = if over_dark_hero {
        (
            hsla(220. / 360., 0.28, 0.08, 0.72),
            hsla(0., 0., 1., 0.22),
            hsla(0., 0., 0.94, 1.0),
        )
    } else {
        (
            theme.secondary.opacity(0.75),
            hairline_color(cx),
            theme.muted_foreground,
        )
    };
    h_flex()
        .id(id)
        .cursor_pointer()
        .self_start()
        .max_w_full()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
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

impl NewsSection {
    pub(super) fn render_press_bento(
        &self,
        lead: &FeedArticle,
        side: &[FeedArticle],
        now_ts: u64,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hero = self.render_lead_hero_card(lead, now_ts, cx);
        let side_stack = v_flex().flex_1().min_w_0().gap_2p5().children(
            side.iter()
                .map(|a| self.render_side_story_card(a, now_ts, cx)),
        );

        if wide {
            h_flex()
                .w_full()
                .items_stretch()
                .gap_3p5()
                .child(div().flex_basis(relative(0.60)).min_w_0().child(hero))
                .child(div().flex_basis(relative(0.40)).min_w_0().child(side_stack))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_3()
                .child(hero)
                .child(side_stack)
                .into_any_element()
        }
    }

    fn render_lead_hero_card(
        &self,
        article: &FeedArticle,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cover_art = article
            .image_url
            .as_deref()
            .map(|url| art_image(url, 960, false, cx));

        let theme = cx.theme();
        let radius_lg = theme.radius_lg;
        let hover_border = hairline_strong(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let dot_color = source_dot_color(&article.source_id);
        let time = format_press_time(article.published_at, now_ts);
        let read_mins = estimate_read_minutes(if article.body_html.is_empty() {
            &article.summary
        } else {
            &article.body_html
        });
        let read_label = t_args(
            "manage.news.gaming.read_minutes",
            &[("minutes", &read_mins.to_string())],
        );
        let meta: SharedString = if time.is_empty() {
            read_label
        } else {
            format!("{time} · {read_label}").into()
        };
        let lib_match = self.gaming.library_matches.get(&article.id).cloned();

        let cover: AnyElement = match cover_art {
            Some(ArtImage::Ready(img)) => img
                .image_cache(&self.images)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new()
                .absolute()
                .inset_0()
                .size_full()
                .into_any_element(),
            Some(ArtImage::Missing) | None => div()
                .absolute()
                .inset_0()
                .size_full()
                .bg(placeholder_bg)
                .into_any_element(),
        };

        let scrim_base = hsla(220. / 360., 0.28, 0.05, 1.0);
        let clicked = article.clone();
        let mid_url = irori_ui::web_url(&article.url);

        div()
            .id(ElementId::Name(
                format!("gaming-lead-card-{}", article.id).into(),
            ))
            .debug_selector(|| "gaming-lead-story".into())
            .relative()
            .w_full()
            .h_full()
            .min_h(rems(17.5))
            .rounded(radius_lg)
            .border_1()
            .border_color(hairline_color(cx))
            .overflow_hidden()
            .keyboard_focusable(cx)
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
            .child(cover)
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(scrim_base.opacity(0.16), 0.),
                linear_color_stop(scrim_base.opacity(0.95), 1.),
            )))
            .child(
                v_flex()
                    .relative()
                    .size_full()
                    .justify_end()
                    .p_5()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(scrim_base.opacity(0.68))
                                    .border_1()
                                    .border_color(hsla(0., 0., 1., 0.22))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(hsla(0., 0., 1., 1.0))
                                    .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(dot_color))
                                    .child(article.source_name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(hsla(0., 0., 0.96, 0.82))
                                    .child(meta),
                            ),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .line_height(relative(1.24))
                            .text_color(hsla(0., 0., 1., 1.0))
                            .line_clamp(3)
                            .child(article.title.clone()),
                    )
                    .when(!article.summary.is_empty(), |v| {
                        v.child(
                            div()
                                .text_xs()
                                .text_color(hsla(0., 0., 0.94, 0.78))
                                .line_clamp(2)
                                .child(article.summary.clone()),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .pt_1()
                            .child(
                                lib_match
                                    .map(|(gid, title)| {
                                        render_library_pill(
                                            ElementId::Name(
                                                format!("press-hero-lib-{}", article.id).into(),
                                            ),
                                            gid,
                                            title,
                                            true,
                                            cx,
                                        )
                                    })
                                    .unwrap_or_else(|| div().into_any_element()),
                            )
                            .child(
                                Button::new("press-hero-read")
                                    .small()
                                    .primary()
                                    .rounded_full()
                                    .label(t("manage.news.gaming.read"))
                                    .icon(IconName::ArrowRight),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_side_story_card(
        &self,
        article: &FeedArticle,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thumb_art = article
            .image_url
            .as_deref()
            .map(|url| art_image(url, 320, false, cx));

        let theme = cx.theme();
        let radius = theme.radius;
        let muted = theme.muted_foreground;
        let hover_border = hairline_strong(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let dot_color = source_dot_color(&article.source_id);
        let time = format_press_time(article.published_at, now_ts);

        let thumb: AnyElement = match thumb_art {
            Some(ArtImage::Ready(img)) => img
                .image_cache(&self.images)
                .w(rems(6.2))
                .h(rems(4.2))
                .flex_shrink_0()
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new()
                .w(rems(6.2))
                .h(rems(4.2))
                .flex_shrink_0()
                .rounded(radius)
                .into_any_element(),
            Some(ArtImage::Missing) | None => h_flex()
                .w(rems(6.2))
                .h(rems(4.2))
                .flex_shrink_0()
                .rounded(radius)
                .bg(placeholder_bg)
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Newspaper)
                        .small()
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        let clicked = article.clone();
        let mid_url = irori_ui::web_url(&article.url);

        card(cx)
            .id(ElementId::Name(
                format!("gaming-side-card-{}", article.id).into(),
            ))
            .flex_1()
            .w_full()
            .keyboard_focusable(cx)
            .cursor_pointer()
            .p_2p5()
            .gap_0()
            .hover(move |s| s.border_color(hover_border))
            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                if let Some(url) = &mid_url {
                    cx.open_url(url);
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_gaming_article(clicked.clone(), window, cx);
            }))
            .child(
                h_flex().w_full().items_center().gap_3().child(thumb).child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .text_color(muted)
                                .child(
                                    div()
                                        .w(px(7.))
                                        .h(px(7.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(dot_color),
                                )
                                .child(div().truncate().child(article.source_name.clone()))
                                .when(!time.is_empty(), |r| {
                                    r.child("·").child(div().flex_shrink_0().child(time))
                                }),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .line_clamp(2)
                                .child(article.title.clone()),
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
        let hover_border = hairline_strong(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let dot_color = source_dot_color(&article.source_id);
        let time = format_press_time(article.published_at, now_ts);
        let lib_match = self.gaming.library_matches.get(&article.id).cloned();

        let cover: AnyElement = match article
            .image_url
            .as_deref()
            .map(|url| art_image(url, 480, false, cx))
        {
            Some(ArtImage::Ready(img)) => img
                .image_cache(&self.images)
                .w_full()
                .h(rems(8.2))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new().w_full().h(rems(8.2)).into_any_element(),
            Some(ArtImage::Missing) | None => h_flex()
                .w_full()
                .h(rems(8.2))
                .items_center()
                .justify_center()
                .bg(placeholder_bg)
                .child(
                    Icon::new(IconName::Newspaper)
                        .size(rems(1.6))
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        let clicked = article.clone();
        let mid_url = irori_ui::web_url(&article.url);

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
            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                if let Some(url) = &mid_url {
                    cx.open_url(url);
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_gaming_article(clicked.clone(), window, cx);
            }))
            .child(cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .justify_between()
                    .p_3()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(
                                        h_flex()
                                            .min_w_0()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .w(px(7.))
                                                    .h(px(7.))
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .bg(dot_color),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(article.source_name.clone()),
                                            ),
                                    )
                                    .when(!time.is_empty(), |r| {
                                        r.child(div().flex_shrink_0().child(time))
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .line_clamp(2)
                                    .child(article.title.clone()),
                            ),
                    )
                    .when_some(lib_match, |v, (gid, title)| {
                        v.child(render_library_pill(
                            ElementId::Name(format!("press-card-lib-{}", article.id).into()),
                            gid,
                            title,
                            false,
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_gaming_empty(
        &self,
        filtered_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        if !filtered_only {
            let muted = theme.muted_foreground;
            return panel(cx)
                .w_full()
                .p_6()
                .gap_3()
                .items_start()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(IconName::Radio, theme.primary, rems(2.), cx))
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .child(t("manage.news.gaming.empty")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(t("manage.news.gaming.empty_hint")),
                                ),
                        ),
                )
                .child(
                    Button::new("gaming-empty-sources")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::Radio)
                        .label(t("manage.news.gaming.sources"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_sources_dialog(window, cx);
                        })),
                )
                .into_any_element();
        }
        panel(cx)
            .w_full()
            .p_6()
            .gap_3()
            .items_start()
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(icon_halo(IconName::SearchX, theme.info, rems(2.), cx))
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t("manage.news.gaming.no_match")),
                    ),
            )
            .child(
                Button::new("gaming-clear-filters")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RotateCcw)
                    .label(t("manage.news.clear_filters"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.gaming.selected_source = None;
                        this.gaming.query.clear();
                        this.gaming.reset_pagination();
                        this.gaming_search.update(cx, |input, cx| {
                            input.set_value("", window, cx);
                        });
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}
