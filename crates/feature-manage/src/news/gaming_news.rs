//! `Gaming news` sub-view inside `Stores -> News`: visual RSS/Atom card grid,
//! source filters, in-app native article reader with on-demand Reader Mode, and
//! a source management dialog for built-in presets plus custom RSS/Atom URLs.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, ScrollStrategy, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, UniformListScrollHandle, Window, canvas, div, rems, uniform_list,
};
use irori_services::{ArticleContent, FeedArticle, NewsFeedsConfig, PRESET_FEEDS};
use irori_ui::backend;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, panel};
use irori_ui::surface::{hairline_strong, icon_halo};

use super::my_games::format_date;
use super::{NewsSection, notice_strip, now_unix, tonal_badge};
use crate::common::{card, card_grid_capped, card_grid_columns, tonal_pill_surface};

/// Minimum card width (in rem) for the Gaming news grid.
const MIN_ARTICLE_CARD_REM: f32 = 18.5;
/// Maximum columns in the Gaming news grid on wide screens.
const MAX_ARTICLE_COLUMNS: u16 = 4;
/// Fixed uniform card height (in rem) for virtualized Gaming news rows.
const ARTICLE_CARD_HEIGHT_REM: f32 = 20.5;
/// Number of articles shown initially in `Gaming news`.
pub(crate) const GAMING_INITIAL_PAGE: usize = 20;
/// Number of additional articles loaded each time the user reaches the bottom.
pub(crate) const GAMING_PAGE_STEP: usize = 12;

/// UI state for the `Gaming news` sub-view.
pub(crate) struct GamingNewsState {
    pub config: NewsFeedsConfig,
    pub articles: Vec<FeedArticle>,
    pub failed_sources: Vec<String>,
    pub selected_source: Option<String>,
    pub query: String,
    pub visible_count: usize,
    pub selected_article: Option<FeedArticle>,
    pub reader_content: Option<ArticleContent>,
    pub reader_loading: bool,
    pub loaded: bool,
    pub initial_loading: bool,
    pub refreshing: bool,
    load_gen: u64,
    reader_gen: u64,
}

impl Default for GamingNewsState {
    fn default() -> Self {
        Self {
            config: NewsFeedsConfig::default(),
            articles: Vec::new(),
            failed_sources: Vec::new(),
            selected_source: None,
            query: String::new(),
            visible_count: GAMING_INITIAL_PAGE,
            selected_article: None,
            reader_content: None,
            reader_loading: false,
            loaded: false,
            initial_loading: false,
            refreshing: false,
            load_gen: 0,
            reader_gen: 0,
        }
    }
}

impl GamingNewsState {
    /// Return to the first page of 20 articles and scroll back to the top.
    pub(crate) fn reset_pagination(&mut self, scroll: &UniformListScrollHandle) {
        self.visible_count = GAMING_INITIAL_PAGE;
        scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}

/// Compute the next visible article count after loading one more page of 12.
pub(crate) fn next_page_count(current: usize, total: usize) -> usize {
    if current >= total {
        current
    } else {
        current.saturating_add(GAMING_PAGE_STEP).min(total)
    }
}

/// Whether a scroll container (`offset_y <= 0`, `max_offset_y >= 0`) is close
/// enough to the bottom to trigger loading the next page.
#[cfg(test)]
pub(crate) fn should_load_more(offset_y: f32, max_offset_y: f32, threshold_px: f32) -> bool {
    max_offset_y > 0.0 && (max_offset_y + offset_y) <= threshold_px
}

/// Filter articles by selected source and case-insensitive title/summary search.
pub(crate) fn filter_articles(
    articles: &[FeedArticle],
    source_id: Option<&str>,
    query: &str,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    articles
        .iter()
        .enumerate()
        .filter(|(_, a)| source_id.is_none_or(|wanted| a.source_id == wanted))
        .filter(|(_, a)| {
            q.is_empty()
                || a.title.to_lowercase().contains(&q)
                || a.summary.to_lowercase().contains(&q)
                || a.source_name.to_lowercase().contains(&q)
        })
        .map(|(i, _)| i)
        .collect()
}

impl NewsSection {
    /// Load cached gaming articles off-thread first, then refresh enabled RSS feeds.
    pub(crate) fn load_gaming_news(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if force {
            self.gaming.reset_pagination(&self.gaming_scroll);
        }
        self.gaming.load_gen = self.gaming.load_gen.wrapping_add(1);
        let generation = self.gaming.load_gen;
        self.gaming.refreshing = true;
        if !self.gaming.loaded {
            self.gaming.initial_loading = true;
        }
        cx.notify();

        let b_cfg = backend(cx);
        let cfg_task = irori_ui::run(cx, async move {
            let worker = b_cfg.clone();
            let cfg = b_cfg
                .spawn_blocking(move || worker.news_feeds_config())
                .await
                .map_err(anyhow::Error::from)?;
            let cached = b_cfg.cached_gaming_news().await;
            Ok((cfg, cached))
        });

        let b_refresh = backend(cx);
        let refresh_task =
            irori_ui::run(
                cx,
                async move { Ok(b_refresh.refresh_gaming_news(force).await) },
            );

        cx.spawn_in(window, async move |this, cx| {
            if let Ok((cfg, cached)) = cfg_task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.gaming.load_gen != generation {
                        return;
                    }
                    this.gaming.config = cfg;
                    if !cached.is_empty() {
                        this.gaming.articles = cached;
                        this.gaming.loaded = true;
                    }
                    cx.notify();
                });
            }

            if let Ok(result) = refresh_task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.gaming.load_gen != generation {
                        return;
                    }
                    this.gaming.refreshing = false;
                    this.gaming.initial_loading = false;
                    this.gaming.loaded = true;
                    this.gaming.articles = result.articles;
                    this.gaming.failed_sources = result.failed_sources;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_gaming_article(
        &mut self,
        article: FeedArticle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.news_video
            .update(cx, |host, cx| host.stop(Some(window), cx));
        self.gaming.reader_gen = self.gaming.reader_gen.wrapping_add(1);
        let generation = self.gaming.reader_gen;
        self.gaming.selected_article = Some(article.clone());
        self.gaming.reader_content = None;
        self.gaming.reader_loading = true;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.read_gaming_article(&article).await) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(content) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.gaming.reader_gen != generation {
                        return;
                    }
                    this.gaming.reader_loading = false;
                    this.gaming.reader_content = Some(content);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_more_gaming_news(&mut self, total: usize, cx: &mut Context<Self>) {
        let next = next_page_count(self.gaming.visible_count, total);
        if next != self.gaming.visible_count {
            self.gaming.visible_count = next;
            cx.notify();
        }
    }

    pub(crate) fn render_gaming_news(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(article) = self.gaming.selected_article.clone() {
            return self.render_gaming_reader(&article, cx);
        }

        let now_ts = now_unix();
        let filtered = filter_articles(
            &self.gaming.articles,
            self.gaming.selected_source.as_deref(),
            &self.gaming.query,
        );
        let total = filtered.len();
        let visible_len = total.min(self.gaming.visible_count);
        let has_more = visible_len < total;
        let cols = card_grid_columns(
            &self.grid_width,
            MIN_ARTICLE_CARD_REM,
            MAX_ARTICLE_COLUMNS,
            window,
        )
        .max(1);
        // Only the visible rows inside `uniform_list` are mounted, so keep
        // the image cache sized to ~4 screens of visible cards rather than the
        // full paginated article count.
        self.sync_image_cache_capacity((cols * 4).min(visible_len), window, cx);

        let toolbar = self.render_gaming_toolbar(cx);
        let partial_notice = (!self.gaming.failed_sources.is_empty()).then(|| {
            let joined = self.gaming.failed_sources.join(", ");
            notice_strip(
                IconName::CircleAlert,
                cx.theme().warning,
                t_args(
                    "manage.news.gaming.partial_failed",
                    &[("sources", joined.as_str())],
                ),
                cx,
            )
        });

        let body: AnyElement = if self.gaming.initial_loading && self.gaming.articles.is_empty() {
            let skeletons: Vec<AnyElement> = (0..6)
                .map(|_| Skeleton::new().h(rems(17.)).w_full().into_any_element())
                .collect();
            card_grid_capped(
                &self.grid_width,
                MIN_ARTICLE_CARD_REM,
                MAX_ARTICLE_COLUMNS,
                skeletons,
                window,
            )
            .into_any_element()
        } else if self.gaming.articles.is_empty() {
            let theme = cx.theme();
            let muted = theme.muted_foreground;
            panel(cx)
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
                .into_any_element()
        } else if filtered.is_empty() {
            let info = cx.theme().info;
            panel(cx)
                .w_full()
                .p_6()
                .gap_3()
                .items_start()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(IconName::SearchX, info, rems(2.), cx))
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
                            this.gaming.reset_pagination(&this.gaming_scroll);
                            this.gaming_search.update(cx, |input, cx| {
                                input.set_value("", window, cx);
                            });
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            let visible_indices: Vec<usize> = filtered.into_iter().take(visible_len).collect();
            let row_count = visible_indices.len().div_ceil(cols);
            let width_tracker = self.grid_width.clone();
            let scheduled = Rc::new(Cell::new(false));
            let list = uniform_list(
                "gaming-news-rows",
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    if has_more && !scheduled.get() && range.end >= row_count.saturating_sub(1) {
                        scheduled.set(true);
                        let view = cx.entity().downgrade();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.load_more_gaming_news(total, cx);
                            });
                        });
                    }
                    range
                        .map(|row_ix| {
                            let start = row_ix * cols;
                            let end = (start + cols).min(visible_indices.len());
                            let cards: Vec<AnyElement> = visible_indices[start..end]
                                .iter()
                                .filter_map(|&idx| this.gaming.articles.get(idx).cloned())
                                .map(|article| this.render_article_card(&article, now_ts, cx))
                                .collect();
                            div()
                                .w_full()
                                .pb_3()
                                .pr_1()
                                .grid()
                                .grid_cols(cols as u16)
                                .gap_3()
                                .children(cards)
                                .into_any_element()
                        })
                        .collect()
                }),
            )
            .size_full()
            .track_scroll(&self.gaming_scroll);

            let footer = has_more.then(|| {
                let muted = cx.theme().muted_foreground;
                let shown_str = visible_len.to_string();
                let total_str = total.to_string();
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .justify_center()
                    .items_center()
                    .gap_3()
                    .py_2()
                    .child(div().text_xs().text_color(muted).child(t_args(
                        "manage.news.gaming.showing_count",
                        &[("shown", shown_str.as_str()), ("total", total_str.as_str())],
                    )))
                    .child(
                        Button::new("gaming-load-more")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ChevronDown)
                            .label(t("manage.news.gaming.load_more"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.load_more_gaming_news(total, cx);
                            })),
                    )
            });

            return v_flex()
                .size_full()
                .min_h_0()
                .gap_3()
                .child(div().flex_shrink_0().w_full().child(toolbar))
                .children(partial_notice)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            canvas(
                                move |bounds, window, _| {
                                    if width_tracker.replace(bounds.size.width) != bounds.size.width
                                    {
                                        window.refresh();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                        .child(list),
                )
                .children(footer)
                .into_any_element();
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(div().flex_shrink_0().w_full().child(toolbar))
            .children(partial_notice)
            .child(div().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }

    fn render_gaming_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let primary = cx.theme().primary;
        let mut sources: Vec<(Option<String>, gpui_kit::SharedString)> =
            vec![(None, t("manage.news.gaming.all_sources"))];
        for preset in PRESET_FEEDS {
            if !self
                .gaming
                .config
                .disabled_presets
                .iter()
                .any(|d| d == preset.id)
            {
                sources.push((Some(preset.id.to_string()), preset.name.into()));
            }
        }
        for custom in &self.gaming.config.custom_feeds {
            sources.push((Some(custom.id.clone()), custom.name.clone().into()));
        }

        h_flex()
            .debug_selector(|| "news-gaming-toolbar".into())
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(
                sources
                    .into_iter()
                    .enumerate()
                    .map(|(ix, (target, label))| {
                        let active = self.gaming.selected_source.as_deref() == target.as_deref();
                        let is_all = target.is_none();
                        tonal_pill_surface(
                            ElementId::Name(format!("gaming-source-pill-{ix}").into()),
                            active,
                            primary,
                            cx,
                        )
                        .when(is_all, |pill| {
                            pill.child(Icon::new(IconName::Globe).xsmall())
                        })
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.gaming.selected_source != target {
                                this.gaming.selected_source = target.clone();
                                this.gaming.reset_pagination(&this.gaming_scroll);
                                cx.notify();
                            }
                        }))
                    }),
            )
            .into_any_element()
    }

    fn render_article_card(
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

    pub(super) fn save_config_and_reload(
        &mut self,
        cfg: NewsFeedsConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gaming.config = cfg.clone();
        self.gaming.reset_pagination(&self.gaming_scroll);
        let b = backend(cx);
        let worker = b.clone();
        let task = irori_ui::run(cx, async move {
            b.spawn_blocking(move || worker.save_news_feeds_config(cfg))
                .await
                .map_err(anyhow::Error::from)?
        });
        cx.spawn_in(window, async move |this, cx| {
            if task.await.is_ok() {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load_gaming_news(false, window, cx);
                });
            }
        })
        .detach();
        cx.notify();
    }
}
