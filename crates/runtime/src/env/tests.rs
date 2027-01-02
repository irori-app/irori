use super::*;
use irori_settings_schema::EnvVar;

fn proton() -> WineInstallation {
    WineInstallation {
        bin: "/t/GE-Proton9-20/proton".into(),
        name: "GE-Proton9-20".into(),
        kind: WineKind::Proton,
        ..Default::default()
    }
}

fn wine(dir: &Path) -> WineInstallation {
    WineInstallation {
        bin: dir.join("bin/wine").to_string_lossy().into_owned(),
        name: "wine-ge-8-26".into(),
        kind: WineKind::Wine,
        lib: Some(dir.join("lib64").to_string_lossy().into_owned()),
        lib32: Some(dir.join("lib").to_string_lossy().into_owned()),
        wineserver: Some(dir.join("bin/wineserver").to_string_lossy().into_owned()),
    }
}

fn input<'a>(gs: &'a GameSettings, w: &'a WineInstallation, host: &'a HostEnv) -> WineEnvInput<'a> {
    WineEnvInput {
        settings: gs,
        wine: w,
        prefix: Path::new("/pfx"),
        game_id: "Game",
        steam_client_path: Path::new("/home/u/.steam/steam"),
        proton_log_dir: Path::new("/home/u"),
        eac_runtime: Path::new("/rt/eac_runtime"),
        battleye_runtime: Path::new("/rt/battleye_runtime"),
        host,
    }
}

fn user(key: &str, value: &str) -> EnvVar {
    EnvVar {
        key: key.into(),
        value: value.into(),
    }
}

#[test]
fn macos_and_windows_do_not_inherit_linux_runtime_features() {
    use irori_core::HostPlatform::{Mac, Windows};
    let settings = GameSettings {
        nvidia_prime: true,
        enable_fsync: true,
        auto_install_dxvk: true,
        show_fps: true,
        enable_msync: true,
        wine_crossover_bottle: "My Games".into(),
        ..Default::default()
    };
    let host = HostEnv::default();
    let mut wine = wine(Path::new("/Applications/Wine.app"));
    for platform in [Mac, Windows] {
        let generic = generic_env_for(
            platform,
            &settings,
            Some(Path::new("/game")),
            Some("umu-sniper"),
            &host,
        );
        for key in [
            "DRI_PRIME",
            "LD_PRELOAD",
            "PROTONPATH",
            "STEAM_COMPAT_INSTALL_PATH",
        ] {
            assert!(!generic.contains_key(key));
        }
        let vars = wine_env_for(platform, &input(&settings, &wine, &host));
        for key in [
            "WINEFSYNC",
            "PROTONPATH",
            "STEAM_COMPAT_DATA_PATH",
            "PROTON_EAC_RUNTIME",
            "LD_LIBRARY_PATH",
        ] {
            assert!(!vars.contains_key(key));
        }
        if platform == Windows {
            assert!(vars.is_empty());
        } else {
            assert_eq!(vars["WINEPREFIX"], "/pfx");
            assert_eq!(vars["WINEMSYNC"], "1");
            // Metal HUD is now wired uniformly in `prepare_launch`.
            assert!(!vars.contains_key("MTL_HUD_ENABLED"));
        }
    }
    wine.kind = WineKind::Crossover;
    let mut moved = input(&settings, &wine, &host);
    moved.prefix = Path::new("/Volumes/Games/Bottles/My Games");
    let vars = wine_env_for(Mac, &moved);
    assert_eq!(vars["CX_BOTTLE"], "My Games");
    assert_eq!(vars["CX_BOTTLE_PATH"], "/Volumes/Games/Bottles");
    assert!(!vars.contains_key("WINEPREFIX"));
}

#[test]
fn quotes() {
    assert_eq!(remove_quote_if_necessary("\"a b\""), "a b");
    assert_eq!(remove_quote_if_necessary("\"\"x\"\""), "x");
    assert_eq!(remove_quote_if_necessary("\"a"), "\"a");
    assert_eq!(remove_quote_if_necessary("\""), "\"");
}

#[test]
fn identity_vars() {
    let env = wrapper_env(&GameId::new(Runner::Legendary, "Fortnite"));
    assert_eq!(env["HEROIC_APP_NAME"], "Fortnite");
    assert_eq!(env["HEROIC_APP_RUNNER"], "legendary");
    assert_eq!(env["IRORI_GAME_ID"], "legendary/Fortnite");
    assert_eq!(env["HEROIC_APP_SOURCE"], "epic");
    assert_eq!(env["STORE"], "egs");
    assert_eq!(env["GAMEID"], "umu-0");
    let side = wrapper_env(&GameId::new(Runner::Sideload, "x"));
    assert!(!side.contains_key("STORE"));
}

#[test]
fn generic_vars() {
    let mut gs = GameSettings {
        nvidia_prime: true,
        ..Default::default()
    };
    gs.environment_options = vec![user("FOO", "\"bar baz\""), user(" ", "x")];
    let host = HostEnv::default();
    let env = generic_env_for(
        irori_core::HostPlatform::Linux,
        &gs,
        Some(Path::new("/games/x")),
        Some("umu-sniper"),
        &host,
    );
    assert_eq!(env["DRI_PRIME"], "1");
    assert_eq!(env["__NV_PRIME_RENDER_OFFLOAD"], "1");
    assert_eq!(env["__GLX_VENDOR_LIBRARY_NAME"], "nvidia");
    assert_eq!(env["STEAM_COMPAT_INSTALL_PATH"], "/games/x");
    assert_eq!(env["PROTONPATH"], "umu-sniper");
    assert_eq!(env["FOO"], "bar baz");
    assert_eq!(env["LD_PRELOAD"], "");
    assert_eq!(env["__GL_SHADER_DISK_CACHE_SIZE"], "10737418240");
    assert_eq!(env["MESA_SHADER_CACHE_MAX_SIZE"], "10G");
    assert_eq!(env.len(), 9);

    let host = HostEnv::from_pairs([("LD_PRELOAD", "/lib/x.so")]);
    assert!(
        !generic_env_for(irori_core::HostPlatform::Linux, &gs, None, None, &host)
            .contains_key("LD_PRELOAD")
    );
    gs.environment_options.push(user("LD_PRELOAD", "/my.so"));
    let env = generic_env_for(
        irori_core::HostPlatform::Linux,
        &gs,
        None,
        None,
        &HostEnv::default(),
    );
    assert_eq!(env["LD_PRELOAD"], "/my.so");
}

#[test]
fn shader_caches_get_room_unless_set_elsewhere() {
    use irori_core::HostPlatform::{Linux, Mac};
    let mut gs = GameSettings {
        shader_cache_size: 4,
        ..Default::default()
    };
    let none = HostEnv::default();
    let env = generic_env_for(Linux, &gs, None, None, &none);
    assert_eq!(env["__GL_SHADER_DISK_CACHE_SIZE"], "4294967296");
    assert_eq!(env["MESA_SHADER_CACHE_MAX_SIZE"], "4G");
    assert!(
        !generic_env_for(Mac, &gs, None, None, &none).contains_key("__GL_SHADER_DISK_CACHE_SIZE")
    );

    let host = HostEnv::from_pairs([("MESA_SHADER_CACHE_MAX_SIZE", "50G")]);
    let env = generic_env_for(Linux, &gs, None, None, &host);
    assert!(!env.contains_key("MESA_SHADER_CACHE_MAX_SIZE"));
    assert!(env.contains_key("__GL_SHADER_DISK_CACHE_SIZE"));

    gs.environment_options = vec![user("__GL_SHADER_DISK_CACHE_SIZE", "1")];
    let env = generic_env_for(Linux, &gs, None, None, &none);
    assert_eq!(env["__GL_SHADER_DISK_CACHE_SIZE"], "1");

    gs.shader_cache_size = 0;
    gs.environment_options.clear();
    let env = generic_env_for(Linux, &gs, None, None, &none);
    assert!(!env.contains_key("__GL_SHADER_DISK_CACHE_SIZE"));
    assert!(!env.contains_key("MESA_SHADER_CACHE_MAX_SIZE"));
}

#[test]
fn proton_reads_controllers_through_sdl_when_asked() {
    let host = HostEnv::default();
    let mut gs = GameSettings::default();
    let w = proton();
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
    assert!(!env.contains_key("PROTON_PREFER_SDL"));
    gs.proton_prefer_sdl = true;
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
    assert_eq!(env["PROTON_PREFER_SDL"], "1");
    // Plain Wine and macOS don't read it.
    let wine = WineInstallation {
        kind: WineKind::Wine,
        ..proton()
    };
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &wine, &host));
    assert!(!env.contains_key("PROTON_PREFER_SDL"));
    let env = wine_env_for(irori_core::HostPlatform::Mac, &input(&gs, &w, &host));
    assert!(!env.contains_key("PROTON_PREFER_SDL"));
}

#[test]
fn gamescope_keeps_the_game_off_wayland() {
    let gs = GameSettings {
        enable_wine_wayland: true,
        enable_hdr: true,
        gamescope: irori_settings_schema::GamescopeSettings {
            enabled: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    let w = proton();
    let host = HostEnv::from_pairs::<_, &str, &str>([]);
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
    assert!(!env.contains_key("PROTON_ENABLE_WAYLAND"));
    assert!(!env.contains_key("PROTON_ENABLE_HDR"));
}

#[test]
fn proton_feature_toggles() {
    let gs = GameSettings {
        descriptor_heap: true,
        dlss_upgrade: true,
        dlss_indicator: true,
        fsr4_upgrade: true,
        fsr4_rdna3_upgrade: true,
        xess_upgrade: true,
        environment_options: vec![user("VKD3D_CONFIG", "\"dxr, force_host_cached\"")],
        ..Default::default()
    };
    let w = proton();
    let host = HostEnv::from_pairs::<_, &str, &str>([]);
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
    assert_eq!(env["VKD3D_CONFIG"], "dxr,force_host_cached,descriptor_heap");
    for key in [
        "PROTON_VKD3D_HEAP",
        "PROTON_DLSS_UPGRADE",
        "PROTON_DLSS_INDICATOR",
        "PROTON_FSR4_UPGRADE",
        "PROTON_FSR4_RDNA3_UPGRADE",
        "PROTON_XESS_UPGRADE",
    ] {
        assert_eq!(env[key], "1", "{key}");
    }

    let off = GameSettings::default();
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&off, &w, &host));
    assert!(!env.contains_key("VKD3D_CONFIG"));
    assert!(!env.contains_key("PROTON_DLSS_UPGRADE"));
}

#[test]
fn mesa_anti_lag_and_glthread_toggles_and_user_override() {
    let host = HostEnv::from_pairs::<_, &str, &str>([]);
    let gs = GameSettings {
        amd_anti_lag: true,
        mesa_glthread: true,
        ..Default::default()
    };
    let env = generic_env_for(irori_core::HostPlatform::Linux, &gs, None, None, &host);
    assert_eq!(env["ENABLE_LAYER_MESA_ANTI_LAG"], "1");
    assert_eq!(env["mesa_glthread"], "true");

    let overridden = GameSettings {
        amd_anti_lag: true,
        mesa_glthread: true,
        environment_options: vec![
            user("ENABLE_LAYER_MESA_ANTI_LAG", "0"),
            user("mesa_glthread", "false"),
        ],
        ..Default::default()
    };
    let env = generic_env_for(
        irori_core::HostPlatform::Linux,
        &overridden,
        None,
        None,
        &host,
    );
    assert_eq!(env["ENABLE_LAYER_MESA_ANTI_LAG"], "0");
    assert_eq!(env["mesa_glthread"], "false");

    let non_linux = generic_env_for(irori_core::HostPlatform::Windows, &gs, None, None, &host);
    assert!(!non_linux.contains_key("ENABLE_LAYER_MESA_ANTI_LAG"));
    assert!(!non_linux.contains_key("mesa_glthread"));
}

#[test]
fn a_chosen_card_replaces_the_offload_switch() {
    use crate::graphics::{GpuAdapter, HostGraphics, graphics_env};
    use irori_core::HostPlatform::Linux;
    let mut gs = GameSettings {
        nvidia_prime: true,
        gpu: "0000:00:02.0".into(),
        ..Default::default()
    };
    let host = HostEnv::from_pairs([("DRI_PRIME", "1")]);
    let mut env = generic_env_for(Linux, &gs, None, None, &host);
    assert!(!env.contains_key("DRI_PRIME"));
    assert!(!env.contains_key("__NV_PRIME_RENDER_OFFLOAD"));
    let graphics = HostGraphics {
        adapters: vec![
            GpuAdapter {
                slot: "0000:00:02.0".into(),
                vendor: 0x8086,
                device: 0xa780,
                driver: "i915".into(),
                boot_vga: true,
                model: None,
            },
            GpuAdapter {
                slot: "0000:01:00.0".into(),
                vendor: 0x10de,
                device: 0x2786,
                driver: "nvidia".into(),
                boot_vga: false,
                model: None,
            },
        ],
        ..Default::default()
    };
    // The game's choice wins over the host's DRI_PRIME.
    layer(&mut env, graphics_env(&gs, &graphics));
    assert_eq!(env["DRI_PRIME"], "pci-0000_00_02_0");
    assert_eq!(env["__VK_LAYER_NV_optimus"], "non_NVIDIA_only");

    // The user's own variables win over the choice.
    gs.environment_options = vec![user("__VK_LAYER_NV_optimus", "NVIDIA_only")];
    let mut env = generic_env_for(Linux, &gs, None, None, &host);
    layer(&mut env, graphics_env(&gs, &graphics));
    assert_eq!(env["__VK_LAYER_NV_optimus"], "NVIDIA_only");

    gs.gpu.clear();
    let env = generic_env_for(Linux, &gs, None, None, &host);
    assert_eq!(env["DRI_PRIME"], "1");
    assert_eq!(env["__NV_PRIME_RENDER_OFFLOAD"], "1");
}

#[test]
fn reflex_turns_on_the_vulkan_layer_with_nvapi() {
    use irori_core::HostPlatform::Linux;
    let host = HostEnv::default();
    let mut gs = GameSettings {
        nvidia_reflex: true,
        ..Default::default()
    };
    let p = proton();
    let env = wine_env_for(Linux, &input(&gs, &p, &host));
    assert_eq!(env["DXVK_NVAPI_VKREFLEX"], "1");
    assert_eq!(env["PROTON_ENABLE_NVAPI"], "1");
    let dir = tempfile::tempdir().unwrap();
    let w = wine(dir.path());
    let env = wine_env_for(Linux, &input(&gs, &w, &host));
    assert_eq!(env["DXVK_NVAPI_VKREFLEX"], "1");
    assert!(
        !wine_env_for(irori_core::HostPlatform::Mac, &input(&gs, &w, &host))
            .contains_key("DXVK_NVAPI_VKREFLEX")
    );

    // Reflex goes through DXVK-NVAPI; without it there is nothing to turn on.
    gs.auto_install_dxvk_nvapi = false;
    let env = wine_env_for(Linux, &input(&gs, &p, &host));
    assert!(!env.contains_key("DXVK_NVAPI_VKREFLEX"));

    gs.auto_install_dxvk_nvapi = true;
    gs.environment_options = vec![user("DXVK_NVAPI_VKREFLEX", "0")];
    let env = wine_env_for(Linux, &input(&gs, &p, &host));
    assert!(
        !env.contains_key("DXVK_NVAPI_VKREFLEX"),
        "user value must win"
    );

    let off = GameSettings::default();
    assert!(!wine_env_for(Linux, &input(&off, &p, &host)).contains_key("DXVK_NVAPI_VKREFLEX"));
}

#[test]
fn descriptor_heap_is_added_once() {
    assert_eq!(with_vkd3d_flag("", "descriptor_heap"), "descriptor_heap");
    assert_eq!(
        with_vkd3d_flag("descriptor_heap", "descriptor_heap"),
        "descriptor_heap"
    );
}

#[test]
fn games_log_loader_errors_unless_told_otherwise() {
    let none = HostEnv::default();
    // Verbose logs are on by default, as in Heroic.
    let gs = GameSettings {
        verbose_logs: false,
        ..Default::default()
    };
    assert_eq!(
        game_debug_env(&gs, &none)["WINEDEBUG"],
        "-all,err+module,err+mscoree"
    );
    // The user's own value, verbose logs (`+fixme` for Proton) and a
    // WINEDEBUG Irori was started with all win.
    let mine = GameSettings {
        environment_options: vec![user("WINEDEBUG", "+relay")],
        ..gs.clone()
    };
    assert!(game_debug_env(&mine, &none).is_empty());
    assert!(game_debug_env(&GameSettings::default(), &none).is_empty());
    let host = HostEnv::from_pairs([("WINEDEBUG", "warn+all")]);
    assert!(game_debug_env(&gs, &host).is_empty());
    // Wine tools keep their own: wine_env alone never sets it.
    let env = wine_env_for(
        irori_core::HostPlatform::Linux,
        &input(&gs, &proton(), &none),
    );
    assert!(!env.contains_key("WINEDEBUG"));
}

#[test]
fn proton_vars() {
    let gs = GameSettings {
        show_fps: true,
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "60".into(),
        enable_esync: false,
        enable_fsync: false,
        enable_wine_wayland: true,
        enable_hdr: true,
        enable_wow64: true,
        verbose_logs: true,
        environment_options: vec![user("WINEDEBUG", "-all")],
        ..Default::default()
    };
    let w = proton();
    let host = HostEnv::from_pairs([("SteamAppId", "42")]);
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
    assert_eq!(
        env["STEAM_COMPAT_CLIENT_INSTALL_PATH"],
        "/home/u/.steam/steam"
    );
    assert_eq!(env["WINEPREFIX"], "/pfx");
    assert_eq!(env["STEAM_COMPAT_DATA_PATH"], "/pfx");
    assert_eq!(env["PROTONPATH"], "/t/GE-Proton9-20");
    assert_eq!(env["DXVK_HUD"], "fps");
    assert_eq!(env["DXVK_FRAME_RATE"], "60");
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.maxFrameRate=60;d3d9.maxFrameRate=60"
    );
    assert_eq!(env["VKD3D_FRAME_RATE"], "60");
    assert_eq!(env["WINE_FULLSCREEN_FSR"], "0");
    assert_eq!(env["PROTON_NO_ESYNC"], "1");
    assert_eq!(env["PROTON_NO_FSYNC"], "1");
    assert!(!env.contains_key("WINEESYNC") && !env.contains_key("WINEFSYNC"));
    assert!(
        !env.contains_key("PROTON_NO_NTSYNC") && !env.contains_key("WINENTSYNC"),
        "Proton turns NTSync on itself"
    );
    assert_eq!(env["PROTON_ENABLE_WAYLAND"], "1");
    assert_eq!(env["PROTON_ENABLE_HDR"], "1");
    assert!(!env.contains_key("DISPLAY"));
    assert_eq!(env["PROTON_USE_WOW64"], "1");
    assert_eq!(env["PROTON_ENABLE_NVAPI"], "1");
    assert_eq!(env["DXVK_NVAPI_ALLOW_OTHER_DRIVERS"], "1");
    assert!(!env.contains_key("DXVK_ENABLE_NVAPI"));
    assert_eq!(env["PROTON_EAC_RUNTIME"], "/rt/eac_runtime");
    assert_eq!(env["PROTON_BATTLEYE_RUNTIME"], "/rt/battleye_runtime");
    assert_eq!(env["STEAM_COMPAT_APP_ID"], "0");
    assert_eq!(env["SteamAppId"], "42");
    assert_eq!(env["SteamGameId"], "irori-Game");
    assert_eq!(env["PROTON_LOG_DIR"], "/home/u");
    assert!(!env.contains_key("WINEDEBUG"), "user value must win");
    assert_eq!(env["DXVK_LOG_LEVEL"], "info");
    assert_eq!(env["VKD3D_DEBUG"], "fixme");
    assert!(!env.contains_key("WINEDLLOVERRIDES"));
    assert!(!env.contains_key("LD_LIBRARY_PATH"));
}

#[test]
fn wine_vars() {
    let dir = tempfile::tempdir().unwrap();
    for d in ["lib/wine", "lib64/wine", "lib64/gstreamer-1.0"] {
        std::fs::create_dir_all(dir.path().join(d)).unwrap();
    }
    let gs = GameSettings {
        enable_fsr: true,
        max_sharpness: Some(4),
        enable_wine_wayland: true,
        enable_hdr: true,
        enable_wow64: true,
        environment_options: vec![user("WineDllOverrides", "\"d3d11=n;\"")],
        ..Default::default()
    };
    let w = wine(dir.path());
    let host = HostEnv::from_pairs([("LD_LIBRARY_PATH", "/host")]);
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
    assert_eq!(env["WINEPREFIX"], "/pfx");
    assert_eq!(env["WineDllOverrides"], "d3d11=n;winemenubuilder.exe=d");
    assert!(!env.contains_key("WINEDLLOVERRIDES"));
    assert_eq!(env["WINE_FULLSCREEN_FSR"], "1");
    assert_eq!(env["WINE_FULLSCREEN_FSR_STRENGTH"], "4");
    assert_eq!(env["WINEESYNC"], "1");
    assert_eq!(env["WINEFSYNC"], "1");
    assert_eq!(env["WINENTSYNC"], "1");
    assert!(!env.contains_key("PROTON_NO_NTSYNC"));
    assert_eq!(env["DISPLAY"], "");
    assert_eq!(env["DXVK_HDR"], "1");
    assert_eq!(env["WINEARCH"], "wow64");
    assert_eq!(env["DXVK_ENABLE_NVAPI"], "1");
    assert!(!env.contains_key("PROTON_ENABLE_NVAPI"));
    assert!(!env.contains_key("SteamGameId"));
    assert_eq!(env["ORIG_LD_LIBRARY_PATH"], "/host");
    let lib = dir.path().join("lib64");
    let lib32 = dir.path().join("lib");
    assert_eq!(
        env["LD_LIBRARY_PATH"],
        format!("{}:{}:/host", lib.display(), lib32.display())
    );
    assert_eq!(
        env["WINEDLLPATH"],
        format!(
            "{}:{}",
            lib.join("wine").display(),
            lib32.join("wine").display()
        )
    );
    assert!(
        !env.contains_key("GST_PLUGIN_SYSTEM_PATH_1_0"),
        "32-bit gst dir missing"
    );

    let plain = GameSettings::default();
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&plain, &w, &host));
    assert_eq!(env["WINEDLLOVERRIDES"], "winemenubuilder.exe=d");
    assert_eq!(env["WINE_FULLSCREEN_FSR"], "0");
    assert!(!env.contains_key("WINE_FULLSCREEN_FSR_STRENGTH"));

    let sys = GameSettings {
        prefer_system_libs: true,
        ..Default::default()
    };
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&sys, &w, &host));
    assert!(!env.contains_key("LD_LIBRARY_PATH"));
    assert!(!env.contains_key("ORIG_LD_LIBRARY_PATH"));
}

#[test]
fn ntsync_off_reaches_proton_and_wine() {
    let dir = tempfile::tempdir().unwrap();
    let gs = GameSettings {
        ntsync: false,
        ..Default::default()
    };
    let none = HostEnv::default();
    for w in [proton(), wine(dir.path())] {
        let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &none));
        assert_eq!(env["PROTON_NO_NTSYNC"], "1", "{}", w.name);
        assert!(!env.contains_key("WINENTSYNC"), "{}", w.name);
    }
}

#[test]
fn fsr_default_strength_and_nvapi_off() {
    let gs = GameSettings {
        enable_fsr: true,
        auto_install_dxvk_nvapi: false,
        ..Default::default()
    };
    let w = proton();
    let host = HostEnv::default();
    let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
    assert_eq!(env["WINE_FULLSCREEN_FSR_STRENGTH"], "2");
    assert_eq!(env["PROTON_DISABLE_NVAPI"], "1");
    assert!(!env.contains_key("DXVK_NVAPI_ALLOW_OTHER_DRIVERS"));
}

#[test]
fn old_ge_builds_hide_gamepad_info() {
    let gs = GameSettings::default();
    let host = HostEnv::default();
    for (name, hit) in [
        ("GE-Proton7-55", true),
        ("Wine-5.11-GE-1", true),
        ("Proton-6.21-GE-2", true),
        ("GE-Proton9-20", false),
    ] {
        let mut w = proton();
        w.name = name.into();
        let env = wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host));
        assert_eq!(env.contains_key("SteamVirtualGamepadInfo"), hit, "{name}");
    }
}

#[test]
fn layers_follow_precedence() {
    let gs = GameSettings {
        environment_options: vec![user("WINEPREFIX", "/user"), user("FIX", "user")],
        ..Default::default()
    };
    let w = proton();
    let host = HostEnv::default();
    let mut env = wrapper_env(&GameId::new(Runner::Gog, "1"));
    layer(
        &mut env,
        generic_env_for(irori_core::HostPlatform::Linux, &gs, None, None, &host),
    );
    let fixes: EnvMap = [("FIX".to_string(), "fix".to_string())].into();
    layer(&mut env, fixes);
    layer(
        &mut env,
        wine_env_for(irori_core::HostPlatform::Linux, &input(&gs, &w, &host)),
    );
    assert_eq!(env["WINEPREFIX"], "/pfx");
    assert_eq!(env["FIX"], "fix");
    assert_eq!(env["STORE"], "gog");
}

#[test]
fn dll_overrides_merge_with_the_users() {
    let add = [("dxgi", "n,b"), ("d3dcompiler_47", "n,b")];
    assert_eq!(add_dll_overrides(None, &add), "dxgi=n,b;d3dcompiler_47=n,b");
    assert_eq!(
        add_dll_overrides(Some("winemenubuilder.exe=d"), &add),
        "winemenubuilder.exe=d;dxgi=n,b;d3dcompiler_47=n,b"
    );
    // The user's own entry for the same DLL gives way; its neighbours stay.
    assert_eq!(
        add_dll_overrides(Some("\"dxgi,d3d11=b;xinput1_3=n;\""), &add),
        "d3d11=b;xinput1_3=n;dxgi=n,b;d3dcompiler_47=n,b"
    );
    assert_eq!(
        add_dll_overrides(Some("DXGI.dll=b;;D3DCompiler_47=d"), &[("dxgi.dll", "n,b")]),
        "D3DCompiler_47=d;dxgi=n,b"
    );
}

#[test]
fn game_dll_overrides_join_the_users_variable() {
    let overrides = [
        irori_core::DllOverride::new("nvapi", "disabled").unwrap(),
        irori_core::DllOverride::new("libglesv2", "builtin").unwrap(),
        irori_core::DllOverride {
            dll: "bad name".into(),
            mode: "n".into(),
        },
    ];
    // The user wrote the variable in their own case; it stays theirs.
    let mut env = EnvMap::from([(
        "WineDllOverrides".to_string(),
        "nvapi=n;d3d11=n;winemenubuilder.exe=d".to_string(),
    )]);
    apply_dll_overrides(&mut env, &overrides);
    assert_eq!(
        env,
        EnvMap::from([(
            "WineDllOverrides".to_string(),
            "d3d11=n;winemenubuilder.exe=d;nvapi=d;libglesv2=b".to_string()
        )])
    );

    let mut env = EnvMap::new();
    apply_dll_overrides(&mut env, &overrides);
    assert_eq!(env["WINEDLLOVERRIDES"], "nvapi=d;libglesv2=b");

    let mut env = EnvMap::new();
    apply_dll_overrides(&mut env, &[]);
    assert!(env.is_empty());
}

#[test]
fn fps_limit_merges_dxvk_config_and_respects_user_overrides() {
    use irori_core::HostPlatform::{Linux, Mac};

    let w = proton();
    let none = HostEnv::default();

    // Merges with quoted user DXVK_CONFIG.
    let gs = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "144".into(),
        environment_options: vec![user("DXVK_CONFIG", "\"dxgi.syncInterval=0;\"")],
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs, &w, &none));
    assert_eq!(env["DXVK_FRAME_RATE"], "144");
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.syncInterval=0;dxgi.maxFrameRate=144;d3d9.maxFrameRate=144"
    );
    assert_eq!(env["VKD3D_FRAME_RATE"], "144");

    // Merges with host DXVK_CONFIG when unset in environment_options.
    let gs_host = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "120".into(),
        ..Default::default()
    };
    let host = HostEnv::from_pairs([("DXVK_CONFIG", "d3d11.maxFrameLatency=1")]);
    let env = wine_env_for(Linux, &input(&gs_host, &w, &host));
    assert_eq!(
        env["DXVK_CONFIG"],
        "d3d11.maxFrameLatency=1;dxgi.maxFrameRate=120;d3d9.maxFrameRate=120"
    );
    assert_eq!(env["VKD3D_FRAME_RATE"], "120");

    // Respects user-set dxgi.maxFrameRate, appends only d3d9.maxFrameRate,
    // and skips DXVK_FRAME_RATE so legacy DXVK does not override it.
    let gs_dxgi = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "144".into(),
        environment_options: vec![user("DXVK_CONFIG", "dxgi.maxFrameRate=90")],
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_dxgi, &w, &none));
    assert!(!env.contains_key("DXVK_FRAME_RATE"));
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.maxFrameRate=90;d3d9.maxFrameRate=144"
    );

    // Respects user-set dxvk.maxFrameRate (leaves DXVK_CONFIG and DXVK_FRAME_RATE untouched).
    let gs_global = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "144".into(),
        environment_options: vec![user("DXVK_CONFIG", "dxvk.maxFrameRate=75")],
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_global, &w, &none));
    assert!(!env.contains_key("DXVK_FRAME_RATE"));
    assert!(!env.contains_key("DXVK_CONFIG"));

    // Duplicate DXVK_CONFIG entries follow last-entry-wins like generic_env_for.
    let gs_dup = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "144".into(),
        environment_options: vec![
            user("DXVK_CONFIG", "dxvk.maxFrameRate=75"),
            user("DXVK_CONFIG", "d3d11.maxFrameLatency=1"),
        ],
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_dup, &w, &none));
    assert_eq!(env["DXVK_FRAME_RATE"], "144");
    assert_eq!(
        env["DXVK_CONFIG"],
        "d3d11.maxFrameLatency=1;dxgi.maxFrameRate=144;d3d9.maxFrameRate=144"
    );

    // Respects user-set DXVK_FRAME_RATE and VKD3D_FRAME_RATE.
    let gs_user_vars = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "144".into(),
        environment_options: vec![
            user("DXVK_FRAME_RATE", "100"),
            user("VKD3D_FRAME_RATE", "110"),
        ],
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_user_vars, &w, &none));
    assert!(!env.contains_key("DXVK_FRAME_RATE"));
    assert!(!env.contains_key("VKD3D_FRAME_RATE"));
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.maxFrameRate=144;d3d9.maxFrameRate=144"
    );

    // macOS sets DXVK_FRAME_RATE and DXVK_CONFIG, never VKD3D_FRAME_RATE.
    let dir = tempfile::tempdir().unwrap();
    let mac_wine = wine(dir.path());
    let env = wine_env_for(Mac, &input(&gs_host, &mac_wine, &none));
    assert_eq!(env["DXVK_FRAME_RATE"], "120");
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.maxFrameRate=120;d3d9.maxFrameRate=120"
    );
    assert!(!env.contains_key("VKD3D_FRAME_RATE"));

    // Non-numeric cap is never injected into any frame rate limit variable.
    let gs_bad = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "60;dxgi.syncInterval=0".into(),
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_bad, &w, &none));
    assert!(!env.contains_key("DXVK_FRAME_RATE"));
    assert!(!env.contains_key("DXVK_CONFIG"));
    assert!(!env.contains_key("VKD3D_FRAME_RATE"));

    // Leading zeros are normalized to base-10 integers.
    let gs_padded = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "060".into(),
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_padded, &w, &none));
    assert_eq!(env["DXVK_FRAME_RATE"], "60");
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.maxFrameRate=60;d3d9.maxFrameRate=60"
    );
    assert_eq!(env["VKD3D_FRAME_RATE"], "60");

    // Negative DXVK cap applies to DXVK only (omitted from VKD3D_FRAME_RATE).
    let gs_neg = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "-60".into(),
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_neg, &w, &none));
    assert_eq!(env["DXVK_FRAME_RATE"], "-60");
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.maxFrameRate=-60;d3d9.maxFrameRate=-60"
    );
    assert!(!env.contains_key("VKD3D_FRAME_RATE"));

    // Whitespace around `=` in user DXVK_CONFIG is recognized.
    let gs_spaced = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "144".into(),
        environment_options: vec![user("DXVK_CONFIG", "dxgi.maxFrameRate = 90")],
        ..Default::default()
    };
    let env = wine_env_for(Linux, &input(&gs_spaced, &w, &none));
    assert!(!env.contains_key("DXVK_FRAME_RATE"));
    assert_eq!(
        env["DXVK_CONFIG"],
        "dxgi.maxFrameRate = 90;d3d9.maxFrameRate=144"
    );
}

#[test]
fn user_env_overrides_wayland_and_hdr_toggles() {
    use irori_core::HostPlatform::Linux;
    let host = HostEnv::default();
    let p = proton();

    // User sets PROTON_ENABLE_WAYLAND=0 while global Wayland + HDR are enabled.
    let gs_disable_wayland = GameSettings {
        enable_wine_wayland: true,
        enable_hdr: true,
        environment_options: vec![user("PROTON_ENABLE_WAYLAND", "0")],
        ..Default::default()
    };
    let wine_vars = wine_env_for(Linux, &input(&gs_disable_wayland, &p, &host));
    assert!(!wine_vars.contains_key("PROTON_ENABLE_WAYLAND"));
    assert!(!wine_vars.contains_key("PROTON_ENABLE_HDR"));

    // Full generic_env + wine_env layering preserves PROTON_ENABLE_WAYLAND=0.
    let mut layered = generic_env_for(Linux, &gs_disable_wayland, None, None, &host);
    layer(&mut layered, wine_vars);
    assert_eq!(
        layered.get("PROTON_ENABLE_WAYLAND").map(String::as_str),
        Some("0")
    );
    assert!(!layered.contains_key("PROTON_ENABLE_HDR"));

    // Quoted or false values also disable HDR auto-injection.
    for raw in ["\"0\"", "", "false", "FALSE"] {
        let gs = GameSettings {
            enable_wine_wayland: true,
            enable_hdr: true,
            environment_options: vec![user("PROTON_ENABLE_WAYLAND", raw)],
            ..Default::default()
        };
        let vars = wine_env_for(Linux, &input(&gs, &p, &host));
        assert!(!vars.contains_key("PROTON_ENABLE_WAYLAND"), "raw={raw}");
        assert!(!vars.contains_key("PROTON_ENABLE_HDR"), "raw={raw}");
    }

    // Explicit PROTON_ENABLE_HDR override is respected while Wayland stays on.
    let gs_hdr_override = GameSettings {
        enable_wine_wayland: true,
        enable_hdr: true,
        environment_options: vec![user("PROTON_ENABLE_HDR", "0")],
        ..Default::default()
    };
    let mut layered = generic_env_for(Linux, &gs_hdr_override, None, None, &host);
    layer(
        &mut layered,
        wine_env_for(Linux, &input(&gs_hdr_override, &p, &host)),
    );
    assert_eq!(
        layered.get("PROTON_ENABLE_WAYLAND").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        layered.get("PROTON_ENABLE_HDR").map(String::as_str),
        Some("0")
    );

    // Steam launch options helper shares the same override behavior.
    let steam_env = proton_display_and_upscaler_env(&gs_disable_wayland, false);
    assert!(!steam_env.contains_key("PROTON_ENABLE_WAYLAND"));
    assert!(!steam_env.contains_key("PROTON_ENABLE_HDR"));

    // Non-Proton Wine respects explicit DISPLAY and DXVK_HDR overrides.
    let dir = tempfile::tempdir().unwrap();
    let w = wine(dir.path());
    let gs_wine_x11 = GameSettings {
        enable_wine_wayland: true,
        enable_hdr: true,
        environment_options: vec![user("DISPLAY", ":0")],
        ..Default::default()
    };
    let mut layered = generic_env_for(Linux, &gs_wine_x11, None, None, &host);
    layer(
        &mut layered,
        wine_env_for(Linux, &input(&gs_wine_x11, &w, &host)),
    );
    assert_eq!(layered.get("DISPLAY").map(String::as_str), Some(":0"));
    assert!(!layered.contains_key("DXVK_HDR"));

    let gs_wine_hdr_override = GameSettings {
        enable_wine_wayland: true,
        enable_hdr: true,
        environment_options: vec![user("DXVK_HDR", "0")],
        ..Default::default()
    };
    let mut layered = generic_env_for(Linux, &gs_wine_hdr_override, None, None, &host);
    layer(
        &mut layered,
        wine_env_for(Linux, &input(&gs_wine_hdr_override, &w, &host)),
    );
    assert_eq!(layered.get("DISPLAY").map(String::as_str), Some(""));
    assert_eq!(layered.get("DXVK_HDR").map(String::as_str), Some("0"));
}

#[test]
fn cnc_ddraw_merges_winedlloverrides_without_clobbering_user_entries() {
    use irori_core::HostPlatform::{Linux, Mac, Windows};
    let host = HostEnv::default();
    let p = proton();
    let dir = tempfile::tempdir().unwrap();
    let w = wine(dir.path());

    // Off by default: Proton gets no WINEDLLOVERRIDES, Wine gets only winemenubuilder.
    let off = GameSettings::default();
    assert!(!wine_env_for(Linux, &input(&off, &p, &host)).contains_key("WINEDLLOVERRIDES"));
    assert_eq!(
        wine_env_for(Linux, &input(&off, &w, &host))["WINEDLLOVERRIDES"],
        "winemenubuilder.exe=d"
    );

    // Enabled on Proton with no user WINEDLLOVERRIDES.
    let on = GameSettings {
        enable_cnc_ddraw: true,
        ..Default::default()
    };
    assert_eq!(
        wine_env_for(Linux, &input(&on, &p, &host))["WINEDLLOVERRIDES"],
        "ddraw=n,b"
    );
    // Enabled on Wine merges after winemenubuilder.exe=d.
    assert_eq!(
        wine_env_for(Linux, &input(&on, &w, &host))["WINEDLLOVERRIDES"],
        "winemenubuilder.exe=d;ddraw=n,b"
    );

    // Enabled on Proton preserves existing user WINEDLLOVERRIDES and key casing.
    let proton_user = GameSettings {
        enable_cnc_ddraw: true,
        environment_options: vec![user("WineDllOverrides", "\"dinput8=n,b;\"")],
        ..Default::default()
    };
    let mut layered = generic_env_for(Linux, &proton_user, None, None, &host);
    layer(
        &mut layered,
        wine_env_for(Linux, &input(&proton_user, &p, &host)),
    );
    assert_eq!(layered["WineDllOverrides"], "dinput8=n,b;ddraw=n,b");
    assert!(!layered.contains_key("WINEDLLOVERRIDES"));

    // Explicit user ddraw override is never duplicated or overwritten.
    for expr in ["ddraw=b;dinput8=n", "DDRAW.DLL,d3d9=b", "\"ddraw=d\""] {
        let gs = GameSettings {
            enable_cnc_ddraw: true,
            environment_options: vec![user("WINEDLLOVERRIDES", expr)],
            ..Default::default()
        };
        let env_p = wine_env_for(Linux, &input(&gs, &p, &host));
        assert!(
            !env_p.contains_key("WINEDLLOVERRIDES"),
            "Proton should leave user ddraw override untouched for {expr}"
        );
        let env_w = wine_env_for(Linux, &input(&gs, &w, &host));
        assert!(
            !env_w["WINEDLLOVERRIDES"].contains("ddraw=n,b"),
            "Wine should not duplicate ddraw=n,b for {expr}: {}",
            env_w["WINEDLLOVERRIDES"]
        );
    }

    // macOS merges ddraw=n,b; Windows ignores Wine env completely.
    assert_eq!(
        wine_env_for(Mac, &input(&on, &w, &host))["WINEDLLOVERRIDES"],
        "ddraw=n,b"
    );
    assert!(wine_env_for(Windows, &input(&on, &w, &host)).is_empty());
}

#[test]
fn outer_gamescope_wrapper_suppresses_wine_wayland_display_override() {
    use irori_core::HostPlatform::Linux;
    let host = HostEnv::default();
    let w = wine(Path::new("/w"));
    let p = proton();
    let gs = GameSettings {
        enable_wine_wayland: true,
        wrapper_options: vec![irori_settings_schema::Wrapper {
            exe: "scopebuddy --".into(),
            args: String::new(),
        }],
        ..Default::default()
    };
    let wine_env = wine_env_for(Linux, &input(&gs, &w, &host));
    assert!(!wine_env.contains_key("DISPLAY"));
    let proton_env = wine_env_for(Linux, &input(&gs, &p, &host));
    assert!(!proton_env.contains_key("PROTON_ENABLE_WAYLAND"));
}
