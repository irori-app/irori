use std::collections::BTreeMap;
use std::path::PathBuf;

use irori_reshade::{Api, Machine, OptiscalerRelease, ProxyDll};

use super::*;
#[cfg(unix)]
use crate::MediaTuningServiceExt as _;
#[cfg(unix)]
use irori_services::Backend;

fn optiscaler_manifest(config: OptiscalerConfig, overrides: &[&str]) -> Manifest {
    Manifest {
        kind: GraphicsMod::Optiscaler,
        version: "v0.7.7".into(),
        exe: PathBuf::from("/g/Game.exe"),
        machine: Machine::X64,
        api: Api::Dxgi,
        dll: config.proxy_dll.file_name().into(),
        dir: PathBuf::from("/g"),
        enabled: true,
        complete: true,
        overrides: overrides.iter().map(|s| (*s).to_string()).collect(),
        files: Vec::new(),
        created_dirs: Vec::new(),
        addon: false,
        source: None,
        optiscaler: Some(config),
        backups: Vec::new(),
    }
}

fn release(version: &str) -> OptiscalerRelease {
    OptiscalerRelease {
        version: version.into(),
        asset_name: format!("OptiScaler_{version}.7z"),
        download_url: format!("https://github.com/optiscaler/OptiScaler/releases/{version}.7z"),
        sha256: "a".repeat(64),
        size: 1024,
        published_at: "2026-11-20".into(),
    }
}

#[test]
fn winedlloverrides_merges_proxy_and_fakenvapi_and_skips_asi() {
    let mesa_dxgi = optiscaler_manifest(
        OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            gpu_driver: GpuDriverMode::MesaAuto,
            proxy_dll: ProxyDll::Dxgi,
            enable_optipatcher: false,
            shortcut_key: None,
            ..Default::default()
        },
        &["dxgi", "nvapi64"],
    );

    let mut env = BTreeMap::from([(
        "WINEDLLOVERRIDES".to_string(),
        "winemenubuilder.exe=d;dxgi=b".to_string(),
    )]);

    // Disabled, incomplete, or missing switch file must not touch env.
    let mut disabled = mesa_dxgi.clone();
    disabled.enabled = false;
    apply_launch_env(&disabled, true, true, &mut env);

    let mut incomplete = mesa_dxgi.clone();
    incomplete.complete = false;
    apply_launch_env(&incomplete, true, true, &mut env);

    apply_launch_env(&mesa_dxgi, false, true, &mut env);
    assert_eq!(env["WINEDLLOVERRIDES"], "winemenubuilder.exe=d;dxgi=b");
    assert!(!env.contains_key("PROTON_ENABLE_NVAPI"));

    // Enabled + present merges proxy DLL and nvapi64, replacing prior dxgi=b.
    apply_launch_env(&mesa_dxgi, true, true, &mut env);
    assert_eq!(
        env["WINEDLLOVERRIDES"],
        "winemenubuilder.exe=d;dxgi=n,b;nvapi64=n,b"
    );
    assert!(!env.contains_key("PROTON_ENABLE_NVAPI"));

    // Fresh env gets both overrides cleanly.
    let mut empty = BTreeMap::new();
    apply_launch_env(&mesa_dxgi, true, true, &mut empty);
    assert_eq!(empty["WINEDLLOVERRIDES"], "dxgi=n,b;nvapi64=n,b");

    // OptiScaler.asi is never emitted into WINEDLLOVERRIDES even if present in overrides.
    let asi_mesa = optiscaler_manifest(
        OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            gpu_driver: GpuDriverMode::MesaAuto,
            proxy_dll: ProxyDll::OptiScalerAsi,
            enable_optipatcher: false,
            shortcut_key: None,
            ..Default::default()
        },
        &["OptiScaler.asi", "nvapi64"],
    );
    let mut asi_env = BTreeMap::new();
    apply_launch_env(&asi_mesa, true, true, &mut asi_env);
    assert_eq!(asi_env["WINEDLLOVERRIDES"], "nvapi64=n,b");

    // OptiScaler.asi without FakeNVAPI emits no WINEDLLOVERRIDES key at all.
    let asi_nvidia = optiscaler_manifest(
        OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            gpu_driver: GpuDriverMode::Nvidia,
            proxy_dll: ProxyDll::OptiScalerAsi,
            enable_optipatcher: true,
            shortcut_key: None,
            ..Default::default()
        },
        &["OptiScaler.asi"],
    );
    let mut asi_nv_env = BTreeMap::new();
    apply_launch_env(&asi_nvidia, true, true, &mut asi_nv_env);
    assert!(!asi_nv_env.contains_key("WINEDLLOVERRIDES"));
    assert_eq!(asi_nv_env["PROTON_ENABLE_NVAPI"], "1");
}

#[test]
fn nvidia_mode_sets_proton_enable_nvapi_without_clobbering_user_override() {
    let nvidia_dxgi = optiscaler_manifest(
        OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            gpu_driver: GpuDriverMode::Nvidia,
            proxy_dll: ProxyDll::Version,
            enable_optipatcher: false,
            shortcut_key: None,
            ..Default::default()
        },
        &["version"],
    );

    // Linux: sets PROTON_ENABLE_NVAPI=1 when absent.
    let mut linux_env = BTreeMap::new();
    apply_launch_env(&nvidia_dxgi, true, true, &mut linux_env);
    assert_eq!(linux_env["WINEDLLOVERRIDES"], "version=n,b");
    assert_eq!(linux_env["PROTON_ENABLE_NVAPI"], "1");

    // Linux: respects explicit user override PROTON_ENABLE_NVAPI=0.
    let mut user_off = BTreeMap::from([("PROTON_ENABLE_NVAPI".to_string(), "0".to_string())]);
    apply_launch_env(&nvidia_dxgi, true, true, &mut user_off);
    assert_eq!(user_off["PROTON_ENABLE_NVAPI"], "0");
    assert_eq!(user_off["WINEDLLOVERRIDES"], "version=n,b");

    // Non-Linux (macOS/Windows): never sets PROTON_ENABLE_NVAPI.
    let mut mac_env = BTreeMap::new();
    apply_launch_env(&nvidia_dxgi, true, false, &mut mac_env);
    assert_eq!(mac_env["WINEDLLOVERRIDES"], "version=n,b");
    assert!(!mac_env.contains_key("PROTON_ENABLE_NVAPI"));

    // Disabled Nvidia manifest does not set PROTON_ENABLE_NVAPI.
    let mut off = nvidia_dxgi.clone();
    off.enabled = false;
    let mut off_env = BTreeMap::new();
    apply_launch_env(&off, true, true, &mut off_env);
    assert!(!off_env.contains_key("PROTON_ENABLE_NVAPI"));
}

#[test]
fn fsr4_upgrade_sets_proton_env_on_linux_without_clobbering_override() {
    let fsr4_manifest = optiscaler_manifest(
        OptiscalerConfig {
            fsr4_upgrade: true,
            ..Default::default()
        },
        &["dxgi", "nvapi64"],
    );

    let mut env = BTreeMap::new();
    apply_launch_env(&fsr4_manifest, true, true, &mut env);
    assert_eq!(
        env.get("PROTON_FSR4_UPGRADE").map(String::as_str),
        Some("1")
    );

    let mut user_off = BTreeMap::from([("PROTON_FSR4_UPGRADE".into(), "0".into())]);
    apply_launch_env(&fsr4_manifest, true, true, &mut user_off);
    assert_eq!(
        user_off.get("PROTON_FSR4_UPGRADE").map(String::as_str),
        Some("0")
    );

    let mut mac_env = BTreeMap::new();
    apply_launch_env(&fsr4_manifest, true, false, &mut mac_env);
    assert!(!mac_env.contains_key("PROTON_FSR4_UPGRADE"));

    // RDNA 3 INT8 and MLFG emit their respective Linux Proton env vars.
    let rdna3_manifest = optiscaler_manifest(
        OptiscalerConfig {
            fsr4_gpu_mode: irori_reshade::optiscaler::Fsr4GpuMode::Int8,
            force_mlfg_rdna3: true,
            ..Default::default()
        },
        &["dxgi", "nvapi64"],
    );
    let mut rdna3_env = BTreeMap::new();
    apply_launch_env(&rdna3_manifest, true, true, &mut rdna3_env);
    assert_eq!(
        rdna3_env
            .get("PROTON_FSR4_RDNA3_UPGRADE")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        rdna3_env.get("PROTON_MLFG_UPGRADE").map(String::as_str),
        Some("1")
    );
}

#[test]
fn status_detects_available_updates_and_channel_switches() {
    let stable_cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: false,
        shortcut_key: None,
        ..Default::default()
    };
    let manifest = optiscaler_manifest(stable_cfg, &["dxgi", "nvapi64"]);

    let mut status = OptiscalerStatus {
        manifest: Some(manifest.clone()),
        channel: OptiscalerChannel::Stable,
        latest: Some(release("v0.7.9")),
        ..Default::default()
    };
    assert!(status.update_available());
    assert_eq!(status.target_exe(), Some(Path::new("/g/Game.exe")));
    assert_eq!(status.target_dir(), Some(Path::new("/g")));

    status.latest = Some(release("v0.7.7"));
    assert!(!status.update_available());

    // Switching selected channel from Stable to Nightly offers update/switch.
    status.channel = OptiscalerChannel::Nightly;
    status.latest = Some(release("nightly-2026-11-20"));
    assert!(status.update_available());

    // Incomplete install never advertises an update.
    let mut incomplete = manifest;
    incomplete.complete = false;
    status.manifest = Some(incomplete);
    assert!(!status.update_available());

    status.manifest = None;
    assert!(!status.update_available());
}

#[cfg(unix)]
#[test]
fn enable_disable_and_remove_lifecycle_for_optiscaler() {
    use irori_core::{GameInfo, InstallPlatform, InstalledInfo, Runner};
    use irori_reshade::journal::{Existing, Planned};

    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "optiscaler-lifecycle".into(),
            title: "OptiScaler Lifecycle".into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_settings_schema::DynStore = Arc::new(crate::tests::PlayStore {
        game,
        command: irori_core::cmd_spec::CommandSpec::new("true"),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();

    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Version,
        enable_optipatcher: true,
        shortcut_key: None,
        ..Default::default()
    };
    let mut base = optiscaler_manifest(cfg, &["version", "nvapi64"]);
    base.dir = dir.path().to_path_buf();
    base.exe = dir.path().join("Game.exe");
    let journal_path = GraphicsMod::Optiscaler.journal_path(&id);
    let planned = vec![
        Planned::new("version.dll", b"optiscaler-bin".to_vec(), Existing::Refuse),
        Planned::new(
            "OptiScaler.ini",
            b"[Plugins]\nLoadAsiPlugins=true\n".to_vec(),
            Existing::Keep,
        ),
        Planned::new("nvapi64.dll", b"fakenvapi-bin".to_vec(), Existing::Keep),
        Planned::new("fakenvapi.ini", b"[fakenvapi]\n".to_vec(), Existing::Keep),
        Planned::new(
            optiscaler::OPTIPATCHER_REL_PATH,
            b"optipatcher-bin".to_vec(),
            Existing::Keep,
        ),
    ];
    journal::apply(&journal_path, base, planned, &|| false).unwrap();

    // While enabled, optiscaler_launch_env merges DLL overrides.
    let mut env = BTreeMap::new();
    rt.block_on(crate::Svc(b.clone()).optiscaler_launch_env(&id, &mut env));
    assert_eq!(env["WINEDLLOVERRIDES"], "version=n,b;nvapi64=n,b");

    // Status reads the installed manifest without touching the network or rescanning the folder.
    let status = rt
        .block_on(b.optiscaler_status(&id, OptiscalerChannel::Stable))
        .unwrap();
    assert_eq!(
        status.manifest.as_ref().map(|m| m.dll.as_str()),
        Some("version.dll")
    );
    assert!(status.detected.is_none());
    assert!(status.manifest.as_ref().unwrap().enabled);

    // configure_optiscaler renames the proxy in-place with zero network calls and preserves version.
    let (step, _rx): (Arc<dyn Fn(Step) + Send + Sync>, ProgressSink) =
        (Arc::new(|_| {}), Arc::new(|_| {}));
    let reconf = rt
        .block_on(b.configure_optiscaler(
            &id,
            OptiscalerInstallParams {
                config: OptiscalerConfig {
                    channel: OptiscalerChannel::Stable,
                    gpu_driver: GpuDriverMode::MesaAuto,
                    proxy_dll: ProxyDll::Winmm,
                    enable_optipatcher: true,
                    shortcut_key: None,
                    ..Default::default()
                },
                chosen_exe: None,
                overwrite_proxy: false,
                local_archive: None,
            },
            step,
            _rx,
            CancellationToken::new(),
        ))
        .unwrap();
    assert_eq!(reconf.version, "v0.7.7");
    assert_eq!(reconf.dll, "winmm.dll");
    assert!(!dir.path().join("version.dll").exists());
    assert!(dir.path().join("winmm.dll").exists());

    // Restore version.dll so the rest of the lifecycle test checks the original assertions.
    rt.block_on(b.configure_optiscaler(
        &id,
        OptiscalerInstallParams {
            config: OptiscalerConfig {
                channel: OptiscalerChannel::Stable,
                gpu_driver: GpuDriverMode::MesaAuto,
                proxy_dll: ProxyDll::Version,
                enable_optipatcher: true,
                shortcut_key: None,
                ..Default::default()
            },
            chosen_exe: None,
            overwrite_proxy: false,
            local_archive: None,
        },
        Arc::new(|_| {}),
        Arc::new(|_| {}),
        CancellationToken::new(),
    ))
    .unwrap();

    // Syncing global shortcut updates inheriting games (shortcut_key: None) and leaves overrides intact.
    let count = rt
        .block_on(b.sync_global_optiscaler_shortcut(Some("0x24".into())))
        .unwrap();
    assert_eq!(count, 1);
    let synced_ini = std::fs::read_to_string(dir.path().join("OptiScaler.ini")).unwrap();
    assert!(synced_ini.contains("ShortcutKey=0x24"), "{synced_ini}");

    // Switching proxy onto an occupied slot fails without overwrite_proxy, and succeeds with it.
    std::fs::write(dir.path().join("dxgi.dll"), b"old-dll").unwrap();
    let blocked = rt.block_on(b.configure_optiscaler(
        &id,
        OptiscalerInstallParams {
            config: OptiscalerConfig {
                channel: OptiscalerChannel::Stable,
                gpu_driver: GpuDriverMode::MesaAuto,
                proxy_dll: ProxyDll::Dxgi,
                enable_optipatcher: true,
                shortcut_key: None,
                ..Default::default()
            },
            chosen_exe: None,
            overwrite_proxy: false,
            local_archive: None,
        },
        Arc::new(|_| {}),
        Arc::new(|_| {}),
        CancellationToken::new(),
    ));
    assert!(matches!(
        blocked.as_ref().err().and_then(ReshadeError::of),
        Some(ReshadeError::DllTaken { name }) if name == "dxgi.dll"
    ));
    let overwritten = rt
        .block_on(b.configure_optiscaler(
            &id,
            OptiscalerInstallParams {
                config: OptiscalerConfig {
                    channel: OptiscalerChannel::Stable,
                    gpu_driver: GpuDriverMode::MesaAuto,
                    proxy_dll: ProxyDll::Dxgi,
                    enable_optipatcher: true,
                    shortcut_key: None,
                    ..Default::default()
                },
                chosen_exe: None,
                overwrite_proxy: true,
                local_archive: None,
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
            CancellationToken::new(),
        ))
        .unwrap();
    assert_eq!(overwritten.dll, "dxgi.dll");
    assert_eq!(
        std::fs::read(dir.path().join("dxgi.dll")).unwrap(),
        b"optiscaler-bin"
    );
    // Move back to version.dll for the remaining assertions below.
    rt.block_on(b.configure_optiscaler(
        &id,
        OptiscalerInstallParams {
            config: OptiscalerConfig {
                channel: OptiscalerChannel::Stable,
                gpu_driver: GpuDriverMode::MesaAuto,
                proxy_dll: ProxyDll::Version,
                enable_optipatcher: true,
                shortcut_key: None,
                ..Default::default()
            },
            chosen_exe: None,
            overwrite_proxy: false,
            local_archive: None,
        },
        Arc::new(|_| {}),
        Arc::new(|_| {}),
        CancellationToken::new(),
    ))
    .unwrap();

    // Disabling renames the switch file and suppresses launch env overrides.
    rt.block_on(b.set_graphics_mod_enabled(&id, GraphicsMod::Optiscaler, false))
        .unwrap();
    assert!(!dir.path().join("version.dll").exists());
    assert!(dir.path().join("version.dll.irori-disabled").exists());
    let mut disabled_env = BTreeMap::new();
    rt.block_on(crate::Svc(b.clone()).optiscaler_launch_env(&id, &mut disabled_env));
    assert!(disabled_env.is_empty());

    // Re-enabling restores the switch file.
    rt.block_on(b.set_optiscaler_enabled(&id, true)).unwrap();
    assert!(dir.path().join("version.dll").exists());
    assert!(!dir.path().join("version.dll.irori-disabled").exists());

    // User modifies OptiScaler.ini; removal must keep it and delete the rest.
    std::fs::write(
        dir.path().join("OptiScaler.ini"),
        b"[Plugins]\nLoadAsiPlugins=true\n; user tweak\n",
    )
    .unwrap();

    let report = rt
        .block_on(b.remove_graphics_mod(&id, GraphicsMod::Optiscaler))
        .unwrap();
    assert_eq!(report.removed, 4);
    assert_eq!(report.kept, vec![PathBuf::from("OptiScaler.ini")]);
    assert!(!dir.path().join("version.dll").exists());
    assert!(!dir.path().join("nvapi64.dll").exists());
    assert!(!dir.path().join("fakenvapi.ini").exists());
    assert!(!dir.path().join(optiscaler::OPTIPATCHER_REL_PATH).exists());
    assert!(!dir.path().join("OptiScaler").exists());
    assert!(dir.path().join("OptiScaler.ini").exists());
    assert!(!journal_path.exists());
}

#[cfg(unix)]
#[test]
fn reshade_and_optiscaler_coexist_in_launch_env_and_removal() {
    use irori_core::{GameInfo, InstallPlatform, InstalledInfo, Runner};
    use irori_reshade::journal::{Existing, Planned};

    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "optiscaler-coexist".into(),
            title: "OptiScaler Coexist".into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_settings_schema::DynStore = Arc::new(crate::tests::PlayStore {
        game,
        command: irori_core::cmd_spec::CommandSpec::new("true"),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();

    // Install ReShade on dxgi.dll and OptiScaler on version.dll + Nvidia mode.
    let reshade_base = Manifest {
        kind: GraphicsMod::Reshade,
        version: "6.7.3".into(),
        exe: dir.path().join("Game.exe"),
        machine: Machine::X64,
        api: Api::Dxgi,
        dll: "dxgi.dll".into(),
        dir: dir.path().to_path_buf(),
        enabled: true,
        complete: true,
        overrides: vec!["dxgi".into(), "d3dcompiler_47".into()],
        files: Vec::new(),
        created_dirs: Vec::new(),
        addon: false,
        source: None,
        optiscaler: None,
        backups: Vec::new(),
    };
    journal::apply(
        &GraphicsMod::Reshade.journal_path(&id),
        reshade_base,
        vec![Planned::new(
            "dxgi.dll",
            b"reshade".to_vec(),
            Existing::Refuse,
        )],
        &|| false,
    )
    .unwrap();

    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::Nvidia,
        proxy_dll: ProxyDll::Version,
        enable_optipatcher: false,
        shortcut_key: None,
        ..Default::default()
    };
    let mut opti_base = optiscaler_manifest(cfg, &["version"]);
    opti_base.dir = dir.path().to_path_buf();
    opti_base.exe = dir.path().join("Game.exe");
    journal::apply(
        &GraphicsMod::Optiscaler.journal_path(&id),
        opti_base,
        vec![Planned::new(
            "version.dll",
            b"optiscaler".to_vec(),
            Existing::Refuse,
        )],
        &|| false,
    )
    .unwrap();

    let mut env = BTreeMap::new();
    rt.block_on(crate::Svc(b.clone()).reshade_launch_env(&id, &mut env));
    rt.block_on(crate::Svc(b.clone()).optiscaler_launch_env(&id, &mut env));
    assert_eq!(
        env["WINEDLLOVERRIDES"],
        "dxgi=n,b;d3dcompiler_47=n,b;version=n,b"
    );
    if cfg!(target_os = "linux") {
        assert_eq!(env["PROTON_ENABLE_NVAPI"], "1");
    }

    // Removing ReShade must leave OptiScaler intact.
    rt.block_on(b.remove_reshade(&id)).unwrap();
    assert!(!dir.path().join("dxgi.dll").exists());
    assert!(dir.path().join("version.dll").exists());
    assert!(GraphicsMod::Optiscaler.journal_path(&id).exists());

    // Removing OptiScaler cleans up cleanly.
    let report = rt.block_on(b.remove_optiscaler(&id)).unwrap();
    assert_eq!(report.removed, 1);
    assert!(!dir.path().join("version.dll").exists());
    assert!(!GraphicsMod::Optiscaler.journal_path(&id).exists());
}

#[test]
fn steam_windows_games_support_graphics_mods() {
    use irori_core::{GameInfo, InstallPlatform, InstalledInfo, Runner};
    let win = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "400".into(),
        title: "Portal".into(),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: "/games/Portal".into(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    }
    .finalize();
    // Steam on macOS runs only Mac builds.
    let mac = irori_core::HostPlatform::current() == irori_core::HostPlatform::Mac;
    assert_eq!(crate::supports_reshade(&win), !mac);

    // As Steam's entries mark a game it runs without Proton.
    let native = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "400".into(),
        title: "Portal".into(),
        is_installed: true,
        is_linux_native: true,
        install: Some(InstalledInfo {
            install_path: "/games/Portal".into(),
            platform: InstallPlatform::Linux,
            ..Default::default()
        }),
        ..Default::default()
    }
    .finalize();
    assert!(!crate::supports_reshade(&native));
}

#[test]
fn install_params_from_defaults_preserves_channel_and_overwrite_flag() {
    let defaults = irori_settings_schema::OptiscalerDefaults {
        channel: "nightly".into(),
        proxy_dll: "version.dll".into(),
        enable_optipatcher: true,
        force_fsr4_i8: true,
        fg_input: "dlssg".into(),
        fg_output: "optifg".into(),
        spoof_dxgi: Some(false),
        streamline_spoofing: Some(true),
        low_latency_output: "xell".into(),
        force_mlfg_rdna3: true,
        ..Default::default()
    };
    let params = OptiscalerInstallParams::from_defaults(&defaults, true);
    assert_eq!(params.config.channel, OptiscalerChannel::Nightly);
    assert_eq!(params.config.proxy_dll, ProxyDll::Version);
    assert!(params.config.enable_optipatcher);
    assert!(params.config.force_fsr4_i8);
    assert_eq!(params.config.fg_input, irori_reshade::FgInput::Dlssg);
    assert_eq!(params.config.fg_output, irori_reshade::FgOutput::OptiFg);
    assert_eq!(params.config.spoof_dxgi, Some(false));
    assert_eq!(params.config.streamline_spoofing, Some(true));
    assert_eq!(
        params.config.low_latency_output,
        irori_reshade::optiscaler::LowLatencyOutput::XeLL
    );
    assert!(params.config.force_mlfg_rdna3);
    assert!(params.overwrite_proxy);
}

#[test]
fn anr_fg_update_available_triggers_even_when_optiscaler_version_matches() {
    let manifest = optiscaler_manifest(
        OptiscalerConfig {
            channel: OptiscalerChannel::Nightly,
            enable_anr_fg: true,
            anr_fg_version: Some("FG-V.B19".into()),
            ..Default::default()
        },
        &["dxgi"],
    );
    let status = OptiscalerStatus {
        manifest: Some(manifest),
        channel: OptiscalerChannel::Nightly,
        latest: Some(OptiscalerRelease {
            version: "v0.7.7".into(),
            asset_name: "OptiScaler.7z".into(),
            download_url: "https://github.com/optiscaler/OptiScaler-nightly/releases/download/v0.7.7/OptiScaler.7z".into(),
            sha256: "a".repeat(64),
            size: 100,
            published_at: "2026-12-20".into(),
        }),
        latest_anr_fg: Some(OptiscalerRelease {
            version: "FG-V.B20".into(),
            asset_name: "anr-fg-V.B20-addon.zip".into(),
            download_url: "https://github.com/apex-compute/ANR/releases/download/FG-V.B20/anr-fg-V.B20-addon.zip".into(),
            sha256: "b".repeat(64),
            size: 100,
            published_at: "2026-11-19".into(),
        }),
        ..Default::default()
    };
    assert!(!status.optiscaler_update_available());
    assert!(status.anr_fg_update_available());
    assert!(status.update_available());
}

#[cfg(unix)]
#[test]
fn sync_installed_optiscaler_defaults_preserves_anr_fg_pipeline() {
    use irori_core::{GameInfo, InstallPlatform, InstalledInfo, Runner};
    use irori_reshade::journal::{Existing, Planned};

    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "optiscaler-anr-sync".into(),
            title: "OptiScaler ANR Sync".into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_settings_schema::DynStore = Arc::new(crate::tests::PlayStore {
        game,
        command: irori_core::cmd_spec::CommandSpec::new("true"),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();

    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Nightly,
        gpu_driver: GpuDriverMode::Nvidia,
        proxy_dll: ProxyDll::Dxgi,
        enable_anr_fg: true,
        anr_fg_version: Some("FG-V.B20".into()),
        fg_input: irori_reshade::FgInput::NvngxFg,
        fg_output: irori_reshade::FgOutput::Auto,
        ..Default::default()
    };
    let mut base = optiscaler_manifest(cfg, &["dxgi"]);
    base.dir = dir.path().to_path_buf();
    base.exe = dir.path().join("Game.exe");
    let ini = b"[FrameGen]\r\nFGInput=nvngxfg\r\nFGNvngxReplacement=Apex Neural Rendering FG\r\nDisableHudless=false\r\n[Upscalers]\r\nDx12Upscaler=auto\r\n";
    journal::apply(
        &GraphicsMod::Optiscaler.journal_path(&id),
        base,
        vec![
            Planned::new("dxgi.dll", b"optiscaler".to_vec(), Existing::Refuse),
            Planned::new("OptiScaler.ini", ini.to_vec(), Existing::Refuse),
        ],
        &|| false,
    )
    .unwrap();

    // Big Picture syncs defaults with fg_input="auto", fg_output="auto", dx12_upscaler="xess".
    let defaults = irori_settings_schema::OptiscalerDefaults {
        dx12_upscaler: "xess".into(),
        fg_input: "auto".into(),
        fg_output: "auto".into(),
        ..Default::default()
    };
    let synced = rt
        .block_on(b.sync_installed_optiscaler_defaults(&id, &defaults, false))
        .unwrap();
    assert!(synced);

    let updated = rt.block_on(b.optiscaler_manifest(&id)).unwrap();
    let updated_cfg = updated.optiscaler.unwrap();
    assert!(updated_cfg.enable_anr_fg);
    assert_eq!(updated_cfg.anr_fg_version.as_deref(), Some("FG-V.B20"));
    assert_eq!(updated_cfg.fg_input, irori_reshade::FgInput::NvngxFg);
    assert_eq!(updated_cfg.fg_output, irori_reshade::FgOutput::Auto);
    assert_eq!(
        updated_cfg.dx12_upscaler,
        irori_reshade::UpscalerChoice::Xess
    );

    let ini_after = std::fs::read_to_string(dir.path().join("OptiScaler.ini")).unwrap();
    assert!(ini_after.contains("FGInput=nvngxfg"), "{ini_after}");
    assert!(
        ini_after.contains("FGNvngxReplacement=Apex Neural Rendering FG"),
        "{ini_after}"
    );
    assert!(ini_after.contains("Dx12Upscaler=xess"), "{ini_after}");
}

#[cfg(target_os = "linux")]
#[test]
fn scenario_execution_shared_shortcut_skips_overrides_and_live_session_until_next_launch() {
    use irori_core::{GameInfo, InstallPlatform, InstalledInfo, Runner};
    use irori_reshade::journal::{Existing, Planned};

    crate::tests::isolate_paths();
    let root = tempfile::tempdir().unwrap();
    let local = GameId::new(Runner::Sideload, "inheriting-local");
    let steam = GameId::new(Runner::Steam, "90000001");
    let special = GameId::new(Runner::Sideload, "own-key");
    let live = GameId::new(Runner::Sideload, "in-session");
    let dir = |id: &GameId| root.path().join(id.app_name.as_ref());
    let read = |id: &GameId| std::fs::read_to_string(dir(id).join("OptiScaler.ini")).unwrap();
    for id in [&local, &steam, &special, &live] {
        let key = if id == &special { "0x78" } else { "0x2D" };
        let cfg = OptiscalerConfig {
            shortcut_key: (id == &special).then(|| key.to_owned()),
            proxy_dll: ProxyDll::Dxgi,
            ..Default::default()
        };
        let mut manifest = optiscaler_manifest(cfg, &["dxgi"]);
        manifest.dir = dir(id);
        std::fs::create_dir_all(&manifest.dir).unwrap();
        manifest.exe = manifest.dir.join("Game.exe");
        let ini = format!("[Menu]\nShortcutKey={key}\n[Local]\nKeep=1\n");
        journal::apply(
            &GraphicsMod::Optiscaler.journal_path(id),
            manifest,
            vec![
                Planned::new("dxgi.dll", b"no executable code".to_vec(), Existing::Refuse),
                Planned::new("OptiScaler.ini", ini.into_bytes(), Existing::Refuse),
            ],
            &|| false,
        )
        .unwrap();
    }

    // A short local process exercises the real running-games registry. No game,
    // DLL, network service, Steam process or Windows environment is started.
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: live.app_name.to_string(),
            title: "Temporary session".into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: dir(&live).display().to_string(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let store: irori_settings_schema::DynStore = Arc::new(crate::tests::PlayStore {
        game,
        command: irori_core::cmd_spec::CommandSpec::new("sleep").args(["2"]),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    b.settings.set_game_value(
        &live,
        "iroriSandbox",
        Some(serde_json::json!(
            irori_settings_schema::SandboxSettings::default()
        )),
    );
    b.set_working_offline(true);
    b.runtime().block_on(async {
        b.launch(&live, None, vec![]).await.unwrap();
        assert!(b.is_running(&live));
        b.settings
            .update_app(|app| app.game.optiscaler.shortcut_key = "0x77".into());
        let count = b
            .sync_global_optiscaler_shortcut(Some("0x77".into()))
            .await
            .unwrap();
        assert_eq!(count, 2);
        for id in [&local, &steam] {
            let ini = read(id);
            assert!(ini.contains("ShortcutKey=0x77"), "{ini}");
            assert!(ini.contains("Keep=1"));
        }
        assert!(read(&special).contains("ShortcutKey=0x78"));
        assert!(read(&live).contains("ShortcutKey=0x2D"));
        tokio::time::timeout(std::time::Duration::from_secs(15), async {
            while b.is_running(&live) {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        crate::Svc(b.clone())
            .optiscaler_launch_env(&live, &mut BTreeMap::new())
            .await;
        assert!(read(&live).contains("ShortcutKey=0x77"));
        assert_eq!(
            b.sync_global_optiscaler_shortcut(Some("0x77".into()))
                .await
                .unwrap(),
            0
        );
        b.settings
            .update_app(|app| app.game.optiscaler.shortcut_key = "-1".into());
        assert_eq!(
            b.sync_global_optiscaler_shortcut(Some("-1".into()))
                .await
                .unwrap(),
            3
        );
        for id in [&local, &steam, &special, &live] {
            let value = if id == &special { "0x78" } else { "-1" };
            assert!(read(id).contains(&format!("ShortcutKey={value}")));
            let manifest = b.optiscaler_manifest(id).await.unwrap();
            assert_eq!(
                manifest.optiscaler.as_ref().unwrap().shortcut_key.is_some(),
                id == &special
            );
            journal::remove(
                &GraphicsMod::Optiscaler.journal_path(id),
                &manifest,
                &|_| Ok(()),
            )
            .unwrap();
        }
    });
}
