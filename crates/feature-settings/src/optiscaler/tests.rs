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
fn key_conversions_round_trip() {
    assert_eq!(
        channel_from_key(channel_key(OptiscalerChannel::Stable)),
        OptiscalerChannel::Stable
    );
    assert_eq!(
        channel_from_key(channel_key(OptiscalerChannel::Nightly)),
        OptiscalerChannel::Nightly
    );
    assert_eq!(
        driver_from_key(driver_key(GpuDriverMode::MesaAuto)),
        GpuDriverMode::MesaAuto
    );
    assert_eq!(
        driver_from_key(driver_key(GpuDriverMode::Nvidia)),
        GpuDriverMode::Nvidia
    );
    assert_eq!(proxy_items().len(), ProxyDll::ALL.len());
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
fn target_summary_prefers_chosen_then_detected_then_auto() {
    crate::i18n::register();
    let auto = t("settings.optiscaler.target.auto");
    let mut status = OptiscalerStatus::default();
    assert_eq!(target_summary(&status, None, &auto), auto);

    status.detected = Some(Detection {
        exe: PathBuf::from("/games/Foo/Binaries/Win64/Foo.exe"),
        dir: PathBuf::from("/games/Foo/Binaries/Win64"),
        machine: Machine::X64,
        api: Some(Api::Dxgi),
        dll: Some("dxgi.dll".into()),
        searched: false,
        banned: None,
    });
    let detected = target_summary(&status, None, &auto);
    assert!(detected.contains("Foo.exe"), "{detected}");
    assert!(detected.contains("/games/Foo/Binaries/Win64"), "{detected}");

    let chosen = PathBuf::from("/games/Foo/Custom/Alt.exe");
    let summary = target_summary(&status, Some(&chosen), &auto);
    assert!(summary.contains("Alt.exe"), "{summary}");
    assert!(summary.contains("/games/Foo/Custom"), "{summary}");
}

#[test]
fn installed_help_mentions_dll_overrides_and_catalog_errors() {
    crate::i18n::register();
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
    let help = installed_help(&status, &manifest, Runner::Sideload, None);
    assert!(help.contains("dxgi.dll"), "{help}");
    assert!(help.contains("Foo-Win64-Shipping.exe"), "{help}");
    assert!(help.contains("Delete"), "{help}");
    assert!(help.contains("offline"), "{help}");
    if !cfg!(target_os = "windows") {
        assert!(help.contains("dxgi.dll, nvapi64.dll"), "{help}");
    }
    if cfg!(target_os = "linux") {
        assert!(help.contains("PROTON_ENABLE_NVAPI=1"), "{help}");
    }

    let steam_help = installed_help(&status, &manifest, Runner::Steam, None);
    if !cfg!(target_os = "windows") {
        assert!(steam_help.contains("Proton"), "{steam_help}");
        assert!(
            !steam_help.contains("PROTON_ENABLE_NVAPI=1"),
            "{steam_help}"
        );
    }

    // Inherited global shortcut key is shown when manifest has no per-game override.
    let mut inherited_manifest = manifest;
    inherited_manifest.optiscaler.as_mut().unwrap().shortcut_key = None;
    let inherited_help =
        installed_help(&status, &inherited_manifest, Runner::Sideload, Some("0x24"));
    assert!(inherited_help.contains("Home"), "{inherited_help}");
}

#[test]
fn dll_taken_error_suggests_alternative_proxies() {
    crate::i18n::register();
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
    crate::i18n::register();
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
    crate::i18n::register();
    for step in [
        Step::DownloadingOptiscaler,
        Step::DownloadingFakenvapi,
        Step::DownloadingOptipatcher,
    ] {
        let text = step_text(step);
        assert!(!text.is_empty(), "{step:?} returned empty text");
    }
}

#[test]
fn not_installed_help_follows_active_shortcut_key() {
    crate::i18n::register();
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
    assert!(err_help.contains("offline"), "{err_help}");

    let labels = Labels::load();
    assert!(!labels.channel_help.contains("optiscaler/OptiScaler"));
    assert!(!labels.driver_help.contains("FakeNVAPI"));
    assert!(!labels.optipatcher_help.contains("OptiPatcher.asi"));
    assert!(!labels.shortcut_help.contains("ShortcutKey"));
}

#[test]
fn optiscaler_and_replay_route_ids_open_dedicated_sections() {
    assert_eq!(
        crate::game_view::GameSection::from_id("optiscaler"),
        Some(crate::game_view::GameSection::Optiscaler)
    );
    assert_eq!(
        crate::game_view::GameSection::from_id("replay"),
        Some(crate::game_view::GameSection::Replay)
    );
    assert_eq!(
        crate::game_view::GameSection::from_id("hud"),
        Some(crate::game_view::GameSection::PerformanceHud)
    );
}
