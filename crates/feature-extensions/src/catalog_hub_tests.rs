//! Catalog navigation with signed fixtures. Keep all network paths inert.
use super::super::tests::{ensure_catalog_test_paths, signed_catalog};
use super::*;
use gpui_kit::component::Root;
use gpui_kit::{Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowOptions};

fn installed(id: &str, kind: AddonKind, version: &str) -> InstalledAddonRef {
    InstalledAddonRef {
        id: id.to_owned(),
        kind,
        version: version.to_owned(),
    }
}

#[test]
fn updates_require_the_installed_kind_a_newer_release_and_no_critical_revocation() {
    let catalog = signed_catalog();
    let old = installed("community.hltb", AddonKind::Extension, "2.0.10");
    let mut state = CatalogState::default();
    state.apply_verified_catalog(
        &catalog,
        None,
        &[
            old.clone(),
            installed("community.ember-dusk", AddonKind::Extension, "0.9.0"),
            installed("community.revoked-pack", AddonKind::Pack, "0.9.0"),
        ],
    );
    assert_eq!(state.visible_entries().len(), 3);
    let mut cache = CatalogDerivedCache::default();
    cache.sync(&state, "pt_BR");
    assert_eq!(cache.visible.len(), 3);
    state.show_updates(true);
    cache.sync(&state, "pt_BR");
    assert_eq!(cache.visible.len(), 1);
    assert_eq!(state.update_from(cache.visible[0]), Some("2.0.10"));
    assert_eq!(state.visible_entries()[0].entry.id, "community.hltb");
    assert_eq!(state.count_for_filter(CatalogTargetFilter::All), 1);
    assert_eq!(state.count_for_filter(CatalogTargetFilter::Desktop), 0);
    assert_eq!(cache.counts[CatalogTargetFilter::Extension.index()], 1);
    state.query = "absent".into();
    assert!(state.visible_entries().is_empty());
    assert!(!state.no_updates());
    state.query.clear();
    for version in ["2.1.0", "2.2.0", "development"] {
        assert!(state.sync_installed(&[installed(
            "community.hltb",
            AddonKind::Extension,
            version
        )]));
        cache.sync(&state, "pt_BR");
        assert!(cache.visible.is_empty() && state.no_updates());
    }
    assert!(state.sync_installed(std::slice::from_ref(&old)));
    let rev = state.data_revision;
    assert!(!state.sync_installed(&[old]));
    assert_eq!(rev, state.data_revision);
    assert!(state.sync_installed(&[]));
    assert!(state.no_updates());
    state.show_updates(false);
    assert_eq!(state.visible_entries().len(), 3);
}

#[gpui_kit::test]
fn installed_opens_without_a_catalog_and_switching_reuses_the_verified_view(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let backend = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });
    let (handle, _) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let hub = cx.new(|cx| {
                let mut hub = ManageAddonsHubView::new(PackApplyCallbacks::default(), window, cx);
                assert_eq!(hub.active_tab, ManageAddonsTab::Installed);
                assert!(hub.catalog.is_none());
                let catalog = signed_catalog();
                let mut state = CatalogState::default();
                state.apply_verified_catalog(
                    &catalog,
                    None,
                    &[installed("community.hltb", AddonKind::Extension, "1.0.0")],
                );
                hub.catalog =
                    Some(cx.new(|_| CatalogBrowserView::new(state).with_verified_catalog(catalog)));
                hub
            });
            cx.new(|cx| Root::new(hub, window, cx))
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for (tab, extension, theme) in [
        ("addons-tab-updates", true, false),
        ("addons-tab-catalog", true, true),
        ("addons-tab-installed", false, false),
        ("addons-tab-updates", true, false),
    ] {
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let bounds = vcx.debug_bounds(tab).unwrap();
        vcx.simulate_click(bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        assert_eq!(
            vcx.debug_bounds("catalog-install-community.hltb").is_some(),
            extension,
            "{tab}"
        );
        assert_eq!(
            vcx.debug_bounds("catalog-try-community.ember-dusk")
                .is_some(),
            theme,
            "{tab}"
        );
    }
}
