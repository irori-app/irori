//! Stores -> News tab: unified My games patch notes and announcements feed.
//! Loads lazily on first visit, reads disk cache off the UI thread first, and
//! fetches stale apps in paced batches without background polling.

mod gaming_cards;
mod gaming_news;
mod my_games;
mod my_games_list;
mod my_games_toolbar;
mod reader;
mod reader_my_games;
mod reader_sidebar;
mod releases;
mod sources_dialog;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, hsla, px, rems,
};
use irori_services::{NewsBadge, NewsFeedSnapshot, NewsScope, NewsState};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::i18n::t;
use irori_ui::rich_text::NewsVideoHost;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::{backend, models};

use self::gaming_news::GamingNewsState;
use self::my_games::MyGamesState;
use self::releases::ReleasesState;
use crate::common::{capsule_input, notify_info, segmented_pill, segmented_track};

/// Sub-sections inside `Stores -> News`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NewsSubTab {
    #[default]
    MyGames,
    GamingNews,
    Releases,
}

/// Base image cache capacity for Steam CDN banners and covers inside News.
pub(crate) const NEWS_IMAGE_CACHE_CAPACITY: usize = 24;
/// Upper bound for dynamic image cache growth across virtualized News grids.
pub(crate) const MAX_NEWS_IMAGE_CACHE: usize = 40;

/// Compute bounded LRU image cache capacity so mounted cards never evict each
/// other within the same paint pass.
pub(crate) fn image_cache_capacity_for(visible_cards: usize) -> usize {
    visible_cards
        .saturating_add(16)
        .clamp(NEWS_IMAGE_CACHE_CAPACITY, MAX_NEWS_IMAGE_CACHE)
}

/// Current Unix timestamp in seconds.
pub(crate) fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Show or hide the Stores page's News tab (`iroriNews`).
pub fn set_news_shown(shown: bool, window: &mut Window, cx: &mut App) {
    crate::common::backend_op(cx, move |b| b.settings.update_app(|s| s.news = shown));
    let message = if shown {
        t("manage.news.shown_notice")
    } else {
        t("manage.news.hidden_notice")
    };
    notify_info(message, window, cx);
}

/// Visual tone and sentence-case localized label for a [`NewsBadge`].
pub(crate) fn badge_style(badge: NewsBadge, cx: &App) -> (Hsla, SharedString) {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    match badge {
        NewsBadge::PatchNotes => (theme.success, t("manage.news.filter.patches")),
        NewsBadge::Update => (
            if dark {
                hsla(184. / 360., 0.65, 0.58, 1.0)
            } else {
                hsla(184. / 360., 0.78, 0.31, 1.0)
            },
            t("manage.news.badge.update"),
        ),
        NewsBadge::DevBlog => (theme.info, t("manage.news.badge.dev_blog")),
        NewsBadge::News => (theme.info, t("manage.news.filter.news")),
        NewsBadge::Promo => (
            if dark {
                hsla(272. / 360., 0.88, 0.76, 1.0)
            } else {
                hsla(268. / 360., 0.58, 0.56, 1.0)
            },
            t("manage.news.filter.promo"),
        ),
    }
}

/// Translucent tonal capsule badge (`tone.opacity(0.14)` fill, `0.42` hairline
/// border, contrast-checked ink) shared across News cards, readers, and headers.
pub(crate) fn tonal_badge(label: impl Into<SharedString>, tone: Hsla, cx: &App) -> Div {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    div()
        .flex_shrink_0()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(tone.opacity(0.14))
        .border_1()
        .border_color(tone.opacity(0.42))
        .text_xs()
        .font_medium()
        .text_color(fg)
        .child(label.into())
}

/// Compact hairline translucent status banner for offline, rate-limit, or
/// partial-failure notices inside News sub-views.
pub(crate) fn notice_strip(
    icon: IconName,
    tone: Hsla,
    message: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .w_full()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px_3()
        .py_1p5()
        .rounded(theme.radius)
        .bg(tone.opacity(0.10))
        .border_1()
        .border_color(tone.opacity(0.32))
        .child(Icon::new(icon).xsmall().text_color(fg))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(fg)
                .child(message.into()),
        )
        .into_any_element()
}

/// Unified News hub mounted inside `StoresView` when `iroriNews` is enabled.
pub struct NewsSection {
    embedded: bool,
    pub(crate) subtab: NewsSubTab,
    pub(crate) news_state: NewsState,
    pub(crate) my_games: MyGamesState,
    pub(crate) gaming: GamingNewsState,
    pub(crate) releases: ReleasesState,
    pub(crate) search: Entity<InputState>,
    pub(crate) gaming_search: Entity<InputState>,
    pub(crate) releases_search: Entity<InputState>,
    pub(crate) body_width: Rc<Cell<Pixels>>,
    pub(crate) reader_width: Rc<Cell<Pixels>>,
    pub(crate) grid_width: Rc<Cell<Pixels>>,
    pub(crate) releases_width: Rc<Cell<Pixels>>,
    pub(crate) my_games_reader_scroll: ScrollHandle,
    pub(crate) gaming_reader_scroll: ScrollHandle,
    pub(crate) gaming_scroll: UniformListScrollHandle,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) images: Entity<LruImageCache>,
    pub(crate) news_video: Entity<NewsVideoHost>,
    image_cache_capacity: usize,
    pub(crate) load_gen: u64,
    visit_marked: bool,
    language: irori_ui::i18n::LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl NewsSection {
    #[cfg(test)]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(false, window, cx)
    }

    pub fn embedded(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(true, window, cx)
    }

    fn build(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.news.filter_games")));
        let gaming_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.news.gaming.search")));
        let releases_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.news.releases.search")));
        let news_video = cx.new(NewsVideoHost::new);
        let m = models(cx).clone();
        let subscriptions = vec![
            cx.observe(&news_video, |_, _, cx| cx.notify()),
            cx.observe_in(&m.library, window, |this, _, window, cx| {
                this.reload_cached_my_games(window, cx);
                if this.gaming.loaded || this.subtab == NewsSubTab::GamingNews {
                    this.rebuild_gaming_library_matches(cx);
                }
                if this.releases.loaded || this.subtab == NewsSubTab::Releases {
                    this.refresh_owned_steam_map(window, cx);
                }
            }),
            cx.observe_in(&m.news, window, |this, _, window, cx| {
                this.reload_cached_my_games(window, cx);
            }),
            cx.observe(&m.statuses, |_, _, cx| cx.notify()),
            cx.observe(&m.accounts, |_, _, cx| cx.notify()),
            cx.observe(&art_store(cx), |_, _, cx| cx.notify()),
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let hide_promos = settings.read(cx).app.news_hide_promos;
                if this.my_games.hide_promos != hide_promos {
                    this.my_games.hide_promos = hide_promos;
                    this.my_games.sync_selection(&this.news_state);
                }
                if this.releases.loaded || this.subtab == NewsSubTab::Releases {
                    this.refresh_owned_steam_map(window, cx);
                }
                cx.notify();
            }),
            cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.my_games.query = input.read(cx).value().to_string();
                    this.my_games.sync_selection(&this.news_state);
                    cx.notify();
                }
            }),
            cx.subscribe(&gaming_search, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.gaming.query = input.read(cx).value().to_string();
                    this.gaming.reset_pagination(&this.gaming_scroll);
                    cx.notify();
                }
            }),
            cx.subscribe(&releases_search, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.releases.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];

        let my_games = MyGamesState {
            hide_promos: m.settings.read(cx).app.news_hide_promos,
            ..MyGamesState::default()
        };
        let mut section = Self {
            embedded,
            subtab: NewsSubTab::MyGames,
            news_state: NewsState::default(),
            my_games,
            gaming: GamingNewsState::default(),
            releases: ReleasesState::default(),
            search,
            gaming_search,
            releases_search,
            body_width: Rc::new(Cell::new(px(0.))),
            reader_width: Rc::new(Cell::new(px(0.))),
            grid_width: Rc::new(Cell::new(px(0.))),
            releases_width: Rc::new(Cell::new(px(0.))),
            my_games_reader_scroll: ScrollHandle::new(),
            gaming_reader_scroll: ScrollHandle::new(),
            gaming_scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            images: LruImageCache::with_budget(
                NEWS_IMAGE_CACHE_CAPACITY,
                STORES_IMAGE_BUDGET_BYTES,
                cx,
            ),
            news_video,
            image_cache_capacity: NEWS_IMAGE_CACHE_CAPACITY,
            load_gen: 0,
            visit_marked: false,
            language: irori_ui::i18n::LanguageStamp::new(),
            _subscriptions: subscriptions,
        };
        section.load_my_games(false, window, cx);
        section
    }

    /// Switcher track rendered in Row 1 of the Stores hub bar when News is active.
    pub(crate) fn render_hub_subtabs(entity: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        let subtab = entity.read(cx).subtab;
        let primary = cx.theme().primary;
        let subtabs = [
            (
                NewsSubTab::MyGames,
                "news-subtab-my-games",
                IconName::Gamepad2,
                t("manage.news.subtab.my_games"),
            ),
            (
                NewsSubTab::GamingNews,
                "news-subtab-gaming",
                IconName::Newspaper,
                t("manage.news.subtab.gaming"),
            ),
            (
                NewsSubTab::Releases,
                "news-subtab-releases",
                IconName::CalendarDays,
                t("manage.news.subtab.releases"),
            ),
        ];
        let weak = entity.downgrade();
        let switcher =
            segmented_track(cx)
                .id("news-subtabs")
                .flex_wrap()
                .children(subtabs.into_iter().map(|(target, id, icon, label)| {
                    let weak = weak.clone();
                    segmented_pill(id, subtab == target, primary, cx)
                        .child(Icon::new(icon).xsmall())
                        .child(label)
                        .on_click(move |_, window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.select_subtab(target, window, cx);
                            });
                        })
                }));
        vec![switcher.into_any_element()]
    }

    pub(super) fn select_subtab(
        &mut self,
        target: NewsSubTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.subtab != target {
            self.news_video
                .update(cx, |host, cx| host.stop(Some(window), cx));
            match self.subtab {
                NewsSubTab::MyGames => {
                    self.load_gen = self.load_gen.wrapping_add(1);
                    self.my_games.snapshot = NewsFeedSnapshot::default();
                    self.my_games.loaded = false;
                    self.my_games.initial_loading = false;
                    self.my_games.refreshing = false;
                }
                NewsSubTab::GamingNews => self.gaming.clear_cached_state(),
                NewsSubTab::Releases => self.releases.clear_cached_state(),
            }
            self.images
                .update(cx, |images, cx| images.clear(Some(window), cx));
            irori_ui::rich_text::clear_caches();
            irori_ui::rich_text::clear_image_caches_in(window, cx);
            irori_core::util::release_freed_memory();

            self.subtab = target;
            match target {
                NewsSubTab::MyGames => self.load_my_games(false, window, cx),
                NewsSubTab::GamingNews => self.load_gaming_news(false, window, cx),
                NewsSubTab::Releases => self.load_releases(false, window, cx),
            }
            cx.notify();
        } else if target == NewsSubTab::GamingNews && self.gaming.selected_article.is_some() {
            self.close_gaming_article(window, cx);
        }
    }

    pub(super) fn render_trailing_controls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subtab = self.subtab;
        let muted = cx.theme().muted_foreground;
        let (search_entity, refreshing) = match subtab {
            NewsSubTab::MyGames => (&self.search, self.my_games.refreshing),
            NewsSubTab::GamingNews => (&self.gaming_search, self.gaming.refreshing),
            NewsSubTab::Releases => (&self.releases_search, self.releases.refreshing),
        };
        let search_icon = Icon::new(IconName::Search)
            .small()
            .text_color(muted)
            .into_any_element();
        let refresh_btn = Button::new("news-header-refresh")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::RefreshCw)
            .loading(refreshing)
            .tooltip(t("manage.news.refresh"))
            .accessibility_label(t("manage.news.refresh"))
            .on_click(cx.listener(move |this, _, window, cx| match subtab {
                NewsSubTab::MyGames => this.load_my_games(true, window, cx),
                NewsSubTab::GamingNews => this.load_gaming_news(true, window, cx),
                NewsSubTab::Releases => this.load_releases(true, window, cx),
            }));
        let sources_btn = (subtab == NewsSubTab::GamingNews).then(|| {
            Button::new("gaming-sources-btn")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Radio)
                .label(t("manage.news.gaming.sources"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_sources_dialog(window, cx);
                }))
                .into_any_element()
        });
        let filter_btn =
            (subtab == NewsSubTab::MyGames).then(|| self.render_my_games_filter_btn(cx));

        h_flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .children(sources_btn)
            .child(div().w(rems(13.)).min_w_0().child(capsule_input(
                search_entity,
                Some(search_icon),
                true,
                true,
                window,
                cx,
            )))
            .children(filter_btn)
            .child(refresh_btn)
            .into_any_element()
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.my_games.snapshot = NewsFeedSnapshot::default();
        self.my_games.loaded = false;
        self.gaming.clear_cached_state();
        self.releases.clear_cached_state();
    }

    /// Switch the library scope dropdown and reload cached + fresh posts.
    pub(crate) fn set_scope(
        &mut self,
        scope: NewsScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.my_games.scope == scope {
            return;
        }
        self.news_video
            .update(cx, |host, cx| host.stop(Some(window), cx));
        self.my_games.scope = scope;
        self.my_games.selected_gid = None;
        self.my_games.expanded_groups.clear();
        self.load_my_games(false, window, cx);
    }

    /// Reload only the disk-cached feed snapshot off the UI thread (no network).
    pub(crate) fn reload_cached_my_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.my_games.scope.clone();
        let categories = Arc::clone(&models(cx).library.read(cx).categories);
        let b = backend(cx);
        let worker = b.clone();
        let task = irori_ui::run(cx, async move {
            b.spawn_blocking(move || worker.cached_news_feed(&scope, &categories))
                .await
                .map_err(anyhow::Error::from)
        });
        let expected_scope = self.my_games.scope.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(snap) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.my_games.scope == expected_scope {
                        this.apply_my_games_snapshot(snap, false);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Load cached posts immediately off the UI thread, then refresh stale apps.
    pub(crate) fn load_my_games(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_gen = self.load_gen.wrapping_add(1);
        let generation = self.load_gen;
        let scope = self.my_games.scope.clone();
        let categories = Arc::clone(&models(cx).library.read(cx).categories);
        let should_mark_visit = !self.visit_marked;
        self.visit_marked = true;
        self.my_games.refreshing = true;
        self.my_games.error = None;
        if !self.my_games.loaded {
            self.my_games.initial_loading = true;
        }
        cx.notify();

        let b_cache = backend(cx);
        let cache_scope = scope.clone();
        let cache_cats = Arc::clone(&categories);
        let cache_task = irori_ui::run(cx, async move {
            let worker = b_cache.clone();
            b_cache
                .spawn_blocking(move || {
                    let state = if should_mark_visit {
                        Some(worker.ensure_news_watermark())
                    } else {
                        None
                    };
                    let snap = worker.cached_news_feed(&cache_scope, &cache_cats);
                    (snap, state)
                })
                .await
                .map_err(anyhow::Error::from)
        });

        let b_refresh = backend(cx);
        let refresh_task = irori_ui::run(cx, async move {
            b_refresh
                .refresh_news_feed(&scope, &categories, force)
                .await
        });

        cx.spawn_in(window, async move |this, cx| {
            if let Ok((cached, state)) = cache_task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.load_gen != generation {
                        return;
                    }
                    if let Some(st) = state {
                        this.news_state = st;
                        this.my_games.session_last_visited_at = this.news_state.last_visited_at;
                    }
                    this.apply_my_games_snapshot(cached, true);
                    cx.notify();
                });
            }

            let refreshed = refresh_task.await;
            let _ = this.update(cx, |this, cx| {
                if this.load_gen != generation {
                    return;
                }
                this.my_games.refreshing = false;
                this.my_games.initial_loading = false;
                match refreshed {
                    Ok(snap) => {
                        this.my_games.error = None;
                        this.apply_my_games_snapshot(snap, true);
                    }
                    Err(e) => {
                        this.my_games.error = Some(format!("{e:#}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_my_games_snapshot(&mut self, snap: NewsFeedSnapshot, keep_session_visit: bool) {
        if !keep_session_visit && !self.my_games.loaded {
            self.my_games.session_last_visited_at = snap.last_visited_at;
            if self.news_state.last_visited_at == 0 {
                self.news_state.last_visited_at = snap.last_visited_at;
            }
        }
        self.my_games.loaded = true;
        self.my_games.snapshot = snap;
        self.my_games.sync_selection(&self.news_state);
    }

    /// Mark one announcement GID as read both locally and on disk.
    pub(crate) fn mark_update_read(&mut self, gid: &str, cx: &mut Context<Self>) {
        if self.news_state.mark_update_read(gid) {
            let owned = gid.to_owned();
            crate::common::backend_op(cx, move |b| {
                let _ = b.mark_update_read(&owned);
            });
            cx.notify();
        }
    }

    /// Mark one announcement GID as unread both locally and on disk.
    pub(crate) fn mark_update_unread(&mut self, gid: &str, cx: &mut Context<Self>) {
        if self.news_state.mark_update_unread(gid) {
            let owned = gid.to_owned();
            crate::common::backend_op(cx, move |b| {
                let _ = b.mark_update_unread(&owned);
            });
            cx.notify();
        }
    }

    /// Mark every currently visible post read by advancing the watermark.
    pub(crate) fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let now = now_unix();
        self.news_state.mark_all_updates_read(now);
        self.my_games.session_last_visited_at = now;
        self.my_games.unread_only = false;
        self.my_games.sync_selection(&self.news_state);
        crate::common::backend_op(cx, |b| {
            let _ = b.mark_all_updates_read();
        });
        cx.notify();
    }

    /// Resize the News image cache when the mounted card count exceeds the
    /// current capacity so thumbnails do not thrash within one frame.
    pub(crate) fn sync_image_cache_capacity(
        &mut self,
        visible_cards: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let capacity = image_cache_capacity_for(visible_cards);
        if capacity != self.image_cache_capacity {
            self.image_cache_capacity = capacity;
            self.images.update(cx, |images, cx| {
                images.set_capacity(capacity, Some(window), cx)
            });
        }
    }
}

impl Render for NewsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            self.search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.news.filter_games"), window, cx);
            });
            self.gaming_search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.news.gaming.search"), window, cx);
            });
            self.releases_search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.news.releases.search"), window, cx);
            });
        }
        let subtab = self.subtab;
        let primary = cx.theme().primary;

        let standalone_header = (!self.embedded).then(|| {
            let subtabs = [
                (
                    NewsSubTab::MyGames,
                    "news-subtab-my-games",
                    IconName::Gamepad2,
                    t("manage.news.subtab.my_games"),
                ),
                (
                    NewsSubTab::GamingNews,
                    "news-subtab-gaming",
                    IconName::Newspaper,
                    t("manage.news.subtab.gaming"),
                ),
                (
                    NewsSubTab::Releases,
                    "news-subtab-releases",
                    IconName::CalendarDays,
                    t("manage.news.subtab.releases"),
                ),
            ];
            let switcher = segmented_track(cx).id("news-subtabs").flex_wrap().children(
                subtabs.into_iter().map(|(target, id, icon, label)| {
                    segmented_pill(id, subtab == target, primary, cx)
                        .child(Icon::new(icon).xsmall())
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_subtab(target, window, cx);
                        }))
                }),
            );
            let in_gaming_reader =
                subtab == NewsSubTab::GamingNews && self.gaming.selected_article.is_some();
            let trailing_controls =
                (!in_gaming_reader).then(|| self.render_trailing_controls(window, cx));
            h_flex()
                .debug_selector(|| "news-unified-header".into())
                .flex_shrink_0()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(switcher)
                .children(trailing_controls)
        });

        let active_body = match self.subtab {
            NewsSubTab::MyGames => self.render_my_games(window, cx),
            NewsSubTab::GamingNews => self.render_gaming_news(window, cx),
            NewsSubTab::Releases => self.render_releases(window, cx),
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && this.subtab == NewsSubTab::GamingNews
                    && this.gaming.selected_article.is_some()
                {
                    this.close_gaming_article(window, cx);
                    cx.stop_propagation();
                }
            }))
            .image_cache(self.images.clone())
            .children(standalone_header)
            .child(div().flex_1().min_h_0().w_full().child(active_body))
    }
}
