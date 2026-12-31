use irori_core::Runner;
use irori_runtime::graphics::GpuAdapter;
use irori_settings_schema::{FpsLimiter, GamescopeSettings, HudVsync};

use super::*;

#[test]
fn unified_composer_combines_mako_vkbasalt_hud_and_args() {
    let mut app = AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
    let game = GameSettings {
        launcher_args: "-nolauncher".into(),
        lsfg: irori_settings_schema::LsfgSettings {
            enabled: true,
            layer: irori_settings_schema::LAYER_MAKO.into(),
            multiplier: 3,
            ..Default::default()
        },
        vkbasalt: irori_settings_schema::VkBasaltSettings {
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
        assert!(!cmd.contains("ENABLE_VKBASALT=1"), "{cmd}");
        assert!(!cmd.contains("VKBASALT_CONFIG_FILE="), "{cmd}");
        assert!(cmd.contains("MANGOHUD=1"), "{cmd}");
        assert!(cmd.contains("mako-launch %command%"), "{cmd}");
        assert!(!cmd.contains("mangohud --dlsym"), "{cmd}");
    }
}

#[test]
fn unified_composer_includes_afmf_vars_with_hud() {
    let mut app = AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
    let game = GameSettings {
        afmf: irori_settings_schema::AfmfSettings {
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
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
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
    // Under gamescope (`--mangoapp` with `MANGOHUD=0`), Proton/Wine games use
    // DXVK/VKD3D to cap the render loop even in Mailbox/VSync-off mode, because
    // `mangoapp` is an external overlay and gamescope `-r` alone only sets the
    // nested display refresh rate.
    assert!(cmd.contains("DXVK_FRAME_RATE=171"), "{cmd}");
    assert!(cmd.contains("VKD3D_FRAME_RATE=171"), "{cmd}");
    assert!(!cmd.contains("-r 171"), "{cmd}");
    assert!(cmd.contains("--mangoapp"), "{cmd}");
    assert!(cmd.contains("-- gamemoderun %command%"), "{cmd}");
    assert!(cmd.contains("MANGOHUD_CONFIGFILE="), "{cmd}");
    assert!(cmd.contains("MANGOHUD=0"), "{cmd}");
    assert!(!cmd.contains("MANGOHUD=1"), "{cmd}");
    assert!(!cmd.contains("mangohud --dlsym"), "{cmd}");
    assert!(!cmd.contains("PROTON_ENABLE_WAYLAND"), "{cmd}");
    assert!(comp.features.contains(&SteamLaunchFeature::Gamescope));
    assert!(comp.features.contains(&SteamLaunchFeature::FpsCap(171)));
    assert!(comp.features.contains(&SteamLaunchFeature::GameMode));
    let sidecar = comp.mangohud_sidecar.expect("mangohud sidecar");
    assert_eq!(sidecar.profile.fps_limit, None);

    // Explicitly selecting Gamescope routes `-r 171 --framerate-limit 171` to
    // gamescope and clears both DXVK and MangoHud caps.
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
    assert!(gs_cmd.contains("-r 171 --framerate-limit 171"), "{gs_cmd}");
    assert!(!gs_cmd.contains("DXVK_FRAME_RATE"), "{gs_cmd}");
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
    user_app.hud.mode = irori_settings_schema::GlobalHudMode::MangoHudUserConfig;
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

#[test]
fn user_wrappers_are_composed_before_command_and_merged_idempotently() {
    use irori_settings_schema::Wrapper;

    let app = AppSettings::default();
    let game = GameSettings {
        wrapper_options: vec![
            Wrapper {
                exe: "scb --".into(),
                args: String::new(),
            },
            Wrapper {
                exe: "game-performance %command%".into(),
                args: String::new(),
            },
            Wrapper {
                exe: "strace".into(),
                args: r#"-o "/tmp/a b""#.into(),
            },
        ],
        launcher_args: "-novid".into(),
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
    assert_eq!(
        comp.command.as_deref(),
        Some("scb -- game-performance strace -o '/tmp/a b' %command% -novid")
    );

    // Repeated merges keep user-configured wrappers idempotent without losing Steam-only wrappers.
    let first = merge_into_steam_line(Some("prime-run %command% -skipintro"), &comp, &extras)
        .expect("first merge");
    assert_eq!(
        first,
        "scb -- game-performance strace -o '/tmp/a b' prime-run %command% -skipintro -novid"
    );
    let second = merge_into_steam_line(Some(&first), &comp, &extras).expect("second merge");
    assert_eq!(second, first);
}

#[cfg(target_os = "linux")]
#[test]
fn steam_compose_omits_vkbasalt_when_mako_and_mangohud_are_both_active() {
    let mut app = AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;

    let mut game = GameSettings::default();
    game.lsfg.enabled = true;
    game.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    game.vkbasalt.enabled = true;
    game.vkbasalt.cas = 60;

    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "1091500"));
    let extras = SteamGameLaunchExtras {
        is_proton_build: true,
        ..Default::default()
    };

    // MAKO + MangoHud + vkBasalt -> vkBasalt must be omitted while MAKO and MangoHud remain.
    let comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        true,
        Some("/usr/bin/mako-launch"),
        &extras,
    );
    let cmd = comp.command.as_deref().expect("composed command");
    assert!(cmd.contains("MAKO_ENV=1"), "{cmd}");
    assert!(cmd.contains("/usr/bin/mako-launch"), "{cmd}");
    assert!(cmd.contains("MANGOHUD=1"), "{cmd}");
    assert!(!cmd.contains("ENABLE_VKBASALT"), "{cmd}");
    assert!(!cmd.contains("VKBASALT_CONFIG_FILE"), "{cmd}");
    assert!(comp.vkbasalt_file.is_none());
    assert!(!comp.features.contains(&SteamLaunchFeature::VkBasalt));

    // Merging over an existing line with ENABLE_VKBASALT strips the stale vkBasalt vars.
    let merged = merge_into_steam_line(
        Some("ENABLE_VKBASALT=1 VKBASALT_CONFIG_FILE=/tmp/old.conf %command%"),
        &comp,
        &extras,
    )
    .expect("merged");
    assert!(!merged.contains("ENABLE_VKBASALT"), "{merged}");
    assert!(!merged.contains("VKBASALT_CONFIG_FILE"), "{merged}");

    // MAKO + vkBasalt with HUD Off (and no MangoHud cap/vsync) -> vkBasalt stays active.
    let app_off = AppSettings::default();
    let comp_no_hud = compose_steam_launch_for_settings_with_extras(
        &app_off,
        &game,
        &scope,
        HudBackend::MangoHud,
        true,
        Some("/usr/bin/mako-launch"),
        &extras,
    );
    let cmd_no_hud = comp_no_hud.command.as_deref().expect("command without hud");
    assert!(cmd_no_hud.contains("ENABLE_VKBASALT=1"), "{cmd_no_hud}");
    assert!(comp_no_hud.vkbasalt_file.is_some());
    assert!(comp_no_hud.features.contains(&SteamLaunchFeature::VkBasalt));

    // lsfg-vk + MangoHud + vkBasalt -> vkBasalt stays active.
    let mut lsfg_game = game.clone();
    lsfg_game.lsfg.layer = irori_settings_schema::LAYER_LSFG_VK.into();
    let comp_lsfg = compose_steam_launch_for_settings_with_extras(
        &app,
        &lsfg_game,
        &scope,
        HudBackend::MangoHud,
        true,
        Some("/usr/bin/mako-launch"),
        &extras,
    );
    let cmd_lsfg = comp_lsfg.command.as_deref().expect("lsfg command");
    assert!(cmd_lsfg.contains("ENABLE_VKBASALT=1"), "{cmd_lsfg}");
    assert!(comp_lsfg.features.contains(&SteamLaunchFeature::VkBasalt));
}

#[test]
fn merge_into_steam_line_is_idempotent_with_anti_lag_glthread_and_next_hud() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let mut app = AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
    let game = GameSettings {
        amd_anti_lag: true,
        mesa_glthread: true,
        use_game_mode: true,
        ..Default::default()
    };
    let extras = SteamGameLaunchExtras {
        is_proton_build: true,
        has_gamemode_bin: true,
        ..Default::default()
    };
    let scope = SteamLaunchScope::PerGame(GameId::new(Runner::Steam, "334455"));
    let mut comp = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &extras,
    );
    // Per-game Steam scope must always target a dedicated per-game MangoHud sidecar
    // so live in-game overlay edits write the exact file Steam passed to the game.
    let sidecar = comp.mangohud_sidecar.as_ref().expect("mangohud sidecar");
    assert_eq!(sidecar.conf_name, "steam_334455");

    // Simulate `--steam-next-hud` wrapper present in `comp.wrappers` as well.
    comp.wrappers
        .push("'/usr/bin/irori' --steam-next-hud".into());

    let first = merge_into_steam_line(Some("FOO=bar %command% --windowed"), &comp, &extras)
        .expect("first merge");
    let second = merge_into_steam_line(Some(&first), &comp, &extras).expect("second merge");
    assert_eq!(
        second, first,
        "merge_into_steam_line must be strictly idempotent"
    );
    assert_eq!(first.matches("ENABLE_LAYER_MESA_ANTI_LAG=").count(), 1);
    assert_eq!(first.matches("mesa_glthread=").count(), 1);
    assert_eq!(first.matches("--steam-next-hud").count(), 1);
    assert!(first.contains("FOO=bar"));
    assert!(first.ends_with("%command% --windowed"));
}

#[test]
fn steam_next_wrapper_prefers_appimage_env_over_current_exe() {
    use std::ffi::OsStr;
    use std::path::Path;

    let resolved = ResolvedHud::MangoHudProfile(Box::default());
    let wrapper = steam_next_wrapper_for(
        true,
        false,
        &resolved,
        true,
        Some(OsStr::new("/home/u/Apps/Irori's.AppImage")),
        Some(Path::new("/tmp/.mount_Irori123/usr/bin/irori")),
    );
    assert_eq!(
        wrapper.as_deref(),
        Some("'/home/u/Apps/Irori'\\''s.AppImage' --steam-next-hud")
    );

    // Empty APPIMAGE falls back to current_exe.
    let fallback = steam_next_wrapper_for(
        true,
        false,
        &resolved,
        true,
        Some(OsStr::new("")),
        Some(Path::new("/usr/bin/irori")),
    );
    assert_eq!(
        fallback.as_deref(),
        Some("'/usr/bin/irori' --steam-next-hud")
    );

    // Disabled under gamescope or when unsupported.
    assert_eq!(
        steam_next_wrapper_for(
            true,
            true,
            &resolved,
            true,
            None,
            Some(Path::new("/usr/bin/irori"))
        ),
        None
    );
    assert_eq!(
        steam_next_wrapper_for(
            true,
            false,
            &resolved,
            false,
            None,
            Some(Path::new("/usr/bin/irori"))
        ),
        None
    );
}

#[test]
fn resolve_steam_frame_limit_honors_next_hud_without_classic_bin_and_profile_cap() {
    let mut app = AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
    app.hud.use_next = true;
    app.hud.mangohud.fps_limit = Some(72);

    let mut game = GameSettings::default();
    let cx = LimitContext {
        linux: true,
        gamescope: false,
        mangohud: true, // Next active even without Classic binary
        mangohud_shown: true,
        wine: true,
    };
    // Profile FPS limit is honored when unified DXVK switch is off.
    let limit = resolve_steam_frame_limit_with_context(&app, &game, cx, false);
    assert_eq!(
        limit,
        Some(irori_runtime::frame_limit::FrameLimit {
            limiter: Limiter::MangoHud,
            fps: 72,
        })
    );

    // Deliberate Off (`enable_dxvk_fps_limit = false` + `dxvk_fps_cap = "0"`) overrides profile cap.
    game.dxvk_fps_cap = "0".into();
    assert_eq!(
        resolve_steam_frame_limit_with_context(&app, &game, cx, false),
        None
    );

    // Stale custom_mangohud.fps_limit is ignored when game_hud.mode is InheritGlobal.
    game.dxvk_fps_cap.clear();
    game.game_hud.mode = irori_settings_schema::GameHudMode::InheritGlobal;
    game.game_hud.custom_mangohud = Some(MangoHudProfile {
        fps_limit: Some(30),
        ..Default::default()
    });
    assert_eq!(
        resolve_steam_frame_limit_with_context(&app, &game, cx, false).map(|l| l.fps),
        Some(72)
    );

    // Custom mode uses custom_mangohud.fps_limit.
    game.game_hud.mode = irori_settings_schema::GameHudMode::Custom;
    assert_eq!(
        resolve_steam_frame_limit_with_context(&app, &game, cx, false).map(|l| l.fps),
        Some(30)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn next_hud_steam_compose_uses_mangohud_limiter_without_classic_bin() {
    if !irori_runtime::next_hud::supported() {
        return;
    }
    let mut app = AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
    app.hud.use_next = true;
    let game = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "60".into(),
        fps_limiter: FpsLimiter::Auto,
        ..Default::default()
    };
    let extras = SteamGameLaunchExtras {
        is_proton_build: true,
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
    let cmd = comp.command.as_deref().expect("composed command");
    assert!(cmd.contains("--steam-next-hud"), "{cmd}");
    assert!(!cmd.contains("DXVK_FRAME_RATE"), "{cmd}");
    assert!(!cmd.contains("VKD3D_FRAME_RATE"), "{cmd}");
    assert!(!cmd.contains("DXVK_CONFIG"), "{cmd}");
    assert!(comp.features.contains(&SteamLaunchFeature::FpsCap(60)));
}

#[cfg(target_os = "linux")]
#[test]
fn gamescope_anatase_sgsr_custom_bin_and_decoupled_refresh_in_steam_compose() {
    let app = AppSettings {
        gamescope_path: "/opt/anatase/bin/gamescope-anatase".into(),
        ..Default::default()
    };
    let game = GameSettings {
        gamescope: GamescopeSettings {
            enabled: Some(true),
            enable_upscaling: true,
            upscale_method: "sgsr".into(),
            sharpness: "7".into(),
            refresh_rate: "120".into(),
            enable_frame_gen: true,
            frame_gen_quality: 8,
            ..Default::default()
        },
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "60".into(),
        fps_limiter: FpsLimiter::Gamescope,
        ..Default::default()
    };
    let anatase_extras = SteamGameLaunchExtras {
        is_proton_build: true,
        gamescope_caps: irori_core_io::gamescope_caps::GamescopeHelpCaps {
            new_cli: true,
            supports_sgsr: true,
            supports_hide_cursor_delay: true,
            is_anatase: true,
        },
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
        &anatase_extras,
    );
    let cmd = comp.command.as_deref().expect("composed command");
    assert!(cmd.contains("/opt/anatase/bin/gamescope-anatase"), "{cmd}");
    assert!(cmd.contains("-F sgsr"), "{cmd}");
    assert!(cmd.contains("--sharpness 7"), "{cmd}");
    assert!(cmd.contains("-r 120"), "{cmd}");
    assert!(cmd.contains("--framerate-limit 60"), "{cmd}");

    // On mainline Gamescope (no SGSR support), `-F sgsr` falls back to `-F fsr`.
    let mainline_extras = SteamGameLaunchExtras {
        is_proton_build: true,
        gamescope_caps: irori_core_io::gamescope_caps::GamescopeHelpCaps {
            new_cli: true,
            supports_sgsr: false,
            supports_hide_cursor_delay: false,
            is_anatase: false,
        },
        ..Default::default()
    };
    let fallback = compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &scope,
        HudBackend::MangoHud,
        true,
        None,
        &mainline_extras,
    );
    let fallback_cmd = fallback.command.as_deref().expect("fallback command");
    assert!(fallback_cmd.contains("-F fsr"), "{fallback_cmd}");
    assert!(!fallback_cmd.contains("-F sgsr"), "{fallback_cmd}");
}
