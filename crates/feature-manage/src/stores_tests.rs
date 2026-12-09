//! Offline GPUI tests for `StoresView` sub-tab eviction.

use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions, px, size};

use super::{StoresTab, StoresView};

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
    });

    // Switch Mods -> Stores: all secondary sub-tabs are dropped.
    vcx.update(|window, cx| {
        view.update(cx, |s, cx| s.select_tab(StoresTab::Stores, window, cx));
        let s = view.read(cx);
        assert_eq!(s.tab, StoresTab::Stores);
        assert!(s.deals.is_none());
        assert!(s.news.is_none());
        assert!(s.recomps.is_none());
        assert!(s.mod_store.is_none());
    });
}
