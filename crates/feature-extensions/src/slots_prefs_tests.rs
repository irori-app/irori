use irori_packs::composition::PackComposition;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px,
    size,
};
use irori_core::Paths;
use irori_packs::{InstalledPack, PackManifest, ThemeModePref, ThemeSeed};
use irori_services::Backend;
use irori_settings_schema::settings::PackSlotsPrefs;
use irori_ui::hooks::PackApplyCallbacks;

use super::live::SlotRequest;
use super::*;

// Paths is a process singleton. GPUI fixtures otherwise read or overwrite
// each other's settings.json while testing commit, reboot and restoration.
// Use the same binary, a single exact case, and an independently cleaned temp
// directory. An empty test selection must fail, never pass silently.
pub(super) fn isolated(module: &str, name: &str) -> bool {
    const CHILD: &str = "IRORI_TEST_ISOLATED_PROFILE";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let case = format!("{}::{name}", module.split_once("::").unwrap().1);
    let home = tempfile::tempdir().unwrap();
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .env("TMPDIR", home.path())
        .env("IRORI_HOME", home.path())
        .args(["--exact", &case, "--nocapture"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && log.contains("1 passed"),
        "{log}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    true
}

fn init_test_paths() {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let _ = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("create temp test paths dir");
        let _ = Paths::init(Paths::under(tmp.path()));
        tmp
    });
}

fn sample_installed_pack(id: &str) -> InstalledPack {
    let json = format!(
        r##"{{
            "manifest_version": 2,
            "id": "{id}",
            "name": "Ember Dusk",
            "version": "1.0.0",
            "seed": {{
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "#ff6b2c"
            }}
        }}"##
    );
    InstalledPack {
        manifest: PackManifest::parse_bytes(json.as_bytes()).expect("parse manifest"),
        dir: PathBuf::from(format!("/data/packs/{id}")),
    }
}

#[test]
fn parses_theme_seed_into_four_swatch_colors_and_rejects_invalid_hex() {
    let valid = ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#121016".into(),
        surface: "#1c1824".into(),
        foreground: "#f3effa".into(),
        accent: "#ff6b2c".into(),
        highlight: None,
    };
    let swatch = seed_swatch_colors(&valid).expect("valid seed parses");
    assert!(swatch.accent.a > 0.99);
    assert!(swatch.background.l < swatch.foreground.l);

    let broken = ThemeSeed {
        accent: "not-a-color".into(),
        ..valid
    };
    assert!(seed_swatch_colors(&broken).is_none());
}

#[test]
fn responsive_column_helpers_cover_narrow_steam_deck_16_9_and_ultrawide() {
    // Narrow 960x600 (minus sidebar ~40 rem)
    assert_eq!(slot_grid_columns(40.0), 1);
    assert_eq!(pack_cards_columns(40.0), 1);

    // 16:10 Steam Deck (1280x800 ~71 rem) and 16:9 1440x900 (~80 rem)
    assert_eq!(slot_grid_columns(71.0), 2);
    assert_eq!(pack_cards_columns(71.0), 2);

    // 16:9 1920x1080 (~106 rem) and 21:9 (~140 rem) / 32:9 (~280 rem)
    assert_eq!(slot_grid_columns(106.0), 3);
    assert_eq!(pack_cards_columns(106.0), 3);
    assert_eq!(slot_grid_columns(140.0), 3);
    assert_eq!(pack_cards_columns(140.0), 4);
}

#[test]
fn resolves_effective_desktop_and_icon_pack_targets_from_slots() {
    let service = irori_packs::PacksService::new("/data/packs".into());
    let mut slots = PackSlotsPrefs {
        primary_pack: Some("community.primary".into()),
        ..Default::default()
    };
    for pin in [None, Some("community.icons")] {
        slots.icon_pack = pin.map(String::from);
        let view = PackComposition::active(&service, &slots);
        assert_eq!(view.id(PackSlotKind::Desktop), Some("community.primary"));
        assert_eq!(
            view.id(PackSlotKind::Icon),
            pin.or(Some("community.primary"))
        );
    }
    slots.clear();
    let view = PackComposition::active(&service, &slots);
    assert!(
        PackSlotKind::ALL
            .iter()
            .all(|slot| view.id(*slot).is_none())
    );
}

#[gpui_kit::test]
fn superseded_slot_requests_never_commit(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let a = SlotRequest::begin(cx, &Default::default(), &Default::default());
        let b = SlotRequest::begin(cx, &Default::default(), &Default::default());
        let second_a = SlotRequest::begin(cx, &Default::default(), &Default::default());
        assert!(!a.is_current(cx));
        assert!(!b.is_current(cx));
        assert!(second_a.is_current(cx));
    });
}

#[gpui_kit::test]
async fn pack_slots_panel_renders_six_slots_and_applies_live_callbacks(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "pack_slots_panel_renders_six_slots_and_applies_live_callbacks",
    ) {
        return;
    }
    cx.executor().allow_parking();
    let applied = cx.new(|_| 0usize);
    let signal = applied.clone();
    init_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    let dir = backend.packs.packs_root().join("community.ember");
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    let manifest = sample_installed_pack("community.ember").manifest;
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(dir.join("icons/play.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 1L8 8Z"/></svg>"#).unwrap();
    backend.packs.invalidate_inventory();
    let icon_swaps: Arc<Mutex<Vec<Option<PathBuf>>>> = Arc::new(Mutex::new(Vec::new()));
    let sound_invalidations = Arc::new(AtomicUsize::new(0));
    let trial_clears = Arc::new(AtomicUsize::new(0));

    let swaps_cb = Arc::clone(&icon_swaps);
    let sounds_cb = Arc::clone(&sound_invalidations);
    let clears_cb = Arc::clone(&trial_clears);
    let callbacks = PackApplyCallbacks {
        swap_icon_overlay: Some(Arc::new(move |dir, cx| {
            signal.update(cx, |count, cx| {
                *count += 1;
                cx.notify();
            });
            swaps_cb.lock().expect("lock swaps").push(dir.map(|store| {
                assert!(store.get("icons/play.svg").is_some());
                store.source
            }));
        })),
        invalidate_sound_pack_cache: Some(Arc::new(move || {
            sounds_cb.fetch_add(1, Ordering::SeqCst);
        })),
        arm_trial_sentinel: None,
        clear_trial_sentinel: Some(Arc::new(move || {
            clears_cb.fetch_add(1, Ordering::SeqCst);
        })),
    };

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let panel_cb = callbacks.clone();
    let (handle, entity) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| PackSlotsPanel::new(panel_cb, window, cx))
        })
        .expect("open pack slots panel window")
    });

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    for selector in [
        "pack-slots-panel",
        "addons-pack-slots-card",
        "addons-installed-packs-card",
        "addons-packs-import-zip",
        "addons-packs-import-folder",
        "pack-slot-card-primary",
        "pack-slot-card-desktop",
        "pack-slot-card-bigpicture",
        "pack-slot-card-icon",
        "pack-slot-card-glyph",
        "pack-slot-card-sound",
        "slot-primary-default",
        "slot-icon-inherit",
        "slot-icon-default",
    ] {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected {selector} to render"));
        assert!(
            bounds.size.width > px(0.) && bounds.size.height > px(0.),
            "{selector} bounds empty: {bounds:?}"
        );
    }

    // Apply a primary pack slot and confirm settings persistence + live callbacks run.
    vcx.update(|window, cx| {
        entity.update(cx, |panel, cx| {
            panel.apply_slots(
                false,
                Some((PackSlotKind::Primary, Some("community.ember".into()))),
                window,
                cx,
            );
        });
    });
    // GPUI parking does not imply that the Tokio asset loader has finished.
    cx.condition(&applied, |count, _| *count >= 1).await;
    vcx.run_until_parked();
    assert_eq!(
        backend.settings.app().ui.pack_slots.primary_pack.as_deref(),
        Some("community.ember")
    );
    assert!(sound_invalidations.load(Ordering::SeqCst) >= 1);
    assert!(trial_clears.load(Ordering::SeqCst) == 0);
    assert_eq!(
        icon_swaps
            .lock()
            .expect("lock swaps")
            .last()
            .cloned()
            .flatten(),
        Some(dir)
    );

    let initial_revision = cx.read(irori_ui::pack_theme::active_pack_revision);
    assert!(initial_revision > 0);
    let sounds_before_icons = sound_invalidations.load(Ordering::SeqCst);
    // Select Irori icons without changing the primary pack, then resume inheritance.
    for (selector, expected) in [
        ("slot-icon-default", None),
        ("slot-icon-inherit", Some("community.ember")),
    ] {
        let pos = vcx.debug_bounds(selector).unwrap().center();
        let previous = cx.read_entity(&applied, |count, _| *count);
        vcx.simulate_click(pos, Default::default());
        cx.condition(&applied, |count, _| *count > previous).await;
        vcx.run_until_parked();
        assert_eq!(
            backend.settings.app().ui.pack_slots.effective_icon_pack(),
            expected
        );
        assert_eq!(
            icon_swaps.lock().unwrap().last().unwrap().is_some(),
            expected.is_some()
        );
    }
    assert_eq!(
        sound_invalidations.load(Ordering::SeqCst),
        sounds_before_icons
    );
    assert_eq!(
        cx.read(irori_ui::pack_theme::active_pack_revision),
        initial_revision
    );
    let swaps_before_sound = icon_swaps.lock().unwrap().len();
    for slot in [
        PackSlotKind::Sound,
        PackSlotKind::Glyph,
        PackSlotKind::BigPicture,
    ] {
        vcx.update(|window, cx| {
            entity.update(cx, |panel, cx| {
                panel.apply_slots(
                    false,
                    Some((slot, Some(PackSlotsPrefs::BUILTIN.into()))),
                    window,
                    cx,
                );
            });
        });
        vcx.run_until_parked();
    }
    assert_eq!(
        sound_invalidations.load(Ordering::SeqCst),
        sounds_before_icons + 1
    );
    assert_eq!(icon_swaps.lock().unwrap().len(), swaps_before_sound);
    assert_eq!(
        cx.read(irori_ui::pack_theme::active_pack_revision),
        initial_revision
    );
    // Reset all slots and confirm slots clear to default.
    let before_reset = cx.read_entity(&applied, |count, _| *count);
    vcx.update(|window, cx| {
        entity.update(cx, |panel, cx| {
            panel.apply_slots(true, None, window, cx);
        });
    });
    cx.condition(&applied, |count, _| *count > before_reset)
        .await;
    vcx.run_until_parked();
    assert!(backend.settings.app().ui.pack_slots.is_empty());

    // Big Picture surface mounts cleanly without desktop file-picker buttons.
    let bp_cb = callbacks;
    let bp_options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (bp_handle, _) = cx.update(|cx| {
        gpui_kit::open_window(bp_options, cx, |window, cx| {
            cx.new(|cx| {
                PackSlotsPanel::with_surface(bp_cb, PackPanelSurface::BigPicturePacks, window, cx)
            })
        })
        .expect("open bp pack slots panel window")
    });
    let mut bp_vcx = VisualTestContext::from_window(bp_handle, cx);
    bp_vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    bp_vcx.run_until_parked();
    assert!(bp_vcx.debug_bounds("addons-pack-slots-card").is_some());
    assert!(bp_vcx.debug_bounds("addons-packs-import-zip").is_none());
}

#[gpui_kit::test]
fn pack_layout_switch_preserves_local_values_and_updates_live(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "pack_layout_switch_preserves_local_values_and_updates_live",
    ) {
        return;
    }
    use gpui_kit::{Context, IntoElement, Render};
    struct Body(Backend);
    impl Render for Body {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .children(super::layout::controls(&self.0, &Default::default(), cx))
        }
    }
    cx.executor().allow_parking();
    init_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let original = backend.settings.app().ui.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(),cx);
        crate::init(cx);
        backend.settings.update_app(|a| a.ui.pack_layout.radius=true);
        irori_ui::pack_theme::stage_active_pack(Some(irori_ui::pack_theme::LoadedDesktopPack {
            dir:Default::default(),discovered:Default::default(),parts: None, is_dev:true,
            manifest:serde_json::from_value(serde_json::json!({
                "manifest_version":2,"name":"Aurora","id":"community.layout","version":"1.0.0","targets":["desktop"],
                "desktop":{"card":{"radius":18}}
            })).unwrap()
        }),cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx|cx.new(|_|Body(backend.clone()))).unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let drain = |v: &mut VisualTestContext| {
        let (tx, rx) = std::sync::mpsc::channel();
        v.update(|_, cx| irori_ui::state::enqueue_blocking(cx, move |_| tx.send(()).unwrap()));
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        v.run_until_parked();
    };
    for expected in [false, true] {
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("pack-layout-density").is_none());
        let bounds = vcx.debug_bounds("pack-layout-radius").unwrap();
        let mut pos = bounds.center();
        pos.x = bounds.left() + px(12.);
        vcx.simulate_click(pos, Default::default());
        drain(&mut vcx);
        vcx.run_until_parked();
        let ui = backend.settings.app().ui.clone();
        assert_eq!(ui.pack_layout.radius, expected);
        assert_eq!(ui.cover_corners, original.cover_corners);
        assert_eq!(
            cx.read(|cx| irori_ui::pack_theme::active_layout(&ui, cx))
                .radius,
            expected.then_some(18.)
        );
    }
    // A temporary look can start between painting a switch and dispatching
    // its click. Neither an old click nor a fresh one may escape Discard.
    let mut pos = vcx.debug_bounds("pack-layout-radius").unwrap().center();
    pos.x = vcx.debug_bounds("pack-layout-radius").unwrap().left() + px(12.);
    vcx.update(|_, cx| {
        crate::trial_bar::ensure_runtime(cx)
            .state
            .enter_active_trial("community.layout".into(), "Aurora".into(), "1.0.0".into());
    });
    vcx.simulate_click(pos, Default::default());
    drain(&mut vcx);
    vcx.run_until_parked();
    assert!(
        backend.settings.app().ui.pack_layout.radius,
        "trial wrote the saved look"
    );
    vcx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    assert!(vcx.debug_bounds("pack-layout-radius").is_none());
    vcx.update(|_, cx| crate::trial_bar::ensure_runtime(cx).state = Default::default());
    backend
        .settings
        .update_app(|a| a.ui.pack_layout = original.pack_layout);
}
