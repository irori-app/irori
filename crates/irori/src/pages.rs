//! Route -> view mapping with 100% event-driven page and cache eviction.
//!
//! `LibraryView` stays mounted while the window is open so scroll position and
//! filters survive. Secondary pages (`Stores`, `Settings`, `Downloads`) are
//! evicted on route leave, window minimize/hide, and game launch while
//! preserving lightweight tab/section/filter metadata; `DownloadsView` is never
//! evicted while any download/install/countdown is active, and `SettingsView`
//! is never evicted while a backup/cleanup/preview/runtime install is active.

use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, Focusable as _, Subscription, Window,
};
use irori_ui::Route;

#[cfg(not(feature = "feature-stats"))]
struct UnavailableFeatureView {
    icon: gpui_kit::assets::IconName,
    title_key: &'static str,
}

#[cfg(not(feature = "feature-stats"))]
impl gpui_kit::Render for UnavailableFeatureView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        irori_ui::components::EmptyState::new(self.icon, irori_ui::i18n::t(self.title_key))
    }
}

#[derive(Default)]
pub struct Pages {
    current: Option<(Route, AnyView)>,
    addon_page: Option<(String, AnyView)>,
    downloads: Option<Entity<irori_downloads::DownloadsView>>,
    downloads_memory: Option<irori_downloads::DownloadsMemory>,
    stores: Option<Entity<irori_manage::StoresView>>,
    stores_memory: Option<irori_manage::StoresMemory>,
    settings: Option<Entity<irori_settings::SettingsView>>,
    settings_memory: Option<irori_settings::SettingsMemory>,
    library: Option<Entity<irori_library::LibraryView>>,
    /// Subscription to the current game page (replaced with the page).
    game_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

/// Top-level cached page bucket used to decide when a route switch leaves a
/// long-lived view (so switching between Settings sub-sections stays in
/// `PageBucket::Settings` instead of evicting Settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageBucket {
    Library,
    Downloads,
    Stores,
    Settings,
    Other,
}

fn page_bucket(route: &Route) -> PageBucket {
    match route {
        Route::Library => PageBucket::Library,
        Route::Downloads => PageBucket::Downloads,
        Route::Stores => PageBucket::Stores,
        Route::Settings(section)
            if matches!(section.as_ref(), "accounts" | "account" | "login") =>
        {
            PageBucket::Stores
        }
        Route::Settings(_) | Route::WineManager | Route::WinePrefix(_) | Route::Emulators => {
            PageBucket::Settings
        }
        _ => PageBucket::Other,
    }
}

/// Pure eviction policy decision for a cached secondary bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EvictionPlan {
    evict_stores: bool,
    evict_settings: bool,
    evict_downloads: bool,
}

fn eviction_plan(active: PageBucket, settings_busy: bool, downloads_busy: bool) -> EvictionPlan {
    EvictionPlan {
        evict_stores: active != PageBucket::Stores,
        evict_settings: active != PageBucket::Settings && !settings_busy,
        evict_downloads: active != PageBucket::Downloads && !downloads_busy,
    }
}

fn settings_busy(settings: &Entity<irori_settings::SettingsView>, cx: &App) -> bool {
    #[cfg(feature = "feature-emulators")]
    let engine_ops = irori_emulators::has_active_engine_ops(cx);
    #[cfg(not(feature = "feature-emulators"))]
    let engine_ops = false;
    settings.read(cx).has_active_work(cx) || engine_ops
}

fn clear_media_caches(window: &mut Window, cx: &mut App) {
    irori_ui::rich_text::clear_caches();
    irori_ui::rich_text::clear_image_caches_in(window, cx);
    irori_ui::surface::clear_backdrop_cache_in(window, cx);
}

fn clear_steam_and_anticheat() {
    #[cfg(feature = "store-steam")]
    if let Some(steam) = crate::stores::STEAM.get() {
        steam.clear_details_cache();
    }
    irori_extras::anticheat::clear_cache();
}

fn clear_store_auxiliary_caches(window: &mut Window, cx: &mut App) {
    #[cfg(feature = "feature-discover")]
    irori_discover::clear_deals_cache(cx);
    #[cfg(feature = "feature-extensions")]
    irori_extensions_ui::trial_bar::clear_idle_catalog_cache(cx);
    #[cfg(feature = "store-recomp")]
    if let Some(recomp) = crate::stores::RECOMP.get() {
        recomp.clear_catalog_cache();
    }
    clear_media_caches(window, cx);
    irori_ui::components::clear_wordmark_cache(cx);
    irori_ui::components::clear_system_logo_cache(cx);
    irori_ui::backend(cx).clear_volatile_caches();
    irori_extras::anticheat::clear_cache();
}

impl Pages {
    pub fn view<V: 'static>(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyView {
        if let Some((r, v)) = &self.current
            && r == route
        {
            return v.clone();
        }
        let prev = self.current.as_ref().map(|(r, _)| r.clone());
        if let Some(prev_route) = &prev {
            self.on_leave(prev_route, route, window, cx);
        }
        let view = self.build(route, window, cx);
        self.current = Some((route.clone(), view.clone()));
        if prev.is_some() {
            cx.defer(|cx| crate::tray_hide::sweep_executors(cx, "route_leave"));
        }
        view
    }

    /// Friends holds a live conversation. Never keep it mounted behind an addon
    /// or while the main window is hidden.
    pub fn clear_friends_view(&mut self) {
        if matches!(self.current, Some((Route::Friends, _))) {
            self.current = None;
        }
    }

    pub fn addon_view(
        &mut self,
        entry: &irori_ui::hooks::AddonSidebarEntry,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        if let Some((id, view)) = &self.addon_page
            && id == &entry.ext_id
        {
            return view.clone();
        }
        let view = (entry.render_page)(window, cx);
        self.addon_page = Some((entry.ext_id.clone(), view.clone()));
        view
    }

    pub fn current_addon_view(&self, ext_id: &str) -> Option<AnyView> {
        self.addon_page
            .as_ref()
            .filter(|(id, _)| id == ext_id)
            .map(|(_, view)| view.clone())
    }

    pub fn clear_addon_view(&mut self) {
        self.addon_page = None;
    }

    fn evict_stores<V: 'static>(&mut self, window: &mut Window, cx: &mut Context<V>) -> bool {
        let Some(stores) = self.stores.take() else {
            return false;
        };
        self.stores_memory = Some(stores.read(cx).snapshot_memory());
        stores.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
        drop(stores);
        clear_store_auxiliary_caches(window, cx);
        true
    }

    fn evict_settings_if_idle<V: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let Some(settings) = &self.settings else {
            return false;
        };
        settings.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
        if settings_busy(settings, cx) {
            return false;
        }
        self.settings_memory = Some(settings.read(cx).snapshot_memory());
        self.settings = None;
        irori_settings::clear_winetricks_cache();
        true
    }

    fn evict_downloads_if_idle<V: 'static>(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<V>,
    ) -> bool {
        let Some(downloads) = &self.downloads else {
            return false;
        };
        if let Some(window) = window {
            downloads.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
        }
        if downloads.read(cx).is_busy(cx) {
            return false;
        }
        self.downloads_memory = Some(downloads.read(cx).snapshot_memory());
        self.downloads = None;
        true
    }

    /// Event-driven deferred eviction for `DownloadsView`: if the user left
    /// `Route::Downloads` while a transfer was running, drop the off-route view
    /// as soon as all transfers and installs finish.
    pub fn evict_idle_downloads<V: 'static>(&mut self, cx: &mut Context<V>) {
        if self
            .current
            .as_ref()
            .is_some_and(|(r, _)| page_bucket(r) == PageBucket::Downloads)
        {
            return;
        }
        if self.evict_downloads_if_idle(None, cx) {
            cx.defer(|cx| crate::tray_hide::sweep_executors(cx, "downloads_idle"));
        }
    }

    /// Tier B event-driven eviction on window minimize/hide or game launch:
    /// evict all inactive secondary pages (respecting active-work guards),
    /// clear volatile store/backend/UI caches, and sweep all executor heaps.
    pub fn evict_for_background<V: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<V>,
        reason: &'static str,
    ) {
        self.clear_friends_view();
        let active = self
            .current
            .as_ref()
            .map_or(PageBucket::Other, |(r, _)| page_bucket(r));
        let plan = eviction_plan(
            active,
            self.settings.as_ref().is_some_and(|s| settings_busy(s, cx)),
            self.downloads
                .as_ref()
                .is_some_and(|d| d.read(cx).is_busy(cx)),
        );
        if plan.evict_stores {
            let _ = self.evict_stores(window, cx);
        }
        if plan.evict_settings {
            let _ = self.evict_settings_if_idle(window, cx);
        }
        if plan.evict_downloads {
            let _ = self.evict_downloads_if_idle(Some(window), cx);
        }
        if let Some(library) = &self.library
            && (active != PageBucket::Library || reason == "window_hidden")
        {
            library.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
        }
        #[cfg(feature = "feature-discover")]
        irori_discover::clear_deals_cache(cx);
        #[cfg(feature = "feature-extensions")]
        irori_extensions_ui::clear_volatile_caches(cx);
        #[cfg(feature = "store-steam")]
        if let Some(steam) = crate::stores::STEAM.get() {
            steam.clear_details_cache();
        }
        #[cfg(feature = "store-recomp")]
        if let Some(recomp) = crate::stores::RECOMP.get() {
            recomp.clear_catalog_cache();
        }
        clear_media_caches(window, cx);
        self.addon_page = None;
        irori_settings::clear_winetricks_cache();
        irori_ui::backend(cx).clear_volatile_caches();
        cx.defer(move |cx| crate::tray_hide::sweep_executors(cx, reason));
    }

    fn on_leave<V: 'static>(
        &mut self,
        prev: &Route,
        next: &Route,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.addon_page = None;
        let prev_bucket = page_bucket(prev);
        let next_bucket = page_bucket(next);
        if prev_bucket != next_bucket {
            match prev_bucket {
                PageBucket::Library => {
                    if let Some(library) = &self.library {
                        library.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
                    }
                    irori_ui::rich_text::clear_image_caches_in(window, cx);
                    irori_ui::surface::clear_backdrop_cache_in(window, cx);
                }
                PageBucket::Downloads => {
                    let _ = self.evict_downloads_if_idle(Some(window), cx);
                }
                PageBucket::Stores => {
                    let _ = self.evict_stores(window, cx);
                }
                PageBucket::Settings => {
                    let _ = self.evict_settings_if_idle(window, cx);
                }
                PageBucket::Other => {}
            }
        }
        if matches!(prev, Route::Game(_)) {
            self.game_subscription = None;
            clear_media_caches(window, cx);
            if matches!(next, Route::Library | Route::BigPicture) {
                clear_steam_and_anticheat();
            }
        }
        if matches!(prev, Route::BigPicture) {
            if let Some((_, view)) = &self.current
                && let Ok(bp) = view.clone().downcast::<irori_bigpicture::BigPictureView>()
            {
                bp.update(cx, |v, cx| v.clear_image_cache(window, cx));
            }
            clear_media_caches(window, cx);
            clear_steam_and_anticheat();
        }
    }

    fn build<V: 'static>(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyView {
        match route {
            Route::Library => {
                let view = match &self.library {
                    Some(v) => v.clone(),
                    None => {
                        let v = cx.new(|cx| irori_library::LibraryView::new(window, cx));
                        self._subscriptions.push(cx.subscribe_in(
                            &v,
                            window,
                            |_, _, event, window, cx| {
                                crate::routing::library_event(event, window, cx)
                            },
                        ));
                        self.library = Some(v.clone());
                        v
                    }
                };
                let focus = view.read(cx).focus_handle(cx);
                window.defer(cx, move |window, cx| focus.focus(window, cx));
                view.into()
            }
            Route::Downloads => match &self.downloads {
                Some(view) => {
                    view.update(cx, |v, cx| v.refresh_install_disks(cx));
                    view.clone().into()
                }
                None => {
                    let memory = self.downloads_memory;
                    let view = cx.new(|cx| {
                        irori_downloads::DownloadsView::new_with_memory(memory, window, cx)
                    });
                    self.downloads = Some(view.clone());
                    view.into()
                }
            },
            Route::WineManager => self.settings_view("wine-manager", window, cx),
            Route::WinePrefix(p) => irori_ui::hooks::prefix_detail_view(p.clone(), window, cx)
                .unwrap_or_else(|| self.settings_view("wine-manager", window, cx)),
            Route::Emulators => self.settings_view("emulators", window, cx),
            Route::Stores => self.stores_view(window, cx),
            #[cfg(feature = "feature-discover")]
            Route::Friends => irori_discover::friends_page(window, cx),
            #[cfg(not(feature = "feature-discover"))]
            Route::Friends => self.stores_view(window, cx),
            Route::Settings(section)
                if matches!(section.as_ref(), "accounts" | "account" | "login") =>
            {
                irori_manage::request_stores_tab("stores", cx);
                self.stores_view(window, cx)
            }
            Route::Settings(section) => {
                let section = section.clone();
                self.settings_view(&section, window, cx)
            }
            Route::Game(id) => {
                let id = id.clone();
                let page = cx.new(|cx| irori_game::GamePage::new(id, window, cx));
                self.game_subscription =
                    Some(
                        cx.subscribe_in(&page, window, |_, page, event, window, cx| {
                            crate::routing::game_event(page, event, window, cx)
                        }),
                    );
                page.into()
            }
            // Rebuilt on each visit so the numbers are fresh.
            Route::Stats => {
                #[cfg(feature = "feature-stats")]
                {
                    cx.new(|cx| irori_stats::StatsView::new(window, cx)).into()
                }
                #[cfg(not(feature = "feature-stats"))]
                {
                    cx.new(|_| UnavailableFeatureView {
                        icon: gpui_kit::assets::IconName::ChartColumn,
                        title_key: "shell.nav.stats",
                    })
                    .into()
                }
            }
            Route::YearInReview(year) => {
                let _year = *year;
                #[cfg(feature = "feature-stats")]
                {
                    cx.new(|cx| irori_stats::YearReviewView::new(_year, window, cx))
                        .into()
                }
                #[cfg(not(feature = "feature-stats"))]
                {
                    cx.new(|_| UnavailableFeatureView {
                        icon: gpui_kit::assets::IconName::Sparkles,
                        title_key: "shell.palette.year_in_review",
                    })
                    .into()
                }
            }
            Route::Onboarding => cx
                .new(|cx| irori_onboarding::OnboardingView::new(window, cx))
                .into(),
            Route::BigPicture => cx
                .new(|cx| irori_bigpicture::BigPictureView::new(window, cx))
                .into(),
            Route::GameSettings(id, section) => {
                let (id, section) = (id.clone(), section.clone());
                cx.new(|cx| irori_settings::GameSettingsView::new(id, section, window, cx))
                    .into()
            }
        }
    }

    fn stores_view<V: 'static>(&mut self, window: &mut Window, cx: &mut Context<V>) -> AnyView {
        match &self.stores {
            Some(view) => view.clone().into(),
            None => {
                let memory = self.stores_memory;
                let view =
                    cx.new(|cx| irori_manage::StoresView::new_with_memory(memory, window, cx));
                self.stores = Some(view.clone());
                view.into()
            }
        }
    }

    fn settings_view<V: 'static>(
        &mut self,
        section: &str,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyView {
        match &self.settings {
            Some(view) => {
                view.update(cx, |v, cx| v.set_section(section, window, cx));
                view.clone().into()
            }
            None => {
                let section = section.to_string().into();
                let memory = self.settings_memory;
                let view = cx.new(|cx| {
                    irori_settings::SettingsView::new_with_memory(section, memory, window, cx)
                });
                self.settings = Some(view.clone());
                view.into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_bucket_groups_equivalent_cached_routes() {
        assert_eq!(page_bucket(&Route::Library), PageBucket::Library);
        assert_eq!(page_bucket(&Route::Downloads), PageBucket::Downloads);
        assert_eq!(page_bucket(&Route::Stores), PageBucket::Stores);
        assert_eq!(
            page_bucket(&Route::Settings("accounts".into())),
            PageBucket::Stores
        );
        assert_eq!(
            page_bucket(&Route::Settings("general".into())),
            PageBucket::Settings
        );
        assert_eq!(page_bucket(&Route::WineManager), PageBucket::Settings);
        assert_eq!(page_bucket(&Route::Emulators), PageBucket::Settings);
        assert_eq!(page_bucket(&Route::Stats), PageBucket::Other);
    }

    #[test]
    fn eviction_plan_never_evicts_active_page_or_busy_views() {
        // Active Library with nothing busy evicts all 3 secondary pages.
        assert_eq!(
            eviction_plan(PageBucket::Library, false, false),
            EvictionPlan {
                evict_stores: true,
                evict_settings: true,
                evict_downloads: true,
            }
        );
        // Active Stores is never evicted.
        assert!(!eviction_plan(PageBucket::Stores, false, false).evict_stores);
        // Busy Settings or busy Downloads are never evicted even when off-route.
        let busy = eviction_plan(PageBucket::Library, true, true);
        assert!(busy.evict_stores);
        assert!(!busy.evict_settings);
        assert!(!busy.evict_downloads);
        // Active Settings/Downloads are never evicted even when idle.
        assert!(!eviction_plan(PageBucket::Settings, false, false).evict_settings);
        assert!(!eviction_plan(PageBucket::Downloads, false, false).evict_downloads);
    }

    struct PagesHarness {
        pages: Pages,
    }

    impl gpui_kit::Render for PagesHarness {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
        }
    }

    #[gpui_kit::test]
    fn pages_evict_secondary_routes_preserve_memory_and_respect_busy_guards(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use irori_core::{GameId, Runner};
        use irori_services::{DownloadItem, DownloadKind, DownloadState};
        use irori_ui::models::models;

        let _tour_lock = crate::shell::title_bar_tests::lock_tour_test();
        let (_backend, _store) = crate::shell::title_bar_tests::start(cx);
        cx.update(|cx| {
            irori_manage::init(cx);
            irori_downloads::init(cx);
            irori_onboarding::init(cx);
            irori_settings::init(cx);
            irori_library::init(cx);
            #[cfg(feature = "feature-stats")]
            irori_stats::init();
        });

        let (handle, harness) = cx
            .update(|cx| {
                gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| PagesHarness {
                        pages: Pages::default(),
                    })
                })
            })
            .expect("open pages harness window");

        // 1. Library stays mounted across navigation.
        cx.update_window(handle, |_, window, cx| {
            harness.update(cx, |h, cx| {
                let _ = h.pages.view(&Route::Library, window, cx);
                assert!(h.pages.library.is_some());

                // 2. Stores evicts on leave and preserves StoresMemory.
                let _ = h.pages.view(&Route::Stores, window, cx);
                assert!(h.pages.stores.is_some());
                let _ = h.pages.view(&Route::Library, window, cx);
                assert!(h.pages.stores.is_none());
                assert!(h.pages.stores_memory.is_some());
                assert!(h.pages.library.is_some());

                // 3. Settings evicts on leave when idle and preserves SettingsMemory.
                let _ = h
                    .pages
                    .view(&Route::Settings("advanced/compat".into()), window, cx);
                assert!(h.pages.settings.is_some());
                let _ = h.pages.view(&Route::Library, window, cx);
                assert!(h.pages.settings.is_none());
                let saved_mem = h.pages.settings_memory.expect("settings memory saved");

                // Reopening Settings restores the saved sub-tab from SettingsMemory.
                let _ = h
                    .pages
                    .view(&Route::Settings("advanced".into()), window, cx);
                let restored_mem = h
                    .pages
                    .settings
                    .as_ref()
                    .expect("settings rebuilt")
                    .read(cx)
                    .snapshot_memory();
                assert_eq!(restored_mem, saved_mem);
                let _ = h.pages.view(&Route::Library, window, cx);
                assert!(h.pages.settings.is_none());

                // 4. Downloads evicts on leave when idle.
                let _ = h.pages.view(&Route::Downloads, window, cx);
                assert!(h.pages.downloads.is_some());
                let _ = h.pages.view(&Route::Library, window, cx);
                assert!(h.pages.downloads.is_none());
                assert!(h.pages.downloads_memory.is_some());

                // 5. Downloads is NEVER evicted while a download is active,
                //    then evicts via `evict_idle_downloads` once idle off-route.
                let _ = h.pages.view(&Route::Downloads, window, cx);
                assert!(h.pages.downloads.is_some());
                let downloads_model = models(cx).downloads.clone();
                downloads_model.update(cx, |d, _| {
                    d.queue.active.push(DownloadItem {
                        id: GameId::new(Runner::Gog, "busy-game"),
                        title: "Busy Game".into(),
                        kind: DownloadKind::Update(irori_core::UpdateRequest::default()),
                        state: DownloadState::Running,
                        added_at: 0,
                        started_at: None,
                        finished_at: None,
                        download_size: 1024,
                        error: None,
                        progress: None,
                    });
                });
                let _ = h.pages.view(&Route::Library, window, cx);
                assert!(
                    h.pages.downloads.is_some(),
                    "busy DownloadsView must not be evicted on route leave"
                );
                // Tier B background eviction must also respect the busy guard.
                h.pages.evict_for_background(window, cx, "window_hidden");
                assert!(
                    h.pages.downloads.is_some(),
                    "busy DownloadsView must not be evicted on background hide"
                );
                // Once downloads finish while off-route, deferred eviction drops it.
                downloads_model.update(cx, |d, _| d.queue.active.clear());
                h.pages.evict_idle_downloads(cx);
                assert!(
                    h.pages.downloads.is_none(),
                    "idle off-route DownloadsView should evict once transfers finish"
                );

                // 6. Settings is NEVER evicted while a Wine/Proton install is active.
                if !cfg!(windows) {
                    let _ = h.pages.view(&Route::WineManager, window, cx);
                    assert!(h.pages.settings.is_some());
                    let wine_ops = irori_ui::wine_installs::wine_ops(cx);
                    wine_ops.update(cx, |ops, _| {
                        ops.running.insert(
                            "ge-proton:test".into(),
                            irori_ui::wine_installs::WineOp {
                                version: "GE-Proton-Test".into(),
                                live: std::sync::Arc::default(),
                                cancel: irori_core::process::CancellationToken::new(),
                            },
                        );
                    });
                    let _ = h.pages.view(&Route::Library, window, cx);
                    assert!(
                        h.pages.settings.is_some(),
                        "busy SettingsView (running Wine install) must not be evicted"
                    );
                    wine_ops.update(cx, |ops, _| ops.running.clear());
                    h.pages.evict_for_background(window, cx, "game_launch");
                    assert!(
                        h.pages.settings.is_none(),
                        "idle SettingsView should evict on background/game-launch trigger"
                    );
                }

                // 7. Addon sidebar page evicts on route leave and background eviction
                //    clears SlotCache while keeping sidebar_page loading status intact.
                #[cfg(feature = "feature-extensions")]
                {
                    let entry = irori_ui::hooks::AddonSidebarEntry {
                        ext_id: "community.planner".into(),
                        title: "Planner".into(),
                        render_page: std::rc::Rc::new(|_, cx| cx.new(|_| gpui_kit::Empty).into()),
                    };
                    let _ = h.pages.addon_view(&entry, window, cx);
                    assert!(h.pages.current_addon_view("community.planner").is_some());
                    let _ = h.pages.view(&Route::Stores, window, cx);
                    assert!(
                        h.pages.current_addon_view("community.planner").is_none(),
                        "route leave must drop off-route addon_page"
                    );

                    // Background eviction clears SlotCache; while a potential sidebar_page
                    // extension is enabled, is_sidebar_page_loading stays true so shell
                    // preserves ActiveAddonPage until reload finishes.
                    let model = irori_extensions_ui::slot_host::install_slot_host(cx);
                    let rev = models(cx).library.read(cx).snapshot.revision;
                    model.read(cx).cache.insert(
                        irori_extensions_ui::slot_host::SlotCacheKey::new(
                            irori_extensions::UiSlotKind::SidebarPage,
                            "",
                            rev,
                        ),
                        Vec::new(),
                    );
                    assert!(!model.read(cx).cache.is_empty());
                    h.pages.evict_for_background(window, cx, "window_hidden");
                    assert!(
                        model.read(cx).cache.is_empty(),
                        "evict_for_background must clear SlotCache"
                    );
                }
            });
        })
        .expect("pages harness assertions");
    }
}
