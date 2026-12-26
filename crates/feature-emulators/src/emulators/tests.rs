use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, rems, size,
};
use irori_engines::bios::{FileState, FileStatus, SystemBios, SystemState};
use irori_engines::{EngineManifest, Host, Os};
use irori_ui::components::SystemLogo;

use super::*;

fn test_status(
    manifest: std::sync::Arc<EngineManifest>,
    installations: Vec<irori_engines::Installation>,
    default: Option<String>,
) -> EngineStatus {
    EngineStatus {
        installations,
        default,
        cores: Vec::new(),
        managed_flatpak: None,
        origin: irori_engines::CatalogOrigin::Official,
        effective_channel: irori_engines::ReleaseChannel::Stable,
        channel_overridden: false,
        effective_track_only: false,
        external_portable: None,
        rollback_version: None,
        data_home: std::path::PathBuf::new(),
        manifest,
    }
}

fn built_in_manifest(id: &str) -> EngineManifest {
    let json = irori_engines::BUILT_IN
        .iter()
        .find(|(built_in_id, _)| *built_in_id == id)
        .map(|(_, json)| *json)
        .expect("built-in engine");
    EngineManifest::parse(json).expect("built-in manifest")
}

#[test]
fn every_catalog_system_has_a_bundled_logo() {
    for sys in systems::all() {
        assert!(
            SystemLogo::of(&sys.id, rems(8.), rems(4.)).is_some(),
            "missing bundled SVG logo for system {}",
            sys.id
        );
    }
}

#[test]
fn showcase_order_preserves_all_35_featured_platforms_without_duplicates() {
    assert_eq!(ui::SHOWCASE_ORDER.len(), 35);
    let mut seen = std::collections::HashSet::new();
    for &id in ui::SHOWCASE_ORDER {
        assert!(seen.insert(id), "duplicate showcase system {id}");
        assert!(
            systems::get(id).is_some(),
            "showcase system {id} missing from catalog"
        );
    }
}

#[test]
fn maker_filter_groups_all_catalog_makers() {
    assert!(MakerFilter::Sony.matches("Sony"));
    assert!(!MakerFilter::Sony.matches("Nintendo"));
    assert!(MakerFilter::PcAndArcade.matches("NEC"));
    assert!(MakerFilter::PcAndArcade.matches("Various"));
    assert!(MakerFilter::PcAndArcade.matches("id Software"));
    assert!(!MakerFilter::PcAndArcade.matches("Microsoft"));
}

#[test]
fn can_install_engine_checks_host_and_flatpak() {
    let linux = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    let dolphin = built_in_manifest("dolphin");
    assert!(!can_install_engine(&dolphin, linux, false));
    assert!(can_install_engine(&dolphin, linux, true));
    let lichii = built_in_manifest("lichii");
    assert!(can_install_engine(&lichii, linux, false));
    assert!(can_install_engine(&lichii, linux, true));
}

#[test]
fn systems_attention_ignores_systems_without_games() {
    assert!(!system_needs_attention(0, false, true));
    assert!(!system_needs_attention(0, false, false));
    assert!(system_needs_attention(2, false, false));
    assert!(system_needs_attention(2, true, true));
    assert!(!system_needs_attention(2, true, false));
}

#[test]
fn parse_hex_color_handles_valid_and_invalid_inputs() {
    assert!(ui::parse_hex_color("#ff6b2c").is_some());
    assert!(ui::parse_hex_color("").is_none());
    assert!(ui::parse_hex_color("ff6b2c").is_none());
    assert!(ui::parse_hex_color("#fff").is_none());
    assert!(ui::parse_hex_color("#zzzzzz").is_none());
}

#[test]
fn bios_line_reports_ready_missing_and_empty_states() {
    crate::i18n::register();
    let empty = SystemBios {
        system: "nes".into(),
        state: SystemState::Ready,
        files: Vec::new(),
    };
    assert!(ui::bios_line(&empty).is_none());

    let missing = SystemBios {
        system: "ps2".into(),
        state: SystemState::Missing,
        files: vec![FileStatus {
            name: "scph39001.bin".into(),
            pattern: false,
            subdir: None,
            region: Some("USA".into()),
            state: FileState::Missing,
            found: None,
        }],
    };
    let (warn, text) = ui::bios_line(&missing).expect("missing bios produces warning line");
    assert!(warn);
    assert!(text.contains("scph39001.bin"));
}

#[gpui_kit::test]
fn emulators_page_fits_steam_deck_content_width_and_exposes_settings_links(
    cx: &mut TestAppContext,
) {
    crate::ui_tests::setup(cx);
    // ~54 rem useful content width on Steam Deck 1280x800 after Settings sidebar.
    let deck_content_w = px(972.);
    let deck_h = px(760.);
    let (handle, _) = cx.update(|cx| {
        cx.set_reduce_motion(true);
        let bounds = Bounds::centered(None, size(deck_content_w, deck_h), cx);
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

    let more_bounds = vcx
        .debug_bounds("emulators-more-btn")
        .expect("header overflow button renders");
    assert!(
        more_bounds.right() <= deck_content_w + px(1.),
        "header actions must stay within Steam Deck content width: more={more_bounds:?}"
    );

    let scraper = vcx
        .debug_bounds("emulators-scraper")
        .expect("ScreenScraper shortcut");
    vcx.simulate_click(scraper.center(), Modifiers::none());
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Settings("field:panel.screenscraper".into())
    );

    // Add games modal exposes discrete LaunchBox artwork link and clicking it navigates.
    let setup_btn = vcx
        .debug_bounds("setup-emulation")
        .expect("Add games button renders");
    vcx.simulate_click(setup_btn.center(), Modifiers::none());
    vcx.run_until_parked();
    vcx.update(|w, cx| _ = w.draw(cx));
    let launchbox_link = vcx
        .debug_bounds("setup-launchbox-link")
        .expect("Add games dialog renders discrete LaunchBox link");
    vcx.simulate_click(launchbox_link.center(), Modifiers::none());
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("emulation-setup-dialog").is_none(),
        "clicking LaunchBox artwork link closes Add games dialog"
    );
    assert_eq!(
        vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Settings("media".into()),
        "LaunchBox link navigates to Advanced -> Artwork"
    );

    // RetroAchievements modal exposes discrete General -> Integrations link and clicking it navigates.
    let retro_btn = vcx
        .debug_bounds("emulators-achievements-btn")
        .expect("RetroAchievements button renders");
    vcx.simulate_click(retro_btn.center(), Modifiers::none());
    vcx.run_until_parked();
    vcx.update(|w, cx| _ = w.draw(cx));
    let integrations_link = vcx
        .debug_bounds("retro-integrations-link")
        .expect("RetroAchievements dialog renders discrete General -> Integrations link");
    vcx.simulate_click(integrations_link.center(), Modifiers::none());
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("retro-achievements-dialog").is_none(),
        "clicking General -> Integrations link closes RetroAchievements dialog"
    );
    assert_eq!(
        vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Settings("general/integrations".into()),
        "RetroAchievements notifications link navigates to General -> Integrations"
    );
}

#[gpui_kit::test]
fn emulators_header_wraps_cleanly_on_narrow_viewport_and_with_update_all(cx: &mut TestAppContext) {
    use irori_engines::releases::Release;
    use irori_engines::{Installation, Origin};
    use std::sync::Arc;

    crate::ui_tests::setup(cx);

    for (label, w_px, with_updates, expect_wrapped) in [
        ("narrow-520", 520., false, true),
        ("deck-932-with-updates", 932., true, false),
    ] {
        let (handle, view) = cx.update(|cx| {
            let bounds = Bounds::centered(None, size(px(w_px), px(700.)), cx);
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
        for _ in 0..100 {
            vcx.run_until_parked();
            if vcx.debug_bounds("platform-card-ps2").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if with_updates {
            vcx.update(|w, cx| {
                let (_, json) = irori_engines::BUILT_IN
                    .iter()
                    .find(|(id, _)| *id == "pcsx2")
                    .expect("pcsx2");
                let manifest = Arc::new(irori_engines::EngineManifest::parse(json).unwrap());
                view.update(cx, |v, cx| {
                    v.statuses = Some(vec![test_status(
                        manifest,
                        vec![Installation {
                            engine: "pcsx2".into(),
                            origin: Origin::Managed,
                            version: Some("1.0.0".into()),
                            program: "/tmp/pcsx2".into(),
                            flatpak: None,
                            dir: None,
                            size: 100,
                        }],
                        None,
                    )]);
                    v.releases.insert(
                        "pcsx2".into(),
                        vec![Release {
                            version: "2.0.0".into(),
                            url: "https://example.invalid/pcsx2".into(),
                            size: None,
                            date: None,
                            file_name: String::new(),
                            sha256: None,
                            checksum_url: None,
                            extras: Vec::new(),
                        }],
                    );
                    cx.notify();
                });
                w.refresh();
                let _ = w.draw(cx);
            });
            vcx.run_until_parked();
        }
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let more = vcx
            .debug_bounds("emulators-more-btn")
            .unwrap_or_else(|| panic!("{label}: overflow button renders"));
        let setup_b = vcx
            .debug_bounds("setup-emulation")
            .unwrap_or_else(|| panic!("{label}: Add games button renders"));
        assert!(
            more.right() <= px(w_px) + px(1.),
            "{label}: header actions must stay inside width {w_px}: more={more:?}"
        );
        assert!(
            setup_b.top() >= more.bottom(),
            "{label}: import belongs below toolbar"
        );
        let bios = vcx.debug_bounds("emulators-bios-btn").expect("BIOS action");
        if expect_wrapped {
            assert!(
                bios.left() <= px(40.),
                "{label}: narrow header must wrap actions below title instead of crushing title: bios={bios:?}"
            );
        }
        if with_updates {
            let upd = vcx
                .debug_bounds("emulators-update-all")
                .expect("Update all button renders");
            assert!(upd.right() <= bios.left() + px(1.));
        }
    }
}

#[gpui_kit::test]
fn cores_and_custom_dialogs_scroll_vertically_to_the_bottom(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, point};

    crate::ui_tests::setup(cx);
    let (handle, _) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| EmulatorsView::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // 1. RetroArch cores modal (38 cores) must actually scroll to the bottom.
    vcx.update(|w, cx| {
        w.set_rem_size(px(18.));
        cores::open_cores_dialog(w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("retroarch-cores-rows").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let vp = vcx
        .debug_bounds("retroarch-cores-viewport")
        .expect("cores viewport renders");
    let before = vcx
        .debug_bounds("retroarch-cores-rows")
        .expect("cores rows render");
    assert!(
        before.bottom() > vp.bottom(),
        "38 RetroArch cores should overflow viewport before scrolling: rows={before:?}, vp={vp:?}"
    );
    let mut after = before;
    for _ in 0..80 {
        vcx.simulate_event(ScrollWheelEvent {
            position: vp.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
            ..Default::default()
        });
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        after = vcx
            .debug_bounds("retroarch-cores-rows")
            .expect("cores rows stay rendered");
        if after.bottom() <= vp.bottom() + px(2.) {
            break;
        }
    }
    assert!(
        after.top() < before.top(),
        "RetroArch cores list must scroll: before={before:?}, after={after:?}"
    );
    assert!(
        after.bottom() <= vp.bottom() + px(2.),
        "RetroArch cores list must scroll all the way to the last core: after={after:?}, vp={vp:?}"
    );

    // 2. Custom emulator systems checklist (35+ systems) must scroll to the bottom.
    vcx.update(|w, cx| {
        w.close_dialog(cx);
        open_custom_engine_dialog(None, w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    let cvp = vcx
        .debug_bounds("custom-systems-viewport")
        .expect("custom systems viewport renders");
    let cbefore = vcx
        .debug_bounds("custom-systems-grid")
        .expect("custom systems grid renders");
    assert!(
        cbefore.bottom() > cvp.bottom(),
        "custom systems checklist should overflow viewport before scrolling: grid={cbefore:?}, vp={cvp:?}"
    );
    let mut cafter = cbefore;
    for _ in 0..40 {
        vcx.simulate_event(ScrollWheelEvent {
            position: cvp.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
            ..Default::default()
        });
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        cafter = vcx
            .debug_bounds("custom-systems-grid")
            .expect("custom systems grid stays rendered");
        if cafter.bottom() <= cvp.bottom() + px(2.) {
            break;
        }
    }
    assert!(
        cafter.top() < cbefore.top(),
        "custom systems checklist must scroll: before={cbefore:?}, after={cafter:?}"
    );
    assert!(
        cafter.bottom() <= cvp.bottom() + px(2.),
        "custom systems checklist must reach bottom: after={cafter:?}, vp={cvp:?}"
    );
}

#[gpui_kit::test]
fn retro_and_bios_dialogs_fit_compact_window_and_retro_updates_profile_live(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    crate::ui_tests::setup(cx);
    let (handle, view) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(800.), px(540.)), cx);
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
        let retro = view.read(cx).retro.clone();
        retro::open_retro_dialog(retro, w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    let retro_dlg = vcx
        .debug_bounds("dialog-0")
        .expect("RetroAchievements dialog renders");
    assert!(
        retro_dlg.bottom() <= px(540.),
        "RetroAchievements dialog must fit 800x540 window: {retro_dlg:?}"
    );
    assert!(
        vcx.debug_bounds("retro-profile").is_none(),
        "View profile stays hidden while signed out"
    );

    // Live sign-in updates footer button without reopening the dialog.
    vcx.update(|w, cx| {
        let retro = view.read(cx).retro.clone();
        retro.update(cx, |r, cx| {
            r.account = Some("testuser".into());
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("retro-profile").is_some(),
        "View profile button appears live after sign-in"
    );

    // Live sign-out hides footer button again.
    vcx.update(|w, cx| {
        let retro = view.read(cx).retro.clone();
        retro.update(cx, |r, cx| {
            r.account = None;
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("retro-profile").is_none(),
        "View profile button hides live after sign-out"
    );

    // BIOS dialog fits 800x540 window cleanly too.
    vcx.update(|w, cx| {
        w.close_dialog(cx);
        bios_dialog::open_bios_dialog(w, cx);
        w.refresh();
        let _ = w.draw(cx);
    });
    for _ in 0..100 {
        vcx.run_until_parked();
        if vcx.debug_bounds("bios-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let bios_dlg = vcx.debug_bounds("dialog-0").expect("BIOS dialog renders");
    assert!(
        bios_dlg.bottom() <= px(540.),
        "BIOS dialog must fit 800x540 window: {bios_dlg:?}"
    );
}

#[gpui_kit::test]
fn attention_only_filter_resets_automatically_when_issues_clear(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (handle, view) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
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

    // Give PS2 one game while no emulator is installed so attention badge appears.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.counts.insert("ps2".into(), 1);
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    let badge = vcx
        .debug_bounds("systems-attention-badge")
        .expect("attention badge renders when a system with games needs attention");
    vcx.simulate_click(badge.center(), Modifiers::none());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("platform-card-ps2").is_some());
    assert!(vcx.debug_bounds("platform-card-snes").is_none());

    // Once all attention issues clear, attention_only must reset so all cards return.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.counts.clear();
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("systems-attention-badge").is_none());
    assert!(
        vcx.debug_bounds("platform-card-snes").is_some(),
        "clearing attention issues must reset attention_only instead of stranding user on empty grid"
    );
}

#[gpui_kit::test]
fn platform_dialog_keeps_open_and_configure_visible_when_update_available(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use irori_engines::releases::Release;
    use irori_engines::{Installation, Origin};
    use std::sync::Arc;

    crate::ui_tests::setup(cx);
    let (handle, _) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| EmulatorsView::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let (_, json) = irori_engines::BUILT_IN
        .iter()
        .find(|(id, _)| *id == "pcsx2")
        .expect("pcsx2");
    let manifest = Arc::new(irori_engines::EngineManifest::parse(json).unwrap());

    let dialog = vcx.update(|w, cx| {
        let dlg = cx.new(|cx| platform_dialog::PlatformDialog::new("ps2".into(), w, cx));
        let d_clone = dlg.clone();
        w.open_dialog(cx, move |d, _, _| d.child(d_clone.clone()));
        dlg
    });
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        dialog.update(cx, |d, cx| {
            // Keep background discovery from replacing the fixture during the draw.
            d._load = None;
            d._releases_load = None;
            d.statuses = Some(vec![test_status(
                manifest,
                vec![Installation {
                    engine: "pcsx2".into(),
                    origin: Origin::Managed,
                    version: Some("1.0.0".into()),
                    program: "/tmp/pcsx2".into(),
                    flatpak: None,
                    dir: None,
                    size: 100,
                }],
                None,
            )]);
            d.releases.insert(
                "pcsx2".into(),
                vec![Release {
                    version: "2.0.0".into(),
                    url: "https://example.invalid/pcsx2".into(),
                    size: None,
                    date: None,
                    file_name: String::new(),
                    sha256: None,
                    checksum_url: None,
                    extras: Vec::new(),
                }],
            );
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("platform-update-0").is_some(),
        "outdated installed emulator renders Update action"
    );
    assert!(
        vcx.debug_bounds("platform-open-0").is_some(),
        "outdated installed emulator still keeps Open action visible"
    );
    assert!(
        vcx.debug_bounds("platform-cfg-0").is_some(),
        "outdated installed emulator still keeps Configure action visible"
    );
    assert!(
        vcx.debug_bounds("platform-more-0").is_some(),
        "outdated installed emulator still keeps overflow menu visible"
    );
}

#[test]
fn recommendation_reason_text_localizes_every_variant_with_system_name() {
    crate::i18n::register();
    for reason in [
        irori_engines::RecommendationReason::Default,
        irori_engines::RecommendationReason::Accuracy,
        irori_engines::RecommendationReason::Compatibility,
        irori_engines::RecommendationReason::Performance,
        irori_engines::RecommendationReason::Features,
    ] {
        let text = platform_dialog::recommendation_reason_text(reason, "Sega Saturn");
        assert!(
            text.contains("Sega Saturn"),
            "missing system name in {text:?} for {reason:?}"
        );
        assert!(
            !text.contains("{system}"),
            "unexpanded placeholder in {text:?} for {reason:?}"
        );
    }
}

#[test]
fn closed_source_metadata_distinguishes_freeware_from_duckstation() {
    let dreamm = built_in_manifest("dreamm");
    assert!(dreamm.is_closed_source());
    let duckstation = built_in_manifest("duckstation");
    assert!(!duckstation.is_closed_source());
    assert_eq!(duckstation.license, "CC-BY-NC-ND-4.0");
}

#[gpui_kit::test]
fn platform_dialog_offers_choose_program_for_downloadable_emulators_and_recognizes_custom_exe(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    use irori_engines::{Installation, Origin};
    use std::sync::Arc;

    crate::ui_tests::setup(cx);
    let (handle, _) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| EmulatorsView::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let mut pcsx2 = built_in_manifest("pcsx2");
    if let Some(irori_engines::manifest::Source::Github { assets, .. }) = pcsx2.sources.first_mut()
    {
        assets
            .entry(Host::current().key())
            .or_insert_with(|| "^pcsx2-test\\.zip$".into());
    }
    let pcsx2 = Arc::new(pcsx2);

    let dialog = vcx.update(|w, cx| {
        let dlg = cx.new(|cx| platform_dialog::PlatformDialog::new("ps2".into(), w, cx));
        let d_clone = dlg.clone();
        w.open_dialog(cx, move |d, _, _| d.child(d_clone.clone()));
        dlg
    });
    vcx.run_until_parked();

    // 1. Uninstalled downloadable emulator (PCSX2) must expose BOTH Choose program… and Install.
    vcx.update(|w, cx| {
        dialog.update(cx, |d, cx| {
            d._load = None;
            d._releases_load = None;
            d.statuses = Some(vec![test_status(pcsx2.clone(), Vec::new(), None)]);
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("platform-pick-pcsx2").is_some(),
        "downloadable uninstalled emulator must still offer Choose program…"
    );
    assert!(
        vcx.debug_bounds("platform-install-pcsx2").is_some(),
        "downloadable uninstalled emulator keeps Install action"
    );

    // 2. Once a custom executable is registered, the row switches to installed actions
    //    (Open/Configure/More) and no longer asks for installation.
    vcx.update(|w, cx| {
        dialog.update(cx, |d, cx| {
            d.statuses = Some(vec![test_status(
                pcsx2.clone(),
                vec![Installation {
                    engine: "pcsx2".into(),
                    origin: Origin::Custom,
                    version: None,
                    program: "/tmp/portable/pcsx2-qt.exe".into(),
                    flatpak: None,
                    dir: None,
                    size: 0,
                }],
                Some("custom".into()),
            )]);
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("platform-install-pcsx2").is_none(),
        "installed custom executable must not keep asking for installation"
    );
    assert!(
        vcx.debug_bounds("platform-open-0").is_some(),
        "installed custom executable renders Open action"
    );
    assert!(
        vcx.debug_bounds("platform-more-0").is_some(),
        "installed custom executable keeps overflow menu for changing/removing program"
    );
}

#[gpui_kit::test]
fn platform_dialog_offers_choose_program_on_retroarch_core_rows_only_while_retroarch_is_missing(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    use irori_engines::{Installation, Origin};
    use std::sync::Arc;

    crate::ui_tests::setup(cx);
    let (handle, _) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| EmulatorsView::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let retroarch = Arc::new(built_in_manifest("retroarch"));

    let dialog = vcx.update(|w, cx| {
        let dlg = cx.new(|cx| platform_dialog::PlatformDialog::new("psx".into(), w, cx));
        let d_clone = dlg.clone();
        w.open_dialog(cx, move |d, _, _| d.child(d_clone.clone()));
        dlg
    });
    vcx.run_until_parked();

    let show = |installations: Vec<Installation>, vcx: &mut VisualTestContext| {
        vcx.update(|w, cx| {
            dialog.update(cx, |d, cx| {
                d._load = None;
                d._releases_load = None;
                d.statuses = Some(vec![EngineStatus {
                    installations,
                    default: None,
                    cores: Vec::new(),
                    managed_flatpak: None,
                    origin: irori_engines::CatalogOrigin::Official,
                    effective_channel: irori_engines::ReleaseChannel::Stable,
                    channel_overridden: false,
                    effective_track_only: false,
                    external_portable: None,
                    rollback_version: None,
                    data_home: std::path::PathBuf::new(),
                    manifest: retroarch.clone(),
                }]);
                cx.notify();
            });
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
    };

    // 1. Without RetroArch, a core row lets you point at your own RetroArch.
    show(Vec::new(), &mut vcx);
    assert!(
        vcx.debug_bounds("platform-pick-retroarch-swanstation")
            .is_some(),
        "core row offers Choose program… while RetroArch is missing"
    );
    assert_eq!(
        vcx.debug_bounds("platform-install-retroarch-swanstation")
            .is_some(),
        can_install_engine(
            &retroarch,
            Host::current(),
            irori_engines::flatpak::is_available()
        ),
        "core row keeps Install while RetroArch is missing, where RetroArch can be installed"
    );

    // 2. With RetroArch present but not the core, Install only fetches the core.
    show(
        vec![Installation {
            engine: "retroarch".into(),
            origin: Origin::Custom,
            version: None,
            program: "/tmp/portable/retroarch.exe".into(),
            flatpak: None,
            dir: None,
            size: 0,
        }],
        &mut vcx,
    );
    assert!(
        vcx.debug_bounds("platform-pick-retroarch-swanstation")
            .is_none(),
        "core row stops offering Choose program… once RetroArch is there"
    );
    assert!(
        vcx.debug_bounds("platform-install-retroarch-swanstation")
            .is_some(),
        "core row offers installing the missing core"
    );
    assert!(
        ["platform-more-0", "platform-more-1", "platform-more-2"]
            .into_iter()
            .any(|id| vcx.debug_bounds(id).is_some()),
        "core row keeps overflow menu to change or clear RetroArch while the core is missing"
    );
}

#[gpui_kit::test]
fn platform_dialog_marks_a_core_from_the_users_retroarch_ready_without_offering_to_remove_it(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    use irori_engines::state::CoreInstall;
    use irori_engines::{Installation, Origin};
    use std::sync::Arc;

    crate::ui_tests::setup(cx);
    let (handle, _) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| EmulatorsView::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let status = EngineStatus {
        installations: vec![Installation {
            engine: "retroarch".into(),
            origin: Origin::Custom,
            version: None,
            program: "/tmp/portable/retroarch.exe".into(),
            flatpak: None,
            dir: None,
            size: 0,
        }],
        default: Some("custom".into()),
        cores: vec![(
            "swanstation".into(),
            CoreInstall {
                path: "/tmp/portable/cores/swanstation_libretro.dll".into(),
                date: String::new(),
                size: 4,
            },
        )],
        managed_flatpak: None,
        origin: irori_engines::CatalogOrigin::Official,
        effective_channel: irori_engines::ReleaseChannel::Stable,
        channel_overridden: false,
        effective_track_only: false,
        external_portable: None,
        rollback_version: None,
        data_home: std::path::PathBuf::new(),
        manifest: Arc::new(built_in_manifest("retroarch")),
    };
    assert!(status.has_core("swanstation"));
    assert!(
        !status.core_removable("swanstation"),
        "a core in the user's RetroArch folder is never Irori's to delete"
    );

    let dialog = vcx.update(|w, cx| {
        let dlg = cx.new(|cx| platform_dialog::PlatformDialog::new("psx".into(), w, cx));
        let d_clone = dlg.clone();
        w.open_dialog(cx, move |d, _, _| d.child(d_clone.clone()));
        dlg
    });
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        dialog.update(cx, |d, cx| {
            d._load = None;
            d._releases_load = None;
            d.statuses = Some(vec![status.clone()]);
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("platform-install-retroarch-swanstation")
            .is_none(),
        "a core the user's RetroArch already has needs no install"
    );
    // Only the RetroArch row has an installation, so it is the one with Open.
    assert!(
        ["platform-open-0", "platform-open-1", "platform-open-2"]
            .into_iter()
            .any(|id| vcx.debug_bounds(id).is_some()),
        "the row is ready to play"
    );

    // CoresDialog shows a non-destructive external badge instead of a Remove button.
    let cores_dlg = vcx.update(|w, cx| {
        w.close_dialog(cx);
        let dlg = cx.new(|cx| cores::CoresDialog::new(w, cx));
        let d_clone = dlg.clone();
        w.open_dialog(cx, move |d, _, _| d.child(d_clone.clone()));
        dlg
    });
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        cores_dlg.update(cx, |d, cx| {
            d._load = None;
            d.status = Some(status);
            d.filter = cores::CoreFilter::Installed;
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("external-core-swanstation").is_some(),
        "external core shows the From RetroArch badge in CoresDialog"
    );
}
