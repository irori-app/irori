use irori_core::{FpsLimiter, GamescopeSettings, HudVsync, Runner};
use irori_runtime::graphics::GpuAdapter;

use super::*;

#[test]
fn composes_hud_env_and_args_without_duplicates() {
    assert_eq!(compose_steam_launch_line(None, &[], &[]), None);

    let hud = "MANGOHUD_CONFIGFILE=\"/tmp/g.conf\" mangohud --dlsym %command%";
    let composed = compose_steam_launch_line(
        Some(hud),
        &[("PROTON_ENABLE_NVAPI", "1")],
        &["-aspect".into(), "21:9".into(), "-aspect".into()],
    )
    .unwrap();
    assert_eq!(
        composed,
        "PROTON_ENABLE_NVAPI=1 MANGOHUD_CONFIGFILE=\"/tmp/g.conf\" mangohud --dlsym %command% -aspect 21:9"
    );

    let only_args =
        compose_steam_launch_line(None, &[], &["--doorstop-enable".into(), "true".into()]).unwrap();
    assert_eq!(only_args, "%command% --doorstop-enable true");
}

#[test]
fn unified_composer_combines_mako_vkbasalt_hud_and_args() {
    let mut app = AppSettings::default();
    app.hud.mode = irori_core::GlobalHudMode::IroriProfile;
    let game = GameSettings {
        launcher_args: "-nolauncher".into(),
        lsfg: irori_core::LsfgSettings {
            enabled: true,
            layer: irori_core::LAYER_MAKO.into(),
            multiplier: 3,
            ..Default::default()
        },
        vkbasalt: irori_core::VkBasaltSettings {
            enabled: true,
            cas: 40,
            ..Default::default()
        },
        ..Default::default()
    };

    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));
    let res =
        compose_steam_launch_for_settings(&app, &game, &scope, true, Some("mako-launch"), &[]);
    let cmd = res.command.expect("command");
    assert!(cmd.ends_with("%command% -nolauncher"), "{cmd}");
    if cfg!(target_os = "linux") {
        assert!(cmd.contains("MAKO_ENV=1"), "{cmd}");
        assert!(cmd.contains("MAKO_MULTIPLIER=3"), "{cmd}");
        assert!(cmd.contains("ENABLE_VKBASALT=1"), "{cmd}");
        assert!(cmd.contains("VKBASALT_CONFIG_FILE="), "{cmd}");
        assert!(cmd.contains("MANGOHUD=1"), "{cmd}");
        assert!(cmd.contains("mako-launch %command%"), "{cmd}");
        assert!(!cmd.contains("mangohud --dlsym"), "{cmd}");
    }
}

#[test]
fn unified_composer_includes_afmf_vars_with_hud() {
    let mut app = AppSettings::default();
    app.hud.mode = irori_core::GlobalHudMode::IroriProfile;
    let game = GameSettings {
        afmf: irori_core::AfmfSettings {
            enabled: true,
            performance_mode: "quality".into(),
            gamescope_compat: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));
    let res = compose_steam_launch_for_settings(&app, &game, &scope, true, None, &[]);
    if cfg!(target_os = "linux") {
        let cmd = res.command.expect("command");
        assert!(cmd.contains("AFMF_ENABLE=1"), "{cmd}");
        assert!(cmd.contains("AFMF_PERFORMANCE_MODE=quality"), "{cmd}");
        assert!(cmd.contains("AFMF_GAMESCOPE=1"), "{cmd}");
        assert!(
            res.features
                .contains(&SteamLaunchFeature::FrameGen("AFMF".into()))
        );
    }
}

#[test]
fn gamescope_with_mangohud_uses_mangoapp_and_suppresses_wayland() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let mut app = AppSettings::default();
    app.hud.mode = irori_core::GlobalHudMode::IroriProfile;
    let game = GameSettings {
        gamescope: GamescopeSettings {
            enable_upscaling: true,
            window_type: "fullscreen".into(),
            upscale_width: "3440".into(),
            upscale_height: "1440".into(),
            enable_adaptive_sync: true,
            ..Default::default()
        },
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "171".into(),
        fps_limiter: FpsLimiter::Auto,
        use_game_mode: true,
        enable_wine_wayland: true,
        enable_hdr: true,
        ..Default::default()
    };
    let extras = SteamGameLaunchExtras {
        is_proton_build: true,
        has_gamemode_bin: true,
        ..Default::default()
    };
    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));
    let comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &extras,
    );
    let cmd = comp.command.as_deref().expect("command");
    assert!(cmd.contains("gamescope"), "{cmd}");
    assert!(!cmd.contains("-r 171"), "{cmd}");
    assert!(cmd.contains("--mangoapp"), "{cmd}");
    assert!(cmd.contains("-- gamemoderun %command%"), "{cmd}");
    assert!(cmd.contains("MANGOHUD_CONFIGFILE="), "{cmd}");
    assert!(cmd.contains("MANGOHUD=0"), "{cmd}");
    assert!(!cmd.contains("MANGOHUD=1"), "{cmd}");
    assert!(!cmd.contains("mangohud --dlsym"), "{cmd}");
    assert!(!cmd.contains("PROTON_ENABLE_WAYLAND"), "{cmd}");
    assert!(!cmd.contains("DXVK_FRAME_RATE"), "{cmd}");
    assert!(comp.features.contains(&SteamLaunchFeature::Gamescope));
    assert!(comp.features.contains(&SteamLaunchFeature::FpsCap(171)));
    assert!(comp.features.contains(&SteamLaunchFeature::GameMode));
    let sidecar = comp.mangohud_sidecar.expect("mangohud sidecar");
    assert_eq!(sidecar.profile.fps_limit, Some(171));

    // Explicitly selecting Gamescope routes `-r 171` to gamescope and clears MangoHud's cap.
    let mut gs_game = game;
    gs_game.fps_limiter = FpsLimiter::Gamescope;
    let gs_comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &gs_game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &extras,
    );
    let gs_cmd = gs_comp.command.as_deref().expect("command");
    assert!(gs_cmd.contains("-r 171"), "{gs_cmd}");
    assert_eq!(
        gs_comp
            .mangohud_sidecar
            .expect("mangohud sidecar")
            .profile
            .fps_limit,
        None
    );
}

#[test]
fn hidden_mangohud_enforces_fps_cap_and_vsync_when_hud_is_off() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let app = AppSettings::default(); // GlobalHudMode::Off
    let game = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "90".into(),
        fps_limiter: FpsLimiter::MangoHud,
        vsync: HudVsync::Mailbox,
        ..Default::default()
    };
    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "440"));
    let comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &SteamGameLaunchExtras::default(),
    );
    let cmd = comp.command.as_deref().expect("command");
    assert!(cmd.contains("MANGOHUD_CONFIGFILE="), "{cmd}");
    assert!(cmd.contains("mangohud --dlsym %command%"), "{cmd}");
    let sidecar = comp.mangohud_sidecar.expect("hidden mangohud sidecar");
    assert!(sidecar.profile.no_display);
    assert_eq!(sidecar.profile.fps_limit, Some(90));
    assert_eq!(sidecar.profile.vsync, HudVsync::Mailbox);

    // Under gamescope, hidden MangoHud uses `--mangoapp` with `MANGOHUD=0` so a
    // session-level `MANGOHUD=1` cannot load a second Vulkan layer HUD.
    let mut gs_game = game;
    gs_game.gamescope.enabled = Some(true);
    let gs_comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &gs_game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &SteamGameLaunchExtras::default(),
    );
    let gs_cmd = gs_comp.command.as_deref().expect("command");
    assert!(gs_cmd.contains("--mangoapp"), "{gs_cmd}");
    assert!(gs_cmd.contains("MANGOHUD=0"), "{gs_cmd}");
    assert!(!gs_cmd.contains("MANGOHUD=1"), "{gs_cmd}");

    // User-config MangoHud under gamescope also emits `MANGOHUD=0`.
    let mut user_app = AppSettings::default();
    user_app.hud.mode = irori_core::GlobalHudMode::MangoHudUserConfig;
    let user_comp = compose_steam_launch_for_settings_with_extras(
        &user_app,
        &gs_game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &SteamGameLaunchExtras::default(),
    );
    let user_cmd = user_comp.command.as_deref().expect("command");
    assert!(user_cmd.contains("--mangoapp"), "{user_cmd}");
    assert!(user_cmd.contains("MANGOHUD=0"), "{user_cmd}");
    assert!(!user_cmd.contains("MANGOHUD=1"), "{user_cmd}");
}

#[test]
fn proton_only_vars_skipped_on_native_linux_and_applied_on_proton() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let app = AppSettings::default();
    let game = GameSettings {
        enable_wine_wayland: true,
        enable_hdr: true,
        dlss_upgrade: true,
        fsr4_upgrade: true,
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "120".into(),
        fps_limiter: FpsLimiter::Dxvk,
        ..Default::default()
    };
    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "570"));

    // Native Linux build: none of the Proton/DXVK env vars emit.
    let native_extras = SteamGameLaunchExtras {
        is_proton_build: false,
        ..Default::default()
    };
    let native = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        false,
        None,
        &native_extras,
    );
    assert!(
        native
            .command
            .as_deref()
            .is_none_or(|c| !c.contains("PROTON_") && !c.contains("DXVK_")),
        "{:?}",
        native.command
    );

    // Proton build: Wayland, HDR, upscalers, and DXVK cap all emit.
    let mut proton_extras = SteamGameLaunchExtras {
        is_proton_build: true,
        active_dll_overrides: vec!["dxgi".into(), "winhttp".into()],
        has_reshade: true,
        has_mod_dlls: true,
        ..Default::default()
    };
    proton_extras.graphics.adapters = vec![
        GpuAdapter {
            slot: "0000:00:02.0".into(),
            vendor: 0x8086,
            device: 0x9a49,
            driver: "i915".into(),
            boot_vga: true,
            model: None,
        },
        GpuAdapter {
            slot: "0000:03:00.0".into(),
            vendor: 0x1002,
            device: 0x744c,
            driver: "amdgpu".into(),
            boot_vga: false,
            model: None,
        },
    ];
    let mut game_gpu = game.clone();
    game_gpu.gpu = "0000:03:00.0".into();

    let proton = compose_steam_launch_for_settings_with_extras(
        &app,
        &game_gpu,
        &scope,
        HudBackend::MangoHud,
        false,
        None,
        &proton_extras,
    );
    let cmd = proton.command.as_deref().expect("proton command");
    assert!(cmd.contains("PROTON_ENABLE_WAYLAND=1"), "{cmd}");
    assert!(cmd.contains("PROTON_ENABLE_HDR=1"), "{cmd}");
    assert!(cmd.contains("PROTON_DLSS_UPGRADE=1"), "{cmd}");
    assert!(cmd.contains("PROTON_FSR4_UPGRADE=1"), "{cmd}");
    assert!(cmd.contains("DXVK_FRAME_RATE=120"), "{cmd}");
    assert!(cmd.contains("VKD3D_FRAME_RATE=120"), "{cmd}");
    assert!(cmd.contains("DRI_PRIME=pci-0000_03_00_0"), "{cmd}");
    assert!(
        cmd.contains("WINEDLLOVERRIDES=\"dxgi=n,b;winhttp=n,b\""),
        "{cmd}"
    );
}

#[test]
fn surgical_merge_preserves_user_tokens_and_cleans_stale_irori_tokens() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let app = AppSettings::default();
    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));

    // Step 1: User already has PROTON_LOG=1, custom WINEDLLOVERRIDES, and -novid.
    let existing = "PROTON_LOG=1 WINEDLLOVERRIDES='custom_user=n,b;old_reshade=n,b' gamescope -f -r 60 -- gamemoderun %command% -novid";

    // Enable GameMode + ReShade (dxgi) + OptiScaler (version) while removing old_reshade.
    let game = GameSettings {
        use_game_mode: true,
        ..Default::default()
    };
    let extras = SteamGameLaunchExtras {
        is_proton_build: true,
        active_dll_overrides: vec!["dxgi".into(), "version".into()],
        inactive_dll_overrides: vec!["old_reshade".into()],
        has_reshade: true,
        has_optiscaler: true,
        has_gamemode_bin: true,
        ..Default::default()
    };
    let comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &extras,
    );
    let merged = merge_into_steam_line(Some(existing), &comp, &extras).expect("merged");
    assert!(merged.contains("PROTON_LOG=1"), "{merged}");
    assert!(merged.contains("custom_user=n,b"), "{merged}");
    assert!(merged.contains("dxgi=n,b"), "{merged}");
    assert!(merged.contains("version=n,b"), "{merged}");
    assert!(!merged.contains("old_reshade"), "{merged}");
    assert!(!merged.contains("gamescope"), "{merged}");
    assert!(merged.contains("gamemoderun %command% -novid"), "{merged}");

    // Step 2: Turn everything OFF in Irori. User tokens stay; Irori tokens disappear.
    let empty_game = GameSettings::default();
    let cleanup_extras = SteamGameLaunchExtras {
        is_proton_build: true,
        inactive_dll_overrides: vec!["dxgi".into(), "version".into()],
        ..Default::default()
    };
    let empty_comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &empty_game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &cleanup_extras,
    );
    let after_cleanup =
        merge_into_steam_line(Some(&merged), &empty_comp, &cleanup_extras).expect("user kept");
    assert_eq!(
        after_cleanup,
        "PROTON_LOG=1 WINEDLLOVERRIDES=custom_user=n,b %command% -novid"
    );

    // Step 3: When existing line ONLY had Irori tokens and everything is turned OFF, returns None.
    let irori_only =
        "MANGOHUD_CONFIGFILE=\"/tmp/a.conf\" gamescope -f --mangoapp -- gamemoderun %command%";
    assert_eq!(
        merge_into_steam_line(Some(irori_only), &empty_comp, &cleanup_extras),
        None
    );

    // Step 4: Bare user arg `-novid` without `%command%` drops `%command%` when Irori turns off.
    let with_gm = merge_into_steam_line(Some("-novid"), &comp, &extras).unwrap();
    assert!(
        with_gm.contains("gamemoderun %command% -novid"),
        "{with_gm}"
    );
    let back_to_bare = merge_into_steam_line(Some(&with_gm), &empty_comp, &cleanup_extras).unwrap();
    assert_eq!(back_to_bare, "-novid");
}

#[test]
fn missing_gamemode_bin_omits_wrapper_and_cleans_stale_token() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let app = AppSettings::default();
    let game = GameSettings {
        use_game_mode: true,
        ..Default::default()
    };
    let extras = SteamGameLaunchExtras {
        is_proton_build: true,
        has_gamemode_bin: false,
        ..Default::default()
    };
    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));
    let comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        false,
        None,
        &extras,
    );
    assert_eq!(comp.command, None);
    assert!(!comp.features.contains(&SteamLaunchFeature::GameMode));

    let cleaned =
        merge_into_steam_line(Some("gamemoderun %command% -novid"), &comp, &extras).unwrap();
    assert_eq!(cleaned, "-novid");
}
