use super::*;

fn ctx_for(kind: WineKind, umu: bool) -> WineContext {
    WineContext::new(
        WineInstallation {
            bin: "'/p/GE/proton'".into(),
            name: "GE".into(),
            kind,
            ..Default::default()
        },
        "/pfx".into(),
        umu,
        "/usr/bin/umu-run".into(),
    )
}

/// A `wineserver` stand-in in the test's own folder, so the test doesn't
/// depend on the host having `/usr/bin/true` (NixOS and the Nix build
/// sandbox don't).
#[cfg(unix)]
fn fake_wineserver(dir: &Path) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join("wineserver");
    std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn bootstrap_addon_override_is_temporary_and_preserves_game_dlls() {
    assert_eq!(
        bootstrap_overrides("d3d11,dxgi=n;MSCOREE.dll=n;mshtml,other=b"),
        "d3d11,dxgi=n;other=b;mscoree,mshtml=d"
    );
    let app = AppSettings::default();
    let settings = GameSettings::default();
    let wc = ctx_for(WineKind::Wine, false);
    let mut cmd = WineCommand::new(["wineboot", "--init"]);
    cmd.initialize_prefix = true;
    let boot = wine_spec(&app, &settings, &wc, &cmd, &HostEnv::default());
    if cfg!(target_os = "macos") {
        assert!(boot.env["WINEDLLOVERRIDES"].contains("mscoree,mshtml=d"));
    }
    let game = wine_spec(
        &app,
        &settings,
        &wc,
        &WineCommand::new(["game.exe"]),
        &HostEnv::default(),
    );
    assert!(
        !game
            .env
            .get("WINEDLLOVERRIDES")
            .is_some_and(|v| v.contains("mscoree"))
    );
}

#[cfg(unix)]
#[tokio::test]
async fn failed_wineboot_is_not_accepted_as_a_complete_prefix() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("wine");
    std::fs::write(&bin, b"#!/bin/sh\nmkdir -p \"$WINEPREFIX/drive_c\" \"$WINEPREFIX/dosdevices\"\ntouch \"$WINEPREFIX/system.reg\" \"$WINEPREFIX/user.reg\" \"$WINEPREFIX/userdef.reg\"\nexit 17\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let wc = WineContext::new(
        WineInstallation {
            bin: bin.to_string_lossy().into_owned(),
            wineserver: Some(fake_wineserver(dir.path())),
            kind: WineKind::Wine,
            ..Default::default()
        },
        dir.path().join("prefix"),
        false,
        PathBuf::new(),
    );
    assert!(
        verify_prefix(
            &AppSettings::default(),
            &GameSettings::default(),
            &wc,
            &OpContext::detached()
        )
        .await
        .is_err()
    );
    assert!(wc.prefix.join("system.reg").exists());
    assert!(!prefix_complete(&wc), "failed setup must remain retryable");
    std::fs::write(&bin, b"#!/bin/sh\nexit 0\n").unwrap();
    assert!(
        verify_prefix(
            &AppSettings::default(),
            &GameSettings::default(),
            &wc,
            &OpContext::detached()
        )
        .await
        .unwrap()
    );
    assert!(prefix_complete(&wc));
}

#[cfg(unix)]
#[tokio::test]
async fn prefix_failures_say_what_went_wrong_past_wine_fixme_lines() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("wine");
    let wc = WineContext::new(
        WineInstallation {
            bin: bin.to_string_lossy().into_owned(),
            wineserver: Some(fake_wineserver(dir.path())),
            kind: WineKind::Wine,
            ..Default::default()
        },
        dir.path().join("prefix"),
        false,
        PathBuf::new(),
    );
    let fixme = "00f0:fixme:winediag:loader_init Please mention your exact version when filing bug reports on winehq.org.";
    async fn attempt(bin: &Path, wc: &WineContext, script: String) -> String {
        std::fs::write(bin, script).unwrap();
        std::fs::set_permissions(bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = verify_prefix(
            &AppSettings::default(),
            &GameSettings::default(),
            wc,
            &OpContext::detached(),
        )
        .await
        .unwrap_err();
        format!("{e:#}")
    }

    let msg = Box::pin(attempt(
        &bin,
        &wc,
        format!("#!/bin/sh\necho '{fixme}' >&2\nexit 0\n"),
    ))
    .await;
    assert!(msg.contains("finished, but the prefix is missing"), "{msg}");
    assert!(msg.contains("system.reg"), "{msg}");
    assert!(!msg.contains("fixme"), "{msg}");

    let msg = Box::pin(attempt(
        &bin,
        &wc,
        format!(
        "#!/bin/sh\necho 'wine: could not load kernel32.dll, status c0000135' >&2\necho '{fixme}' >&2\nexit 3\n"
        ),
    ))
    .await;
    assert!(msg.contains("exited with code 3"), "{msg}");
    assert!(msg.contains("could not load kernel32.dll"), "{msg}");
    assert!(!msg.contains("fixme"), "{msg}");
}

#[cfg(unix)]
#[tokio::test]
async fn umu_createprefix_is_judged_by_the_files_it_leaves() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let proton = dir.path().join("proton");
    std::fs::write(&proton, b"").unwrap();
    let umu = dir.path().join("umu-run");
    let mut wc = WineContext::new(
        discovery::proton_build(dir.path(), "GE-Proton"),
        dir.path().join("prefix"),
        true,
        umu.clone(),
    );
    std::fs::write(&umu, b"#!/bin/sh\nmkdir -p \"$WINEPREFIX/drive_c\" \"$WINEPREFIX/dosdevices\"\ntouch \"$WINEPREFIX/system.reg\" \"$WINEPREFIX/user.reg\" \"$WINEPREFIX/userdef.reg\"\necho 'Command exited with status: 1' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&umu, std::fs::Permissions::from_mode(0o755)).unwrap();
    let verify = |wc: WineContext| async move {
        verify_prefix(
            &AppSettings::default(),
            &GameSettings::default(),
            &wc,
            &OpContext::detached(),
        )
        .await
    };

    assert!(Box::pin(verify(wc.clone())).await.unwrap());
    assert!(prefix_complete(&wc));

    wc.prefix = dir.path().join("empty");
    std::fs::write(&umu, b"#!/bin/sh\nexit 1\n").unwrap();
    let e = Box::pin(verify(wc.clone())).await.unwrap_err();
    assert!(format!("{e:#}").contains("exited with code 1"), "{e:#}");
    assert!(!prefix_complete(&wc), "failed setup must remain retryable");
}

fn flat_prefix(dir: &Path) {
    std::fs::create_dir_all(dir.join("drive_c")).unwrap();
    std::fs::create_dir_all(dir.join("dosdevices")).unwrap();
    std::fs::write(dir.join("system.reg"), "").unwrap();
}

#[tokio::test]
async fn direct_proton_never_nests_a_prefix_in_a_flat_one() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("proton");
    std::fs::write(&bin, "").unwrap();
    let prefix = dir.path().join("prefix");
    flat_prefix(&prefix);
    let wc = WineContext::new(
        WineInstallation {
            bin: bin.to_string_lossy().into_owned(),
            name: "GE-Proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        prefix.clone(),
        false,
        PathBuf::new(),
    );
    assert_eq!(
        prefix_layout(&prefix),
        PrefixLayout::Flat { pfx_link: false }
    );
    let e = verify_prefix(
        &AppSettings::default(),
        &GameSettings::default(),
        &wc,
        &OpContext::detached(),
    )
    .await
    .unwrap_err();
    assert!(format!("{e:#}").contains("umu"), "{e:#}");
    assert!(!prefix.join("pfx").exists());
    assert!(!prefix.join(BOOTSTRAP_MARKER).exists());
    // With umu the same prefix is the right one.
    assert!(
        check_layout(&WineContext {
            uses_umu: true,
            ..wc
        })
        .is_ok()
    );
}

#[test]
fn layouts_match_their_runners() {
    let dir = tempfile::tempdir().unwrap();
    let mut wine = ctx_for(WineKind::Wine, false);
    wine.prefix = dir.path().join("p");
    let direct = WineContext {
        wine: WineInstallation {
            kind: WineKind::Proton,
            ..wine.wine.clone()
        },
        ..wine.clone()
    };
    assert_eq!(prefix_layout(&wine.prefix), PrefixLayout::Empty);
    assert!(check_layout(&wine).is_ok() && check_layout(&direct).is_ok());

    flat_prefix(&wine.prefix.join("pfx"));
    assert_eq!(prefix_layout(&wine.prefix), PrefixLayout::Proton);
    assert!(check_layout(&direct).is_ok());
    assert!(check_layout(&wine).is_err());
    let umu = WineContext {
        uses_umu: true,
        ..direct.clone()
    };
    assert!(check_layout(&umu).is_err());
    let crossover = WineContext {
        wine: WineInstallation {
            kind: WineKind::Crossover,
            ..wine.wine.clone()
        },
        ..wine.clone()
    };
    assert!(check_layout(&crossover).is_ok());
}

#[cfg(unix)]
#[test]
fn an_umu_prefix_serves_proton_run_directly() {
    let dir = tempfile::tempdir().unwrap();
    let mut direct = ctx_for(WineKind::Proton, false);
    direct.prefix = dir.path().to_path_buf();
    flat_prefix(dir.path());
    std::os::unix::fs::symlink(dir.path(), dir.path().join("pfx")).unwrap();
    assert_eq!(
        prefix_layout(dir.path()),
        PrefixLayout::Flat { pfx_link: true }
    );
    assert!(check_layout(&direct).is_ok());
}

#[test]
fn umu_and_direct_proton_prefix_layouts_remain_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let mut umu = ctx_for(WineKind::Proton, true);
    umu.prefix = dir.path().into();
    for name in ["drive_c", "dosdevices"] {
        std::fs::create_dir_all(dir.path().join(name)).unwrap();
    }
    for name in ["system.reg", "user.reg", "userdef.reg"] {
        std::fs::write(dir.path().join(name), "").unwrap();
    }
    assert!(prefix_complete(&umu));
    assert_eq!(umu.wine_prefix_dir(), dir.path());
    let direct = WineContext {
        uses_umu: false,
        ..umu
    };
    assert!(!prefix_complete(&direct));
}

#[test]
fn command_lines() {
    let app = AppSettings::default();
    let gs = GameSettings::default();
    let host = HostEnv::default();
    let mut cmd = WineCommand::new(["winecfg"]);
    cmd.verb = "run";
    cmd.cwd = Some("/g".into());
    cmd.env.insert("PROTON_VERB".into(), "x".into());

    let wc = ctx_for(WineKind::Proton, false);
    let spec = wine_spec(&app, &gs, &wc, &cmd, &host);
    assert_eq!(spec.program, PathBuf::from("/p/GE/proton"));
    assert_eq!(spec.args, vec!["run", "winecfg"]);
    assert_eq!(spec.env["PROTON_VERB"], "run");
    if cfg!(target_os = "linux") {
        assert_eq!(spec.env["STEAM_COMPAT_DATA_PATH"], "/pfx");
    } else {
        assert!(!spec.env.contains_key("STEAM_COMPAT_DATA_PATH"));
    }
    assert_eq!(spec.cwd.as_deref(), Some(Path::new("/g")));
    assert!(!spec.env.contains_key("GAMEID"));

    let wc = ctx_for(WineKind::Proton, true);
    let spec = wine_spec(&app, &gs, &wc, &cmd, &host);
    assert_eq!(spec.program, PathBuf::from("/usr/bin/umu-run"));
    assert_eq!(spec.args, vec!["winecfg"]);
    assert_eq!(spec.env["GAMEID"], "umu-0");
    if cfg!(target_os = "linux") {
        assert_eq!(spec.env["PROTONPATH"], "/p/GE");
    }

    let mut wc = ctx_for(WineKind::Wine, false);
    wc.wine.bin = "/w/bin/wine".into();
    let spec = wine_spec(&app, &gs, &wc, &cmd, &host);
    assert_eq!(spec.program, PathBuf::from("/w/bin/wine"));
    assert_eq!(spec.args, vec!["winecfg"]);
    if cfg!(windows) {
        assert!(!spec.env.contains_key("WINEPREFIX"));
    } else {
        assert_eq!(spec.env["WINEPREFIX"], "/pfx");
    }
}

#[tokio::test]
async fn installed_games_bookkeeping() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx");
    assert!(register_game(&prefix, "a").await.unwrap());
    assert!(!register_game(&prefix, "a").await.unwrap());
    assert!(register_game(&prefix, "b").await.unwrap());
    let text = std::fs::read_to_string(prefix.join("installed_games")).unwrap();
    assert_eq!(text, r#"["a","b"]"#);
}

#[tokio::test]
async fn spawn_failure_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin/wine");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, b"not executable").unwrap();
    std::fs::write(dir.path().join("bin/wineserver"), b"").unwrap();
    let wc = WineContext::new(
        discovery::wine_build(dir.path(), "broken"),
        dir.path().join("prefix"),
        false,
        PathBuf::new(),
    );
    let mut cmd = WineCommand::new(["winecfg"]);
    cmd.skip_prefix_check = true;
    let res = run_wine(
        &AppSettings::default(),
        &GameSettings::default(),
        &wc,
        cmd,
        &OpContext::detached(),
    )
    .await;
    assert!(res.is_err());
}

#[test]
fn proton_inner_wine() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("files/bin")).unwrap();
    std::fs::write(dir.path().join("proton"), b"").unwrap();
    std::fs::write(dir.path().join("files/bin/wine"), b"").unwrap();
    std::fs::write(dir.path().join("files/bin/wineserver"), b"").unwrap();
    let wc = WineContext::new(
        discovery::proton_build(dir.path(), "GE"),
        "/games/pfx".into(),
        false,
        PathBuf::new(),
    );
    let (w, p) = wine_from_proton(&wc);
    assert_eq!(w.kind, WineKind::Wine);
    assert!(Path::new(&w.bin).ends_with("files/bin/wine"));
    assert!(Path::new(&w.wineserver.unwrap()).ends_with("files/bin/wineserver"));
    assert_eq!(p, PathBuf::from("/games/pfx/pfx"));
    let umu = WineContext {
        uses_umu: true,
        ..wc
    };
    assert_eq!(wine_from_proton(&umu).1, PathBuf::from("/games/pfx"));
}

#[test]
fn validate_prefix_path_expands_home_and_rejects_traversal() {
    assert!(validate_prefix_path("").is_err());
    assert!(validate_prefix_path("   ").is_err());
    assert!(validate_prefix_path("relative/prefix").is_err());
    assert!(validate_prefix_path("../escape").is_err());

    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("MyPrefix");
    assert_eq!(validate_prefix_path(&ok.to_string_lossy()).unwrap(), ok);

    let traversal = dir.path().join("MyPrefix").join("..").join("escape");
    assert!(validate_prefix_path(&traversal.to_string_lossy()).is_err());

    if let Some(home) = dirs::home_dir() {
        assert_eq!(
            validate_prefix_path("~/Games/Prefixes/Portable").unwrap(),
            home.join("Games/Prefixes/Portable")
        );
    }
}

#[tokio::test]
async fn ensure_prefix_games_dir_sanitizes_title_and_rejects_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx");

    let (drive_c, games_dir) = ensure_prefix_games_dir(&prefix, "Game: Director's Cut")
        .await
        .unwrap();
    assert_eq!(drive_c, prefix.join("drive_c"));
    assert_eq!(
        games_dir,
        drive_c.join("Games").join("Game_ Director's Cut")
    );
    assert!(games_dir.is_dir());

    let (_, slash_dir) = ensure_prefix_games_dir(&prefix, "Fate/stay night")
        .await
        .unwrap();
    assert_eq!(slash_dir, drive_c.join("Games").join("Fate_stay night"));
    assert!(slash_dir.is_dir());

    for bad in ["", "   ", ".", "..", "../escape", "a/../b", "a\\..\\b"] {
        assert!(
            ensure_prefix_games_dir(&prefix, bad).await.is_err(),
            "expected traversal or blank title {bad:?} to be rejected"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn create_wine_prefix_initializes_prefix_and_games_dir_without_executable() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("wine");
    std::fs::write(
        &bin,
        b"#!/bin/sh\nmkdir -p \"$WINEPREFIX/drive_c\" \"$WINEPREFIX/dosdevices\"\ntouch \"$WINEPREFIX/system.reg\" \"$WINEPREFIX/user.reg\" \"$WINEPREFIX/userdef.reg\"\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    let prefixes_root = dir.path().join("Prefixes");
    let app = AppSettings {
        default_wine_prefix_dir: prefixes_root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let settings = GameSettings {
        wine_version: WineInstallation {
            bin: bin.to_string_lossy().into_owned(),
            name: "Test Wine".into(),
            wineserver: Some(fake_wineserver(dir.path())),
            kind: WineKind::Wine,
            ..Default::default()
        },
        ..Default::default()
    };

    let created = crate::create_wine_prefix(
        &app,
        &settings,
        "Hollow Knight: Portable",
        &OpContext::detached(),
    )
    .await
    .unwrap();
    assert!(created.newly_initialized);
    assert_eq!(
        created.prefix,
        prefixes_root.join("Hollow Knight_ Portable")
    );
    assert_eq!(created.drive_c, created.prefix.join("drive_c"));
    assert_eq!(
        created.games_dir,
        created
            .drive_c
            .join("Games")
            .join("Hollow Knight_ Portable")
    );
    assert!(created.prefix.join("system.reg").is_file());
    assert!(created.games_dir.is_dir());

    // Calling again on an already-initialized prefix succeeds idempotently.
    let second = crate::create_wine_prefix(
        &app,
        &settings,
        "Hollow Knight: Portable",
        &OpContext::detached(),
    )
    .await
    .unwrap();
    assert!(!second.newly_initialized);
    assert_eq!(second.games_dir, created.games_dir);

    // Path traversal in an explicit prefix is refused before Wine runs.
    let mut bad_settings = settings.clone();
    bad_settings.wine_prefix = dir
        .path()
        .join("Prefixes/../escape")
        .to_string_lossy()
        .into_owned();
    assert!(
        crate::create_wine_prefix(&app, &bad_settings, "Safe Title", &OpContext::detached())
            .await
            .is_err()
    );
}

#[test]
fn wine_spec_propagates_umu_identity_and_respects_user_overrides() {
    let app = AppSettings::default();
    let host = HostEnv::default();

    let umu_wc = ctx_for(WineKind::Proton, true)
        .with_umu_identity(Some("umu-1091500".into()), Some("itchio".into()));
    let cmd = WineCommand::new(["createprefix"]);
    let spec = wine_spec(&app, &GameSettings::default(), &umu_wc, &cmd, &host);
    assert_eq!(
        spec.env.get("GAMEID").map(String::as_str),
        Some("umu-1091500")
    );
    assert_eq!(spec.env.get("STORE").map(String::as_str), Some("itchio"));

    // User environment_options take precedence over resolved umu identity.
    let custom = GameSettings {
        environment_options: vec![
            irori_settings_schema::EnvVar {
                key: "GAMEID".into(),
                value: "umu-0".into(),
            },
            irori_settings_schema::EnvVar {
                key: "STORE".into(),
                value: "gog".into(),
            },
        ],
        ..Default::default()
    };
    let overridden = wine_spec(&app, &custom, &umu_wc, &cmd, &host);
    assert_eq!(
        overridden.env.get("GAMEID").map(String::as_str),
        Some("umu-0")
    );
    assert_eq!(overridden.env.get("STORE").map(String::as_str), Some("gog"));

    // Direct Proton (uses_umu = false) does not inject umu GAMEID/STORE.
    let direct_wc = ctx_for(WineKind::Proton, false)
        .with_umu_identity(Some("umu-1091500".into()), Some("itchio".into()));
    let direct = wine_spec(&app, &GameSettings::default(), &direct_wc, &cmd, &host);
    assert!(!direct.env.contains_key("GAMEID"));
    assert!(!direct.env.contains_key("STORE"));
}

#[cfg(unix)]
#[tokio::test]
async fn verify_prefix_passes_resolved_umu_game_id_and_store_to_createprefix() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let umu_bin = dir.path().join("umu-run");
    let proton_bin = dir.path().join("proton");
    let recorded = dir.path().join("recorded.env");
    std::fs::write(&proton_bin, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&proton_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = format!(
        "#!/bin/sh\n\
         printf 'GAMEID=%s\\nSTORE=%s\\nARGS=%s\\n' \"$GAMEID\" \"$STORE\" \"$*\" > '{}'\n\
         mkdir -p \"$WINEPREFIX/drive_c\" \"$WINEPREFIX/dosdevices\"\n\
         touch \"$WINEPREFIX/system.reg\" \"$WINEPREFIX/user.reg\" \"$WINEPREFIX/userdef.reg\"\n\
         exit 1\n",
        recorded.display()
    );
    std::fs::write(&umu_bin, script).unwrap();
    std::fs::set_permissions(&umu_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    let prefix = dir.path().join("pfx");
    let wc = WineContext::new(
        WineInstallation {
            bin: proton_bin.to_string_lossy().into_owned(),
            name: "GE-Proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        prefix.clone(),
        true,
        umu_bin,
    )
    .with_umu_identity(Some("umu-650670".into()), Some("itchio".into()));

    let created = verify_prefix(
        &AppSettings::default(),
        &GameSettings::default(),
        &wc,
        &OpContext::detached(),
    )
    .await
    .unwrap();
    assert!(created);

    let env_dump = std::fs::read_to_string(&recorded).unwrap();
    assert!(env_dump.contains("GAMEID=umu-650670\n"), "{env_dump}");
    assert!(env_dump.contains("STORE=itchio\n"), "{env_dump}");
    assert!(env_dump.contains("ARGS=createprefix\n"), "{env_dump}");
}

#[cfg(unix)]
#[tokio::test]
async fn create_game_prefix_initializes_idempotently_and_rejects_traversal() {
    use irori_core::{GameId, GameInfo, InstallPlatform, Runner};
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("wine");
    std::fs::write(
        &bin,
        b"#!/bin/sh\nmkdir -p \"$WINEPREFIX/drive_c\" \"$WINEPREFIX/dosdevices\"\ntouch \"$WINEPREFIX/system.reg\" \"$WINEPREFIX/user.reg\" \"$WINEPREFIX/userdef.reg\"\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    let prefixes_root = dir.path().join("Prefixes");
    let app = AppSettings {
        default_wine_prefix_dir: prefixes_root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let settings = GameSettings {
        wine_version: WineInstallation {
            bin: bin.to_string_lossy().into_owned(),
            name: "Test Wine".into(),
            wineserver: Some(fake_wineserver(dir.path())),
            kind: WineKind::Wine,
            ..Default::default()
        },
        ..Default::default()
    };
    let game = GameInfo {
        runner: Some(Runner::Itch),
        app_name: "grimoire".into(),
        title: "Grimoire".into(),
        ..Default::default()
    };
    let id = GameId::new(Runner::Itch, "grimoire");
    let target = crate::Target {
        id: &id,
        game: &game,
        platform: InstallPlatform::Windows,
    };

    let first = crate::create_game_prefix(&app, &settings, target, &OpContext::detached())
        .await
        .unwrap();
    assert!(first.newly_initialized);
    assert!(first.prefix.join("system.reg").is_file());
    // Does not create the portable sideload Games/<title> folder.
    assert!(!first.prefix.join("drive_c/Games").exists());

    let second = crate::create_game_prefix(&app, &settings, target, &OpContext::detached())
        .await
        .unwrap();
    assert!(!second.newly_initialized);
    assert_eq!(second.prefix, first.prefix);

    let mut bad = settings.clone();
    bad.wine_prefix = dir
        .path()
        .join("Prefixes/../escape")
        .to_string_lossy()
        .into_owned();
    assert!(
        crate::create_game_prefix(&app, &bad, target, &OpContext::detached())
            .await
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn repair_relocated_prefix_links_fixes_pfx_drive_c_and_user_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let old_home = tmp.path().join("Downloads/Irori.AppImage.home");
    let new_home = tmp.path().join("Documents/Irori.AppImage.home");
    let prefix = new_home.join("Games/Irori/Prefixes/Hades");

    std::fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/users/steamuser")).unwrap();
    std::fs::write(prefix.join("system.reg"), b"").unwrap();

    // 1. Stale absolute `pfx` symlink pointing to the old prefix path.
    let old_prefix = old_home.join("Games/Irori/Prefixes/Hades");
    std::os::unix::fs::symlink(&old_prefix, prefix.join("pfx")).unwrap();
    // 2. Dangling absolute `dosdevices/c:` symlink.
    std::os::unix::fs::symlink(old_prefix.join("drive_c"), prefix.join("dosdevices/c:")).unwrap();
    // 3. Wine user folder symlink into old home vs unrelated external folder.
    let external = tmp.path().join("external/docs");
    std::fs::create_dir_all(&external).unwrap();
    std::os::unix::fs::symlink(
        old_home.join("Documents"),
        prefix.join("drive_c/users/steamuser/Documents"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&external, prefix.join("drive_c/users/steamuser/Music")).unwrap();

    let prev = vec![old_home.to_string_lossy().into_owned()];
    let cur = new_home.to_string_lossy().into_owned();
    super::relocate::repair_prefix_links_with(&prefix, |p| {
        irori_core_io::relocation::remap_home_path_with(p, &prev, &cur, false)
    });

    assert_eq!(
        std::fs::read_link(prefix.join("pfx")).unwrap(),
        Path::new(".")
    );
    assert_eq!(
        std::fs::read_link(prefix.join("dosdevices/c:")).unwrap(),
        Path::new("../drive_c")
    );
    let repointed_docs =
        std::fs::read_link(prefix.join("drive_c/users/steamuser/Documents")).unwrap();
    assert_eq!(repointed_docs, new_home.join("Documents"));
    assert!(repointed_docs.is_dir());
    assert_eq!(
        std::fs::read_link(prefix.join("drive_c/users/steamuser/Music")).unwrap(),
        external,
        "external symlinks outside previous homes must stay untouched"
    );

    // After repair, direct Proton sees the prefix as valid (`pfx -> .`).
    let wc = WineContext::new(
        WineInstallation {
            bin: "/opt/proton/proton".into(),
            name: "Proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        prefix,
        false,
        PathBuf::new(),
    );
    check_layout(&wc).unwrap();
}
