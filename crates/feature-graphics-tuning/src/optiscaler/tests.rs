use std::path::PathBuf;

use irori_reshade::{Api, Detection, Machine, ReshadeError};

use super::*;

fn sample_manifest(config: OptiscalerConfig) -> Manifest {
    Manifest {
        kind: GraphicsMod::Optiscaler,
        version: "v0.7.9".into(),
        exe: PathBuf::from("/games/Foo/Binaries/Win64/Foo-Win64-Shipping.exe"),
        machine: Machine::X64,
        api: Api::Dxgi,
        dll: config.proxy_dll.file_name().into(),
        dir: PathBuf::from("/games/Foo/Binaries/Win64"),
        enabled: true,
        complete: true,
        overrides: vec!["dxgi".into(), "nvapi64".into()],
        files: Vec::new(),
        created_dirs: Vec::new(),
        addon: false,
        source: None,
        optiscaler: Some(config),
    }
}

#[test]
fn proxy_items_and_helper_exe_heuristic() {
    assert_eq!(proxy_items().len(), ProxyDll::ALL.len());
    assert!(looks_like_helper_exe(Path::new(
        "/games/bdk/battlenet.overlay.runtime.exe"
    )));
    assert!(looks_like_helper_exe(Path::new(
        "/games/Foo/CrashReporter.exe"
    )));
    assert!(!looks_like_helper_exe(Path::new(
        "/games/Diablo IV/Diablo IV.exe"
    )));
}

#[test]
fn pending_changes_tracks_config_and_executable() {
    let base = OptiscalerConfig::default();
    let status = OptiscalerStatus {
        manifest: Some(sample_manifest(base.clone())),
        ..Default::default()
    };
    assert!(!has_pending_changes(&status, &base, None));

    let mut modified = base.clone();
    modified.enable_optipatcher = true;
    assert!(has_pending_changes(&status, &modified, None));

    let mut upscaler_mod = base.clone();
    upscaler_mod.dx12_upscaler = UpscalerChoice::Fsr31;
    assert!(has_pending_changes(&status, &upscaler_mod, None));

    let mut fg_mod = base.clone();
    fg_mod.fg_output = FgOutput::OptiFg;
    assert!(has_pending_changes(&status, &fg_mod, None));

    let mut fsr4_mod = base.clone();
    fsr4_mod.fsr4_upgrade = true;
    assert!(has_pending_changes(&status, &fsr4_mod, None));

    let same_exe = PathBuf::from("/games/Foo/Binaries/Win64/Foo-Win64-Shipping.exe");
    assert!(!has_pending_changes(&status, &base, Some(&same_exe)));

    let other_exe = PathBuf::from("/games/Foo/Other.exe");
    assert!(has_pending_changes(&status, &base, Some(&other_exe)));
}

#[test]
fn discard_exe_clears_pending_change_without_legacy_config() {
    let mut config = OptiscalerConfig::default();
    let mut manifest = sample_manifest(config.clone());
    manifest.optiscaler = None;
    let status = OptiscalerStatus {
        manifest: Some(manifest.clone()),
        ..Default::default()
    };
    let mut chosen = Some(PathBuf::from("/games/Foo/Other.exe"));
    assert!(has_pending_changes(&status, &config, chosen.as_deref()));
    assert!(!actions::discard_edits(
        &mut config,
        &mut chosen,
        manifest.optiscaler
    ));
    assert!(chosen.is_none());
    assert!(!has_pending_changes(&status, &config, chosen.as_deref()));
}

#[test]
fn target_parts_prefers_chosen_then_detected() {
    let mut status = OptiscalerStatus::default();
    assert!(target_parts(&status, None).is_none());

    status.detected = Some(Detection {
        exe: PathBuf::from("/games/Foo/Binaries/Win64/Foo.exe"),
        dir: PathBuf::from("/games/Foo/Binaries/Win64"),
        machine: Machine::X64,
        api: Some(Api::Dxgi),
        dll: Some("dxgi.dll".into()),
        searched: false,
        banned: None,
    });
    let (program, folder, is_helper) = target_parts(&status, None).expect("detected");
    assert_eq!(program, "Foo.exe");
    assert_eq!(folder, "/games/Foo/Binaries/Win64");
    assert!(!is_helper);

    let chosen = PathBuf::from("/games/Foo/Custom/Alt.exe");
    let (program, folder, _) = target_parts(&status, Some(&chosen)).expect("chosen");
    assert_eq!(program, "Alt.exe");
    assert_eq!(folder, "/games/Foo/Custom");
}

#[test]
fn installed_help_mentions_dll_overrides_and_catalog_errors() {
    irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    let cfg = OptiscalerConfig {
        gpu_driver: GpuDriverMode::Nvidia,
        shortcut_key: Some("0x2E".into()),
        ..Default::default()
    };
    let manifest = sample_manifest(cfg);
    let status = OptiscalerStatus {
        manifest: Some(manifest.clone()),
        catalog_error: Some("offline".into()),
        ..Default::default()
    };
    let help = installed_help(&status, &manifest, None);
    assert!(help.contains("dxgi.dll"), "{help}");
    assert!(help.contains("Delete"), "{help}");
    assert!(
        help.contains(t("settings.optiscaler.catalog_failed").as_ref()),
        "{help}"
    );

    let runtime_note = installed_runtime_note(&manifest, Runner::Sideload).unwrap_or_default();
    if !cfg!(target_os = "windows") {
        assert!(
            runtime_note.contains("dxgi.dll, nvapi64.dll"),
            "{runtime_note}"
        );
    }
    if cfg!(target_os = "linux") {
        assert!(
            runtime_note.contains("PROTON_ENABLE_NVAPI=1"),
            "{runtime_note}"
        );
    }

    let steam_note = installed_runtime_note(&manifest, Runner::Steam).unwrap_or_default();
    if !cfg!(target_os = "windows") {
        assert!(steam_note.contains("Proton"), "{steam_note}");
        assert!(
            !steam_note.contains("PROTON_ENABLE_NVAPI=1"),
            "{steam_note}"
        );
    }

    // Inherited global shortcut key is shown when manifest has no per-game override.
    let mut inherited_manifest = manifest;
    inherited_manifest.optiscaler.as_mut().unwrap().shortcut_key = None;
    let inherited_help = installed_help(&status, &inherited_manifest, Some("0x24"));
    assert!(inherited_help.contains("Home"), "{inherited_help}");
}

#[test]
fn dll_taken_error_suggests_alternative_proxies() {
    irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    let err = anyhow::Error::new(ReshadeError::DllTaken {
        name: "dxgi.dll".into(),
    });
    let text = error_text(&err);
    assert!(text.contains("dxgi.dll"), "{text}");
    assert!(text.contains("winmm.dll"), "{text}");
    assert!(text.contains("version.dll"), "{text}");
    assert!(text.contains("OptiScaler.asi"), "{text}");
}

#[test]
fn unsupported_arch_error_mentions_optiscaler_not_reshade() {
    irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    let err = anyhow::Error::new(ReshadeError::UnsupportedArch);
    let optiscaler_text = error_text(&err);
    assert!(optiscaler_text.contains("OptiScaler"), "{optiscaler_text}");
    assert!(optiscaler_text.contains("64-bit"), "{optiscaler_text}");
    assert!(
        !optiscaler_text.contains("ReShade"),
        "OptiScaler arch error should not mention ReShade: {optiscaler_text}"
    );

    let reshade_text = crate::graphics_mods::error_text(&err, GraphicsMod::Reshade);
    assert!(reshade_text.contains("ReShade"), "{reshade_text}");
}

#[test]
fn optiscaler_steps_have_localized_text() {
    irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    for step in [
        Step::DownloadingOptiscaler,
        Step::DownloadingFakenvapi,
        Step::DownloadingOptipatcher,
        Step::DownloadingAnrFg,
    ] {
        let text = step_text(step);
        assert!(!text.is_empty(), "{step:?} returned empty text");
    }
}

#[test]
fn not_installed_help_follows_active_shortcut_key() {
    irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    let status = OptiscalerStatus::default();
    let mut cfg = OptiscalerConfig::default();

    let default_help = not_installed_help(&status, &cfg, None);
    assert!(default_help.contains("Insert"), "{default_help}");
    assert!(!default_help.contains("FakeNVAPI"), "{default_help}");
    assert!(!default_help.contains("GitHub"), "{default_help}");

    let inherited_help = not_installed_help(&status, &cfg, Some("0x24"));
    assert!(inherited_help.contains("Home"), "{inherited_help}");
    assert!(!inherited_help.contains("Insert"), "{inherited_help}");

    cfg.shortcut_key = Some("0x2E".into());
    let override_help = not_installed_help(&status, &cfg, Some("0x24"));
    assert!(override_help.contains("Delete"), "{override_help}");
    assert!(!override_help.contains("Insert"), "{override_help}");
    assert!(!override_help.contains("Home"), "{override_help}");

    let err_status = OptiscalerStatus {
        catalog_error: Some("offline".into()),
        ..Default::default()
    };
    let err_help = not_installed_help(&err_status, &cfg, None);
    assert!(err_help.contains("Delete"), "{err_help}");
    assert!(
        err_help.contains(t("settings.optiscaler.catalog_failed").as_ref()),
        "{err_help}"
    );

    assert!(!t("settings.optiscaler.channel.help").contains("optiscaler/OptiScaler"));
    assert!(!t("settings.optiscaler.gpu_driver.help").contains("FakeNVAPI"));
    assert!(!t("settings.optiscaler.optipatcher.help").contains("OptiPatcher.asi"));
    assert!(!t("settings.optiscaler.shortcut.help").contains("ShortcutKey"));
}

#[test]
fn pending_change_count_and_setup_summary_track_revamp_fields() {
    irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    let base = OptiscalerConfig::default();
    let status = OptiscalerStatus {
        manifest: Some(sample_manifest(base.clone())),
        ..Default::default()
    };
    assert_eq!(pending_change_count(&status, &base, None), 0);

    let mut edited = base.clone();
    edited.dx12_upscaler = UpscalerChoice::Fsr31;
    edited.fg_output = FgOutput::OptiFg;
    edited.force_reflex = 2;
    assert_eq!(pending_change_count(&status, &edited, None), 3);

    edited.enable_optipatcher = true;
    edited.enable_anr_fg = true;
    edited.anr_fg_version = Some("FG-V.B20".into());
    let summary = setup_summary(&edited, None);
    assert!(summary.contains("dxgi.dll"), "{summary}");
    assert!(summary.contains("OptiPatcher"), "{summary}");
    assert!(summary.contains("ANR FG"), "{summary}");

    // Installer-managed `anr_fg_version` metadata alone must not trigger unsaved state.
    let mut version_only = base.clone();
    version_only.anr_fg_version = Some("FG-V.B20".into());
    assert_eq!(pending_change_count(&status, &version_only, None), 0);
}

#[test]
fn fg_conflict_helpers_identify_active_generators() {
    assert!(!is_generating_fg_output(FgOutput::Auto));
    assert!(!is_generating_fg_output(FgOutput::NoFg));
    assert!(is_generating_fg_output(FgOutput::OptiFg));
    assert!(is_generating_fg_output(FgOutput::FsrFg));
    assert!(is_generating_fg_output(FgOutput::Nukems));

    let mut game = irori_settings_schema::GameSettings::default();
    assert_eq!(active_frame_gen_engine_name(&game), None);

    game.lsfg.enabled = true;
    game.lsfg.layer = irori_settings_schema::LAYER_LSFG_VK.into();
    if cfg!(target_os = "linux") {
        assert_eq!(active_frame_gen_engine_name(&game), Some("LSFG-VK"));
    } else {
        assert_eq!(active_frame_gen_engine_name(&game), None);
    }

    game.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    if cfg!(target_os = "linux") {
        assert_eq!(active_frame_gen_engine_name(&game), Some("MAKO"));
    }

    game.afmf.enabled = true;
    if cfg!(target_os = "linux") {
        assert_eq!(active_frame_gen_engine_name(&game), Some("AFMF"));
    }

    game.smooth_motion = true;
    if cfg!(target_os = "linux") {
        assert_eq!(active_frame_gen_engine_name(&game), Some("Smooth Motion"));
    }
}

#[test]
fn graphics_review_catalog_errors_do_not_echo_raw_transport_details() {
    irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
    let config = OptiscalerConfig::default();
    let manifest = sample_manifest(config.clone());
    let status = OptiscalerStatus {
        catalog_error: Some(
            "error sending request for url (https://example.invalid/releases): connection refused"
                .into(),
        ),
        ..Default::default()
    };
    for text in [
        installed_help(&status, &manifest, None),
        not_installed_help(&status, &config, None),
    ] {
        assert!(!text.contains("example.invalid"), "{text}");
        assert!(!text.contains("connection refused"), "{text}");
    }
}

#[gpui_kit::test]
fn scenario_execution_f8_is_only_applied_after_confirmation(cx: &mut gpui_kit::TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel, _, _root) = crate::ui_tests::open_at_with_win_game(
        1024.,
        760.,
        "global-key-confirm",
        cx,
        |id, w, cx| {
            let mut panel = OptiscalerPanel::new(id, w, cx);
            panel.set_status_for_test(
                OptiscalerStatus {
                    manifest: Some(sample_manifest(OptiscalerConfig {
                        shortcut_key: Some("0x77".into()),
                        ..Default::default()
                    })),
                    ..Default::default()
                },
                w,
                cx,
            );
            panel
        },
    );
    let mut window = gpui_kit::VisualTestContext::from_window(handle, cx);
    let b = window.read(backend);
    let initial = b.settings.app().game.optiscaler.shortcut_key.clone();
    assert_ne!(initial, "0x77");
    for (button, expected) in [
        ("optiscaler-global-shortcut-cancel", initial.as_str()),
        ("optiscaler-global-shortcut-confirm", "0x77"),
    ] {
        window.update(|w, cx| panel.update(cx, |p, cx| p.confirm_shortcut(w, cx)));
        window.run_until_parked();
        assert_eq!(b.settings.app().game.optiscaler.shortcut_key, initial);
        let bounds = window.debug_bounds(button).expect("shortcut decision");
        window.simulate_click(bounds.center(), Default::default());
        window.run_until_parked();
        assert_eq!(b.settings.app().game.optiscaler.shortcut_key, expected);
    }
    b.settings
        .update_app(|app| app.game.optiscaler.shortcut_key = initial);
}

#[gpui_kit::test]
fn scenario_execution_automatic_target_and_cancelled_proxy_replacement(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let (handle, panel, id, tmp) =
        crate::ui_tests::open_at_with_win_game(1280., 900., "automatic-target", cx, |id, w, cx| {
            let mut p = OptiscalerPanel::new(id, w, cx);
            let status = OptiscalerStatus {
                detected: Some(Detection {
                    exe: "/tmp/fixture/Auto.exe".into(),
                    dir: "/tmp/fixture".into(),
                    machine: Machine::X64,
                    api: Some(Api::Dxgi),
                    dll: Some("dxgi.dll".into()),
                    searched: false,
                    banned: None,
                }),
                ..Default::default()
            };
            p.set_status_for_test(status, w, cx);
            p.chosen_exe = Some("/tmp/fixture/Custom.exe".into());
            p
        });
    let mut w = gpui_kit::VisualTestContext::from_window(handle, cx);
    w.run_until_parked();
    let auto = w
        .debug_bounds("optiscaler-auto-exe")
        .expect("Reset to automatic program");
    w.simulate_click(auto.center(), Default::default());
    w.run_until_parked();
    assert!(w.debug_bounds("optiscaler-auto-exe").is_none());
    let dir = tmp.path().join(id.app_name.as_ref());
    let proxy = dir.join("dxgi.dll");
    std::fs::write(&proxy, b"local fixture").unwrap();
    w.update(|window, cx| {
        panel.update(cx, |p, cx| {
            assert!(p.chosen_exe.is_none());
            let (name, _, _) = target_parts(p.status().unwrap(), p.chosen_exe.as_deref()).unwrap();
            assert_eq!(name, "Auto.exe");
            p.confirm_overwrite_proxy(
                "dxgi.dll".into(),
                ExistingDllKind::Unknown,
                false,
                window,
                cx,
            );
        })
    });
    w.run_until_parked();
    let cancel = w
        .debug_bounds("optiscaler-overwrite-cancel")
        .expect("review replacement");
    assert!(w.debug_bounds("optiscaler-overwrite-confirm").is_some());
    w.simulate_click(cancel.center(), Default::default());
    w.run_until_parked();
    assert!(w.debug_bounds("optiscaler-overwrite-confirm").is_none());
    assert!(w.read(|cx| panel.read(cx).busy.is_none()));
    assert_eq!(std::fs::read(proxy).unwrap(), b"local fixture");
    assert!(!dir.join("OptiScaler.ini").exists());
}

#[gpui_kit::test]
fn pipeline_lane_upscaling_value_wraps_instead_of_truncating_on_narrow_tile(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct RestoreLang;
    impl Drop for RestoreLang {
        fn drop(&mut self) {
            irori_ui::i18n::set_language("en");
        }
    }
    let _guard = crate::lock_test_settings();
    let _lang = RestoreLang;
    let (handle, _panel, _, _tmp) =
        crate::ui_tests::open_at_with_win_game(600., 900., "lane-value-wrap", cx, |id, w, cx| {
            irori_ui::i18n::set_language("pt_BR");
            let mut p = OptiscalerPanel::new(id, w, cx);
            p.set_status_for_test(
                OptiscalerStatus {
                    manifest: Some(sample_manifest(OptiscalerConfig::default())),
                    ..Default::default()
                },
                w,
                cx,
            );
            p
        });
    let mut w = gpui_kit::VisualTestContext::from_window(handle, cx);
    w.run_until_parked();
    for _ in 0..2 {
        w.update(|window, cx| {
            window.activate_window();
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    let tile = w
        .debug_bounds("optiscaler-lane-upscaling")
        .expect("upscaling lane tile rendered");
    let value = w
        .debug_bounds("optiscaler-lane-upscaling-value")
        .expect("upscaling lane value rendered");
    assert!(
        value.right() <= tile.right() + gpui_kit::px(1.),
        "upscaling lane value {value:?} overflowed tile {tile:?}"
    );
    assert!(
        value.size.height > gpui_kit::px(10.),
        "upscaling lane value {value:?} should have non-zero height"
    );
}

#[gpui_kit::test]
fn preinstall_shows_advanced_and_adjust_expanded_without_guide(cx: &mut gpui_kit::TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _panel, _, _tmp) =
        crate::ui_tests::open_at_with_win_game(1200., 900., "preinstall-open", cx, |id, w, cx| {
            let mut p = OptiscalerPanel::new(id, w, cx);
            p.set_status_for_test(OptiscalerStatus::default(), w, cx);
            p
        });
    let mut w = gpui_kit::VisualTestContext::from_window(handle, cx);
    w.run_until_parked();
    for _ in 0..2 {
        w.update(|window, cx| {
            window.activate_window();
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    assert!(
        w.debug_bounds("optiscaler-guide").is_none(),
        "How to use in game guide must not be rendered"
    );
    assert!(
        w.debug_bounds("optiscaler-setup-disclosure").is_some(),
        "Advanced integration header should render"
    );
    assert!(
        w.debug_bounds("optiscaler-adjust").is_some(),
        "Adjust before installing header should render"
    );
    assert!(
        w.debug_bounds("optiscaler-lane-upscaling").is_some(),
        "Adjust before installing pipeline lanes must be visible without expanding"
    );
    assert!(
        w.debug_bounds("optiscaler-choose").is_some(),
        "Target and version executable picker should remain visible"
    );
}
