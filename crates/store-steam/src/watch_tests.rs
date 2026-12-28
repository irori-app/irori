use super::*;

fn args(line: &str) -> Vec<String> {
    line.split(' ').map(String::from).collect()
}

#[test]
fn recognises_the_reaper_of_one_app() {
    let reaper = args(
        "/home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=440 -- /home/u/.local/share/Steam/ubuntu12_32/steam-launch-wrapper -- hl2.sh",
    );
    assert!(is_reaper_for("440", &reaper));
    assert!(!is_reaper_for("4400", &reaper));
    assert!(!is_reaper_for("44", &reaper));
    // The game's own arguments after `--` don't count.
    assert!(!is_reaper_for(
        "620",
        &args("reaper SteamLaunch AppId=440 -- game AppId=620")
    ));
    assert!(!is_reaper_for("440", &args("steam SteamLaunch AppId=440")));
}

#[test]
fn steams_install_script_is_not_the_game() {
    // Run under the game's reaper before the game, it ends seconds before
    // the game starts: following it ends the session (and takes the mods
    // out) under the game's feet.
    assert!(!is_reaper_for(
        "489830",
        &args(
            "/home/u/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=489830 Install=1 -- proton run iscriptevaluator.exe"
        )
    ));
}

#[test]
fn recognises_the_game_among_host_processes() {
    let watch = SteamGameWatch::new(
        "440".into(),
        "/home/u/.local/share/Steam/steamapps/common/Team Fortress 2".into(),
        PathBuf::from("/nonexistent/appmanifest_440.acf"),
    );
    let process = |command_line: &str| HostProcess {
        started: 100,
        pid: 7,
        command_line: command_line.into(),
    };
    assert!(!watch.is_game_host_process(&process(
        "/home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=440 -- hl2.sh"
    )));
    // A folder holding spaces matches on the whole command line.
    assert!(watch.is_game_host_process(&process(
        "/home/u/.local/share/Steam/steamapps/common/Team Fortress 2/tf_linux64 -game tf"
    )));
    assert!(!watch.is_game_host_process(&process(
        "/home/u/.local/share/Steam/ubuntu12_32/steam -silent"
    )));
}

#[test]
fn follows_the_manifest_while_steam_prepares_the_launch() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("appmanifest_620.acf");
    let watch = SteamGameWatch::new(
        "620".into(),
        dir.path()
            .join("no such game folder")
            .to_string_lossy()
            .into_owned(),
        manifest.clone(),
    );
    let write = |flags: u64| {
        std::fs::write(
            &manifest,
            format!("\"AppState\" {{ \"appid\" \"620\" \"StateFlags\" \"{flags}\" }}"),
        )
        .unwrap()
    };
    write(state::FULLY_INSTALLED | state::UPDATE_RUNNING);
    assert!(watch.running());
    write(state::FULLY_INSTALLED | state::APP_RUNNING);
    assert!(watch.running());
    // A pending update alone is not a launch.
    write(state::FULLY_INSTALLED | 2);
    assert!(!watch.running());
}

#[test]
fn distinguishes_direct_game_executables_from_steam_and_proton_wrappers() {
    let install = "/mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls";

    assert!(is_direct_install_program(
        install,
        None,
        &[r"S:\steamapps\common\BangOnBalls\BoB.exe".into()],
    ));
    assert!(is_direct_install_program(
        install,
        None,
        &[
            r"S:\steamapps\common\BangOnBalls\BoB\Binaries\Win64\BoB-Win64-Shipping.exe".into(),
            "BoB".into(),
        ],
    ));
    assert!(is_direct_install_program(
        install,
        Some(std::path::Path::new(
            "/mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.x86_64"
        )),
        &["BoB.x86_64".into()],
    ));

    assert!(!is_direct_install_program(
        install,
        Some(std::path::Path::new(
            "/home/u/.local/share/Steam/ubuntu12_32/reaper"
        )),
        &args(
            "/home/u/.local/share/Steam/ubuntu12_32/reaper SteamLaunch AppId=1227650 -- /mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.exe",
        ),
    ));
    assert!(!is_direct_install_program(
        install,
        Some(std::path::Path::new("/usr/bin/python3")),
        &args(
            "python3 /home/u/.local/share/Steam/compatibilitytools.d/Proton/proton waitforexitandrun /mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.exe",
        ),
    ));
    assert!(!is_direct_install_program(
        install,
        None,
        &args(
            r"c:\windows\system32\steam.exe /mnt/Asgard/SteamLibrary/steamapps/common/BangOnBalls/BoB.exe",
        ),
    ));
    assert!(!is_direct_install_program(
        install,
        None,
        &[r"S:\steamapps\common\BangOnBalls2\Game.exe".into()],
    ));
}

#[test]
fn recognises_macos_wine_and_crossover_bottle_game_executables() {
    let bottle_install = "/Users/me/Library/Application Support/CrossOver/Bottles/Steam/drive_c/Program Files (x86)/Steam/steamapps/common/Hades";
    let watch = SteamGameWatch::new(
        "1145360".into(),
        bottle_install.into(),
        PathBuf::from("/nonexistent/appmanifest_1145360.acf"),
    );

    // wine64-preloader replacing argv[0] with Windows .exe path.
    assert!(watch.is_direct_process(
        Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
        &[r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe".into()],
    ));
    assert!(watch.is_game_process(
        Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
        &[r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe".into()],
    ));

    // CrossOver wineloader keeping loader in argv[0] and game .exe in argv[1].
    assert!(watch.is_direct_process(
        Some(std::path::Path::new(
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wineloader"
        )),
        &[
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wineloader".into(),
            "--bottle".into(),
            "Steam".into(),
            r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe".into(),
            "-dx11".into(),
        ],
    ));

    // Windows Steam itself inside the same bottle must NOT match the game.
    assert!(!watch.is_direct_process(
        Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
        &[r"C:\Program Files (x86)\Steam\steam.exe".into()],
    ));
    assert!(!watch.is_game_process(
        Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
        &[r"C:\Program Files (x86)\Steam\steam.exe".into()],
    ));

    // Another game in the same bottle must NOT match.
    assert!(!watch.is_direct_process(
        Some(std::path::Path::new("/opt/wine/bin/wine64-preloader")),
        &[r"C:\Program Files (x86)\Steam\steamapps\common\Hades II\Ship\Hades2.exe".into()],
    ));
}

#[test]
fn auxiliaries_cannot_confirm_or_sustain_a_steam_game() {
    let base = r"C:\Steam\steamapps\common\Example";
    let watch = SteamGameWatch::new("440".into(), base.into(), PathBuf::new());
    for name in [
        "UnityCrashHandler64.exe",
        "CrashReportClient.exe",
        "EasyAntiCheat.exe",
        "BEService_x64.exe",
        "Crashpad_Handler",
        "vc_redist.x64.exe",
    ] {
        let file = format!(r"{base}\{name}");
        let exe = Some(std::path::Path::new(&file));
        assert!(!watch.is_direct_process(exe, &[]), "{name}");
        assert!(!watch.is_game_process(exe, std::slice::from_ref(&file)));
        assert!(!watch.is_game_process(None, &["wine64".into(), file.clone()]));
        let remote = HostProcess {
            started: 100,
            pid: 10,
            command_line: format!("{file} --arg"),
        };
        assert!(!watch.is_direct_host_process(&remote));
        assert!(!watch.is_game_host_process(&remote));
    }
    for name in [
        "Example.exe",
        "GameLauncher.exe",
        "java.exe",
        "CrashBandicoot.exe",
    ] {
        let file = format!(r"{base}\{name}");
        assert!(watch.is_game_process(
            Some(std::path::Path::new(&file)),
            &["game".into(), "CrashReportClient.exe".into()]
        ));
    }
}

#[test]
fn only_current_verified_processes_are_candidates_for_control() {
    let mut tracked = Identities::default();
    let first = ProcessId {
        pid: 2,
        started: 10,
    };
    assert!(tracked.replace(vec![first]));
    assert!(!tracked.replace(vec![ProcessId {
        pid: 2,
        started: 11
    }]));
    assert!(tracked.ids().is_empty());
    assert!(tracked.replace(vec![ProcessId {
        pid: 3,
        started: 11
    }]));
    assert_eq!(tracked.ids(), vec![3]);
}
