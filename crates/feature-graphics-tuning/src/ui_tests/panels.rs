//! High-churn graphics & post-FX settings panel tests: OptiScaler, Frame Gen
//! (`mako_card`), Hex Patches, ReShade/RenoDX, vkBasalt, and Mods Quick.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_reshade::optiscaler::{FgOutput, OptiscalerConfig};
use irori_reshade::renodx::{Catalog, DOWNLOADS_URL};
use irori_reshade::{Api, Detection, GraphicsMod, Machine, Manifest};
use irori_services_media_tuning::hex_patch::{
    HexBackupState, HexCandidateBinary, HexFileEntry, HexFileStatus, HexGameStatus, HexPatchMode,
    HexPatchRecord,
};
use irori_services_media_tuning::{OptiscalerStatus, RenodxMatchKind, RenodxStatus, ReshadeStatus};

use super::{assert_bounds_in_viewport, draw_twice, open_at, open_at_with_win_game};
use crate::frame_gen::FrameGenPanel;
use crate::hex_patches::HexPatchesPanel;
use crate::mods_quick::ModsQuickPanel;
use crate::optiscaler::{OptiLane, OptiscalerPanel};
use crate::renodx::RenodxPanel;
use crate::reshade::ReshadePanel;
use crate::vkbasalt_panel::VkBasaltPanel;

fn sample_optiscaler_manifest(config: OptiscalerConfig, enabled: bool) -> Manifest {
    Manifest {
        kind: GraphicsMod::Optiscaler,
        version: "v0.7.9".into(),
        exe: PathBuf::from("/tmp/irori-opti/Binaries/Win64/Game.exe"),
        machine: Machine::X64,
        api: Api::Dxgi,
        dll: config.proxy_dll.file_name().into(),
        dir: PathBuf::from("/tmp/irori-opti/Binaries/Win64"),
        enabled,
        complete: true,
        overrides: vec!["dxgi".into(), "nvapi64".into()],
        files: Vec::new(),
        created_dirs: Vec::new(),
        addon: false,
        source: None,
        optiscaler: Some(config),
    }
}

struct OptiscalerHost {
    panel: Entity<OptiscalerPanel>,
}

impl Render for OptiscalerHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let save_bar = self.panel.read(cx).render_save_bar(self.panel.clone(), cx);
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(self.panel.clone())
            .children(save_bar)
    }
}

#[gpui_kit::test]
fn optiscaler_panel_renders_lanes_switches_on_click_and_shows_save_bar(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, host, _id, _tmp) = open_at_with_win_game(
        1280.,
        800.,
        "pass2-optiscaler-game",
        cx,
        move |id, window, cx| {
            let panel = cx.new(|cx| OptiscalerPanel::new(id, window, cx));
            OptiscalerHost { panel }
        },
    );
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);

    let base_cfg = OptiscalerConfig::default();
    let status = OptiscalerStatus {
        manifest: Some(sample_optiscaler_manifest(base_cfg, true)),
        detected: Some(Detection {
            exe: PathBuf::from("/tmp/irori-opti/Binaries/Win64/Game.exe"),
            dir: PathBuf::from("/tmp/irori-opti/Binaries/Win64"),
            machine: Machine::X64,
            api: Some(Api::Dxgi),
            dll: Some("dxgi.dll".into()),
            searched: false,
            banned: None,
        }),
        ..Default::default()
    };

    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.set_status_for_test(status, window, cx));
    });
    draw_twice(&mut vcx);

    for sel in [
        "optiscaler-lane-upscaling",
        "optiscaler-lane-framegen",
        "optiscaler-lane-latency",
    ] {
        let b = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} missing"));
        assert_bounds_in_viewport(sel, b, 1280., 800.);
    }
    assert!(vcx.debug_bounds("optiscaler-save-bar").is_none());

    // Clicking the FrameGen lane switches the active master-detail editor.
    let fg_lane = vcx.debug_bounds("optiscaler-lane-framegen").unwrap();
    vcx.simulate_click(fg_lane.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| panel.read(cx).active_lane_for_test()),
        Some(OptiLane::FrameGen)
    );

    // Mutating fg_output surfaces the pinned save bar.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.set_fg_output_for_test(FgOutput::OptiFg, cx));
    });
    draw_twice(&mut vcx);
    let save_bar = vcx
        .debug_bounds("optiscaler-save-bar")
        .expect("optiscaler-save-bar should show when edits are pending");
    assert_bounds_in_viewport("optiscaler-save-bar", save_bar, 1280., 800.);

    // Busy/installing state renders progress and disables lane clicks.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.set_installing_for_test(Some(42.0), cx));
    });
    draw_twice(&mut vcx);
    assert!(vcx.debug_bounds("optiscaler-save-bar").is_none());
    let latency_lane = vcx.debug_bounds("optiscaler-lane-latency").unwrap();
    vcx.simulate_click(latency_lane.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| panel.read(cx).active_lane_for_test()),
        Some(OptiLane::FrameGen),
        "lane click must stay disabled while installing"
    );

    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.clear_busy_for_test(cx));
    });
    draw_twice(&mut vcx);

    // Enabling ANR FG surfaces its max-multiplier controls and keeps the save bar visible.
    if !cfg!(target_os = "macos") {
        vcx.update(|_, cx| {
            panel.update(cx, |p, cx| p.set_anr_fg_for_test(true, cx));
        });
        draw_twice(&mut vcx);
        assert!(
            vcx.debug_bounds("optiscaler-anr-max-auto").is_some(),
            "ANR FG max-multiplier chips should render when ANR FG is enabled"
        );
        assert!(vcx.debug_bounds("optiscaler-save-bar").is_some());
    }
}

#[gpui_kit::test]
fn frame_gen_mako_fixed_adaptive_and_conflict_banner(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "pass2-mako-card");
    let id_opti = id.clone();
    let id_check = id.clone();

    struct FgHost {
        fg: Entity<FrameGenPanel>,
        opti: Entity<OptiscalerPanel>,
    }
    impl Render for FgHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w_full().child(self.fg.clone())
        }
    }

    let (handle, host) = open_at(1280., 800., cx, move |window, cx| {
        let opti = cx.new(|cx| OptiscalerPanel::new(id_opti, window, cx));
        let fg = cx.new(|_| FrameGenPanel::new(id).with_optiscaler(Some(opti.clone())));
        FgHost { fg, opti }
    });
    let (fg, opti) = cx.read(|cx| {
        let h = host.read(cx);
        (h.fg.clone(), h.opti.clone())
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);

    if cfg!(target_os = "linux") {
        // Select MAKO engine tile.
        let mako_tile = vcx
            .debug_bounds("fg-method-mako")
            .expect("fg-method-mako tile");
        vcx.simulate_click(mako_tile.center(), Modifiers::default());
        draw_twice(&mut vcx);

        assert!(vcx.read(|cx| irori_ui::backend(cx).settings.game(&id_check).lsfg.enabled));
        let fixed_btn = vcx.debug_bounds("fg-mako-fixed").expect("fg-mako-fixed");
        let adaptive_btn = vcx
            .debug_bounds("fg-mako-adaptive")
            .expect("fg-mako-adaptive");
        assert_bounds_in_viewport("fg-mako-fixed", fixed_btn, 1280., 800.);
        assert_bounds_in_viewport("fg-mako-adaptive", adaptive_btn, 1280., 800.);

        // Fixed mode renders multiplier chips; click 3x (index 1).
        let mult_3x = vcx
            .debug_bounds("fg-mako-mult-1")
            .expect("fg-mako-mult-1 chip");
        vcx.simulate_click(mult_3x.center(), Modifiers::default());
        draw_twice(&mut vcx);
        assert_eq!(
            vcx.read(|cx| irori_ui::backend(cx)
                .settings
                .game(&id_check)
                .lsfg
                .multiplier),
            3
        );

        // Switch to Adaptive mode and click 120 FPS target (index 2).
        let adaptive_btn = vcx.debug_bounds("fg-mako-adaptive").unwrap();
        vcx.simulate_click(adaptive_btn.center(), Modifiers::default());
        draw_twice(&mut vcx);
        assert!(vcx.read(|cx| {
            irori_ui::backend(cx)
                .settings
                .game(&id_check)
                .lsfg
                .adaptive_mode
        }));
        let fps_120 = vcx
            .debug_bounds("fg-mako-target-fps-2")
            .expect("fg-mako-target-fps-2 chip");
        vcx.simulate_click(fps_120.center(), Modifiers::default());
        draw_twice(&mut vcx);
        assert_eq!(
            vcx.read(|cx| irori_ui::backend(cx)
                .settings
                .game(&id_check)
                .lsfg
                .target_fps),
            120
        );

        // Pair with an active OptiScaler FG manifest -> conflict banner must appear.
        let cfg = OptiscalerConfig {
            fg_output: FgOutput::OptiFg,
            ..Default::default()
        };
        let status = OptiscalerStatus {
            manifest: Some(sample_optiscaler_manifest(cfg, true)),
            ..Default::default()
        };
        vcx.update(|window, cx| {
            opti.update(cx, |o, cx| o.set_status_for_test(status, window, cx));
        });
        draw_twice(&mut vcx);
        let conflict = vcx
            .debug_bounds("fg-optifg-conflict")
            .expect("fg-optifg-conflict banner");
        assert_bounds_in_viewport("fg-optifg-conflict", conflict, 1280., 800.);

        // Pair with an active ANR FG manifest (fg_output = Auto) -> conflict banner must also appear.
        let anr_cfg = OptiscalerConfig {
            enable_anr_fg: true,
            ..Default::default()
        };
        let anr_status = OptiscalerStatus {
            manifest: Some(sample_optiscaler_manifest(anr_cfg, true)),
            ..Default::default()
        };
        vcx.update(|window, cx| {
            opti.update(cx, |o, cx| o.set_status_for_test(anr_status, window, cx));
        });
        draw_twice(&mut vcx);
        let anr_conflict = vcx
            .debug_bounds("fg-optifg-conflict")
            .expect("fg-optifg-conflict banner for ANR FG");
        assert_bounds_in_viewport("fg-optifg-conflict", anr_conflict, 1280., 800.);

        // Turning off Frame Gen clears sidebar dot and conflict banner.
        let none_tile = vcx.debug_bounds("fg-method-none").unwrap();
        vcx.simulate_click(none_tile.center(), Modifiers::default());
        draw_twice(&mut vcx);
        assert!(vcx.read(|cx| fg.read(cx).sidebar_dot(cx).is_none()));
        assert!(vcx.debug_bounds("fg-optifg-conflict").is_none());
    }
}

#[gpui_kit::test]
fn hex_patches_panel_renders_ready_and_anticheat_state_at_narrow_width(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "pass2-hex-game");
    let (handle, panel) = open_at(960., 600., cx, move |window, cx| {
        HexPatchesPanel::new(id, window, cx)
    });
    let exe = PathBuf::from("/tmp/irori-hex/Game.exe");
    let status = HexGameStatus {
        game_root: PathBuf::from("/tmp/irori-hex"),
        candidates: vec![HexCandidateBinary {
            path: exe.clone(),
            rel_path: "Game.exe".into(),
            size_bytes: 16 * 1024 * 1024,
            recommended: true,
        }],
        entries: vec![HexFileStatus {
            entry: HexFileEntry {
                rel_path: "Game.exe".into(),
                abs_path: exe,
                backup_file: "abc-Game.exe".into(),
                original_sha256: "a".repeat(32),
                patched_sha256: "b".repeat(32),
                patches: vec![HexPatchRecord {
                    id: "p1".into(),
                    label: "Ultrawide 21:9".into(),
                    mode: HexPatchMode::FindReplace {
                        find: "39 8E E3 3F".into(),
                        replace: "8E E3 18 40".into(),
                    },
                    offsets: vec![0x1024],
                    applied_at: "2026-12-10T00:00:00Z".into(),
                }],
            },
            state: HexBackupState::BackedUp,
            backup_exists: true,
        }],
        anticheat: vec!["Easy Anti-Cheat".into()],
    };
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.set_status_for_test(status, window, cx));
    });
    draw_twice(&mut vcx);
}

#[gpui_kit::test]
fn reshade_and_renodx_panels_render_across_installed_and_uninstalled_states(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();

    // 1. ReShade panel: installed disabled, then installed enabled against a Windows game.
    let (h_rs, rs_panel, _rs_id, _rs_tmp) =
        open_at_with_win_game(960., 600., "pass2-reshade-game", cx, |id, window, cx| {
            ReshadePanel::new(id, window, cx)
        });
    let mut vcx_rs = VisualTestContext::from_window(h_rs, cx);
    let manifest: Manifest = serde_json::from_value(serde_json::json!({
        "version": "6.8.0",
        "exe": "/tmp/game/Game.exe",
        "machine": "x64",
        "api": "dxgi",
        "dll": "dxgi.dll",
        "dir": "/tmp/game",
        "enabled": false,
        "complete": true,
        "overrides": ["dxgi"],
        "files": []
    }))
    .expect("manifest");
    for enabled in [false, true] {
        let mut m = manifest.clone();
        m.enabled = enabled;
        let status = ReshadeStatus {
            manifest: Some(m),
            latest: Some("6.8.0".into()),
            anticheat: Vec::new(),
            renodx: None,
            config: None,
            presets: vec!["Default.ini".into()],
            target_exe: Some("Game.exe".into()),
        };
        vcx_rs.update(|window, cx| {
            rs_panel.update(cx, |p, cx| p.set_status_for_test(status, window, cx));
        });
        draw_twice(&mut vcx_rs);
        assert_eq!(vcx_rs.read(|cx| rs_panel.read(cx).is_active()), enabled);
    }
    drop(vcx_rs);

    // 2. RenoDX panel: catalog + suggested match renders actions cleanly at 960x600.
    let index = serde_json::json!({"games": [{"title": "Test Game", "mods": [
        {"id": "testmod", "title": "Test Game HDR",
         "artifacts": [{"name": "renodx-test.addon64", "arch": "x64"}]}
    ]}]});
    let release = serde_json::json!({"assets": [{
        "name": "renodx-test.addon64",
        "digest": format!("sha256:{}", "c".repeat(64)),
        "updated_at": "2026-12-01T00:00:00Z",
        "browser_download_url": format!("{DOWNLOADS_URL}renodx-test.addon64"),
    }]});
    let catalog = Arc::new(
        Catalog::parse(
            index.to_string().as_bytes(),
            release.to_string().as_bytes(),
            DOWNLOADS_URL,
        )
        .expect("catalog"),
    );
    struct NarrowHost {
        panel: Entity<RenodxPanel>,
    }
    impl Render for NarrowHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(rems(36.)).child(self.panel.clone())
        }
    }
    let (h_rdx, host, _rdx_id, _rdx_tmp) =
        open_at_with_win_game(960., 600., "pass2-renodx-game", cx, |id, window, cx| {
            let panel = cx.new(|cx| RenodxPanel::new(id, window, cx));
            NarrowHost { panel }
        });
    let rdx_panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx_rdx = VisualTestContext::from_window(h_rdx, cx);
    let rdx_status = RenodxStatus {
        catalog: Some(catalog.clone()),
        suggested: vec!["testmod".into()],
        match_kind: Some(RenodxMatchKind::Exact),
        ..Default::default()
    };
    vcx_rdx.update(|window, cx| {
        rdx_panel.update(cx, |p, cx| p.set_status_for_test(rdx_status, window, cx));
    });
    draw_twice(&mut vcx_rdx);
    for sel in [
        "renodx-panel-card",
        "renodx-install",
        "renodx-actions",
        "renodx-choose",
    ] {
        let bounds = vcx_rdx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} missing for Windows game"));
        assert_bounds_in_viewport(sel, bounds, 960., 600.);
    }
    assert!(
        vcx_rdx.debug_bounds("renodx-select-wrap").is_none(),
        "manual mod picker should stay collapsed behind toggle when an exact match exists"
    );

    // Without a suggested match, the manual catalog picker band renders immediately.
    let manual_status = RenodxStatus {
        catalog: Some(catalog),
        suggested: Vec::new(),
        match_kind: None,
        ..Default::default()
    };
    vcx_rdx.update(|window, cx| {
        rdx_panel.update(cx, |p, cx| p.set_status_for_test(manual_status, window, cx));
    });
    draw_twice(&mut vcx_rdx);
    let select_wrap = vcx_rdx
        .debug_bounds("renodx-select-wrap")
        .expect("renodx-select-wrap missing in manual picker state");
    assert_bounds_in_viewport("renodx-select-wrap", select_wrap, 960., 600.);
}

#[gpui_kit::test]
fn vkbasalt_panel_renders_and_persists_toggle_key(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "pass2-vkbasalt-game");
    let id_check = id.clone();
    let (handle, panel) = open_at(960., 600., cx, move |window, cx| {
        VkBasaltPanel::new(id, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.set_toggle_key("F10", window, cx));
    });
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| irori_ui::backend(cx)
            .settings
            .game(&id_check)
            .vkbasalt
            .toggle_key),
        "F10"
    );
}

#[gpui_kit::test]
fn mods_quick_panel_renders_standalone_and_embedded(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "pass2-mods-quick");
    let (handle, panel) = open_at(960., 600., cx, move |_, _| ModsQuickPanel::new(id, false));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.activate(window, cx));
    });
    draw_twice(&mut vcx);

    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.set_embedded(true);
            cx.notify();
        });
    });
    draw_twice(&mut vcx);
}

#[gpui_kit::test]
fn mods_quick_loader_card_is_context_aware(cx: &mut TestAppContext) {
    use irori_services_mods::{ModsView, ScriptExtender, UnityLoader, UnityModLoader};

    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "mods-quick-loader-ctx");
    let (handle, panel) = open_at(1024., 768., cx, move |_, _| ModsQuickPanel::new(id, false));
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // 1. Generic game: neither Script Extender nor Unity loader card is shown.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.set_view_for_test(ModsView::default(), cx));
    });
    draw_twice(&mut vcx);
    assert!(vcx.debug_bounds("mq-loader-card").is_none());
    assert!(vcx.debug_bounds("mq-script-extender-row").is_none());
    assert!(vcx.debug_bounds("mq-unity-loader-row").is_none());

    // 2. Bethesda game: Script Extender card only.
    let bethesda_view = ModsView {
        script_extender: Some(ScriptExtender {
            name: "SKSE",
            loader: "skse64_loader.exe".into(),
            available: true,
            in_use: false,
            steam: false,
        }),
        ..Default::default()
    };
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.set_view_for_test(bethesda_view, cx));
    });
    draw_twice(&mut vcx);
    let se_row = vcx
        .debug_bounds("mq-script-extender-row")
        .expect("script extender row should render for Bethesda game");
    assert_bounds_in_viewport("mq-script-extender-row", se_row, 1024., 768.);
    assert!(vcx.debug_bounds("mq-unity-loader-row").is_none());

    // 3. Unity game: equal-width Off | BepInEx | MelonLoader segmented rail only.
    let unity_view = ModsView {
        unity_loader: Some(UnityLoader {
            active: UnityModLoader::BepInEx,
            bepinex_installed: true,
            melonloader_installed: false,
            bepinex_in_game_dir: true,
            melonloader_in_game_dir: false,
        }),
        ..Default::default()
    };
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.set_view_for_test(unity_view, cx));
    });
    draw_twice(&mut vcx);
    assert!(vcx.debug_bounds("mq-script-extender-row").is_none());
    let off = vcx
        .debug_bounds("mq-unity-loader-off")
        .expect("Off segment");
    let bep = vcx
        .debug_bounds("mq-unity-loader-bepinex")
        .expect("BepInEx segment");
    let melon = vcx
        .debug_bounds("mq-unity-loader-melonloader")
        .expect("MelonLoader segment");
    for (name, bounds) in [
        ("mq-unity-loader-off", off),
        ("mq-unity-loader-bepinex", bep),
        ("mq-unity-loader-melonloader", melon),
    ] {
        assert_bounds_in_viewport(name, bounds, 1024., 768.);
    }
    assert!(
        (f32::from(off.size.width) - f32::from(bep.size.width)).abs() <= 2.0
            && (f32::from(bep.size.width) - f32::from(melon.size.width)).abs() <= 2.0,
        "Unity segmented rail options must have equal widths: off={:?} bep={:?} melon={:?}",
        off.size.width,
        bep.size.width,
        melon.size.width
    );
}

#[gpui_kit::test]
fn frame_gen_exposes_installed_anr_without_leaving_the_page(cx: &mut TestAppContext) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let _guard = crate::lock_test_settings();
    let (handle, _host, _id, _tmp) =
        open_at_with_win_game(1024., 768., "anr-editor", cx, |id, w, cx| {
            let panel = cx.new(|cx| OptiscalerPanel::new(id.clone(), w, cx));
            let config = OptiscalerConfig {
                enable_anr_fg: true,
                ..Default::default()
            };
            let status = OptiscalerStatus {
                manifest: Some(sample_optiscaler_manifest(config, true)),
                ..Default::default()
            };
            panel.update(cx, |p, cx| p.set_status_for_test(status, w, cx));
            FrameGenPanel::new(id).with_optiscaler(Some(panel))
        });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);
    let button = vcx
        .debug_bounds("fg-opti-editor")
        .expect("OptiScaler editor");
    assert_bounds_in_viewport("fg-opti-editor", button, 1024., 768.);
    // The selector is a vertical list, with the ANR action alongside it.
    let native = vcx.debug_bounds("fg-method-none").expect("native frames");
    let mako = vcx.debug_bounds("fg-method-mako").expect("MAKO");
    assert_eq!(native.origin.x, mako.origin.x);
    assert!(mako.origin.y >= native.origin.y + native.size.height);
    assert!(button.origin.x >= native.origin.x + native.size.width);
    vcx.simulate_click(button.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert!(vcx.debug_bounds("optiscaler-anr-max-auto").is_some());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn graphics_review_exposes_anr_action_for_enabled_stable_installation(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _host, _id, _tmp) =
        open_at_with_win_game(1024., 768., "anr-review", cx, |id, w, cx| {
            let panel = cx.new(|cx| OptiscalerPanel::new(id.clone(), w, cx));
            let status = OptiscalerStatus {
                manifest: Some(sample_optiscaler_manifest(
                    OptiscalerConfig::default(),
                    true,
                )),
                ..Default::default()
            };
            panel.update(cx, |p, cx| p.set_status_for_test(status, w, cx));
            FrameGenPanel::new(id).with_optiscaler(Some(panel))
        });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);
    let action = vcx
        .debug_bounds("fg-anr-enable")
        .expect("direct Nightly review");
    assert_bounds_in_viewport("fg-anr-enable", action, 1024., 768.);
    assert!(vcx.debug_bounds("fg-opti-editor").is_some());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn graphics_review_restoring_vkbasalt_effects_keeps_activation_and_shortcut(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "vkb-review-game");
    let check = id.clone();
    let (handle, panel) = open_at(960., 600., cx, move |w, cx| VkBasaltPanel::new(id, w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.update_settings(cx, |s| {
                s.enabled = true;
                s.toggle_key = "F10".into();
                s.dls = 56;
                s.builtin_order = vec!["dls".into()];
                s.effects = vec!["Vibrance".into()];
            });
            p.reset_settings(w, cx);
        });
    });
    let restored = vcx.read(|cx| irori_ui::backend(cx).settings.game(&check).vkbasalt);
    assert!(restored.enabled);
    assert_eq!(restored.toggle_key, "F10");
    assert!(restored.builtin_order.is_empty());
    assert_eq!(
        restored.dls,
        irori_settings_schema::VkBasaltSettings::default().dls
    );
    assert!(restored.effects.is_empty());
}
