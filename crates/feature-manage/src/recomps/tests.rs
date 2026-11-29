//! Headless GPUI UI tests for the Stores -> Recomp tab (strictly offline).

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Modifiers, TestAppContext, VisualTestContext, WindowOptions, px, size,
};
use irori_core::{AppSettings, EventBus, Store as _};
use irori_recomp::{Layout, RecompStore};
use irori_ui::backend;

use crate::{StoresView, install_recomp_store};

fn seed_cached_store() -> (tempfile::TempDir, Arc<RecompStore>) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("recomp-ui");
    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some("http://127.0.0.1:9/pc-catalog.json".into()),
        github_api_base: Some("http://127.0.0.1:9".into()),
    };
    std::fs::create_dir_all(&layout.cache).expect("cache dir");
    let sample = serde_json::json!({
        "catalogVersion": 1,
        "origins": [
            {"id": "n64", "name": "Nintendo 64"},
            {"id": "ps2", "name": "PlayStation 2"},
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
                "about": {"rating": 92, "genres": ["Adventure"], "released": "1998"},
                "handheld": {"ok": true, "devices": ["Steam Deck"], "n": 14}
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
    cx.run_until_parked();
}

#[gpui_kit::test]
fn stores_recomp_tab_is_lazy_groups_ports_and_filters_origins(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_guard = crate::ui_tests::write_settings_lock();
    let (_tmp, store) = seed_cached_store();
    cx.update(|cx| install_recomp_store(store, cx));

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1280.), px(900.)));
    vcx.run_until_parked();

    // Tab is shown (default `iroriRecomps = true`), but catalog cards stay unmounted until clicked.
    assert!(vcx.debug_bounds("stores-tab-recomp").is_some());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_none());

    // Clicking the Recomp tab mounts the section lazily and groups competing ports.
    click(&mut vcx, "stores-tab-recomp");
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_some());
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_some());
    assert!(
        vcx.debug_bounds("recomp-card-oot-recomp").is_none(),
        "secondary port stays grouped under recommended pick"
    );

    // Dynamic console pill filters the grid cleanly.
    click(&mut vcx, "recomp-origin-ps2");
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_some());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_none());

    // Combining PS2 + Steam Deck yields empty state with a Clear filters button.
    click(&mut vcx, "recomp-steam-deck");
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_none());
    assert!(vcx.debug_bounds("recomp-clear-filters").is_some());

    // Clicking Clear filters restores all cards.
    click(&mut vcx, "recomp-clear-filters");
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_some());
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_some());
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());

    // Consoles only hides PC engines and persists to UiPrefs.
    click(&mut vcx, "recomp-consoles-only");
    assert!(vcx.debug_bounds("recomp-card-openra").is_none());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_some());

    // Selecting the PC pill disables Consoles only instead of showing an empty catalog.
    click(&mut vcx, "recomp-origin-pc");
    assert!(vcx.debug_bounds("recomp-card-openra").is_some());
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_none());

    // Steam Deck filter (after clearing) narrows to verified entries and persists layout.
    click(&mut vcx, "recomp-clear-filters-bar");
    click(&mut vcx, "recomp-steam-deck");
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_some());
    assert!(vcx.debug_bounds("recomp-card-jak-pc").is_none());
    click(&mut vcx, "recomp-layout-wide");
    for _ in 0..20 {
        vcx.run_until_parked();
        let prefs = vcx.update(|_, cx| backend(cx).settings.app().ui.recomps);
        if prefs.steam_deck_only && prefs.layout == irori_core::settings::RecompLayout::Wide {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let persisted = vcx.update(|_, cx| backend(cx).settings.app().ui.recomps);
    assert!(persisted.steam_deck_only);
    assert_eq!(persisted.layout, irori_core::settings::RecompLayout::Wide);

    // Turning off `iroriRecomps` hides the tab.
    vcx.update(|_, cx| backend(cx).settings.update_app(|s| s.recomps = false));
    for _ in 0..20 {
        vcx.run_until_parked();
        if vcx.debug_bounds("stores-tab-recomp").is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(vcx.debug_bounds("stores-tab-recomp").is_none());

    // Restore shared test settings before releasing the settings lock.
    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| {
            s.recomps = true;
            s.ui.recomps = Default::default();
        });
    });
}
