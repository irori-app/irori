//! Stores -> News tab: unified My games patch notes and announcements feed.
//! Loads lazily on first visit, reads disk cache off the UI thread first, and
//! fetches stale apps in paced batches without background polling.

use irori_services_discover::DiscoverServiceExt as _;
mod gaming_cards;
mod gaming_news;
mod my_games;
mod my_games_list;
mod my_games_toolbar;
mod reader;
mod reader_my_games;
mod releases;
mod sources_dialog;
#[cfg(test)]
mod tests;
mod widgets;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, NavigationDirection,
    ParentElement as _, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, hsla, px,
    rems,
};
use irori_services::Backend;
use irori_services_discover::{NewsBadge, NewsFeedSnapshot, NewsScope, NewsState};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::components::{PillTone, pill_div, status_banner};
use irori_ui::i18n::t;
use irori_ui::rich_text::NewsVideoHost;
use irori_ui::theme::UiColors;
use irori_ui::{BackendTask, backend, models};

use self::gaming_news::GamingNewsState;
use self::my_games::MyGamesState;
use self::releases::ReleasesState;
use self::widgets::{icon_btn, pill_btn};
use crate::common::{capsule_input, notify_info, row_between, segmented_pill, segmented_track};

/// Sub-sections inside `Stores -> News`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NewsSubTab {
    #[default]
    MyGames,
    GamingNews,
    Releases,
}

pub(crate) const NEWS_IMAGE_CACHE_CAPACITY: usize = 24;
pub(crate) const MAX_NEWS_IMAGE_CACHE: usize = 40;

pub(crate) fn image_cache_capacity_for(visible_cards: usize) -> usize {
    visible_cards
        .saturating_add(16)
        .clamp(NEWS_IMAGE_CACHE_CAPACITY, MAX_NEWS_IMAGE_CACHE)
}

pub(crate) fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Show or hide the Stores page's News tab (`iroriNews`).
pub fn set_news_shown(shown: bool, window: &mut Window, cx: &mut App) {
    crate::common::backend_op(cx, move |b| b.settings.update_app(|s| s.news = shown));
    notify_info(
        if shown {
            t("manage.news.shown_notice")
        } else {
            t("manage.news.hidden_notice")
        },
        window,
        cx,
    );
}

pub(super) fn spawn_blocking_task<T: Send + 'static>(
    cx: &App,
    f: impl FnOnce(&Backend) -> T + Send + 'static,
) -> BackendTask<anyhow::Result<T>> {
    let b = backend(cx);
    let worker = b.clone();
    irori_ui::run(cx, async move {
        b.spawn_blocking(move || f(&worker))
            .await
            .map_err(anyhow::Error::from)
    })
}

pub(crate) fn badge_style(badge: NewsBadge, cx: &App) -> (Hsla, SharedString) {
    let c = UiColors::of(cx);
    let dark = cx.theme().mode.is_dark();
    match badge {
        NewsBadge::PatchNotes => (c.success, t("manage.news.filter.patches")),
        NewsBadge::Update => (
            if dark {
                hsla(184. / 360., 0.65, 0.58, 1.0)
            } else {
                hsla(184. / 360., 0.78, 0.31, 1.0)
            },
            t("manage.news.badge.update"),
        ),
        NewsBadge::DevBlog => (c.info, t("manage.news.badge.dev_blog")),
        NewsBadge::News => (c.info, t("manage.news.filter.news")),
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

pub(crate) fn tonal_badge(label: impl Into<SharedString>, tone: Hsla, cx: &App) -> Div {
    pill_div(label.into(), PillTone::Custom(tone), None, false, cx)
}

pub(crate) fn notice_strip(
    icon: IconName,
    tone: Hsla,
    message: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    status_banner(
        ElementId::Name("news-notice".into()),
        icon,
        PillTone::Custom(tone),
        message.into(),
        None,
        cx,
    )
}

pub(super) fn feed_notice(
    error: Option<&SharedString>,
    err_prefix: SharedString,
    rate_limited: bool,
    offline: bool,
    cx: &App,
) -> Option<AnyElement> {
    let c = UiColors::of(cx);
    let (icon, tone, msg): (_, _, SharedString) = if let Some(err) = error {
        (
            IconName::CircleAlert,
            c.danger,
            format!("{err_prefix} {err}").into(),
        )
    } else if rate_limited {
        (IconName::Clock, c.warning, t("manage.news.rate_limited"))
    } else if offline {
        (IconName::WifiOff, c.info, t("manage.news.offline_cached"))
    } else {
        return None;
    };
    Some(notice_strip(icon, tone, msg, cx))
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
        Self::build_inner(false, true, window, cx)
    }

    #[cfg(test)]
    pub(crate) fn new_offline_for_test(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build_inner(false, false, window, cx)
    }

    pub fn embedded(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build_inner(true, true, window, cx)
    }

    fn on_input_change(
        entity: &Entity<InputState>,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, String) + 'static,
    ) -> Subscription {
        cx.subscribe(entity, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                f(this, input.read(cx).value().to_string());
                cx.notify();
            }
        })
    }

    fn build_inner(
        embedded: bool,
        auto_load: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
                this.reload_cached_my_games(window, cx)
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
            Self::on_input_change(&search, cx, |this, q| {
                this.my_games.query = q;
                this.my_games.sync_selection(&this.news_state);
            }),
            Self::on_input_change(&gaming_search, cx, |this, q| {
                this.gaming.query = q;
                this.gaming.reset_pagination();
            }),
            Self::on_input_change(&releases_search, cx, |this, q| this.releases.query = q),
        ];

        let zero = || Rc::new(Cell::new(px(0.)));
        let mut section = Self {
            embedded,
            subtab: NewsSubTab::MyGames,
            news_state: NewsState::default(),
            my_games: MyGamesState {
                hide_promos: m.settings.read(cx).app.news_hide_promos,
                ..MyGamesState::default()
            },
            gaming: GamingNewsState::default(),
            releases: ReleasesState::default(),
            search,
            gaming_search,
            releases_search,
            body_width: zero(),
            reader_width: zero(),
            grid_width: zero(),
            releases_width: zero(),
            my_games_reader_scroll: ScrollHandle::new(),
            gaming_reader_scroll: ScrollHandle::new(),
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
        if auto_load {
            section.load_my_games(false, window, cx);
        }
        section
    }

    fn subtab_switcher(subtab: NewsSubTab, weak: WeakEntity<Self>, cx: &App) -> AnyElement {
        let primary = UiColors::of(cx).primary;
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
        segmented_track(cx)
            .id("news-subtabs")
            .flex_wrap()
            .children(subtabs.into_iter().map(|(target, id, icon, label)| {
                let weak = weak.clone();
                segmented_pill(id, subtab == target, primary, cx)
                    .child(Icon::new(icon).xsmall())
                    .child(label)
                    .on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.select_subtab(target, window, cx));
                    })
            }))
            .into_any_element()
    }

    pub(crate) fn render_hub_subtabs(entity: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        vec![Self::subtab_switcher(
            entity.read(cx).subtab,
            entity.downgrade(),
            cx,
        )]
    }

    pub(super) fn select_subtab(
        &mut self,
        target: NewsSubTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.subtab == target {
            if target == NewsSubTab::GamingNews && self.gaming.selected_article.is_some() {
                self.close_gaming_article(window, cx);
            }
            return;
        }
        self.news_video
            .update(cx, |host, cx| host.stop(Some(window), cx));
        match self.subtab {
            NewsSubTab::MyGames => {
                self.load_gen = self.load_gen.wrapping_add(1);
                self.my_games.clear_cached_state();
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
    }

    pub(super) fn render_trailing_controls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subtab = self.subtab;
        let (search_entity, refreshing) = match subtab {
            NewsSubTab::MyGames => (&self.search, self.my_games.refreshing),
            NewsSubTab::GamingNews => (&self.gaming_search, self.gaming.refreshing),
            NewsSubTab::Releases => (&self.releases_search, self.releases.refreshing),
        };
        let search_icon = Icon::new(IconName::Search)
            .small()
            .text_color(UiColors::of(cx).muted)
            .into_any_element();
        let search_box = div().w(rems(13.)).min_w_0().child(capsule_input(
            search_entity,
            Some(search_icon),
            true,
            true,
            window,
            cx,
        ));
        let refresh_btn = icon_btn(
            "news-header-refresh",
            IconName::RefreshCw,
            t("manage.news.refresh"),
        )
        .loading(refreshing)
        .on_click(cx.listener(move |this, _, window, cx| match subtab {
            NewsSubTab::MyGames => this.load_my_games(true, window, cx),
            NewsSubTab::GamingNews => this.load_gaming_news(true, window, cx),
            NewsSubTab::Releases => this.load_releases(true, window, cx),
        }));
        let sources_btn = (subtab == NewsSubTab::GamingNews).then(|| {
            pill_btn(
                "gaming-sources-btn",
                IconName::Radio,
                t("manage.news.gaming.sources"),
                false,
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_sources_dialog(window, cx)))
        });
        let filter_btn =
            (subtab == NewsSubTab::MyGames).then(|| self.render_my_games_filter_btn(cx));

        h_flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .children(sources_btn)
            .child(search_box)
            .children(filter_btn)
            .child(refresh_btn)
            .into_any_element()
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.my_games.clear_cached_state();
        self.gaming.clear_cached_state();
        self.releases.clear_cached_state();
    }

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

    pub(crate) fn reload_cached_my_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.my_games.scope.clone();
        let categories = Arc::clone(&models(cx).library.read(cx).categories);
        let expected_scope = scope.clone();
        let task = spawn_blocking_task(cx, move |b| b.cached_news_feed(&scope, &categories));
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
        let mark_visit = !std::mem::replace(&mut self.visit_marked, true);
        self.my_games.refreshing = true;
        self.my_games.error = None;
        self.my_games.initial_loading |= !self.my_games.loaded;
        cx.notify();

        let (cache_scope, cache_cats) = (scope.clone(), Arc::clone(&categories));
        let cache_task = spawn_blocking_task(cx, move |b| {
            (
                b.cached_news_feed(&cache_scope, &cache_cats),
                mark_visit.then(|| b.ensure_news_watermark()),
            )
        });
        let b = backend(cx);
        let refresh_task = irori_ui::run(cx, async move {
            b.refresh_news_feed(&scope, &categories, force).await
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok((cached, state)) = cache_task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.load_gen == generation {
                        if let Some(st) = state {
                            this.my_games.session_last_visited_at = st.last_visited_at;
                            this.news_state = st;
                        }
                        this.apply_my_games_snapshot(cached, true);
                        cx.notify();
                    }
                });
            }
            let refreshed = refresh_task.await;
            let _ = this.update(cx, |this, cx| {
                if this.load_gen == generation {
                    this.my_games.refreshing = false;
                    this.my_games.initial_loading = false;
                    match refreshed {
                        Ok(snap) => {
                            this.my_games.error = None;
                            this.apply_my_games_snapshot(snap, true);
                        }
                        Err(e) => this.my_games.error = Some(format!("{e:#}").into()),
                    }
                    cx.notify();
                }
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

    pub(super) fn set_update_read(&mut self, gid: &str, read: bool, cx: &mut Context<Self>) {
        let changed = if read {
            self.news_state.mark_update_read(gid)
        } else {
            self.news_state.mark_update_unread(gid)
        };
        if changed {
            let owned = gid.to_owned();
            crate::common::backend_op(cx, move |b| {
                let _ = if read {
                    b.mark_update_read(&owned)
                } else {
                    b.mark_update_unread(&owned)
                };
            });
            cx.notify();
        }
    }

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
            for (input, placeholder) in [
                (&self.search, t("manage.news.filter_games")),
                (&self.gaming_search, t("manage.news.gaming.search")),
                (&self.releases_search, t("manage.news.releases.search")),
            ] {
                input.update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            }
        }
        let subtab = self.subtab;
        let standalone_header = (!self.embedded).then(|| {
            let in_gaming_reader =
                subtab == NewsSubTab::GamingNews && self.gaming.selected_article.is_some();
            row_between()
                .debug_selector(|| "news-unified-header".into())
                .flex_shrink_0()
                .flex_wrap()
                .gap_2()
                .child(Self::subtab_switcher(subtab, cx.entity().downgrade(), cx))
                .children((!in_gaming_reader).then(|| self.render_trailing_controls(window, cx)))
        });

        let active_body = match subtab {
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
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| {
                    if this.subtab == NewsSubTab::GamingNews
                        && this.gaming.selected_article.is_some()
                    {
                        this.close_gaming_article(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| {
                    if this.reopen_forward_gaming_article(window, cx) {
                        cx.stop_propagation();
                    }
                }),
            )
            .image_cache(self.images.clone())
            .children(standalone_header)
            .child(div().flex_1().min_h_0().w_full().child(active_body))
    }
}

#[cfg(test)]
impl NewsSection {
    pub(crate) fn subtab_for_test(&self) -> NewsSubTab {
        self.subtab
    }

    pub(crate) fn select_subtab_offline_for_test(
        &mut self,
        target: NewsSubTab,
        cx: &mut Context<Self>,
    ) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.gaming.bump_load_gen_for_test();
        self.releases.load_gen = self.releases.load_gen.wrapping_add(1);
        self.subtab = target;
        cx.notify();
    }

    pub(crate) fn seed_my_games_for_test(
        &mut self,
        entries: Vec<irori_services_discover::GameNewsEntry>,
        cx: &mut Context<Self>,
    ) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.my_games.refreshing = false;
        self.my_games.initial_loading = false;
        self.my_games.loaded = true;
        self.my_games.snapshot = NewsFeedSnapshot {
            entries,
            last_visited_at: 0,
            offline: false,
            rate_limited: false,
            total_games: 1,
            resolved_apps: 1,
        };
        self.my_games.sync_selection(&self.news_state);
        cx.notify();
    }

    pub(crate) fn seed_gaming_news_for_test(
        &mut self,
        articles: Vec<irori_services_discover::FeedArticle>,
        selected: Option<(
            irori_services_discover::FeedArticle,
            irori_services_discover::ArticleContent,
        )>,
        cx: &mut Context<Self>,
    ) {
        self.gaming.loaded = true;
        self.gaming.initial_loading = false;
        self.gaming.refreshing = false;
        self.gaming.articles = articles;
        if let Some((article, content)) = selected {
            self.gaming.selected_article = Some(article);
            self.gaming.reader_content = Some(content);
            self.gaming.reader_loading = false;
        } else {
            self.gaming.selected_article = None;
            self.gaming.reader_content = None;
        }
        cx.notify();
    }

    pub(crate) fn seed_releases_for_test(
        &mut self,
        snap: irori_services_discover::ReleasesSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.releases.apply_snapshot(snap);
        self.releases.loaded = true;
        self.releases.initial_loading = false;
        self.releases.refreshing = false;
        cx.notify();
    }

    pub(crate) fn open_sources_dialog_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sources_dialog(window, cx);
    }
}
