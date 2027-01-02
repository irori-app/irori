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
    let sha = "a1".repeat(32);
    let sample = serde_json::json!({
        "catalogVersion": 1,
        "origins": [
            {"id": "n64", "name": "Nintendo 64"},
            {"id": "switch2", "name": "Nintendo Switch 2"},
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
            "pc": ["shipwright", "oot-recomp", "longshot"]
        }],
        "banner": ["twilight-gc", "jak-pc", "shipwright", "longshot", "gt4-win", "openra"],
        "banners": {
            "linux": ["twilight-gc", "jak-pc", "shipwright", "longshot", "gt4-win", "openra"],
            "windows": ["twilight-gc", "jak-pc", "shipwright", "longshot", "gt4-win", "openra"],
            "macos": ["twilight-gc", "jak-pc", "shipwright", "longshot", "gt4-win", "openra"]
        },
        "bannerInfo": {
            "twilight-gc": {"tag": "Playing Now", "kind": "playing"},
            "jak-pc": {"tag": "Trending", "kind": "rising", "rank": 3},
            "shipwright": {"tag": "Just Updated", "kind": "updated"},
            "longshot": {"tag": "Most Played", "kind": "playtime"},
            "gt4-win": {"tag": "New Arrival", "kind": "new"},
            "openra": {"tag": "Hidden Gem", "kind": "gem"}
        },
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
                "players": 3100,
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
                "players": 2200,
                "systems": ["linux", "windows", "macos"],
                "needs": "Your Jak and Daxter PS2 ISO"
            },
            {
                "id": "twilight-gc",
                "name": "Twilight Princess",
                "game": "The Legend of Zelda: Twilight Princess",
                "blurb": "Native PC recompilation of Twilight Princess.",
                "origin": "gc",
                "repo": "example/twilight-gc",
                "stars": 6600,
                "players": 3900,
                "systems": ["linux", "windows", "macos"],
                "needs": "Your Twilight Princess ISO"
            },
            {
                "id": "gt4-win",
                "name": "GT4 Recomp",
                "origin": "x360",
                "repo": "example/gt4-recomp",
                "stars": 2800,
                "players": 900,
                "systems": ["windows"],
                "needs": "Your Xbox 360 ISO"
            },
            {
                "id": "openra",
                "name": "OpenRA",
                "origin": "pc",
                "repo": "OpenRA/OpenRA",
                "stars": 15000,
                "players": 400,
                "systems": ["linux", "windows", "macos"]
            }
        ],
        "apps_min": [
            {
                "min": "0.90.0-beta.44",
                "apps": [
                    {
                        "id": "longshot",
                        "name": "Longshot",
                        "game": "The Legend of Zelda: Ocarina of Time",
                        "title": "oot",
                        "origin": "switch2",
                        "host": "forgejo",
                        "repo": "git.magicbean.dev/MagicBeanDev/Longshot",
                        "tag": "v4.3.1",
                        "stars": 205,
                        "players": 7752,
                        "systems": ["linux", "windows", "macos"],
                        "files": {
                            "linux": {"name": "longshot-linux.zip", "sha256": sha, "scan": "green"},
                            "windows": {"name": "longshot-win.zip", "sha256": sha, "scan": "green"},
                            "macos": {"name": "longshot-mac.zip", "sha256": sha, "scan": "green"}
                        }
                    }
                ]
            }
        ]
    });
    std::fs::write(layout.catalog_file(), serde_json::to_vec(&sample).unwrap())
        .expect("write catalog");
    let trending = serde_json::json!({
        "week": "2026-12-25",
        "entries": [
            {"id": "longshot", "rank": 1, "last": 1, "move": "same"},
            {"id": "twilight-gc", "rank": 2, "last": 4, "move": "up"},
            {"id": "jak-pc", "rank": 3, "last": 5, "move": "up"}
        ]
    });
    std::fs::write(
        layout.trending_file(),
        serde_json::to_vec(&trending).unwrap(),
    )
    .expect("write trending");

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
    wait_for_selector(&mut vcx, "recomp-hero-carousel");
    assert!(vcx.debug_bounds("recomp-hero-carousel").is_some());
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());
    assert!(vcx.debug_bounds("recomp-hero-origin").is_some());
    assert!(vcx.debug_bounds("recomp-hero-details").is_some());
    for sel in [
        "recomp-hero-dot-0",
        "recomp-hero-dot-1",
        "recomp-hero-dot-2",
        "recomp-hero-dot-3",
        "recomp-hero-dot-4",
        "recomp-hero-dot-5",
    ] {
        assert!(
            vcx.debug_bounds(sel).is_some(),
            "carousel indicator {sel} should be rendered"
        );
    }

    // Navigating the 6-game carousel via next, indicator dots, and wrap-around prev.
    click(&mut vcx, "recomp-hero-next");
    assert!(vcx.debug_bounds("recomp-feat-jak-pc").is_some());
    click(&mut vcx, "recomp-hero-dot-3");
    assert!(vcx.debug_bounds("recomp-feat-longshot").is_some());
    click(&mut vcx, "recomp-hero-dot-0");
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());
    click(&mut vcx, "recomp-hero-prev");
    assert!(vcx.debug_bounds("recomp-feat-openra").is_some());
    click(&mut vcx, "recomp-hero-next");
    assert!(vcx.debug_bounds("recomp-feat-twilight-gc").is_some());

    // Catalog grid preserves all entries in weekly trending order (Longshot #1 before OpenRA).
    assert!(vcx.debug_bounds("recomp-card-longshot").is_some());
    assert!(vcx.debug_bounds("recomp-origin-badge-longshot").is_some());
    assert!(vcx.debug_bounds("recomp-card-twilight-gc").is_some());
    assert!(
        vcx.debug_bounds("recomp-origin-badge-twilight-gc")
            .is_some()
    );
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());
    let longshot_bounds = vcx
        .debug_bounds("recomp-card-longshot")
        .expect("longshot card");
    let openra_bounds = vcx.debug_bounds("recomp-card-openra").expect("openra card");
    assert!(
        longshot_bounds.origin.y < openra_bounds.origin.y
            || (longshot_bounds.origin.y == openra_bounds.origin.y
                && longshot_bounds.origin.x < openra_bounds.origin.x),
        "weekly trending #1 Longshot must sort ahead of high-star OpenRA"
    );
    assert!(
        vcx.debug_bounds("recomp-card-oot-recomp").is_none(),
        "secondary N64 port stays grouped under recommended N64 pick"
    );

    // Dynamic console tile inside the Filters dialog uses tall vertical logo cards and filters cleanly.
    click(&mut vcx, "recomp-filters-trigger");
    let ps2_tile = vcx
        .debug_bounds("recomp-origin-ps2")
        .expect("ps2 platform tile rendered");
    assert!(
        f32::from(ps2_tile.size.height) >= 80.0,
        "platform filter tile should be tall enough for large console logos, got {:?}",
        ps2_tile.size
    );
    click(&mut vcx, "recomp-origin-ps2");
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_some());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_none());
    assert!(vcx.debug_bounds("recomp-hero-carousel").is_none());

    // Clicking the same active console pill inside the Filters dialog toggles it off.
    click(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-origin-ps2");
    click(&mut vcx, "recomp-apply");
    assert!(vcx.debug_bounds("recomp-hero-carousel").is_some());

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
