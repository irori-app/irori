//! Offline GPUI tests for `StoresView` sub-tab eviction and Addons tab wiring.

use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions, px, size};

use super::{StoresTab, StoresView, request_stores_tab};

#[gpui_kit::test]
fn switching_stores_tabs_evicts_previous_subtab_before_loading_next(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(900.)));
    vcx.run_until_parked();

    // Initially on Stores: no secondary sub-tab is mounted.
    vcx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Stores);
        assert!(s.deals.is_none());
        assert!(s.news.is_none());
        assert!(s.recomps.is_none());
        assert!(s.mod_store.is_none());
        assert!(s.addons.is_none());
    });

    // Switch Stores -> Deals: only Deals is mounted.
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::Deals, window, cx));
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Deals);
        assert!(s.deals.is_some());
        assert!(s.news.is_none());
        assert!(s.recomps.is_none());
        assert!(s.mod_store.is_none());
        assert!(s.addons.is_none());
    });

    // Switch Deals -> News: Deals is dropped before News mounts.
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::News, window, cx));
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::News);
        assert!(
            s.deals.is_none(),
            "Deals must be evicted when switching to News"
        );
        assert!(s.news.is_some());
        assert!(s.recomps.is_none());
        assert!(s.mod_store.is_none());
        assert!(s.addons.is_none());
    });

    // Switch News -> Recomp: News is dropped before Recomp mounts.
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::Recomp, window, cx));
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Recomp);
        assert!(s.deals.is_none());
        assert!(
            s.news.is_none(),
            "News must be evicted when switching to Recomp"
        );
        assert!(s.recomps.is_some());
        assert!(s.mod_store.is_none());
        assert!(s.addons.is_none());
    });

    // Switch Recomp -> Mods: Recomp is dropped before Mods mounts.
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::Mods, window, cx));
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Mods);
        assert!(s.deals.is_none());
        assert!(s.news.is_none());
        assert!(
            s.recomps.is_none(),
            "Recomp must be evicted when switching to Mods"
        );
        assert!(s.mod_store.is_some());
        assert!(s.addons.is_none());
    });

    // Switch Mods -> Addons: Mods is dropped before Addons mounts.
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::Addons, window, cx));
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Addons);
        assert!(s.deals.is_none());
        assert!(s.news.is_none());
        assert!(s.recomps.is_none());
        assert!(
            s.mod_store.is_none(),
            "Mods must be evicted when switching to Addons"
        );
        assert!(s.addons.is_some());
    });

    // Switch Addons -> Stores: all secondary sub-tabs are dropped.
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::Stores, window, cx));
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Stores);
        assert!(s.deals.is_none());
        assert!(s.news.is_none());
        assert!(s.recomps.is_none());
        assert!(s.mod_store.is_none());
        assert!(
            s.addons.is_none(),
            "Addons must be evicted when switching back to Stores"
        );
    });
}

#[gpui_kit::test]
fn request_stores_tab_addons_selects_and_preserves_memory(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    cx.update(|cx| request_stores_tab("addons", cx));

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(900.)));
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let memory = vcx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Addons);
        assert!(s.addons.is_some());
        s.snapshot_memory()
    });
    assert!(
        vcx.debug_bounds("stores-tab-addons").is_some(),
        "Addons capsule tab renders when has_addons is true"
    );
    assert!(
        vcx.debug_bounds("stores-addons-scroll").is_some(),
        "Addons tab body renders inside scroll container"
    );

    // Reopening with captured memory restores the Addons tab cleanly.
    let (_handle2, restored) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StoresView::new_with_memory(Some(memory), window, cx))
        })
        .expect("restored window opens")
    });
    cx.update(|cx| {
        let s = restored.read(cx);
        assert_eq!(s.tab, StoresTab::Addons);
        assert!(s.addons.is_some());
    });
}

#[gpui_kit::test]
fn addons_tab_is_hidden_when_addons_hooks_absent(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();
    cx.update(|cx| irori_ui::hooks::install(irori_ui::hooks::Hooks::default(), cx));

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(900.)));
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::Addons, window, cx));
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Stores);
        assert!(s.addons.is_none());
    });
    assert!(vcx.debug_bounds("stores-tab-addons").is_none());
}
