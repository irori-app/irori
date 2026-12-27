use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use irori_engines::releases::Release;
use irori_engines::state::ExternalPortableInstall;
use irori_engines::{CatalogOrigin, EngineManifest, Installation, Origin, ReleaseChannel};

use super::*;

fn built_in(id: &str) -> Arc<EngineManifest> {
    let json = irori_engines::BUILT_IN
        .iter()
        .find(|(bid, _)| *bid == id)
        .map(|(_, j)| *j)
        .expect("built-in engine");
    Arc::new(EngineManifest::parse(json).expect("manifest parses"))
}

fn make_release(version: &str) -> Release {
    Release {
        version: version.into(),
        url: format!("https://example.invalid/{version}.zip"),
        size: Some(42_000_000),
        date: Some("2026-12-01".into()),
        file_name: format!("emu-{version}.zip"),
        sha256: Some("deadbeef".into()),
        checksum_url: None,
        extras: Vec::new(),
    }
}

fn sample_status(id: &str, origin: Origin, ver: Option<&str>) -> EngineStatus {
    let manifest = built_in(id);
    let external_portable = (origin == Origin::ExternalPortable).then(|| ExternalPortableInstall {
        dir: PathBuf::from("/tmp/portable/rpcs3"),
        program: PathBuf::from("/tmp/portable/rpcs3/rpcs3"),
        version: ver.map(String::from),
        extra_preserve: Vec::new(),
        updated_at: String::new(),
    });
    let installations = if ver.is_some() || origin == Origin::System {
        vec![Installation {
            engine: id.into(),
            origin,
            version: ver.map(String::from),
            program: format!("/tmp/{id}").into(),
            flatpak: None,
            dir: external_portable.as_ref().map(|e| e.dir.clone()),
            size: 100,
        }]
    } else {
        Vec::new()
    };
    EngineStatus {
        installations,
        default: None,
        cores: Vec::new(),
        managed_flatpak: None,
        origin: CatalogOrigin::Official,
        effective_channel: ReleaseChannel::Stable,
        channel_overridden: false,
        effective_track_only: false,
        external_portable,
        rollback_version: None,
        data_home: PathBuf::new(),
        manifest,
    }
}

#[test]
fn latest_update_detects_external_portable_updates() {
    let st = sample_status("rpcs3", Origin::ExternalPortable, Some("0.0.34"));
    let mut map = HashMap::new();
    map.insert("rpcs3".into(), vec![make_release("0.0.35")]);
    let upd = ui::latest_update(&map, &st).expect("external portable detects newer release");
    assert_eq!(upd.version, "0.0.35");

    let mut same = HashMap::new();
    same.insert("rpcs3".into(), vec![make_release("0.0.34")]);
    assert!(ui::latest_update(&same, &st).is_none());
}

#[gpui_kit::test]
fn catalog_tab_filters_and_dialogs_fit_compact_window(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (handle, view) = cx.update(|cx| {
        cx.set_reduce_motion(true);
        let bounds = Bounds::centered(None, size(px(960.), px(640.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| EmulatorsView::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-card-ps2").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    // Populate deterministic statuses (one outdated managed, one external portable, one available).
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut pcsx2 = sample_status("pcsx2", Origin::Managed, Some("2.0.0"));
            pcsx2.rollback_version = Some("1.8.0".into());
            let rpcs3 = sample_status("rpcs3", Origin::ExternalPortable, Some("0.0.34"));
            let dolphin = sample_status("dolphin", Origin::Managed, None);
            v.statuses = Some(vec![pcsx2, rpcs3, dolphin]);
            v.releases
                .insert("pcsx2".into(), vec![make_release("2.4.0")]);
            v.releases
                .insert("rpcs3".into(), vec![make_release("0.0.35")]);
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    // Switch to Catalog tab via CapsuleTabs pill.
    let catalog_tab = vcx
        .debug_bounds("emulators-tab-catalog")
        .expect("Catalog tab pill renders");
    vcx.simulate_click(catalog_tab.center(), Modifiers::none());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });

    assert!(vcx.debug_bounds("catalog-row-pcsx2").is_some());
    assert!(vcx.debug_bounds("catalog-row-rpcs3").is_some());
    assert!(vcx.debug_bounds("catalog-row-dolphin").is_some());
    assert!(vcx.debug_bounds("emulators-catalogs-btn").is_some());
    assert!(vcx.debug_bounds("emulators-add-source-btn").is_some());
    assert!(vcx.debug_bounds("catalog-check-updates").is_some());

    // Filter to Updates only: Dolphin (uninstalled) disappears while PCSX2 & RPCS3 stay.
    let updates_chip = vcx
        .debug_bounds("catalog-filter-updates")
        .expect("Updates filter chip renders");
    vcx.simulate_click(updates_chip.center(), Modifiers::none());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(vcx.debug_bounds("catalog-row-pcsx2").is_some());
    assert!(vcx.debug_bounds("catalog-row-rpcs3").is_some());
    assert!(vcx.debug_bounds("catalog-row-dolphin").is_none());

    // Open Catalogs dialog and verify it fits inside 960x640 window.
    vcx.update(|w, cx| {
        catalogs_dialog::open_catalogs_dialog(w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    let cat_dlg = vcx
        .debug_bounds("dialog-0")
        .expect("Catalogs dialog renders");
    assert!(
        cat_dlg.bottom() <= px(640.),
        "Catalogs dialog must fit window: {cat_dlg:?}"
    );

    // Open Add source dialog and verify Repository / Portable / Local tabs render and fit.
    vcx.update(|w, cx| {
        w.close_dialog(cx);
        source_dialog::open_add_source_dialog(source_dialog::SourceTab::Repository, None, w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("source-tab-repository").is_some());
    assert!(vcx.debug_bounds("source-tab-portable").is_some());
    assert!(vcx.debug_bounds("source-tab-local").is_some());
    let src_dlg = vcx
        .debug_bounds("dialog-0")
        .expect("Add source dialog renders");
    assert!(
        src_dlg.bottom() <= px(640.),
        "Add source dialog must fit window: {src_dlg:?}"
    );

    // Open Versions dialog and verify it fits cleanly.
    vcx.update(|w, cx| {
        w.close_dialog(cx);
        versions_dialog::open_versions_dialog("pcsx2".into(), w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    let ver_dlg = vcx
        .debug_bounds("dialog-0")
        .expect("Versions dialog renders");
    assert!(
        ver_dlg.bottom() <= px(640.),
        "Versions dialog must fit window: {ver_dlg:?}"
    );
}

#[gpui_kit::test]
fn emulator_tools_and_platform_filters_are_visible_without_overflow(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    for width in [554., 1010.] {
        let (handle, _) = cx.update(|cx| {
            let bounds = Bounds::centered(None, size(px(width), px(800.)), cx);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| EmulatorsView::new(w, cx)))
                .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.set_rem_size(px(18.));
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        for selector in [
            "emulators-tab-platforms",
            "emulators-tab-catalog",
            "emulators-bios-btn",
            "emulators-achievements-btn",
            "emulators-cores",
            "emulators-roms",
            "emulators-sources",
            "emulators-scummvm",
            "emulators-search",
            "emulators-maker",
        ] {
            let area = vcx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("Missing {selector}"));
            assert!(
                area.left() >= px(0.) && area.right() <= px(width + 1.),
                "{width} {selector} {area:?}"
            );
        }
        let tools = vcx.debug_bounds("emulators-cores").expect("Cores shortcut");
        vcx.simulate_click(tools.center(), Modifiers::none());
        vcx.run_until_parked();
        vcx.update(|w, cx| _ = w.draw(cx));
        assert!(vcx.debug_bounds("retroarch-cores-dialog").is_some());
    }
}
