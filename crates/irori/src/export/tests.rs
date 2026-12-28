use super::*;
use irori_core::InstalledInfo;
use irori_settings_schema::settings::EnvVar;

fn game(runner: Runner, exe: &str) -> GameInfo {
    GameInfo {
        app_name: "Quail".into(),
        runner: Some(runner),
        title: "Quail Quest".into(),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: "/games/Quail".into(),
            executable: exe.into(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn proton() -> WineInstallation {
    WineInstallation {
        bin: "/steam/compatibilitytools.d/GE-Proton10-1/proton".into(),
        name: "GE-Proton10-1".into(),
        kind: WineKind::Proton,
        ..Default::default()
    }
}

fn touch(path: &Path) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, b"img").unwrap();
}

#[test]
fn a_proton_game_names_its_prefix_build_and_variables() {
    let settings = GameSettings {
        launcher_args: "-dx11".into(),
        environment_options: vec![
            EnvVar {
                key: "DXVK_ASYNC".into(),
                value: "1".into(),
            },
            EnvVar {
                key: " ".into(),
                value: "ignored".into(),
            },
        ],
        ..Default::default()
    };
    let entry = entry(
        &game(Runner::Legendary, "Binaries/Quail.exe"),
        &settings,
        Some("/prefixes/Quail Quest".into()),
        Some(&proton()),
        true,
        &["/usr/bin/irori".to_owned()],
        LocalMedia::default(),
    )
    .expect("listed");
    assert_eq!(entry.id, "legendary/Quail");
    assert_eq!(entry.platform, "windows");
    assert_eq!(
        entry.executable.as_deref(),
        Some(Path::new("/games/Quail/Binaries/Quail.exe"))
    );
    assert_eq!(
        entry.launch_command,
        ["/usr/bin/irori", "--launch", "legendary/Quail"]
    );
    let wine = entry.wine.as_ref().expect("runs under Wine");
    assert_eq!(wine.kind, "proton");
    assert!(wine.umu);
    assert_eq!(
        wine.build_path.as_deref(),
        Some(Path::new("/steam/compatibilitytools.d/GE-Proton10-1"))
    );
    assert_eq!(wine.environment, [("DXVK_ASYNC".into(), "1".into())]);
    let json = serde_json::to_value(Export {
        version: VERSION,
        games: vec![entry],
    })
    .unwrap();
    assert_eq!(json["version"], 1);
    let first = json["games"][0].as_object().unwrap();
    assert!(!first.contains_key("icon"));
    assert!(!first.contains_key("cover"));
}

#[test]
fn a_wine_build_root_is_the_parent_of_bin() {
    let wine = WineInstallation {
        bin: "/wine/wine-ge-8/bin/wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert_eq!(build_path(&wine), Some(PathBuf::from("/wine/wine-ge-8")));
}

#[test]
fn native_games_have_no_wine_and_absolute_programs_stay() {
    let entry = entry(
        &game(Runner::Gog, "/opt/quail/start.sh"),
        &GameSettings::default(),
        None,
        None,
        false,
        &["irori".to_owned()],
        LocalMedia::default(),
    )
    .expect("listed");
    assert!(entry.wine.is_none());
    assert_eq!(
        entry.executable.as_deref(),
        Some(Path::new("/opt/quail/start.sh"))
    );
}

#[test]
fn uninstalled_and_browser_games_are_left_out() {
    let mut g = game(Runner::Sideload, "x.exe");
    g.is_installed = false;
    assert!(
        entry(
            &g,
            &GameSettings::default(),
            None,
            None,
            false,
            &[],
            LocalMedia::default()
        )
        .is_none()
    );
    let mut g = game(Runner::Sideload, "");
    g.browser_url = Some("https://example.com".into());
    assert!(
        entry(
            &g,
            &GameSettings::default(),
            None,
            None,
            false,
            &[],
            LocalMedia::default()
        )
        .is_none()
    );
}

#[test]
fn client_run_games_are_opt_in_and_emulation_stays_excluded() {
    for runner in [
        Runner::Legendary,
        Runner::Gog,
        Runner::Nile,
        Runner::Zoom,
        Runner::Itch,
        Runner::Xbox,
        Runner::BattleNet,
        Runner::Sideload,
        Runner::Recomp,
    ] {
        assert!(listed(runner.clone(), false), "{runner:?} default");
        assert!(listed(runner.clone(), true), "{runner:?} include_clients");
    }
    assert!(!listed(Runner::Steam, false));
    assert!(!listed(Runner::Launchers, false));
    assert!(listed(Runner::Steam, true));
    assert!(listed(Runner::Launchers, true));
    assert!(!listed(Runner::Emulation, false));
    assert!(!listed(Runner::Emulation, true));
}

#[test]
fn include_game_filters_clients_dlc_and_concealed_games() {
    let epic = game(Runner::Legendary, "Quail.exe");
    let steam = game(Runner::Steam, "");
    let launcher = game(Runner::Launchers, "Game.exe");
    let emu = game(Runner::Emulation, "game.rom");
    let mut dlc = game(Runner::Steam, "");
    dlc.is_dlc = true;
    let mut hidden_steam = game(Runner::Steam, "");
    hidden_steam.app_name = "secret".into();

    let default = CollectOptions::default();
    let with_clients = CollectOptions {
        include_clients: true,
    };
    let concealed = |id: &GameId| id.app_name.as_ref() == "secret";

    assert!(include_game(&epic, default, concealed));
    assert!(!include_game(&steam, default, concealed));
    assert!(!include_game(&launcher, default, concealed));
    assert!(!include_game(&emu, default, concealed));

    assert!(include_game(&epic, with_clients, concealed));
    assert!(include_game(&steam, with_clients, concealed));
    assert!(include_game(&launcher, with_clients, concealed));
    assert!(!include_game(&emu, with_clients, concealed));
    assert!(!include_game(&dlc, with_clients, concealed));
    assert!(!include_game(&hidden_steam, with_clients, concealed));
}

#[test]
fn client_run_games_never_resolve_or_export_wine() {
    assert!(needs_wine_export(
        Runner::Legendary,
        HostPlatform::Linux,
        InstallPlatform::Windows
    ));
    assert!(!needs_wine_export(
        Runner::Steam,
        HostPlatform::Linux,
        InstallPlatform::Windows
    ));
    assert!(!needs_wine_export(
        Runner::Launchers,
        HostPlatform::Linux,
        InstallPlatform::Windows
    ));

    for runner in [Runner::Steam, Runner::Launchers] {
        let g = game(runner.clone(), "Game.exe");
        let exported = entry(
            &g,
            &GameSettings::default(),
            Some("/prefixes/unused".into()),
            Some(&proton()),
            true,
            &["/usr/bin/irori".to_owned()],
            LocalMedia::default(),
        )
        .expect("client game exported");
        assert!(
            exported.wine.is_none(),
            "{runner:?} must always export wine: None"
        );
        assert_eq!(exported.runner, runner.id());
        assert_eq!(exported.id, format!("{}/Quail", runner.id()));
        assert_eq!(
            exported.launch_command,
            ["/usr/bin/irori", "--launch", &exported.id]
        );
    }
}

#[test]
fn local_media_follows_icon_priority_and_cover_fallback_without_network() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    let art_dir = tmp.path().join("art");

    let cover_file = art_dir.join("cover.jpg");
    let square_file = art_dir.join("square.jpg");
    let wide_file = art_dir.join("wide.jpg");
    let program_icon_file = art_dir.join("program.png");
    let art_icon_url = "https://example.com/icon.png";
    let cached_art_icon = paths.art_original(art_icon_url);
    let uncached_url = "https://example.com/not-downloaded.jpg";

    let mut g = game(Runner::Steam, "");
    g.app_name = "1970580".into();
    let shortcut_icon = irori_extras::shortcuts::icon::icon_path_in(&paths, &g);
    let shortcut_exe_icon = irori_extras::shortcuts::icon::exe_icon_path_in(&paths, &g);

    // Uncached remote URLs resolve to None (zero network).
    g.art_icon = Some(uncached_url.into());
    g.art_cover = Some(uncached_url.into());
    assert_eq!(resolve_local_media(&g, &paths), LocalMedia::default());

    // Fallback 6: wide art resolves for both cover and icon when earlier art is missing.
    touch(&wide_file);
    g.art_wide = Some(format!("file://{}", wide_file.display()));
    assert_eq!(
        resolve_local_media(&g, &paths),
        LocalMedia {
            icon: Some(wide_file.clone()),
            cover: Some(wide_file.clone()),
        }
    );

    // Cover prefers art_cover over art_square/art_wide; icon falls back to cover when no higher icon exists.
    touch(&cover_file);
    g.art_cover = Some(format!("file://{}", cover_file.display()));
    assert_eq!(
        resolve_local_media(&g, &paths),
        LocalMedia {
            icon: Some(cover_file.clone()),
            cover: Some(cover_file.clone()),
        }
    );

    // Fallback 5: art_square beats portrait art_cover for icon while cover keeps art_cover.
    touch(&square_file);
    g.art_square = Some(format!("file://{}", square_file.display()));
    assert_eq!(
        resolve_local_media(&g, &paths),
        LocalMedia {
            icon: Some(square_file.clone()),
            cover: Some(cover_file.clone()),
        }
    );

    // Priority 4: program_icon beats art_square.
    touch(&program_icon_file);
    g.program_icon = Some(format!("file://{}", program_icon_file.display()));
    assert_eq!(
        resolve_local_media(&g, &paths),
        LocalMedia {
            icon: Some(program_icon_file.clone()),
            cover: Some(cover_file.clone()),
        }
    );

    // Priority 3: cached art_icon in Paths::art_original beats program_icon.
    touch(&cached_art_icon);
    g.art_icon = Some(art_icon_url.into());
    assert_eq!(
        resolve_local_media(&g, &paths),
        LocalMedia {
            icon: Some(cached_art_icon.clone()),
            cover: Some(cover_file.clone()),
        }
    );

    // Priority 2: <data>/icons/<runner>-<app>-exe.png beats art_icon.
    touch(&shortcut_exe_icon);
    assert_eq!(
        resolve_local_media(&g, &paths),
        LocalMedia {
            icon: Some(shortcut_exe_icon.clone()),
            cover: Some(cover_file.clone()),
        }
    );

    // Priority 1: <data>/icons/<runner>-<app>.png beats *-exe.png.
    touch(&shortcut_icon);
    assert_eq!(
        resolve_local_media(&g, &paths),
        LocalMedia {
            icon: Some(shortcut_icon.clone()),
            cover: Some(cover_file.clone()),
        }
    );

    // Serialized JSON carries icon and cover when present.
    let exported = entry(
        &g,
        &GameSettings::default(),
        None,
        None,
        false,
        &["/usr/bin/irori".to_owned()],
        resolve_local_media(&g, &paths),
    )
    .expect("exported");
    let json = serde_json::to_value(&exported).unwrap();
    assert_eq!(json["icon"], shortcut_icon.to_string_lossy().as_ref());
    assert_eq!(json["cover"], cover_file.to_string_lossy().as_ref());
}

#[test]
fn local_media_resolves_custom_hicolor_gog_and_exe_icons_without_shortcuts() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    let hicolor = tmp.path().join("xdg-data");
    let steam_icon = hicolor.join("icons/hicolor/256x256/apps/steam_icon_620.png");
    let header_file = tmp.path().join("header.jpg");
    let custom_file = tmp.path().join("custom.png");
    touch(&steam_icon);
    touch(&header_file);
    touch(&custom_file);

    // Steam game without shortcut picks hicolor steam_icon over horizontal art_square.
    let mut steam = game(Runner::Steam, "");
    steam.app_name = "620".into();
    steam.art_square = Some(format!("file://{}", header_file.display()));
    assert_eq!(
        resolve_local_media_in(&steam, &paths, Some(&hicolor), true).icon,
        Some(steam_icon.clone())
    );

    // Explicit custom icon beats existing shortcut PNGs and hicolor icons.
    let stale_shortcut = irori_extras::shortcuts::icon::icon_path_in(&paths, &steam);
    touch(&stale_shortcut);
    steam.art_icon = Some(custom_file.display().to_string());
    steam.custom_art_icon = true;
    assert_eq!(
        resolve_local_media_in(&steam, &paths, Some(&hicolor), true).icon,
        Some(custom_file)
    );

    // GOG game without shortcut picks bundled support/icon.png over cover/square art.
    let gog_dir = tmp.path().join("gog-game");
    let gog_icon = gog_dir.join("support/icon.png");
    touch(&gog_icon);
    let mut gog = game(Runner::Gog, "Game.exe");
    gog.app_name = "999".into();
    gog.install.as_mut().unwrap().install_path = gog_dir.display().to_string();
    gog.art_square = Some(format!("file://{}", header_file.display()));
    assert_eq!(
        resolve_local_media_in(&gog, &paths, Some(&hicolor), true).icon,
        Some(gog_icon)
    );

    // With from_exe=true and both shortcut PNGs present, *-exe.png wins when not custom.
    let gog_exe_png = irori_extras::shortcuts::icon::exe_icon_path_in(&paths, &gog);
    let gog_art_png = irori_extras::shortcuts::icon::icon_path_in(&paths, &gog);
    touch(&gog_exe_png);
    touch(&gog_art_png);
    assert_eq!(
        resolve_local_media_in(&gog, &paths, Some(&hicolor), true).icon,
        Some(gog_exe_png)
    );
    assert_eq!(
        resolve_local_media_in(&gog, &paths, Some(&hicolor), false).icon,
        Some(gog_art_png)
    );
}

#[test]
fn local_art_path_handles_file_urls_and_rejects_invalid_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    let spaced = tmp.path().join("my games/icon 100%.png");
    touch(&spaced);

    // Raw file:// URL produced by `format!("file://{}", path.display())`.
    assert_eq!(
        local_art_path(&format!("file://{}", spaced.display()), &paths),
        Some(spaced.clone())
    );
    // Properly percent-encoded file:// URL.
    if let Ok(encoded) = url::Url::from_file_path(&spaced) {
        assert_eq!(
            local_art_path(encoded.as_str(), &paths),
            Some(spaced.clone())
        );
    }
    // Plain absolute path.
    assert_eq!(
        local_art_path(&spaced.to_string_lossy(), &paths),
        Some(spaced)
    );
    // Rejects data URIs, directories, relative paths, missing files, remote hosts, and UNC shares.
    assert_eq!(local_art_path("data:image/png;base64,AAAA", &paths), None);
    assert_eq!(local_art_path(&tmp.path().to_string_lossy(), &paths), None);
    assert_eq!(local_art_path("relative/icon.png", &paths), None);
    assert_eq!(
        local_art_path("file:///definitely/missing/icon.png", &paths),
        None
    );
    assert_eq!(local_art_path("file://server/share/icon.png", &paths), None);
    assert_eq!(
        local_art_path("file:////server/share/icon.png", &paths),
        None
    );
    assert_eq!(local_art_path("//server/share/icon.png", &paths), None);
    assert_eq!(local_art_path("\\\\server\\share\\icon.png", &paths), None);
    assert_eq!(local_art_path("   ", &paths), None);
}
