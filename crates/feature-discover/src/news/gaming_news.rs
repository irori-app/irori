//! `Press` (`Gaming news`) sub-view inside `Stores -> News`: single-row
//! scrollable source pills with brand-colored dots, editorial Bento (Hero + 3
//! source-diverse side cards), passive word-boundary library pills, clean
//! `Latest stories` 4-column grid, and native Reader Mode with `Prev`/`Next` + `Esc`.

use irori_services_discover::DiscoverServiceExt as _;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    StatefulInteractiveElement as _, Styled as _, Window, div, list, point, px, rems,
};
use irori_core::GameId;
use irori_services_discover::{ArticleContent, FeedArticle, NewsFeedsConfig, PRESET_FEEDS};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use super::gaming_cards::{match_library_game, pick_bento_articles, source_dot_color};
use super::widgets::{NewsListState, eid, is_wide, pill_btn, status_dot, width_tracked};
use super::{NewsSection, NewsSubTab, notice_strip, now_unix, spawn_blocking_task};
use crate::common::{
    card_grid_capped, card_grid_columns, heading_xs, muted_xs, row_between, tonal_pill_surface,
};

const MIN_ARTICLE_CARD_REM: f32 = 16.5;
const MAX_ARTICLE_COLUMNS: u16 = 4;
const BENTO_WIDE_REM: f32 = 52.;
pub(crate) const GAMING_INITIAL_PAGE: usize = 20;
pub(crate) const GAMING_PAGE_STEP: usize = 12;

#[derive(Clone, PartialEq, Eq)]
struct FilteredArticlesKey {
    articles_ptr: usize,
    articles_len: usize,
    first_id: Option<String>,
    selected_source: Option<String>,
    query: String,
}

#[derive(PartialEq, Eq)]
struct GamingListKey {
    filtered: FilteredArticlesKey,
    cols: usize,
    wide_bento: bool,
    has_bento: bool,
}

#[derive(Default)]
struct GamingListCache {
    load_gen: u64,
    reader_gen: u64,
    filtered_key: Option<FilteredArticlesKey>,
    cached_filtered: Rc<Vec<usize>>,
    list_state: NewsListState,
    list_key: Option<GamingListKey>,
    list_count: usize,
    list_has_more: bool,
}

impl GamingListCache {
    fn sync(&mut self, next_key: GamingListKey, item_count: usize, has_more: bool) {
        if self.list_key.as_ref() != Some(&next_key) {
            self.list_key = Some(next_key);
            self.list_count = item_count;
            self.list_has_more = has_more;
            self.list_state.0.reset(item_count);
        } else if self.list_count != item_count || self.list_has_more != has_more {
            let old = self.list_count;
            let splice_start = old.saturating_sub(usize::from(self.list_has_more));
            self.list_count = item_count;
            self.list_has_more = has_more;
            if item_count >= splice_start {
                self.list_state
                    .0
                    .splice(splice_start..old, item_count - splice_start);
            } else {
                self.list_state.0.reset(item_count);
            }
        }
    }
}

pub(crate) struct GamingNewsState {
    pub config: NewsFeedsConfig,
    pub articles: Vec<FeedArticle>,
    pub failed_sources: Vec<String>,
    pub selected_source: Option<String>,
    pub query: String,
    pub visible_count: usize,
    pub selected_article: Option<FeedArticle>,
    pub forward_article: Option<FeedArticle>,
    pub reader_content: Option<ArticleContent>,
    pub reader_loading: bool,
    pub library_matches: HashMap<String, (GameId, String)>,
    pub heading_offsets: Rc<RefCell<HashMap<usize, Pixels>>>,
    pub active_heading: Option<usize>,
    pub loaded: bool,
    pub initial_loading: bool,
    pub refreshing: bool,
    cache: GamingListCache,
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
            forward_article: None,
            reader_content: None,
            reader_loading: false,
            library_matches: HashMap::new(),
            heading_offsets: Rc::new(RefCell::new(HashMap::new())),
            active_heading: None,
            loaded: false,
            initial_loading: false,
            refreshing: false,
            cache: GamingListCache::default(),
        }
    }
}

impl GamingNewsState {
    #[cfg(test)]
    pub(super) fn bump_load_gen_for_test(&mut self) {
        self.cache.load_gen = self.cache.load_gen.wrapping_add(1);
    }

    fn current_filter_key(&self) -> FilteredArticlesKey {
        FilteredArticlesKey {
            articles_ptr: self.articles.as_ptr() as usize,
            articles_len: self.articles.len(),
            first_id: self.articles.first().map(|a| a.id.clone()),
            selected_source: self.selected_source.clone(),
            query: self.query.clone(),
        }
    }

    fn filtered_indices(&mut self) -> Rc<Vec<usize>> {
        let key = self.current_filter_key();
        if self.cache.filtered_key.as_ref() != Some(&key) {
            self.cache.cached_filtered = Rc::new(filter_articles(
                &self.articles,
                self.selected_source.as_deref(),
                &self.query,
            ));
            self.cache.filtered_key = Some(key);
        }
        Rc::clone(&self.cache.cached_filtered)
    }

    pub(crate) fn reset_pagination(&mut self) {
        self.visible_count = GAMING_INITIAL_PAGE;
        self.cache.list_key = None;
        self.cache.list_state.0.scroll_to_reveal_item(0);
    }

    pub(crate) fn clear_cached_state(&mut self) {
        let (config, selected_source, query, load_gen, reader_gen) = (
            std::mem::take(&mut self.config),
            self.selected_source.take(),
            std::mem::take(&mut self.query),
            self.cache.load_gen.wrapping_add(1),
            self.cache.reader_gen.wrapping_add(1),
        );
        *self = Self {
            config,
            selected_source,
            query,
            cache: GamingListCache {
                load_gen,
                reader_gen,
                ..Default::default()
            },
            ..Self::default()
        };
    }
}

pub(crate) fn next_page_count(current: usize, total: usize) -> usize {
    if current >= total {
        current
    } else {
        current.saturating_add(GAMING_PAGE_STEP).min(total)
    }
}

#[cfg(test)]
pub(crate) fn should_load_more(offset_y: f32, max_offset_y: f32, threshold_px: f32) -> bool {
    max_offset_y > 0.0 && (max_offset_y + offset_y) <= threshold_px
}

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
            .filter(|g| g.title.trim().chars().count() >= 4)
            .map(|g| {
                let title = g.title.trim();
                (g.id(), title.to_owned(), title.to_lowercase())
            })
            .collect();
        games.sort_by_key(|b| std::cmp::Reverse(b.2.len()));
        self.gaming.library_matches = self
            .gaming
            .articles
            .iter()
            .filter_map(|article| {
                match_library_game(article, &games).map(|hit| (article.id.clone(), hit))
            })
            .collect();
    }

    pub(crate) fn load_gaming_news(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if force {
            self.gaming.reset_pagination();
        }
        self.gaming.cache.load_gen = self.gaming.cache.load_gen.wrapping_add(1);
        let generation = self.gaming.cache.load_gen;
        self.gaming.refreshing = true;
        self.gaming.initial_loading |= !self.gaming.loaded;
        cx.notify();

        let b_cfg = backend(cx);
        let cfg_task = irori_ui::run(cx, async move {
            let worker = b_cfg.clone();
            let cfg = b_cfg
                .spawn_blocking(move || worker.news_feeds_config())
                .await
                .map_err(anyhow::Error::from)?;
            Ok((cfg, b_cfg.cached_gaming_news().await))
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
                    if this.gaming.cache.load_gen == generation {
                        this.gaming.config = cfg;
                        if !cached.is_empty() {
                            this.gaming.articles = cached;
                            this.gaming.loaded = true;
                            this.rebuild_gaming_library_matches(cx);
                        }
                        cx.notify();
                    }
                });
            }
            if let Ok(result) = refresh_task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.gaming.cache.load_gen == generation {
                        this.gaming.refreshing = false;
                        this.gaming.initial_loading = false;
                        this.gaming.loaded = true;
                        this.gaming.articles = result.articles;
                        this.gaming.failed_sources = result.failed_sources;
                        this.rebuild_gaming_library_matches(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn clear_gaming_reader_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.news_video
            .update(cx, |host, cx| host.stop(Some(window), cx));
        self.gaming.reader_content = None;
        self.gaming.reader_loading = false;
        self.gaming.heading_offsets.borrow_mut().clear();
        self.gaming.active_heading = None;
    }

    pub(super) fn open_gaming_article(
        &mut self,
        article: FeedArticle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_gaming_reader_state(window, cx);
        self.gaming.cache.reader_gen = self.gaming.cache.reader_gen.wrapping_add(1);
        let generation = self.gaming.cache.reader_gen;
        self.gaming.forward_article = None;
        self.gaming.selected_article = Some(article.clone());
        self.gaming.reader_loading = true;
        self.gaming_reader_scroll.set_offset(point(px(0.), px(0.)));
        self.focus_handle.focus(window, cx);
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.read_gaming_article(&article).await) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(content) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.gaming.cache.reader_gen == generation {
                        this.gaming.reader_loading = false;
                        this.gaming.reader_content = Some(content);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn close_gaming_article(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_gaming_reader_state(window, cx);
        if let Some(closed) = self.gaming.selected_article.take() {
            self.gaming.forward_article = Some(closed);
        }
        cx.notify();
    }

    pub(super) fn reopen_forward_gaming_article(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.subtab != NewsSubTab::GamingNews || self.gaming.selected_article.is_some() {
            return false;
        }
        let Some(article) = self.gaming.forward_article.take() else {
            return false;
        };
        self.open_gaming_article(article, window, cx);
        true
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
            let at = |i: usize| {
                filtered
                    .get(i)
                    .and_then(|&idx| self.gaming.articles.get(idx))
                    .cloned()
            };
            let pos = filtered.iter().position(|&idx| {
                self.gaming
                    .articles
                    .get(idx)
                    .is_some_and(|a| a.id == article.id)
            });
            return self.render_gaming_reader(
                &article,
                pos.and_then(|p| p.checked_sub(1)).and_then(&at),
                pos.and_then(|p| at(p + 1)),
                window,
                cx,
            );
        }

        let now_ts = now_unix();
        let total = filtered.len();
        let visible_len = total.min(self.gaming.visible_count);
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
                UiColors::of(cx).warning,
                t_args(
                    "manage.news.gaming.partial_failed",
                    &[("sources", joined.as_str())],
                ),
                cx,
            )
        });

        let body: AnyElement = if self.gaming.initial_loading && self.gaming.articles.is_empty() {
            let skels = (0..6)
                .map(|_| Skeleton::new().h(rems(16.)).w_full().into_any_element())
                .collect();
            card_grid_capped(
                &self.grid_width,
                MIN_ARTICLE_CARD_REM,
                MAX_ARTICLE_COLUMNS,
                skels,
                window,
            )
            .into_any_element()
        } else if self.gaming.articles.is_empty() {
            self.render_gaming_empty(false, cx)
        } else if filtered.is_empty() {
            self.render_gaming_empty(true, cx)
        } else {
            let bento = (self.gaming.selected_source.is_none()
                && self.gaming.query.trim().is_empty())
            .then(|| {
                pick_bento_articles(
                    &self.gaming.articles,
                    &filtered,
                    &self.gaming.library_matches,
                    now_ts,
                )
            })
            .flatten();
            let bento_len = bento.as_ref().map_or(0, |(_, side)| 1 + side.len());
            let visible_indices: Vec<usize> = filtered
                .iter()
                .copied()
                .filter(|idx| {
                    bento
                        .as_ref()
                        .is_none_or(|(l, s)| l != idx && !s.contains(idx))
                })
                .take(visible_len.saturating_sub(bento_len))
                .collect();
            let shown_total = (bento_len + visible_indices.len()).min(total);
            let has_more = shown_total < total;
            let has_bento = bento.is_some();
            let header_rows = usize::from(has_bento && !visible_indices.is_empty());
            let content_rows =
                usize::from(has_bento) + header_rows + visible_indices.len().div_ceil(cols);
            let item_count = content_rows + usize::from(has_more);

            let wide_bento = is_wide(&self.grid_width, BENTO_WIDE_REM, window);
            self.gaming.cache.sync(
                GamingListKey {
                    filtered: self.gaming.current_filter_key(),
                    cols,
                    wide_bento,
                    has_bento,
                },
                item_count,
                has_more,
            );

            let scheduled = Rc::new(Cell::new(false));
            let visible_indices = Rc::new(visible_indices);
            let weak_view = cx.entity().downgrade();
            let footer_ix = has_more.then_some(content_rows);

            let list_el = list(
                self.gaming.cache.list_state.0.clone(),
                move |row_ix, window, cx| {
                    let Some(view) = weak_view.upgrade() else {
                        return div().into_any_element();
                    };
                    if has_more && !scheduled.get() && row_ix >= content_rows.saturating_sub(1) {
                        scheduled.set(true);
                        let wv = view.downgrade();
                        window.defer(cx, move |_, cx| {
                            let _ = wv.update(cx, |this, cx| this.load_more_gaming_news(total, cx));
                        });
                    }
                    if let Some((lead_idx, side_indices)) = bento.as_ref().filter(|_| row_ix == 0) {
                        return view.update(cx, |this, cx| {
                            let Some(lead) = this.gaming.articles.get(*lead_idx).cloned() else {
                                return div().into_any_element();
                            };
                            let side: Vec<FeedArticle> = side_indices
                                .iter()
                                .filter_map(|&idx| this.gaming.articles.get(idx).cloned())
                                .collect();
                            div()
                                .debug_selector(|| "gaming-press-bento".into())
                                .w_full()
                                .pb_4()
                                .pr_1()
                                .child(
                                    this.render_press_bento(&lead, &side, now_ts, wide_bento, cx),
                                )
                                .into_any_element()
                        });
                    }
                    if header_rows == 1 && row_ix == 1 {
                        return heading_xs(t("manage.news.gaming.latest_stories"), cx)
                            .text_color(UiColors::of(cx).fg)
                            .debug_selector(|| "gaming-latest-stories-heading".into())
                            .w_full()
                            .pb_2p5()
                            .pr_1()
                            .into_any_element();
                    }
                    if footer_ix == Some(row_ix) {
                        let (shown_s, total_s) = (shown_total.to_string(), total.to_string());
                        let more_btn = pill_btn(
                            "gaming-load-more",
                            IconName::ChevronDown,
                            t("manage.news.gaming.load_more"),
                            false,
                        )
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.load_more_gaming_news(total, cx));
                        });
                        let count_lbl = t_args(
                            "manage.news.gaming.showing_count",
                            &[("shown", shown_s.as_str()), ("total", total_s.as_str())],
                        );
                        return h_flex()
                            .w_full()
                            .justify_center()
                            .items_center()
                            .gap_3()
                            .py_3()
                            .child(muted_xs(count_lbl, cx).truncate())
                            .child(more_btn)
                            .into_any_element();
                    }
                    let grid_ix = row_ix - usize::from(has_bento) - header_rows;
                    let start = grid_ix * cols;
                    let end = (start + cols).min(visible_indices.len());
                    let Some(slice) = visible_indices.get(start..end).filter(|s| !s.is_empty())
                    else {
                        return div().into_any_element();
                    };
                    let cards: Vec<AnyElement> = view.update(cx, |this, cx| {
                        slice
                            .iter()
                            .filter_map(|&idx| this.gaming.articles.get(idx).cloned())
                            .map(|article| this.render_article_card(&article, now_ts, cx))
                            .collect()
                    });
                    div()
                        .when(grid_ix == 0, |d| {
                            d.debug_selector(|| "gaming-first-grid-row".into())
                        })
                        .w_full()
                        .pb_3()
                        .pr_1()
                        .grid()
                        .grid_cols(cols as u16)
                        .gap_3()
                        .children(cards)
                        .into_any_element()
                },
            )
            .size_full();

            width_tracked(self.grid_width.clone(), list_el)
                .debug_selector(|| "gaming-list-viewport".into())
                .h_full()
                .into_any_element()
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
        let primary = UiColors::of(cx).primary;
        let disabled = &self.gaming.config.disabled_presets;
        let sources = std::iter::once((None, t("manage.news.filter.all")))
            .chain(
                PRESET_FEEDS
                    .iter()
                    .filter(|p| !disabled.iter().any(|d| d == p.id))
                    .map(|p| (Some(p.id.to_string()), p.name.into())),
            )
            .chain(
                self.gaming
                    .config
                    .custom_feeds
                    .iter()
                    .map(|c| (Some(c.id.clone()), c.name.clone().into())),
            );

        let pills = h_flex()
            .id("gaming-source-strip")
            .flex_1()
            .min_w_0()
            .h_auto()
            .overflow_x_scrollbar()
            .items_center()
            .gap_1p5()
            .children(sources.enumerate().map(|(ix, (target, label))| {
                let active = self.gaming.selected_source.as_deref() == target.as_deref();
                let dot_color = target.as_deref().map(source_dot_color);
                tonal_pill_surface(eid(format!("gaming-source-pill-{ix}")), active, primary, cx)
                    .flex_shrink_0()
                    .when_some(dot_color, |pill, color| pill.child(status_dot(7., color)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.gaming.selected_source != target {
                            this.gaming.selected_source = target.clone();
                            this.gaming.reset_pagination();
                            cx.notify();
                        }
                    }))
            }));

        row_between()
            .debug_selector(|| "news-gaming-toolbar".into())
            .gap_2()
            .child(pills)
            .when(self.embedded, |row| {
                row.child(self.render_trailing_controls(window, cx))
            })
            .into_any_element()
    }

    pub(super) fn update_gaming_config(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut NewsFeedsConfig),
    ) {
        let mut next = self.gaming.config.clone();
        f(&mut next);
        self.save_config_and_reload(next, window, cx);
    }

    pub(super) fn save_config_and_reload(
        &mut self,
        cfg: NewsFeedsConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gaming.config = cfg.clone();
        self.gaming.reset_pagination();
        let task = spawn_blocking_task(cx, move |b| b.save_news_feeds_config(cfg));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load_gaming_news(false, window, cx);
                });
            }
        })
        .detach();
        cx.notify();
    }
}
