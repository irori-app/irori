//! `Press` (`Gaming news`) sub-view inside `Stores -> News`: single-row
//! scrollable source pills with brand-colored dots, editorial Bento (Hero + 3
//! source-diverse side cards), passive word-boundary library pills, clean
//! `Latest stories` 4-column grid, and native Reader Mode with `Prev`/`Next` + `Esc`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, ScrollStrategy, StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle,
    Window, canvas, div, point, px, rems, uniform_list,
};
use irori_core::GameId;
use irori_services::{ArticleContent, FeedArticle, NewsFeedsConfig, PRESET_FEEDS};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::panel;
use irori_ui::surface::icon_halo;

use super::gaming_cards::{match_library_game, pick_bento_articles, source_dot_color};
use super::{NewsSection, notice_strip, now_unix};
use crate::common::{card_grid_capped, card_grid_columns, tonal_pill_surface};

/// Minimum card width (in rem) for the Press grid.
const MIN_ARTICLE_CARD_REM: f32 = 16.5;
/// Maximum columns in the Press grid on wide screens.
const MAX_ARTICLE_COLUMNS: u16 = 4;
/// Minimum viewport width (in rem) for the side-by-side Bento layout.
const BENTO_WIDE_REM: f32 = 52.;
/// Number of articles shown initially in `Press`.
pub(crate) const GAMING_INITIAL_PAGE: usize = 20;
/// Number of additional articles loaded each time the user reaches the bottom.
pub(crate) const GAMING_PAGE_STEP: usize = 12;

#[derive(PartialEq, Eq)]
struct FilteredArticlesKey {
    articles_ptr: usize,
    articles_len: usize,
    first_id: Option<String>,
    selected_source: Option<String>,
    query: String,
}

/// UI state for the `Press` (`Gaming news`) sub-view.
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
    pub library_matches: HashMap<String, (GameId, String)>,
    pub heading_offsets: Rc<RefCell<HashMap<usize, Pixels>>>,
    pub active_heading: Option<usize>,
    pub loaded: bool,
    pub initial_loading: bool,
    pub refreshing: bool,
    load_gen: u64,
    reader_gen: u64,
    filtered_cache_key: Option<FilteredArticlesKey>,
    cached_filtered: Rc<Vec<usize>>,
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
            library_matches: HashMap::new(),
            heading_offsets: Rc::new(RefCell::new(HashMap::new())),
            active_heading: None,
            loaded: false,
            initial_loading: false,
            refreshing: false,
            load_gen: 0,
            reader_gen: 0,
            filtered_cache_key: None,
            cached_filtered: Rc::default(),
        }
    }
}

impl GamingNewsState {
    fn filtered_indices(&mut self) -> Rc<Vec<usize>> {
        let ptr = self.articles.as_ptr() as usize;
        let len = self.articles.len();
        let first_id = self.articles.first().map(|a| a.id.as_str());
        let hit = self.filtered_cache_key.as_ref().is_some_and(|k| {
            k.articles_ptr == ptr
                && k.articles_len == len
                && k.first_id.as_deref() == first_id
                && k.selected_source.as_deref() == self.selected_source.as_deref()
                && k.query == self.query
        });
        if !hit {
            let indices =
                filter_articles(&self.articles, self.selected_source.as_deref(), &self.query);
            self.cached_filtered = Rc::new(indices);
            self.filtered_cache_key = Some(FilteredArticlesKey {
                articles_ptr: ptr,
                articles_len: len,
                first_id: first_id.map(str::to_owned),
                selected_source: self.selected_source.clone(),
                query: self.query.clone(),
            });
        }
        Rc::clone(&self.cached_filtered)
    }
    /// Return to the first page of 20 articles and scroll back to the top.
    pub(crate) fn reset_pagination(&mut self, scroll: &UniformListScrollHandle) {
        self.visible_count = GAMING_INITIAL_PAGE;
        scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Drop cached articles and reader content when leaving `Press`.
    pub(crate) fn clear_cached_state(&mut self) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.reader_gen = self.reader_gen.wrapping_add(1);
        self.articles = Vec::new();
        self.failed_sources = Vec::new();
        self.library_matches.clear();
        self.selected_article = None;
        self.reader_content = None;
        self.reader_loading = false;
        self.heading_offsets.borrow_mut().clear();
        self.active_heading = None;
        self.loaded = false;
        self.initial_loading = false;
        self.refreshing = false;
        self.visible_count = GAMING_INITIAL_PAGE;
        self.filtered_cache_key = None;
        self.cached_filtered = Rc::default();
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
    /// Precompute word-boundary library matches whenever articles or the library
    /// change (never inside `render()`).
    pub(crate) fn rebuild_gaming_library_matches(&mut self, cx: &gpui_kit::App) {
        if self.gaming.articles.is_empty() {
            self.gaming.library_matches.clear();
            return;
        }
        let mut games: Vec<(GameId, String, String)> = models(cx)
            .library
            .read(cx)
            .snapshot
            .all_games()
            .filter_map(|g| {
                let title = g.title.trim();
                if title.chars().count() < 4 {
                    return None;
                }
                Some((g.id(), title.to_owned(), title.to_lowercase()))
            })
            .collect();
        // Match longer titles first ("Path of Exile 2" before "Path of Exile").
        games.sort_by_key(|b| std::cmp::Reverse(b.2.len()));

        let mut matches = HashMap::new();
        for article in &self.gaming.articles {
            if let Some(hit) = match_library_game(article, &games) {
                matches.insert(article.id.clone(), hit);
            }
        }
        self.gaming.library_matches = matches;
    }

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
                        this.rebuild_gaming_library_matches(cx);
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
                    this.rebuild_gaming_library_matches(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn open_gaming_article(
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
        self.gaming.heading_offsets.borrow_mut().clear();
        self.gaming.active_heading = None;
        self.gaming_reader_scroll.set_offset(point(px(0.), px(0.)));
        self.focus_handle.focus(window, cx);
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

    /// Close Reader Mode and return to the exact scroll position in the grid.
    pub(crate) fn close_gaming_article(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.news_video
            .update(cx, |host, cx| host.stop(Some(window), cx));
        self.gaming.selected_article = None;
        self.gaming.reader_content = None;
        self.gaming.reader_loading = false;
        self.gaming.heading_offsets.borrow_mut().clear();
        self.gaming.active_heading = None;
        cx.notify();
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
        let filtered = self.gaming.filtered_indices();

        if let Some(article) = self.gaming.selected_article.clone() {
            let pos = filtered.iter().position(|&idx| {
                self.gaming
                    .articles
                    .get(idx)
                    .is_some_and(|a| a.id == article.id)
            });
            let prev = pos
                .and_then(|p| p.checked_sub(1))
                .and_then(|p| filtered.get(p))
                .and_then(|&idx| self.gaming.articles.get(idx).cloned());
            let next = pos
                .and_then(|p| filtered.get(p + 1))
                .and_then(|&idx| self.gaming.articles.get(idx).cloned());
            return self.render_gaming_reader(&article, prev, next, window, cx);
        }

        let now_ts = now_unix();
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
        self.sync_image_cache_capacity((cols * 4).min(visible_len.max(4)), window, cx);

        let toolbar = self.render_gaming_toolbar(window, cx);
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
                .map(|_| Skeleton::new().h(rems(16.)).w_full().into_any_element())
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
            let show_bento =
                self.gaming.selected_source.is_none() && self.gaming.query.trim().is_empty();
            let bento = if show_bento {
                pick_bento_articles(
                    &self.gaming.articles,
                    &filtered,
                    &self.gaming.library_matches,
                    now_ts,
                )
            } else {
                None
            };
            let bento_set: Vec<usize> = bento
                .as_ref()
                .map(|(lead, side)| {
                    let mut v = Vec::with_capacity(1 + side.len());
                    v.push(*lead);
                    v.extend(side.iter().copied());
                    v
                })
                .unwrap_or_default();
            let visible_indices: Vec<usize> = filtered
                .iter()
                .copied()
                .filter(|idx| !bento_set.contains(idx))
                .take(visible_len)
                .collect();

            let has_bento = bento.is_some();
            let header_rows = usize::from(has_bento && !visible_indices.is_empty());
            let grid_rows = visible_indices.len().div_ceil(cols);
            let row_count = usize::from(has_bento) + header_rows + grid_rows;

            let measured = self.grid_width.get();
            let wide_bento = measured <= px(0.) || (measured / window.rem_size()) >= BENTO_WIDE_REM;
            let width_tracker = self.grid_width.clone();
            let scheduled = Rc::new(Cell::new(false));
            let bento_clone = bento.clone();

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
                            if has_bento
                                && row_ix == 0
                                && let Some((lead_idx, side_indices)) = &bento_clone
                                && let Some(lead) = this.gaming.articles.get(*lead_idx).cloned()
                            {
                                let side: Vec<FeedArticle> = side_indices
                                    .iter()
                                    .filter_map(|&idx| this.gaming.articles.get(idx).cloned())
                                    .collect();
                                return div()
                                    .w_full()
                                    .pb_4()
                                    .pr_1()
                                    .child(
                                        this.render_press_bento(
                                            &lead, &side, now_ts, wide_bento, cx,
                                        ),
                                    )
                                    .into_any_element();
                            }
                            if header_rows == 1 && row_ix == 1 {
                                return div()
                                    .w_full()
                                    .pb_2p5()
                                    .pr_1()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child(t("manage.news.gaming.latest_stories"))
                                    .into_any_element();
                            }
                            let grid_ix = row_ix - usize::from(has_bento) - header_rows;
                            let start = grid_ix * cols;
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

    fn render_gaming_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let primary = cx.theme().primary;
        let mut sources: Vec<(Option<String>, gpui_kit::SharedString)> =
            vec![(None, t("manage.news.filter.all"))];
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

        let pills = h_flex()
            .id("gaming-source-strip")
            .flex_1()
            .min_w_0()
            .overflow_x_scrollbar()
            .items_center()
            .gap_1p5()
            .children(
                sources
                    .into_iter()
                    .enumerate()
                    .map(|(ix, (target, label))| {
                        let active = self.gaming.selected_source.as_deref() == target.as_deref();
                        let dot_color = target.as_deref().map(source_dot_color);
                        tonal_pill_surface(
                            ElementId::Name(format!("gaming-source-pill-{ix}").into()),
                            active,
                            primary,
                            cx,
                        )
                        .flex_shrink_0()
                        .when_some(dot_color, |pill, color| {
                            pill.child(
                                div()
                                    .w(px(7.))
                                    .h(px(7.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(color),
                            )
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
            );

        h_flex()
            .debug_selector(|| "news-gaming-toolbar".into())
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(pills)
            .when(self.embedded, |row| {
                row.child(self.render_trailing_controls(window, cx))
            })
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
