//! Headless GPUI UI tests for the Stores -> Recomp tab (strictly offline).

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Modifiers, TestAppContext, VisualTestContext, WindowOptions, px, size,
};
use irori_core::{EventBus, Store as _};
use irori_recomp::{Layout, RecompStore};
use irori_settings_schema::AppSettings;
use irori_ui::backend;

use super::RecompsSection;
use crate::install_recomp_store;

fn seed_cached_store() -> (tempfile::TempDir, Arc<RecompStore>) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("recomp-ui");
    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some("http://127.0.0.1:9/pc-catalog.json".into()),
        github_api_base: Some("http://127.0.0.1:9".into()),
        ..Layout::default()
    };
    std::fs::create_dir_all(&layout.cache).expect("cache dir");
    let sample = serde_json::json!({
        "catalogVersion": 1,
        "origins": [
            {"id": "n64", "name": "Nintendo 64"},
            {"id": "ps2", "name": "PlayStation 2"},
            {"id": "gc", "name": "GameCube"},
            {"id": "x360", "name": "Xbox 360"},
            {"id": "pc", "name": "PC"}
        ],
        "titles": [{
            "id": "oot",
            "name": "Ocarina of Time",
            "origin": "n64",
            "pick": "pc:shipwright",
            "why": "Full feature set and mod support",
            "pc": ["shipwright", "oot-recomp"]
        }],
        "apps": [
            {"id":"upcoming-port","name":"Upcoming port","origin":"ps5","soon":true},
            {
                "id": "shipwright",
                "name": "Ship of Harkinian",
                "title": "oot",
                "origin": "n64",
                "repo": "HarbourMasters/Shipwright",
                "stars": 4200,
                "downloads": 2600000,
                "systems": ["linux", "windows", "macos"],
                "needs": "Your Ocarina of Time ROM (.z64)",
                "tags": ["Widescreen", "High FPS"],
                "features": ["Save states", "Custom asset mods"],
                "about": {"rating": 92, "genres": ["Adventure"], "released": "1998"}
            },
            {
                "id": "oot-recomp",
                "name": "OoT Recompiled",
                "title": "oot",
                "origin": "n64",
                "repo": "example/oot-recomp",
                "stars": 900,
                "systems": ["linux", "windows"]
            },
            {
                "id": "jak-pc",
                "name": "OpenGOAL: Jak and Daxter",
                "origin": "ps2",
                "repo": "open-goal/jak-project",
                "stars": 5100,
                "systems": ["linux", "windows", "macos"],
                "needs": "Your Jak and Daxter PS2 ISO"
            },
            {
                "id": "twilight-gc",
                "name": "Twilight Princess",
                "origin": "gc",
                "repo": "example/twilight-gc",
                "stars": 6600,
                "systems": ["linux", "windows", "macos"],
                "needs": "Your Twilight Princess ISO"
            },
            {
                "id": "gt4-win",
                "name": "GT4 Recomp",
                "origin": "x360",
                "repo": "example/gt4-recomp",
                "stars": 2800,
                "systems": ["windows"],
                "needs": "Your Xbox 360 ISO"
            },
            {
                "id": "openra",
                "name": "OpenRA",
                "origin": "pc",
                "repo": "OpenRA/OpenRA",
                "stars": 15000,
                "systems": ["linux", "windows", "macos"]
            }
        ]
    });
    std::fs::write(layout.catalog_file(), serde_json::to_vec(&sample).unwrap())
        .expect("write catalog");

    let settings = Arc::new(|| Arc::new(AppSettings::default()));
    let store = RecompStore::with_layout(EventBus::new(), settings, layout);
    let rt = tokio::runtime::Runtime::new().expect("rt");
    rt.block_on(store.init()).expect("disk-only init");
    (tmp, store)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    crate::ui_tests::draw(cx);
}

/// Wait for a Tokio-backed async load (such as the lazy Recomp catalog read)
/// to land on the GPUI executor and paint `selector`.
fn wait_for_selector(cx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..100 {
        if cx.debug_bounds(selector).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }
}

#[gpui_kit::test]
fn stores_recomp_tab_is_lazy_groups_ports_and_filters_origins(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let _settings_guard = crate::ui_tests::write_settings_lock();
    let (_tmp, store) = seed_cached_store();
    cx.update(|cx| install_recomp_store(crate::test_ports::recomp_port(store), cx));

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| RecompsSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(900.)));
    vcx.run_until_parked();
    wait_for_selector(&mut vcx, "recomp-feat-twilight-gc");
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());
    assert!(vcx.debug_bounds("recomp-feat-jak-pc").is_some());
    assert!(vcx.debug_bounds("recomp-feat-shipwright").is_some());
    assert!(
        vcx.debug_bounds("recomp-card-twilight-gc").is_none(),
        "visible featured titles are not duplicated in the catalog"
    );
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());
    assert!(
        vcx.debug_bounds("recomp-card-oot-recomp").is_none(),
        "secondary port stays grouped under recommended pick"
    );

    // Dynamic console pill inside the Filters dialog filters the grid cleanly and hides Featured.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-origin-ps2");
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_some());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_none());
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_none());

    // Clicking the same active console pill inside the Filters dialog toggles it off.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-origin-ps2");
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());

    // Selecting two platforms takes their union and keeps unrelated games out.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-origin-ps2");
    click(&mut vcx, "recomp-origin-n64");
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_some());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_some());
    assert!(vcx.debug_bounds("recomp-card-openra").is_none());
    click(&mut vcx, "recomp-clear-filters-bar");

    // Upcoming-only platforms remain selectable even with no released games.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-scope-soon");
    click(&mut vcx, "recomp-origin-ps5");
    click(&mut vcx, "recomp-apply");
    vcx.read(|cx| {
        let page = view.read(cx);
        assert!(page.coming_soon_only);
        assert_eq!(page.selected_origins, ["ps5"]);
        assert_eq!(page.soon_groups.len(), 1);
    });
    wait_for_selector(&mut vcx, "recomp-card-upcoming-port");
    assert!(vcx.debug_bounds("recomp-card-upcoming-port").is_some());
    assert!(vcx.debug_bounds("recomp-card-openra").is_none());
    click(&mut vcx, "recomp-clear-filters-bar");

    // Browsing Consoles narrows the picker without applying a catalog filter.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-scope-consoles");
    assert!(vcx.debug_bounds("recomp-origin-pc").is_none());
    assert!(vcx.debug_bounds("recomp-origin-n64").is_some());
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());

    // PC has a dedicated category. Browsing it and Consoles keeps explicit selections.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-family-pc");
    assert!(vcx.debug_bounds("recomp-origin-n64").is_none());
    assert!(vcx.debug_bounds("recomp-origin-pc").is_some());
    click(&mut vcx, "recomp-origin-pc");
    click(&mut vcx, "recomp-scope-consoles");
    click(&mut vcx, "recomp-show-all");
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_none());

    // Clear filters restores default view.
    click(&mut vcx, "recomp-clear-filters-bar");
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());

    // Linux/macOS native filter inside Filters dialog hides Windows-only ports and persists preferences.
    if !cfg!(windows) {
        click(&mut vcx, "recomp-filters-trigger");
        click(&mut vcx, "recomp-native-only");
        click(&mut vcx, "recomp-apply");
        assert!(vcx.debug_bounds("recomp-card-gt4-win").is_none());
        assert!(vcx.debug_bounds("recomp-card-shipwright").is_some());
    }

    click(&mut vcx, "recomp-layout-trigger");
    click(&mut vcx, "recomp-layout-wide");
    for _ in 0..20 {
        vcx.run_until_parked();
        let prefs = vcx.update(|_, cx| backend(cx).settings.app().ui.recomps.clone());
        let native_ok = cfg!(windows) || prefs.native_only;
        if native_ok && prefs.layout == irori_settings_schema::settings::RecompLayout::Wide {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let persisted = vcx.update(|_, cx| backend(cx).settings.app().ui.recomps.clone());
    if !cfg!(windows) {
        assert!(persisted.native_only);
    }
    assert_eq!(
        persisted.layout,
        irori_settings_schema::settings::RecompLayout::Wide
    );

    // Restore shared test settings before releasing the settings lock.
    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| {
            s.recomps = true;
            s.ui.recomps = Default::default();
        });
    });
}

#[gpui_kit::test]
fn stores_recomp_detects_local_copy_showcase_and_favorites_filter(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let rom_tmp = tempfile::tempdir().expect("rom tempdir");
    let gc_dir = rom_tmp.path().join("gc");
    std::fs::create_dir_all(&gc_dir).expect("gc dir");
    std::fs::write(gc_dir.join("Twilight Princess (USA).iso"), b"ISO").expect("write iso");
    let rom_root = rom_tmp.path().display().to_string();

    let (_tmp, store) = {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("recomp-ui-copy");
        let layout = Layout {
            config: root.join("config"),
            cache: root.join("cache"),
            data: root.join("data"),
            catalog_url: Some("http://127.0.0.1:9/pc-catalog.json".into()),
            github_api_base: Some("http://127.0.0.1:9".into()),
            ..Layout::default()
        };
        std::fs::create_dir_all(&layout.cache).expect("cache dir");
        let sample = serde_json::json!({
            "catalogVersion": 1,
            "origins": [
                {"id": "gc", "name": "GameCube"},
                {"id": "pc", "name": "PC"}
            ],
            "apps": [
                {
                    "id": "twilight-gc",
                    "name": "Twilight Princess",
                    "origin": "gc",
                    "repo": "example/twilight-gc",
                    "stars": 6600,
                    "systems": ["linux", "windows", "macos"],
                    "needs": "Your Twilight Princess ISO"
                },
                {
                    "id": "openra",
                    "name": "OpenRA",
                    "origin": "pc",
                    "repo": "OpenRA/OpenRA",
                    "stars": 15000,
                    "systems": ["linux", "windows", "macos"],
                    "needs": "Your copy of Red Alert"
                }
            ]
        });
        std::fs::write(layout.catalog_file(), serde_json::to_vec(&sample).unwrap())
            .expect("write catalog");
        let rom_root_c = rom_root.clone();
        let settings = Arc::new(move || {
            Arc::new(AppSettings {
                recomp_sources: vec![rom_root_c.clone()],
                ..AppSettings::default()
            })
        });
        let store = RecompStore::with_layout(EventBus::new(), settings, layout);
        let rt = tokio::runtime::Runtime::new().expect("rt");
        rt.block_on(store.init()).expect("disk-only init");
        (tmp, store)
    };

    cx.update(|cx| {
        install_recomp_store(crate::test_ports::recomp_port(store), cx);
        backend(cx).settings.update_app(|s| {
            s.recomps = true;
            s.ui.recomps.favorites = vec!["openra".into()];
        });
    });

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| RecompsSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(900.)));
    vcx.run_until_parked();
    wait_for_selector(&mut vcx, "recomp-filter-library");

    // Local ISO match puts Twilight Princess into the compatible hero showcase
    // and exposes the In library quick chip.
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());
    assert!(vcx.debug_bounds("recomp-filter-library").is_some());

    // Clicking In library filters the catalog down to matching copies.
    click(&mut vcx, "recomp-filter-library");
    assert!(vcx.debug_bounds("recomp-card-twilight-gc").is_some());
    assert!(vcx.debug_bounds("recomp-card-openra").is_none());

    // Clear filters, then filter by Favorites (`openra`).
    click(&mut vcx, "recomp-clear-filters-bar");
    click(&mut vcx, "recomp-filter-favorites");
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());
    assert!(vcx.debug_bounds("recomp-card-twilight-gc").is_none());

    // Evicting the tab must release derived cache, external/warning lists,
    // detected copies, and list row count.
    vcx.update(|window, cx| {
        _view.update(cx, |this, cx| {
            this.catalog_warnings
                .push(irori_ui::store_ports::recomp::CatalogWarning {
                    source: irori_ui::store_ports::recomp::CatalogSource::Quiver,
                    message: "timeout".into(),
                });
            this.clear_image_cache(window, cx);
            assert!(this.ready_cache.is_none());
            assert!(this.catalog_warnings.is_empty());
            assert!(this.external_recomps.is_empty());
            assert!(this.discovered_rom_folders.is_empty());
            assert!(this.detected_copies.is_empty());
            assert!(this.last_pc_fingerprint.is_empty());
            assert_eq!(this.list_count, 0);
        });
    });

    // Restore shared test settings.
    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| {
            s.recomps = true;
            s.ui.recomps = Default::default();
        });
    });
}

#[gpui_kit::test]
fn unbaked_installable_only_default_and_lazy_detail_resolution(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let _settings_guard = crate::ui_tests::write_settings_lock();

    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("recomp-unbaked-ui");
    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some("http://127.0.0.1:9/pc-catalog.json".into()),
        quiver_api_url: Some(String::new()),
        unbaked_api_url: Some("http://127.0.0.1:9/unbaked".into()),
        ..Layout::default()
    };
    std::fs::create_dir_all(layout.cache.join("unbaked-games")).expect("cache dirs");
    let rl_catalog = serde_json::json!({
        "catalogVersion": 1,
        "origins": [{"id": "n64", "name": "Nintendo 64"}],
        "apps": [{
            "id": "shipwright",
            "name": "Ship of Harkinian",
            "origin": "n64",
            "repo": "HarbourMasters/Shipwright",
            "stars": 5000,
            "systems": ["linux", "windows", "macos"]
        }]
    });
    std::fs::write(
        layout.catalog_file(),
        serde_json::to_vec(&rl_catalog).unwrap(),
    )
    .expect("write rl cache");

    let unbaked_index = serde_json::json!([
        {
            "id": "unbaked:doom-3",
            "name": "Doom 3",
            "game": "Doom 3",
            "origin": "pc",
            "stars": 2600,
            "systems": ["windows", "linux", "macos"],
            "tags": ["Source port"],
            "sources": ["unbaked"],
            "unbaked": {
                "slug": "doom-3",
                "methods": ["Source port"],
                "toolchains": [],
                "native_build": true
            }
        },
        {
            "id": "unbaked:de-blob",
            "name": "de Blob",
            "game": "de Blob",
            "origin": "wii",
            "stars": 54,
            "systems": ["windows", "linux", "macos"],
            "tags": ["Decomp"],
            "sources": ["unbaked"],
            "unbaked": {
                "slug": "de-blob",
                "methods": ["Decomp"],
                "toolchains": [],
                "native_build": false
            }
        }
    ]);
    std::fs::write(
        layout.unbaked_catalog_file(),
        serde_json::to_vec(&unbaked_index).unwrap(),
    )
    .expect("write unbaked index cache");

    let doom3_projects = serde_json::json!([
        {
            "id": "unbaked-proj:doom-3:0",
            "name": "dhewm3",
            "game": "Doom 3",
            "origin": "pc",
            "repo": "dhewm/dhewm3",
            "stars": 2600,
            "systems": ["windows", "linux", "macos"],
            "license": "GPL-3.0",
            "blurb": "Doom 3 PC source port",
            "tags": ["Source port"],
            "sources": ["unbaked"],
            "unbaked": {
                "slug": "doom-3",
                "methods": ["Source port"],
                "toolchains": [],
                "native_build": true
            }
        },
        {
            "id": "unbaked-proj:doom-3:1",
            "name": "doom3-source",
            "game": "Doom 3",
            "origin": "pc",
            "repo": "id-Software/DOOM-3",
            "stars": 4200,
            "systems": [],
            "license": "GPL-3.0",
            "tags": ["Source release"],
            "sources": ["unbaked"],
            "unbaked": {
                "slug": "doom-3",
                "methods": ["Source release"],
                "toolchains": [],
                "native_build": false
            }
        }
    ]);
    std::fs::write(
        layout.unbaked_game_cache_file("doom-3"),
        serde_json::to_vec(&doom3_projects).unwrap(),
    )
    .expect("write doom-3 projects cache");

    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    let rt = tokio::runtime::Runtime::new().expect("rt");
    rt.block_on(store.init()).expect("disk-only init");
    rt.block_on(store.refresh_catalog(false))
        .expect("load cached catalog");

    cx.update(|cx| {
        install_recomp_store(crate::test_ports::recomp_port(store), cx);
        backend(cx).settings.update_app(|s| {
            s.recomps = true;
            s.ui.recomps = Default::default();
        });
    });

    let mut inner: Option<gpui_kit::Entity<RecompsSection>> = None;
    let (handle, _root) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let child = cx.new(|cx| RecompsSection::new(window, cx));
            inner = Some(child.clone());
            cx.new(|cx| gpui_kit::component::Root::new(child, window, cx))
        })
        .expect("window opens")
    });
    let view = inner.expect("recomps section created");
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(900.)));
    vcx.run_until_parked();
    wait_for_selector(&mut vcx, "recomp-card-unbaked:doom-3");

    // Default installable_only = true shows unbaked PC-build game, hides pure decomp row,
    // and does NOT mark Filters as active (no Clear Filters bar button).
    assert!(vcx.debug_bounds("recomp-card-unbaked:doom-3").is_some());
    assert!(vcx.debug_bounds("recomp-card-unbaked:de-blob").is_none());
    assert!(vcx.debug_bounds("recomp-clear-filters-bar").is_none());
    vcx.read(|cx| {
        assert!(!view.read(cx).has_active_filters());
    });

    // Unchecking Installable only in Filters reveals the pure decomp row.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-installable-only");
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-card-unbaked:de-blob").is_some());
    assert!(vcx.debug_bounds("recomp-clear-filters-bar").is_some());

    // Clear filters restores default installable_only = true.
    click(&mut vcx, "recomp-clear-filters-bar");
    assert!(vcx.debug_bounds("recomp-card-unbaked:de-blob").is_none());

    // Clicking the unbaked PC-build card opens RecompDetailDialog and lazily resolves
    // projects: dhewm3 gets Install + Repository, source-only gets Repository only.
    click(&mut vcx, "recomp-card-unbaked:doom-3");
    wait_for_selector(&mut vcx, "unbaked-proj-install-0");
    assert!(vcx.debug_bounds("unbaked-proj-repo-0").is_some());
    assert!(vcx.debug_bounds("unbaked-proj-install-0").is_some());
    assert!(vcx.debug_bounds("unbaked-proj-repo-1").is_some());
    assert!(vcx.debug_bounds("unbaked-proj-install-1").is_none());

    // Restore shared test settings.
    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| {
            s.recomps = true;
            s.ui.recomps = Default::default();
        });
    });
}
