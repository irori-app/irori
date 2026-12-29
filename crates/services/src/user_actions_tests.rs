use super::*;

fn action(target: &str, args: &str, in_prefix: bool) -> UserAction {
    UserAction {
        target: target.into(),
        args: args.into(),
        in_prefix,
        ..Default::default()
    }
}

#[test]
fn links_programs_and_prefix_programs_start_their_own_way() {
    assert!(matches!(
        plan(&action("https://example.org/wiki", "", true), HostPlatform::Linux).unwrap(),
        ActionRun::Link(url) if url == "https://example.org/wiki"
    ));
    let ActionRun::InPrefix(argv) = plan(
        &action(r"C:\Tools\Map.exe", r#"--level "C:\Maps\one.map""#, true),
        HostPlatform::Linux,
    )
    .unwrap() else {
        panic!("in the prefix")
    };
    assert_eq!(argv, [r"C:\Tools\Map.exe", "--level", r"C:\Maps\one.map"]);
    // Windows runs Windows programs itself.
    let native = plan(&action("/opt/tool", "a 'b c'", true), HostPlatform::Windows).unwrap();
    assert!(matches!(native, ActionRun::Program(_)));
    // An absolute path on this system: `/opt/…` isn't one on Windows.
    let dir = std::env::temp_dir().join("r2");
    let program = dir.join("r2modman");
    let ActionRun::Program(spec) = plan(
        &action(&program.to_string_lossy(), "--game ror2", false),
        HostPlatform::Linux,
    )
    .unwrap() else {
        panic!("a program")
    };
    assert_eq!(spec.program, program);
    assert_eq!(spec.cwd.as_deref(), Some(dir.as_path()));
    assert!(plan(&action(" ", "", false), HostPlatform::Linux).is_err());
}

#[test]
fn steam_proton_games_use_steam_prefix_backend_on_linux_only() {
    let steam_proton = irori_core::GameInfo {
        runner: Some(Runner::Steam),
        is_installed: true,
        install: Some(irori_core::InstalledInfo {
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(
        prefix_backend_on(&steam_proton, HostPlatform::Linux),
        Some(PrefixBackend::SteamProton)
    );
    assert_eq!(prefix_backend_on(&steam_proton, HostPlatform::Mac), None);
    assert_eq!(
        prefix_backend_on(&steam_proton, HostPlatform::Windows),
        None
    );

    let steam_native = irori_core::GameInfo {
        install: Some(irori_core::InstalledInfo {
            platform: InstallPlatform::Linux,
            ..Default::default()
        }),
        ..steam_proton.clone()
    };
    assert_eq!(prefix_backend_on(&steam_native, HostPlatform::Linux), None);

    let gog_win = irori_core::GameInfo {
        runner: Some(Runner::Gog),
        ..steam_proton.clone()
    };
    assert_eq!(
        prefix_backend_on(&gog_win, HostPlatform::Linux),
        Some(PrefixBackend::Irori)
    );
    assert_eq!(prefix_backend_on(&gog_win, HostPlatform::Windows), None);

    let launcher_game = irori_core::GameInfo {
        runner: Some(Runner::Launchers),
        ..steam_proton
    };
    assert_eq!(prefix_backend_on(&launcher_game, HostPlatform::Linux), None);
}

#[test]
fn steam_prefix_spec_reports_missing_prefix_or_protontricks() {
    let steam_dir = Path::new("/home/u/.local/share/Steam");
    let program = std::env::temp_dir().join("smf").join("Mod Manager.exe");

    let missing_pfx = build_steam_prefix_spec(
        "HITMAN World of Assassination",
        "1659040",
        steam_dir,
        &program,
        &[],
        false,
        Some(vec!["/usr/bin/protontricks-launch".into()]),
    )
    .unwrap_err();
    assert!(missing_pfx.to_string().contains("Proton prefix"));

    let missing_pt = build_steam_prefix_spec(
        "HITMAN World of Assassination",
        "1659040",
        steam_dir,
        &program,
        &[],
        true,
        None,
    )
    .unwrap_err();
    assert!(
        missing_pt
            .to_string()
            .contains("Protontricks isn't installed")
    );

    let spec = build_steam_prefix_spec(
        "HITMAN World of Assassination",
        "1659040",
        steam_dir,
        &program,
        &["--auto".into()],
        true,
        Some(vec!["/usr/bin/protontricks-launch".into()]),
    )
    .unwrap();
    assert_eq!(spec.program, Path::new("/usr/bin/protontricks-launch"));
    assert_eq!(
        spec.args,
        ["--appid", "1659040", &program.to_string_lossy(), "--auto"]
    );
    assert_eq!(
        spec.env.get("STEAM_DIR").map(String::as_str),
        Some("/home/u/.local/share/Steam")
    );
    assert_eq!(spec.cwd.as_deref(), program.parent());
}

#[tokio::test]
async fn has_any_dir_finds_secondary_or_primary_compatdata() {
    let tmp = tempfile::tempdir().unwrap();
    let secondary_install = tmp.path().join("lib2/steamapps/common/HITMAN 3");
    let primary_steam = tmp.path().join("steam");
    let resolve = || {
        irori_runtime::protontricks::resolve_prefix(
            Some(&secondary_install),
            &primary_steam,
            "1659040",
        )
        .unwrap()
    };
    assert!(resolve().is_none());

    let primary_pfx = primary_steam.join("steamapps/compatdata/1659040/pfx");
    std::fs::create_dir_all(&primary_pfx).unwrap();
    assert_eq!(resolve(), Some(primary_pfx.canonicalize().unwrap()));
}
