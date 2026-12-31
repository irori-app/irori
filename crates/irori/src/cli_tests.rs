use super::*;

fn parse(args: &[&str]) -> Cli {
    Cli::parse(args.iter().map(|s| s.to_string()))
}

#[test]
fn session_flag_implies_big_picture_and_is_a_request() {
    let cli = parse(&["--session"]);
    assert!(cli.session);
    assert!(cli.big_picture);
    assert!(cli.has_request());
}

#[test]
fn opening_a_launcher_by_flag_and_link() {
    for args in [
        &["--open-launcher", "battlenet"][..],
        &["irori://launcher/battlenet"][..],
    ] {
        let cli = parse(args);
        assert_eq!(cli.open_launcher.as_deref(), Some("battlenet"));
        assert!(cli.has_request() && cli.open_launcher_only());
    }
    assert!(!parse(&["--open-launcher", "ea", "irori://library"]).open_launcher_only());
    assert_eq!(parse(&["--open-launcher", "../x"]).open_launcher, None);
    assert_eq!(parse(&["--open-launcher"]).open_launcher, None);
    assert!(HELP.contains("--open-launcher"));
}

#[test]
fn capture_flags_are_requests_for_the_running_instance() {
    let clip = parse(&["--save-clip"]);
    assert!(clip.save_clip && !clip.screenshot);
    assert!(clip.capture() && clip.has_request());
    let shot = parse(&["--screenshot"]);
    assert!(shot.screenshot && shot.capture() && shot.has_request());
    let none = parse(&["--minimized"]);
    assert!(!none.capture() && !none.has_request());
    assert!(HELP.contains("--save-clip") && HELP.contains("--screenshot"));
}

#[test]
fn the_quick_launcher_is_asked_for_by_flag_and_link() {
    for args in [&["--quick-launch"][..], &["irori://quick-launch"][..]] {
        let cli = parse(args);
        assert!(cli.quick_launch && cli.has_request() && cli.quick_launch_only());
    }
    let both = parse(&["--quick-launch", "irori://library"]);
    assert!(both.quick_launch && !both.quick_launch_only());
    assert!(!parse(&[]).quick_launch_only());
    assert!(HELP.contains("--quick-launch"));
    assert!(HELP.contains("--toggle-hud"));
}

#[test]
fn a_launch_with_minimized_or_no_gui_opens_no_window() {
    for flag in ["--minimized", "--tray", "--no-gui"] {
        assert!(
            parse(&["--launch", "gog/1", flag]).launch_without_window(),
            "{flag}"
        );
        assert!(parse(&[flag, "--launch", "gog/1", "--wait"]).launch_without_window());
    }
    assert!(!parse(&["--launch", "gog/1"]).launch_without_window());
    assert!(!parse(&["--minimized"]).launch_without_window());
    assert!(!parse(&["--launch", "gog/1", "--no-gui", "--big-picture"]).launch_without_window());
    assert!(!parse(&["--no-gui", "irori://library", "--launch", "gog/1"]).launch_without_window());
    assert!(!parse(&["--no-gui", "irori://launch/gog/1"]).launch_without_window());
    assert!(!HELP.contains("--no-gui"), "a hidden alias");
}

#[test]
fn parses_flags_and_urls() {
    assert_eq!(
        parse(&["--launch", "gog/1207658924"]).launch,
        Some(GameId::new(Runner::Gog, "1207658924"))
    );
    assert_eq!(
        parse(&["irori://launch/legendary/Fortnite"]).launch,
        Some(GameId::new(Runner::Legendary, "Fortnite"))
    );
    assert_eq!(
        parse(&["heroic://launch?appName=abc&runner=nile"]).launch,
        Some(GameId::new(Runner::Nile, "abc"))
    );
    assert_eq!(
        parse(&["heroic://launch/Sugar"]).launch,
        Some(GameId::new(Runner::Legendary, "Sugar"))
    );
    assert_eq!(
        parse(&["irori://game/sideload/x1"]).open,
        Some(GameId::new(Runner::Sideload, "x1"))
    );
    assert!(parse(&["--big-screen"]).big_picture);
    assert!(parse(&["--big-picture"]).big_picture);
    assert!(parse(&["irori://bigscreen"]).big_picture);
    assert!(parse(&["irori://bigpicture"]).big_picture);
    assert_eq!(parse(&["irori://library"]).route, Some(Route::Library));
    assert_eq!(parse(&["irori://downloads"]).route, Some(Route::Downloads));
    assert_eq!(parse(&["irori://updates"]).route, Some(Route::Downloads));
    assert_eq!(
        parse(&["irori://settings/wine"]).route,
        Some(Route::Settings("wine".into()))
    );
    assert_eq!(
        parse(&["irori://settings"]).route,
        Some(Route::Settings("general".into()))
    );
    assert!(!parse(&["https://example.com"]).has_request());
}

#[test]
fn stats_links_open_the_year_in_review() {
    let route = |link: &str| parse(&[link]).route;
    assert_eq!(route("irori://stats"), Some(Route::Stats));
    assert_eq!(route("irori://stats/year"), Some(Route::YearInReview(None)));
    assert_eq!(
        route("irori://stats/year/2025"),
        Some(Route::YearInReview(Some(2025)))
    );
    assert_eq!(
        route("irori://stats/year/soon"),
        Some(Route::YearInReview(None))
    );
}

#[test]
fn nexus_links_are_kept_for_the_mod_installer() {
    let cli = parse(&["nxm://stardewvalley/mods/1/files/2?key=k&expires=1"]);
    assert_eq!(
        cli.nxm.as_deref(),
        Some("nxm://stardewvalley/mods/1/files/2?key=k&expires=1")
    );
    assert!(cli.has_request());
    assert_eq!(cli.launch, None);
}

#[test]
fn thunderstore_links_are_kept_for_the_mod_installer() {
    let link = "ror2mm://v1/install/thunderstore.io/bbepis/BepInExPack/5.4.2100/";
    let cli = parse(&[link]);
    assert_eq!(cli.thunderstore.as_deref(), Some(link));
    assert_eq!(cli.windows_uri, None);
    assert!(cli.has_request());
}

#[cfg(not(windows))]
#[test]
fn windows_files_open_in_a_game_prefix() {
    let file = |args: &[&str]| parse(args).windows_file;
    assert_eq!(
        file(&["/home/me/Downloads/Setup.EXE"]),
        Some(PathBuf::from("/home/me/Downloads/Setup.EXE"))
    );
    assert_eq!(
        file(&["file:///home/me/My%20Games/patch.msi"]),
        Some(PathBuf::from("/home/me/My Games/patch.msi"))
    );
    assert!(parse(&["/tmp/fix.reg"]).has_request());
    assert_eq!(file(&["/home/me/notes.txt"]), None);
    assert_eq!(file(&["file:///home/me/notes.txt"]), None);
    assert_eq!(file(&["setup.exe"]), None);
    assert_eq!(
        absolute_file_args(
            vec![
                "setup.exe".into(),
                "--minimized".into(),
                "/abs/x.bat".into(),
                "file:///abs/y.msi".into(),
            ],
            Path::new("/home/me/Downloads"),
        ),
        [
            "/home/me/Downloads/setup.exe",
            "--minimized",
            "/abs/x.bat",
            "file:///abs/y.msi"
        ]
    );
    assert!(is_windows_file_arg("setup.exe"));
    assert!(!is_windows_file_arg("refresh"));
}

#[cfg(not(windows))]
#[test]
fn other_programs_links_open_in_a_game_prefix() {
    let uri = |args: &[&str]| parse(args).windows_uri;
    assert_eq!(uri(&["ddnet:[::1]:8303"]), Some("ddnet:[::1]:8303".into()));
    assert_eq!(
        uri(&["someapp://join/12?pass=x"]),
        Some("someapp://join/12?pass=x".into())
    );
    assert!(parse(&["ddnet:[::1]:8303"]).has_request());
    let irori = parse(&["irori://launch/gog/1"]);
    assert_eq!(irori.windows_uri, None);
    assert_eq!(irori.launch, Some(GameId::new(Runner::Gog, "1")));
    let heroic = parse(&["heroic://launch?appName=abc&runner=nile"]);
    assert_eq!(heroic.windows_uri, None);
    assert!(heroic.launch.is_some());
    assert_eq!(uri(&["lutris:quake"]), None);
    assert_eq!(parse(&["lutris:quake"]).lutris, Some("quake".into()));
    assert_eq!(uri(&["nxm://skyrim/mods/1/files/2"]), None);
    assert_eq!(uri(&["file:///home/me/setup.exe"]), None);
    assert_eq!(uri(&["https://example.com"]), None);
    assert_eq!(uri(&["C:\\Games\\setup.exe"]), None);
    assert_eq!(uri(&["/home/me/setup.exe"]), None);
    assert_eq!(uri(&["--launch", "gog/1"]), None);
}

#[test]
fn links_are_not_commands() {
    assert!(is_link_arg("lutris:quake"));
    assert!(is_link_arg("ddnet:[::1]:8303"));
    assert!(is_link_arg("irori://library"));
    assert!(!is_link_arg("refresh"));
    assert!(!is_link_arg("C:\\setup.exe"));
    assert!(!is_link_arg("/home/me/setup.exe"));
}

#[test]
fn lutris_links_open_the_script_installer() {
    let slug = |args: &[&str]| parse(args).lutris;
    assert_eq!(slug(&["irori://lutris/quake"]), Some("quake".into()));
    assert_eq!(slug(&["lutris:quake"]), Some("quake".into()));
    assert_eq!(
        slug(&["lutris:install/the-witcher-3"]),
        Some("the-witcher-3".into())
    );
    assert_eq!(slug(&["lutris:quake?revision=12"]), Some("quake".into()));
    assert!(parse(&["lutris:quake"]).has_request());
    assert_eq!(slug(&["lutris:rungameid/12"]), None);
    assert_eq!(slug(&["irori://lutris/..%2Fetc"]), None);
    assert_eq!(slug(&["lutris:"]), None);
    assert_eq!(slug(&["irori://lutris"]), None);
}

#[test]
fn safe_mode_and_addon_deep_link_parse_cleanly() {
    assert!(parse(&["--safe-mode"]).safe_mode);
    let addon = parse(&["irori://addon/community.midnight-shelf"]);
    assert_eq!(addon.addon.as_deref(), Some("community.midnight-shelf"));
    assert!(addon.has_request());
    assert_eq!(parse(&["irori://addon/..%2Fescape"]).addon, None);
}

#[test]
fn pack_dev_and_ext_dev_flags_parse_and_absolutize_in_absolute_file_args() {
    let cwd = if cfg!(windows) {
        Path::new(r"C:\home\me\work")
    } else {
        Path::new("/home/me/work")
    };
    let abs_ext = if cfg!(windows) {
        r"C:\opt\abs-ext"
    } else {
        "/opt/abs-ext"
    };
    let expected_pack = cwd.join("my-pack");
    let expected_ext = cwd.join("./my-ext");
    let absolutized = absolute_file_args(
        vec![
            "--pack-dev".into(),
            "my-pack".into(),
            "--ext-dev".into(),
            "./my-ext".into(),
        ],
        cwd,
    );
    assert_eq!(
        absolutized,
        vec![
            "--pack-dev".to_string(),
            expected_pack.to_string_lossy().into_owned(),
            "--ext-dev".to_string(),
            expected_ext.to_string_lossy().into_owned(),
        ]
    );
    let cli = Cli::parse(absolutized);
    assert_eq!(cli.pack_dev, Some(expected_pack));
    assert_eq!(cli.ext_dev, Some(expected_ext));
    assert!(cli.has_request());

    // Inline `=` forms and already-absolute paths are handled too.
    let expected_inline_pack = cwd.join("themes/ember");
    let inline = absolute_file_args(
        vec![
            "--pack-dev=themes/ember".into(),
            format!("--ext-dev={abs_ext}"),
        ],
        cwd,
    );
    assert_eq!(
        inline,
        vec![
            format!("--pack-dev={}", expected_inline_pack.to_string_lossy()),
            format!("--ext-dev={abs_ext}"),
        ]
    );
    let cli_inline = Cli::parse(inline);
    assert_eq!(cli_inline.pack_dev, Some(expected_inline_pack));
    assert_eq!(cli_inline.ext_dev, Some(PathBuf::from(abs_ext)));
    assert!(HELP.contains("--pack-dev") && HELP.contains("--ext-dev"));
}

#[test]
fn safe_mode_forwarded_to_running_instance_returns_explicit_error() {
    let err = validate_forwarded_instance(&parse(&["--safe-mode"]))
        .expect_err("forwarding --safe-mode to running instance must error");
    let msg = err.to_string();
    assert!(
        msg.contains("--safe-mode") && msg.contains("already-running"),
        "unexpected error message: {msg}"
    );
    assert!(validate_forwarded_instance(&parse(&["irori://library"])).is_ok());
}

#[test]
fn wine_prefix_deep_link_preserves_full_path_and_rejects_traversal() {
    assert_eq!(
        parse(&["irori://wine-prefix/home/alice/Prefixes/RPGs"]).route,
        Some(Route::WinePrefix(PathBuf::from(
            "/home/alice/Prefixes/RPGs"
        )))
    );
    assert_eq!(
        parse(&["irori://wine-prefix/%2Fhome%2Falice%2FPrefixes%2FRPGs"]).route,
        Some(Route::WinePrefix(PathBuf::from(
            "/home/alice/Prefixes/RPGs"
        )))
    );
    assert_eq!(
        parse(&["irori://wine-prefix/C:/Prefixes/RPGs"]).route,
        Some(Route::WinePrefix(PathBuf::from("C:/Prefixes/RPGs")))
    );
    assert_eq!(
        parse(&["irori://wine-prefix/home/alice/../../etc/passwd"]).route,
        None
    );
    assert_eq!(
        parse(&["irori://wine-prefix/home/alice/%2e%2e/etc/passwd"]).route,
        None
    );
    assert_eq!(
        parse(&["irori://wine-prefix/home\\alice\\..\\etc"]).route,
        None
    );
    assert_eq!(parse(&["irori://wine-prefix/C:"]).route, None);
    assert_eq!(parse(&["irori://wine-prefix/C:/"]).route, None);
    assert_eq!(
        irori_core::paths::parse_prefix_deep_link("/home/alice\0/evil"),
        None
    );
    assert_eq!(
        irori_core::paths::parse_prefix_deep_link("\\\\server\\share\\pfx"),
        None
    );
}

#[test]
fn live_control_flags_parse_validate_and_reject_bad_inputs() {
    let set = parse(&["--set-language", "pt-br"]);
    assert_eq!(set.set_language.as_deref(), Some("pt-br"));
    assert!(set.is_live_control() && set.has_request());
    assert_eq!(
        parse_language_request("pt-br").unwrap(),
        LanguageRequest::Set("pt_BR")
    );

    let eq = parse(&["--set-language=system"]);
    assert_eq!(eq.set_language.as_deref(), Some("system"));
    assert_eq!(
        parse_language_request("SYSTEM").unwrap(),
        LanguageRequest::System
    );

    let toggle = parse(&["--set-language", "toggle"]);
    assert_eq!(
        parse_language_request(toggle.set_language.as_deref().unwrap()).unwrap(),
        LanguageRequest::Toggle
    );

    assert_eq!(
        parse_language_request("en,pt-BR").unwrap(),
        LanguageRequest::TogglePair("en", "pt_BR")
    );

    // Missing value stays Some("") so live_control fails with exit 2 instead of opening GUI.
    let missing = parse(&["--set-language"]);
    assert_eq!(missing.set_language.as_deref(), Some(""));
    assert!(missing.is_live_control());
    assert!(parse_language_request("").is_err());

    for bad in ["xx", "../en", "en,en", "en,de,fr", "en,xx", "en\0"] {
        assert!(parse_language_request(bad).is_err(), "must reject {bad:?}");
    }

    let reload = parse(&["--reload-settings"]);
    assert!(reload.reload_settings && reload.is_live_control() && reload.has_request());

    // Never exposed via untrusted irori:// URLs.
    assert!(!parse(&["irori://reload-settings"]).is_live_control());
    assert!(!parse(&["irori://set-language/de"]).is_live_control());

    // Conflicting startup flags rejected.
    assert!(
        crate::live_control::validate_live_control(&parse(&["--reload-settings", "--safe-mode"]))
            .is_err()
    );
    assert!(
        crate::live_control::validate_live_control(&parse(&["--set-language", "de", "--wait"]))
            .is_err()
    );

    assert!(HELP.contains("--set-language"));
    assert!(HELP.contains("--reload-settings"));
}
