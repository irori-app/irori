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
            assert!(h.pages.stores.view.is_some());
            let _ = h.pages.view(&Route::Library, window, cx);
            assert!(h.pages.stores.view.is_none());
            assert!(h.pages.stores.memory.is_some());
            assert!(h.pages.library.is_some());

            // 3. Settings evicts on leave when idle and preserves SettingsMemory.
            let _ = h.pages.view(&Route::Settings("general".into()), window, cx);
            let initial_mem = h
                .pages
                .settings
                .view
                .as_ref()
                .expect("settings mounted")
                .read(cx)
                .snapshot_memory();
            let _ = h
                .pages
                .view(&Route::Settings("general/library".into()), window, cx);
            let _ = h.pages.view(&Route::Library, window, cx);
            assert!(h.pages.settings.view.is_none());
            let saved_mem = h.pages.settings.memory.expect("settings memory saved");

            assert_ne!(saved_mem, initial_mem, "non-default sub-tab saved");

            // Reopening Settings restores the saved sub-tab from SettingsMemory.
            let _ = h.pages.view(&Route::Settings("general".into()), window, cx);
            let restored_mem = h
                .pages
                .settings
                .view
                .as_ref()
                .expect("settings rebuilt")
                .read(cx)
                .snapshot_memory();
            assert_eq!(restored_mem, saved_mem);
            let _ = h.pages.view(&Route::Library, window, cx);
            assert!(h.pages.settings.view.is_none());

            // 4. Downloads evicts on leave when idle.
            let _ = h.pages.view(&Route::Downloads, window, cx);
            assert!(h.pages.downloads.view.is_some());
            let _ = h.pages.view(&Route::Library, window, cx);
            assert!(h.pages.downloads.view.is_none());
            assert!(h.pages.downloads.memory.is_some());

            // 5. Downloads is NEVER evicted while a download is active,
            //    then evicts via `evict_idle_downloads` once idle off-route.
            let _ = h.pages.view(&Route::Downloads, window, cx);
            assert!(h.pages.downloads.view.is_some());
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
                h.pages.downloads.view.is_some(),
                "busy DownloadsView must not be evicted on route leave"
            );
            // Tier B background eviction must also respect the busy guard.
            h.pages.evict_for_background(window, cx, "window_hidden");
            assert!(
                h.pages.downloads.view.is_some(),
                "busy DownloadsView must not be evicted on background hide"
            );
            // Once downloads finish while off-route, deferred eviction drops it.
            downloads_model.update(cx, |d, _| d.queue.active.clear());
            h.pages.evict_idle_downloads(cx);
            assert!(
                h.pages.downloads.view.is_none(),
                "idle off-route DownloadsView should evict once transfers finish"
            );

            // 6. Settings is NEVER evicted while a Wine/Proton install is active.
            if !cfg!(windows) {
                let _ = h.pages.view(&Route::WineManager, window, cx);
                assert!(h.pages.settings.view.is_some());
                let wine_ops = irori_ui_dialogs::wine_installs::wine_ops(cx);
                wine_ops.update(cx, |ops, _| {
                    ops.running.insert(
                        "ge-proton:test".into(),
                        irori_ui_dialogs::wine_installs::WineOp {
                            version: "GE-Proton-Test".into(),
                            live: std::sync::Arc::default(),
                            cancel: irori_core::cmd_spec::CancellationToken::new(),
                        },
                    );
                });
                let _ = h.pages.view(&Route::Library, window, cx);
                assert!(
                    h.pages.settings.view.is_some(),
                    "busy SettingsView (running Wine install) must not be evicted"
                );
                wine_ops.update(cx, |ops, _| ops.running.clear());
                h.pages.evict_for_background(window, cx, "game_launch");
                assert!(
                    h.pages.settings.view.is_none(),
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
