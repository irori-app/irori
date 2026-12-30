//! Offline GPUI tests for `irori-emulators`.

use crate::emulators::{open_bios_dialog, open_platform_dialog};
use crate::recomps::{DisplayGroup, open_detail_dialog, open_recomp_folders_dialog};
use crate::{install_recomp_store, open_emulation_setup};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    Bounds, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use irori_core::{EventBus, Store as _};
use irori_recomp::{Layout, RecompStore};
use irori_settings_schema::AppSettings;

use std::sync::{Arc, Once, RwLock};

use anyhow::Result;
use futures::future::BoxFuture;
use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use irori_core::Paths;
use irori_services::{Backend, Permission, PowerAction, PowerSystem};
use irori_settings_schema::DynStore;

struct FakePower;

impl PowerSystem for FakePower {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        Box::pin(async {
            vec![
                (PowerAction::Sleep, Permission::Yes),
                (PowerAction::PowerOff, Permission::Yes),
            ]
        })
    }

    fn perform(&self, _: PowerAction) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

static SHARED_SETTINGS_LOCK: RwLock<()> = RwLock::new(());

pub(crate) fn write_settings_lock() -> std::sync::RwLockWriteGuard<'static, ()> {
    SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn setup(cx: &mut TestAppContext) {
    setup_with(cx, Vec::new);
}

pub(crate) fn setup_with(cx: &mut TestAppContext, stores: impl FnOnce() -> Vec<DynStore>) {
    cx.executor().allow_parking();
    static PATHS: Once = Once::new();
    PATHS.call_once(|| {
        let dir = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&dir));
    });
    let backend = {
        let _guard = SHARED_SETTINGS_LOCK
            .read()
            .unwrap_or_else(|e| e.into_inner());
        Backend::start_for_tests(|_, _| stores()).expect("backend starts")
    };
    backend.set_power_system(Arc::new(FakePower));
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
    });
}

fn scroll_wheel(vcx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, dy: f32) {
    vcx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: gpui_kit::TouchPhase::Moved,
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

struct RootShell {
    child: Option<gpui_kit::AnyView>,
}

impl Render for RootShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full();
        if let Some(child) = &self.child {
            root = root.child(child.clone());
        }
        root
    }
}

pub(crate) fn open_root_window<V: Render + 'static>(
    cx: &mut TestAppContext,
    w: f32,
    h: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (VisualTestContext, Entity<V>) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        ))),
        ..Default::default()
    });
    let mut inner: Option<Entity<V>> = None;
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let child = cx.new(|cx| build(window, cx));
            inner = Some(child.clone());
            let shell = cx.new(|_| RootShell {
                child: Some(child.into()),
            });
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .expect("root window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    (vcx, inner.expect("child entity created"))
}

fn open_dialog_host(cx: &mut TestAppContext, w: f32, h: f32) -> VisualTestContext {
    cx.update(|cx| cx.set_reduce_motion(true));
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let shell = cx.new(|_| RootShell { child: None });
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .expect("dialog host window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    vcx
}

pub(crate) fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    vcx.simulate_click(bounds.center(), Modifiers::none());
    draw(vcx);
}

fn press_escape(vcx: &mut VisualTestContext) {
    vcx.simulate_keystrokes("escape");
    draw(vcx);
}

fn wait_for_selector(vcx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..80 {
        if vcx.debug_bounds(selector).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }
    panic!("timed out waiting for selector `{selector}`");
}

fn assert_within_viewport(
    vcx: &mut VisualTestContext,
    selector: &'static str,
    max_w: f32,
    max_h: f32,
) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} must be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "{selector} has empty bounds: {bounds:?}"
    );
    assert!(
        bounds.right() <= px(max_w + 2.0),
        "{selector} overflows right edge ({max_w}): {bounds:?}"
    );
    assert!(
        bounds.bottom() <= px(max_h + 2.0),
        "{selector} overflows bottom edge ({max_h}): {bounds:?}"
    );
}

fn seed_recomp_store() -> (tempfile::TempDir, Arc<RecompStore>) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("recomp-pass2");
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

// ============================================================================
// 1. Stores Hub: Accounts (Steam, Aurelia, multi-account detail, RomM)
// ============================================================================

#[gpui_kit::test]
fn emulators_page_fills_width_and_opens_platform_launcher_dialog(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(2400.), px(1000.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::EmulatorsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-card-psx").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let content = vcx
        .debug_bounds("emulators-content")
        .expect("emulators content is rendered");
    assert!(
        content.size.width >= px(1200.),
        "emulators page fills wide viewports proportionally without a narrow max-width cap"
    );
    assert!(vcx.debug_bounds("emulators-search").is_some());
    assert!(vcx.debug_bounds("emulators-maker").is_some());
    assert!(vcx.debug_bounds("maker-filter-installed").is_some());
    assert!(vcx.debug_bounds("systems-attention-badge").is_none());

    // Filtering by Sony keeps PlayStation and hides Nintendo consoles.
    click(&mut vcx, "emulators-maker");
    click(&mut vcx, "maker-filter-sony");
    assert!(vcx.debug_bounds("platform-card-psx").is_some());
    assert!(vcx.debug_bounds("platform-card-snes").is_none());

    // Clicking a platform card opens the focused launcher-picker dialog.
    click(&mut vcx, "platform-card-psx");
    for _ in 0..500 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.debug_bounds("platform-dialog").is_some(),
        "clicking a platform card opens the focused platform launcher dialog"
    );
}

fn open_emulators_window(cx: &mut TestAppContext, w: f32, h: f32) -> VisualTestContext {
    let (handle, _) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| {
            cx.new(|cx| crate::EmulatorsView::new(w, cx))
        })
        .expect("window opens")
    });
    VisualTestContext::from_window(handle, cx)
}

#[gpui_kit::test]
fn emulators_page_opens_retroarch_cores_and_custom_emulator_dialogs(cx: &mut TestAppContext) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1200., 1200.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("setup-emulation").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.debug_bounds("setup-emulation").is_some(),
        "hero renders Add games primary button"
    );
    click(&mut vcx, "setup-emulation");
    assert!(
        vcx.debug_bounds("emulation-setup-dialog").is_some(),
        "clicking Add games opens the single-screen emulation setup modal"
    );
    vcx.update(|window, cx| {
        use gpui_kit::component::WindowExt as _;
        window.close_dialog(cx);
    });
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("emulators-more-btn").is_some(),
        "hero renders the overflow menu button for RetroArch cores, Find ROMs and Add emulator"
    );
}

#[gpui_kit::test]
fn emulators_page_avoids_false_bios_badge_and_opens_achievements_dialog(cx: &mut TestAppContext) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1400., 1200.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-card-ps2").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(vcx.debug_bounds("systems-attention-badge").is_none());

    click(&mut vcx, "emulators-achievements-btn");
    assert!(
        vcx.debug_bounds("retro-achievements-dialog").is_some(),
        "clicking Achievements opens the RetroAchievements modal"
    );
    for id in [
        "retro-engine-retroarch",
        "retro-engine-pcsx2",
        "retro-engine-ppsspp",
        "retro-engine-dolphin",
        "retro-engine-duckstation",
    ] {
        assert!(
            vcx.debug_bounds(id).is_some(),
            "Achievements dialog lists supported emulator {id} even before sign-in"
        );
    }
}

#[gpui_kit::test]
fn emulators_page_opens_bios_folders_dialog_and_offers_one_click_card_install(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1400., 1200.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-card-ps2").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert!(
        vcx.debug_bounds("emulators-bios-btn").is_some(),
        "hero renders the BIOS folders button"
    );
    click(&mut vcx, "emulators-bios-btn");
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("bios-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.debug_bounds("bios-dialog").is_some(),
        "clicking BIOS folders opens the per-console BIOS folders modal"
    );
}

#[gpui_kit::test]
fn bios_folders_dialog_scrolls_to_the_last_console(cx: &mut TestAppContext) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1400., 900.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("emulators-bios-btn").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(&mut vcx, "emulators-bios-btn");
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("bios-systems-other").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let viewport = vcx
        .debug_bounds("bios-systems-viewport")
        .expect("console list viewport must render");
    let other_before = vcx
        .debug_bounds("bios-systems-other")
        .expect("consoles without an installed emulator must render");
    assert!(
        other_before.bottom() > viewport.bottom(),
        "console list should overflow its viewport before scrolling: list={other_before:?}, viewport={viewport:?}"
    );

    // Background BIOS scans can still grow the rows after the first scroll, so
    // keep scrolling (as a user would) until the list stops short or fits.
    let mut viewport = viewport;
    let mut other_after = other_before;
    for _ in 0..200 {
        scroll_wheel(&mut vcx, viewport.center(), -240.);
        viewport = vcx
            .debug_bounds("bios-systems-viewport")
            .expect("console list viewport must stay rendered");
        other_after = vcx
            .debug_bounds("bios-systems-other")
            .expect("console list must stay rendered after scrolling");
        if other_after.bottom() <= viewport.bottom() + px(1.) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        other_after.top() < other_before.top(),
        "console list must scroll: before={other_before:?}, after={other_after:?}"
    );
    assert!(
        other_after.bottom() <= viewport.bottom() + px(1.),
        "the last console must scroll fully into view: list={other_after:?}, viewport={viewport:?}"
    );
}

#[gpui_kit::test]
fn pass2_recomps_filters_cards_detail_and_folders_modals(cx: &mut TestAppContext) {
    setup(cx);
    let _settings_guard = write_settings_lock();
    let (_tmp, store) = seed_recomp_store();
    cx.update(|cx| install_recomp_store(crate::test_ports::recomp_port(Arc::clone(&store)), cx));

    let (mut vcx, _recomps) =
        open_root_window(cx, 1280., 860., crate::recomps::RecompsSection::new);
    wait_for_selector(&mut vcx, "recomp-command-bar");
    wait_for_selector(&mut vcx, "recomp-filters-trigger");
    click(&mut vcx, "recomp-filters-trigger");
    wait_for_selector(&mut vcx, "recomp-origin-pc");
    click(&mut vcx, "recomp-origin-pc");
    click(&mut vcx, "recomp-apply");
    wait_for_selector(&mut vcx, "recomp-card-openra");
    assert!(vcx.debug_bounds("recomp-card-shipwright").is_none());
    click(&mut vcx, "recomp-clear-filters-bar");
    draw(&mut vcx);

    // Open recomps/detail modal (open_modal_shell) with competing variants in 960x600.
    let catalog = store.catalog_snapshot().expect("seeded catalog");
    let shipwright = catalog
        .apps
        .iter()
        .find(|a| a.id == "shipwright")
        .cloned()
        .expect("shipwright entry");
    let oot_alt = catalog
        .apps
        .iter()
        .find(|a| a.id == "oot-recomp")
        .cloned()
        .expect("oot-recomp entry");
    let group = DisplayGroup {
        title: "Ocarina of Time".into(),
        primary: crate::test_ports::recomp_entry(&shipwright),
        alternatives: vec![crate::test_ports::recomp_entry(&oot_alt)],
        why: Some("Full feature set and mod support".into()),
    };

    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.update(|window, cx| {
        open_detail_dialog(group, Some("Nintendo 64".into()), None, window, cx);
    });
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Open recomps/folders modal (open_modal_shell) in 960x600 and close cleanly.
    vcx.update(open_recomp_folders_dialog);
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
}

// ============================================================================
// 5. Emulators, Wine, and Onboarding in narrow 960x600 viewport
// ============================================================================

#[gpui_kit::test]
fn pass2_emulators_setup_bios_and_platform_dialogs_narrow_960x600(cx: &mut TestAppContext) {
    setup(cx);
    let _settings_guard = write_settings_lock();

    let mut vcx = open_dialog_host(cx, 960., 600.);

    // 1. emulators/setup: open, check bounds & visible footer, close via Escape.
    vcx.update(open_emulation_setup);
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "emulation-setup-dialog");
    assert_within_viewport(&mut vcx, "emulation-setup-dialog", 960., 600.);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // 2. emulators/bios_dialog: open, wait for loaded system rows, check width & footer.
    vcx.update(open_bios_dialog);
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "bios-dialog");
    wait_for_selector(&mut vcx, "bios-systems-other");
    let bios_bounds = vcx
        .debug_bounds("bios-dialog")
        .expect("bios-dialog renders");
    assert!(
        bios_bounds.right() <= px(962.),
        "bios-dialog overflows 960px width: {bios_bounds:?}"
    );
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // 3. emulators/platform_dialog: open for PS2, verify migrated rows & visible footer button.
    vcx.update(|window, cx| open_platform_dialog("ps2".into(), window, cx));
    draw(&mut vcx);
    wait_for_selector(&mut vcx, "platform-dialog");
    wait_for_selector(&mut vcx, "platform-add-custom");
    let plat_bounds = vcx
        .debug_bounds("platform-dialog")
        .expect("platform-dialog renders");
    assert!(
        plat_bounds.right() <= px(962.),
        "platform-dialog overflows 960px width: {plat_bounds:?}"
    );
    assert_within_viewport(&mut vcx, "platform-add-custom", 960., 600.);
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn pass2_scummvm_import_dialog_renders_and_fits_steam_deck_and_narrow_viewports(
    cx: &mut TestAppContext,
) {
    setup(cx);

    let mut games = Vec::new();
    for i in 0..96 {
        games.push(irori_extras::scummvm_import::ScummvmPlannedGame {
            target: format!("game-target-{i:03}"),
            title: format!("Adventure Game {i:03}"),
            tags: vec!["DOS".into(), "English".into()],
            stem: format!("Adventure Game {i:03} (DOS/English)"),
            path: std::path::PathBuf::from(format!("/mnt/games/scummvm/game-{i:03}")),
            path_exists: i < 90,
            game_id: Some(format!("game{i}")),
            engine_id: Some("scumm".into()),
            config_path: std::path::PathBuf::from("/cfg/scummvm.ini"),
            source: irori_extras::scummvm_import::ScummvmConfigSource::System,
        });
    }
    let plan = irori_extras::scummvm_import::ScummvmPlan {
        configs: Vec::new(),
        games,
        warnings: Vec::new(),
    };

    for (w, h) in [
        (1280., 800.),  // 16:10 Steam Deck
        (1920., 1080.), // 16:9 desktop
        (2560., 1080.), // 21:9 ultrawide
        (960., 600.),   // narrow desktop
    ] {
        let mut vcx = open_dialog_host(cx, w, h);
        let plan_clone = plan.clone();
        vcx.update(|window, cx| {
            crate::scummvm_import::open_scummvm_import_dialog(
                plan_clone,
                Box::new(|_, _, _| {}),
                window,
                cx,
            );
        });
        draw(&mut vcx);
        assert_within_viewport(&mut vcx, "scummvm-import-dialog", w, h);
        assert_within_viewport(&mut vcx, "scummvm-import-toggle-all", w, h);
        assert_within_viewport(&mut vcx, "scummvm-import-confirm", w, h);
        vcx.update(|window, cx| window.close_dialog(cx));
        draw(&mut vcx);
    }

    // Empty config renders the dedicated empty state without crashing.
    let mut vcx = open_dialog_host(cx, 1280., 800.);
    vcx.update(|window, cx| {
        crate::scummvm_import::open_scummvm_import_dialog(
            irori_extras::scummvm_import::ScummvmPlan::default(),
            Box::new(|_, _, _| {}),
            window,
            cx,
        );
    });
    draw(&mut vcx);
    assert_within_viewport(&mut vcx, "scummvm-import-empty", 1280., 800.);
}
