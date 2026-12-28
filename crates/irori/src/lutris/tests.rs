use super::*;

// Lutris runs on Linux, and its commands and the arguments Irori keeps
// there use POSIX quoting; Windows splits arguments by its own rules.
#[cfg(unix)]
#[test]
fn lutris_commands_become_programs_alongside() {
    let p = program_of("/opt/trainer --speed '2 x'").unwrap();
    assert_eq!(p.path, "/opt/trainer");
    assert_eq!(
        irori_core::cmd_spec::split_args(&p.args),
        ["--speed", "2 x"]
    );
    assert!(p.enabled && p.stop_with_game && !p.in_prefix);
    assert!(program_of("  ").is_none());
}

#[cfg(unix)]
#[test]
fn windows_apps_get_their_arguments_in_windows_quoting() {
    let args = app_args(SideloadPlatform::Windows, r#"-name 'a b' -dx11 "c\"d""#);
    assert_eq!(
        irori_core::cmd_spec::split_windows_args(&args),
        ["-name", "a b", "-dx11", "c\"d"]
    );
    assert_eq!(app_args(SideloadPlatform::Linux, "-a 'b c'"), "-a 'b c'");
}

#[test]
fn games_irori_has_are_found_the_way_an_import_finds_them() {
    let known = InLibrary {
        programs: ["/g/hades.exe".to_string()].into(),
        roms: ["/roms/mario.sfc".to_string()].into(),
        games: [GameId::new(Runner::Gog, "123").key()].into(),
    };
    let game = |kind| PlannedGame {
        lutris_id: 1,
        name: "x".into(),
        slug: "x".into(),
        runner: "wine".into(),
        kind,
        favourite: false,
        hidden: false,
        categories: Vec::new(),
        playtime_minutes: 0,
        last_played: None,
        cover: None,
        commands: Default::default(),
    };
    let native = |exe: &str| ImportKind::Native {
        exe: exe.into(),
        args: None,
        working_dir: None,
        env: Default::default(),
    };
    assert!(known.has(&game(native("/g/hades.exe"))));
    assert!(!known.has(&game(native("/g/celeste.exe"))));
    assert!(known.has(&game(ImportKind::Emulated {
        system: "snes".into(),
        engine: "snes9x".into(),
        rom: "/roms/mario.sfc".into(),
        game_id: None,
    })));
    assert!(known.has(&game(ImportKind::StoreGame {
        service: "gog".into(),
        service_id: "123".into(),
    })));
    assert!(!known.has(&game(ImportKind::Steam {
        app_id: "620".into(),
        args: None,
    })));
}

#[test]
fn wine_builds_match_by_their_shared_name() {
    assert_eq!(wine_key("lutris-GE-Proton8-26-x86_64"), "ge-proton8-26");
    assert_eq!(wine_key("GE-Proton8-26"), "ge-proton8-26");
    assert_eq!(service_runner("egs"), Some(Runner::Legendary));
    assert_eq!(service_runner("humblebundle"), None);
}
