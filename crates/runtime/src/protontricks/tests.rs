use super::*;

#[test]
fn prefers_the_program_on_path_then_flathub() {
    let dir = tempfile::tempdir().unwrap();
    let apps = vec![dir.path().to_path_buf()];
    let native = |n: &str| (n == "protontricks").then(|| PathBuf::from("/usr/bin/protontricks"));
    assert_eq!(
        command_from(&native, &apps),
        Some(vec!["/usr/bin/protontricks".to_string()])
    );
    let flatpak_only = |n: &str| (n == "flatpak").then(|| PathBuf::from("/usr/bin/flatpak"));
    assert_eq!(command_from(&flatpak_only, &apps), None);
    std::fs::create_dir_all(dir.path().join(FLATPAK_ID)).unwrap();
    assert_eq!(
        command_from(&flatpak_only, &apps).unwrap(),
        ["/usr/bin/flatpak", "run", FLATPAK_ID]
    );
    assert_eq!(command_from(&|_| None, &apps), None);
}

#[test]
fn finds_protontricks_launch() {
    let dir = tempfile::tempdir().unwrap();
    let apps = vec![dir.path().to_path_buf()];
    let native = |n: &str| {
        (n == "protontricks-launch").then(|| PathBuf::from("/usr/bin/protontricks-launch"))
    };
    assert_eq!(
        launch_command_from(&native, &apps).unwrap(),
        ["/usr/bin/protontricks-launch"]
    );
    // `protontricks` alone on PATH doesn't bring the launcher.
    let only_tricks = |n: &str| match n {
        "protontricks" => Some(PathBuf::from("/usr/bin/protontricks")),
        "flatpak" => Some(PathBuf::from("/usr/bin/flatpak")),
        _ => None,
    };
    assert_eq!(launch_command_from(&only_tricks, &apps), None);
    std::fs::create_dir_all(dir.path().join(FLATPAK_ID)).unwrap();
    assert_eq!(
        launch_command_from(&only_tricks, &apps).unwrap(),
        [
            "/usr/bin/flatpak",
            "run",
            "--command=protontricks-launch",
            FLATPAK_ID
        ]
    );
}

#[test]
fn builds_arguments_and_finds_the_prefix() {
    assert_eq!(args("620", &[]), ["--gui", "620"]);
    assert_eq!(
        args("620", &["vcrun2019".into(), "d3dx9".into()]),
        ["620", "-q", "vcrun2019", "d3dx9"]
    );
    assert_eq!(
        prefix_of(Path::new("/lib/steamapps/common/Portal 2"), "620").unwrap(),
        Path::new("/lib/steamapps/compatdata/620/pfx")
    );
    assert_eq!(prefix_of(Path::new("/"), "620"), None);
}

#[test]
fn prefix_candidates_checks_library_then_primary_steam_dir() {
    let steam_dir = Path::new("/home/u/.local/share/Steam");
    let secondary = Path::new("/mnt/games/SteamLibrary/steamapps/common/HITMAN 3");
    assert_eq!(
        prefix_candidates(Some(secondary), steam_dir, "1659040"),
        vec![
            PathBuf::from("/mnt/games/SteamLibrary/steamapps/compatdata/1659040/pfx"),
            PathBuf::from("/home/u/.local/share/Steam/steamapps/compatdata/1659040/pfx"),
        ]
    );
    // Same library deduplicates.
    let primary_game = steam_dir.join("steamapps/common/Portal 2");
    assert_eq!(
        prefix_candidates(Some(&primary_game), steam_dir, "620"),
        vec![PathBuf::from(
            "/home/u/.local/share/Steam/steamapps/compatdata/620/pfx"
        )]
    );
    assert_eq!(
        prefix_candidates(None, steam_dir, "620"),
        vec![PathBuf::from(
            "/home/u/.local/share/Steam/steamapps/compatdata/620/pfx"
        )]
    );
}

#[test]
fn launch_spec_sets_appid_steam_dir_and_cwd() {
    let steam_dir = Path::new("/home/u/.local/share/Steam");
    let dir = std::env::temp_dir().join("hitman-smf");
    let program = dir.join("Mod Manager.exe");
    let spec = launch_spec(
        vec!["/usr/bin/protontricks-launch".into()],
        steam_dir,
        "1659040",
        &program,
        &["--deploy".into()],
    )
    .unwrap();
    assert_eq!(spec.program, Path::new("/usr/bin/protontricks-launch"));
    assert_eq!(
        spec.args,
        ["--appid", "1659040", &program.to_string_lossy(), "--deploy"]
    );
    assert_eq!(
        spec.env.get("STEAM_DIR").map(String::as_str),
        Some("/home/u/.local/share/Steam")
    );
    assert_eq!(spec.cwd.as_deref(), Some(dir.as_path()));

    let flatpak_spec = launch_spec(
        vec![
            "/usr/bin/flatpak".into(),
            "run".into(),
            "--command=protontricks-launch".into(),
            FLATPAK_ID.into(),
        ],
        steam_dir,
        "1659040",
        Path::new("Mod Manager.exe"),
        &[],
    )
    .unwrap();
    assert_eq!(flatpak_spec.program, Path::new("/usr/bin/flatpak"));
    assert_eq!(
        flatpak_spec.args,
        [
            "run",
            "--command=protontricks-launch",
            FLATPAK_ID,
            "--appid",
            "1659040",
            "Mod Manager.exe",
        ]
    );
    assert_eq!(flatpak_spec.cwd, None);
    assert!(launch_spec(Vec::new(), steam_dir, "1659040", &program, &[]).is_none());
}
