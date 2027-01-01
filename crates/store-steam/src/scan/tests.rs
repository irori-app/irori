use super::*;

fn installed_apps(installs: &[PathBuf]) -> Vec<InstalledApp> {
    installed_apps_for(installs, HostPlatform::current())
}

fn installed_apps_for(installs: &[PathBuf], host: HostPlatform) -> Vec<InstalledApp> {
    installed_apps_in_for(installs, &libraries(installs), host)
}

fn manifest(id: &str, name: &str, dir: &str, flags: u32) -> String {
    format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"universe\"\t\t\"1\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"{dir}\"\n\t\"LastUpdated\"\t\t\"1700000000\"\n\t\"SizeOnDisk\"\t\t\"123456\"\n\t\"buildid\"\t\t\"987\"\n\t\"UserConfig\"\n\t{{\n\t\t\"language\"\t\t\"english\"\n\t}}\n}}\n"
    )
}

#[test]
fn reads_an_installed_game() {
    let app = parse_manifest(
        &manifest("620", "Portal 2", "Portal 2", 4),
        Path::new("/lib"),
    )
    .unwrap();
    assert_eq!(app.app_id, "620");
    assert_eq!(app.name, "Portal 2");
    assert_eq!(
        app.install_path,
        Path::new("/lib/steamapps/common/Portal 2")
    );
    assert_eq!(app.size_on_disk, 123_456);
    assert_eq!(app.build_id, "987");
    assert_eq!(app.last_updated, Some(1_700_000_000));
    assert!(!app.windows_build);
    let proton = manifest("620", "Portal 2", "Portal 2", 4).replace(
        "\"language\"\t\t\"english\"",
        "\"platform_override_dest\"\t\t\"linux\"\n\t\t\"platform_override_source\"\t\t\"windows\"",
    );
    assert!(
        parse_manifest_for(
            &proton,
            Path::new("/lib"),
            HostPlatform::Linux,
            &HashMap::new(),
            &[]
        )
        .unwrap()
        .windows_build
    );
    assert!(
        !parse_manifest_for(
            &proton,
            Path::new("/lib"),
            HostPlatform::Mac,
            &HashMap::new(),
            &[]
        )
        .unwrap()
        .windows_build
    );
    assert!(
        !parse_manifest_for(
            &proton,
            Path::new("/lib"),
            HostPlatform::Windows,
            &HashMap::new(),
            &[]
        )
        .unwrap()
        .windows_build
    );
    // Installed with an update waiting (4 | 2) still counts.
    assert!(parse_manifest(&manifest("620", "Portal 2", "P", 6), Path::new("/l")).is_some());
}

#[test]
fn skips_tools_partial_installs_and_garbage() {
    let lib = Path::new("/lib");
    assert!(parse_manifest(&manifest("1493710", "Proton Experimental", "P", 4), lib).is_none());
    assert!(parse_manifest(&manifest("1628350", "Sniper", "S", 4), lib).is_none());
    assert!(
        parse_manifest(
            &manifest("1", "Steam Linux Runtime 4.0", "SteamLinuxRuntime_4", 4),
            lib
        )
        .is_none()
    );
    // Still downloading for the first time.
    assert!(parse_manifest(&manifest("70", "Half-Life", "Half-Life", 1026), lib).is_none());
    assert!(parse_manifest("", lib).is_none());
    assert!(parse_manifest("\"AppState\" { \"appid\" \"x1\" }", lib).is_none());
}

#[test]
fn scans_every_library_once() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    let second = dir.path().join("Second Drive");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    std::fs::create_dir_all(second.join("steamapps")).unwrap();
    let escaped = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        steam.join("steamapps/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} \"2\" {{ \"path\" \"{}\" }} }}",
            escaped(&steam),
            escaped(&second),
            escaped(&dir.path().join("unplugged"))
        ),
    )
    .unwrap();
    let write = |lib: &Path, id: &str, name: &str| {
        std::fs::write(
            lib.join(format!("steamapps/appmanifest_{id}.acf")),
            manifest(id, name, name, 4),
        )
        .unwrap();
    };
    write(&steam, "620", "Portal 2");
    write(&second, "400", "Portal");
    write(&second, "620", "Portal 2");
    write(&second, "228980", "Steamworks Common Redistributables");
    std::fs::write(second.join("steamapps/notes.txt"), "x").unwrap();

    let steam_only = [steam.clone()];
    assert_eq!(libraries(&steam_only), vec![steam.clone(), second.clone()]);
    let apps = installed_apps(&steam_only);
    let ids: Vec<&str> = apps.iter().map(|a| a.app_id.as_str()).collect();
    assert_eq!(ids, ["400", "620"]);
    assert_eq!(apps[0].install_path, second.join("steamapps/common/Portal"));
    assert!(installed_apps(&[dir.path().join("missing")]).is_empty());
}

/// The setting names a native Steam left behind; the Snap Steam that
/// runs lists a second drive. Its games are installed too.
#[test]
fn reads_the_libraries_of_every_steam_install() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let stale = home.join(".steam/steam");
    let snap = home.join("snap/steam/common/.local/share/Steam");
    let drive = home.join("hdd/SteamLibrary");
    for dir in [&stale, &snap, &drive] {
        std::fs::create_dir_all(dir.join("steamapps")).unwrap();
    }
    let escaped = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        snap.join("steamapps/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            escaped(&snap),
            escaped(&drive)
        ),
    )
    .unwrap();
    let write = |lib: &Path, id: &str, name: &str| {
        std::fs::create_dir_all(lib.join("steamapps/common").join(name)).unwrap();
        std::fs::write(
            lib.join(format!("steamapps/appmanifest_{id}.acf")),
            manifest(id, name, name, 4),
        )
        .unwrap();
    };
    write(&snap, "620", "Portal 2");
    write(&drive, "400", "Portal");
    // A manifest the half-finished move of Portal left in the stale
    // install, without the game's folder.
    std::fs::write(
        stale.join("steamapps/appmanifest_400.acf"),
        manifest("400", "Portal", "Portal", 4),
    )
    .unwrap();

    let installs = steam_installs(&stale, home);
    if cfg!(target_os = "linux") {
        assert_eq!(installs, [stale.clone(), snap.clone()]);
        let apps = installed_apps(&installs);
        let found: Vec<(&str, &Path)> = apps
            .iter()
            .map(|a| (a.app_id.as_str(), a.install_path.as_path()))
            .collect();
        assert_eq!(
            found,
            [
                ("400", drive.join("steamapps/common/Portal").as_path()),
                ("620", snap.join("steamapps/common/Portal 2").as_path()),
            ]
        );
    } else {
        // One Steam per computer elsewhere.
        assert_eq!(installs, std::slice::from_ref(&stale));
    }
    // Every install's libraries, each read once.
    let all = [stale.clone(), snap.clone(), snap.join("../Steam")];
    assert_eq!(
        libraries(&all),
        [stale.clone(), snap.clone(), drive.clone()]
    );
    let apps = installed_apps(&all);
    assert_eq!(
        apps[0].install_path,
        drive.join("steamapps/common/Portal"),
        "the copy with its folder wins over a leftover manifest"
    );
}

#[test]
fn reads_playtime_of_the_latest_user() {
    let text = r#"
"UserLocalConfigStore"
{
	"Software"
	{
		"valve"
		{
			"Steam"
			{
				"Apps"
				{
					"620" { "LastPlayed" "1700000000" "Playtime" "95" "Playtime2wks" "3" }
					"400" { "LastPlayed" "86400" "Playtime" "10" }
					"70" { "Playtime" "0" }
					"10" { "LastPlayed" "1700000000" }
				}
			}
		}
	}
}"#;
    let parsed = parse_local_config(text, plausibility_horizon());
    assert_eq!(parsed.playtime_minutes.len(), 2);
    assert_eq!(parsed.playtime_minutes["620"], 95);
    assert_eq!(parsed.playtime_minutes["400"], 10);
    assert_eq!(
        parsed.last_played,
        HashMap::from([("620".to_string(), 1_700_000_000)])
    );
    // An install or a first launch is activity, though not play.
    assert_eq!(
        parsed.last_activity,
        HashMap::from([
            ("620".to_string(), 1_700_000_000),
            ("10".to_string(), 1_700_000_000),
        ])
    );
    assert!(
        parse_local_config("garbage {", plausibility_horizon())
            .playtime_minutes
            .is_empty()
    );

    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("userdata/1234/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("localconfig.vdf"), text).unwrap();
    let cache = Mutex::new(LocalConfigCache::default());
    let latest = read_cached_for_accounts(&cache, dir.path(), &[]);
    assert_eq!(latest.playtime_minutes["620"], 95);
    assert_eq!(latest.last_activity["10"], 1_700_000_000);
    assert_eq!(cache.lock().parse_count(), 1);
    // Repeated reads of an unchanged file hit the cache without re-parsing.
    let again = read_cached_for_accounts(&cache, dir.path(), &[]);
    assert_eq!(again, latest);
    assert_eq!(cache.lock().parse_count(), 1);
    assert!(
        read_cached_for_accounts(&cache, &dir.path().join("none"), &[])
            .playtime_minutes
            .is_empty()
    );
    // The signed-in account's own file wins over the latest one.
    let own = dir.path().join("userdata/7/config");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(
        own.join("localconfig.vdf"),
        "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \"620\" { \"Playtime\" \"5\" } } } } } }",
    )
    .unwrap();
    let steamid = (STEAMID64_BASE + 7).to_string();
    assert_eq!(
        read_cached_for_accounts(&cache, dir.path(), std::slice::from_ref(&steamid))
            .playtime_minutes["620"],
        5
    );
    // Updating the file invalidates the cache entry.
    std::fs::write(
        own.join("localconfig.vdf"),
        "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \"620\" { \"Playtime\" \"123\" } } } } } }",
    )
    .unwrap();
    assert_eq!(
        read_cached_for_accounts(&cache, dir.path(), &[steamid]).playtime_minutes["620"],
        123
    );
    // Another user's file is never read for a signed-in account.
    let stranger = (STEAMID64_BASE + 8).to_string();
    assert!(
        read_cached_for_accounts(&cache, dir.path(), &[stranger])
            .playtime_minutes
            .is_empty()
    );
}

#[test]
fn finds_cached_art_in_both_layouts() {
    let icon = "0123456789abcdef0123456789abcdef01234567.jpg";
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("appcache/librarycache");
    // Older layout: files directly in the app's folder.
    std::fs::create_dir_all(cache.join("10")).unwrap();
    for name in [
        "library_600x900.jpg",
        "library_hero.jpg",
        "logo.png",
        "header.jpg",
    ] {
        std::fs::write(cache.join("10").join(name), "x").unwrap();
    }
    std::fs::write(cache.join("10").join(icon), "icon").unwrap();
    let old = local_art(dir.path(), "10");
    assert!(old.icon.unwrap().ends_with(icon));
    assert!(old.cover.unwrap().ends_with("10/library_600x900.jpg"));
    assert!(old.header.unwrap().ends_with("10/header.jpg"));
    assert!(old.hero.is_some() && old.logo.is_some());

    // Newer layout: one hashed folder per image.
    let app = cache.join("3393110");
    for (hash, name) in [
        ("145d", "library_capsule.jpg"),
        ("0f3e", "library_hero.jpg"),
        ("7d14", "library_header.jpg"),
        ("a2c3", "logo.png"),
    ] {
        std::fs::create_dir_all(app.join(hash)).unwrap();
        std::fs::write(app.join(hash).join(name), "x").unwrap();
    }
    let new = local_art(dir.path(), "3393110");
    assert!(new.cover.unwrap().ends_with("145d/library_capsule.jpg"));
    assert!(new.header.unwrap().ends_with("7d14/library_header.jpg"));
    assert!(new.hero.unwrap().ends_with("0f3e/library_hero.jpg"));
    assert!(new.logo.unwrap().ends_with("a2c3/logo.png"));

    assert_eq!(local_art(dir.path(), "1"), LocalArt::default());
}

#[test]
fn reads_the_persona_name() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("config")).unwrap();
    std::fs::write(
        dir.path().join("config/loginusers.vdf"),
        "\"users\" { \"76561197960265729\" { \"AccountName\" \"player\" \"PersonaName\" \"Player One\" } }",
    )
    .unwrap();
    assert_eq!(
        persona_name(dir.path(), "76561197960265729").as_deref(),
        Some("Player One")
    );
    assert!(persona_name(dir.path(), "1").is_none());
}

#[test]
fn detects_most_recent_steamid_with_newer_autologin_key() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("config")).unwrap();
    std::fs::write(
        dir.path().join("config/loginusers.vdf"),
        "\"users\" { \"76561198000000011\" { \"AutoLogin\" \"0\" } \"76561198000000012\" { \"AutoLogin\" \"1\" } }",
    )
    .unwrap();
    assert_eq!(
        most_recent_steamid(dir.path()).as_deref(),
        Some("76561198000000012")
    );
}

#[test]
fn detects_proton_windows_builds_without_platform_override() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path();
    let empty = HashMap::new();
    let parse_linux =
        |text: &str| parse_manifest_for(text, lib, HostPlatform::Linux, &empty, &[]).unwrap();

    // 1. SharedDepots referencing Steamworks Common Redistributables (228980).
    let with_redist = manifest("934700", "Dead Island 2", "Dead Island 2", 4).replace(
        "\"UserConfig\"",
        "\"SharedDepots\"\n\t{\n\t\t\"228988\"\t\t\"228980\"\n\t}\n\t\"UserConfig\"",
    );
    assert!(parse_linux(&with_redist).windows_build);
    assert!(
        !parse_manifest_for(&with_redist, lib, HostPlatform::Mac, &empty, &[])
            .unwrap()
            .windows_build
    );

    // 2. Initialized Proton prefix (compatdata/<id>/pfx), vs empty compatdata on Linux-native.
    std::fs::create_dir_all(lib.join("steamapps/compatdata/1222140/pfx")).unwrap();
    assert!(parse_linux(&manifest("1222140", "Detroit", "Detroit", 4)).windows_build);
    std::fs::create_dir_all(lib.join("steamapps/compatdata/570")).unwrap();
    assert!(!parse_linux(&manifest("570", "Dota 2", "dota 2 beta", 4)).windows_build);

    // 3. Unlaunched Windows-only game (no pfx, no 228980) with .exe in install folder.
    let win_dir = lib.join("steamapps/common/IndieWin");
    std::fs::create_dir_all(&win_dir).unwrap();
    std::fs::write(win_dir.join("Game.exe"), b"MZ").unwrap();
    assert!(parse_linux(&manifest("999001", "IndieWin", "IndieWin", 4)).windows_build);

    // 4. Native Linux game with .sh launcher or ELF binary is not classified as Windows.
    let linux_sh_dir = lib.join("steamapps/common/NativeSh");
    std::fs::create_dir_all(linux_sh_dir.join("game")).unwrap();
    std::fs::write(linux_sh_dir.join("game/run.sh"), b"#!/bin/sh\n").unwrap();
    assert!(!parse_linux(&manifest("999002", "NativeSh", "NativeSh", 4)).windows_build);

    let linux_elf_dir = lib.join("steamapps/common/NativeElf");
    std::fs::create_dir_all(&linux_elf_dir).unwrap();
    std::fs::write(linux_elf_dir.join("game_bin"), b"\x7fELF\x02\x01\x01\x00").unwrap();
    std::fs::write(linux_elf_dir.join("helper.exe"), b"MZ").unwrap();
    assert!(!parse_linux(&manifest("999003", "NativeElf", "NativeElf", 4)).windows_build);
}

#[test]
fn detects_proton_via_compat_tool_mapping_and_primary_steam_compatdata() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    let second = dir.path().join("SecondDrive");
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::create_dir_all(steam.join("steamapps/compatdata/300/pfx")).unwrap();
    std::fs::create_dir_all(second.join("steamapps")).unwrap();

    let escaped = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        steam.join("steamapps/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            escaped(&steam),
            escaped(&second),
        ),
    )
    .unwrap();
    std::fs::write(
        steam.join("config/config.vdf"),
        r#""InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"0"
					{
						"name"		"proton_experimental"
					}
					"100"
					{
						"name"		"GE-Proton10-4"
					}
					"200"
					{
						"name"		"SteamLinuxRuntime_sniper"
					}
					"201"
					{
						"name"		"steamlinuxruntime_scout"
					}
				}
			}
		}
	}
}
"#,
    )
    .unwrap();

    for (id, name) in [
        ("100", "ForcedProton"),
        ("200", "NativeSniper"),
        ("201", "NativeScout"),
        ("300", "SecondDrivePfx"),
    ] {
        std::fs::write(
            second.join(format!("steamapps/appmanifest_{id}.acf")),
            manifest(id, name, name, 4),
        )
        .unwrap();
    }

    let linux_apps = installed_apps_for(std::slice::from_ref(&steam), HostPlatform::Linux);
    let by_id = |id: &str| linux_apps.iter().find(|a| a.app_id == id).unwrap();
    assert!(by_id("100").windows_build, "forced Proton tool");
    assert!(
        !by_id("200").windows_build,
        "SteamLinuxRuntime_sniper is native Linux"
    );
    assert!(
        !by_id("201").windows_build,
        "lowercase steamlinuxruntime prefix is native Linux"
    );
    assert!(
        by_id("300").windows_build,
        "compatdata/300/pfx under primary steam_dir"
    );

    // On macOS and Windows, Proton detection never sets windows_build.
    for host in [HostPlatform::Mac, HostPlatform::Windows] {
        let apps = installed_apps_for(std::slice::from_ref(&steam), host);
        assert!(apps.iter().all(|a| !a.windows_build), "{host:?}");
    }
}

#[test]
fn discovers_games_from_config_libraryfolders_and_case_insensitive_manifests() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("C_Steam");
    let drive_d = dir.path().join("D_SteamLibrary");
    let drive_e = dir.path().join("E_SteamLibrary");
    let drive_f = dir.path().join("F_LegacyLibrary");
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    for lib in [&drive_d, &drive_e, &drive_f] {
        std::fs::create_dir_all(lib.join("steamapps")).unwrap();
    }

    let escaped = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    // Only `config/libraryfolders.vdf` lists D: and E:; `steamapps/libraryfolders.vdf` is absent.
    std::fs::write(
        steam.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\" {{ \"path\" \"{}\" }}\n\t\"1\" {{ \"path\" \"{}\" }}\n\t\"2\" {{ \"path\" \"{}\" }}\n}}\n",
            escaped(&steam),
            escaped(&drive_d),
            escaped(&drive_e),
        ),
    )
    .unwrap();
    // Legacy `config/config.vdf` lists F:.
    std::fs::write(
        steam.join("config/config.vdf"),
        format!(
            "\"InstallConfigStore\" {{ \"Software\" {{ \"Valve\" {{ \"Steam\" {{ \"BaseInstallFolder_1\" \"{}\" }} }} }} }}",
            escaped(&drive_f),
        ),
    )
    .unwrap();

    // Case-insensitive manifest filename on D:, standard on E: and F:.
    std::fs::write(
        drive_d.join("steamapps/AppManifest_620.ACF"),
        manifest("620", "Portal 2", "Portal 2", 4),
    )
    .unwrap();
    std::fs::write(
        drive_e.join("steamapps/appmanifest_400.acf"),
        manifest("400", "Portal", "Portal", 4),
    )
    .unwrap();
    std::fs::write(
        drive_f.join("steamapps/appmanifest_70.acf"),
        manifest("70", "Half-Life", "Half-Life", 4),
    )
    .unwrap();

    let installs = [steam.clone()];
    assert_eq!(
        libraries(&installs),
        vec![steam, drive_d.clone(), drive_e.clone(), drive_f.clone()]
    );

    let apps = installed_apps(&installs);
    let found: Vec<(&str, &Path)> = apps
        .iter()
        .map(|a| (a.app_id.as_str(), a.install_path.as_path()))
        .collect();
    assert_eq!(
        found,
        vec![
            ("400", drive_e.join("steamapps/common/Portal").as_path()),
            ("620", drive_d.join("steamapps/common/Portal 2").as_path()),
            ("70", drive_f.join("steamapps/common/Half-Life").as_path()),
        ]
    );
    assert_eq!(
        apps[1].manifest,
        drive_d.join("steamapps/AppManifest_620.ACF")
    );
}

#[test]
fn detects_linux_steam_installs_with_steamapps_before_libraryfolders_vdf_and_reads_config_vdf() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let default_steam = home.join(".steam/steam");
    let debian = home.join(".steam/debian-installation");
    let extra_drive = home.join("games/SteamLibrary");

    std::fs::create_dir_all(debian.join("steamapps")).unwrap();
    std::fs::create_dir_all(debian.join("config")).unwrap();
    std::fs::create_dir_all(extra_drive.join("steamapps")).unwrap();

    // Even before libraryfolders.vdf exists, Linux steam_installs includes
    // candidate dirs that already have a steamapps directory.
    let installs = steam_installs(&default_steam, home);
    if cfg!(target_os = "linux") {
        assert_eq!(installs, [default_steam.clone(), debian.clone()]);
    } else {
        assert_eq!(installs, std::slice::from_ref(&default_steam));
    }

    // config/libraryfolders.vdf is read in addition to steamapps/libraryfolders.vdf.
    let escaped = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        debian.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            escaped(&debian),
            escaped(&extra_drive)
        ),
    )
    .unwrap();
    let libs = libraries(std::slice::from_ref(&debian));
    assert_eq!(libs, vec![debian, extra_drive]);
}

#[test]
fn local_art_prefers_2x_hero_logo_and_header_variants() {
    let dir = tempfile::tempdir().unwrap();
    let app_cache = dir.path().join("appcache/librarycache/620");
    let nested = app_cache.join("abcd1234");
    std::fs::create_dir_all(&nested).unwrap();

    for name in [
        "library_600x900.jpg",
        "library_600x900_2x.jpg",
        "library_hero.jpg",
        "library_hero_2x.jpg",
        "logo.png",
        "library_logo_2x.png",
        "header.jpg",
        "library_header.jpg",
        "header_2x.jpg",
        "library_header_2x.jpg",
    ] {
        std::fs::write(nested.join(name), b"img").unwrap();
    }

    let art = local_art(dir.path(), "620");
    assert_eq!(art.cover, Some(nested.join("library_600x900_2x.jpg")));
    assert_eq!(art.hero, Some(nested.join("library_hero_2x.jpg")));
    assert_eq!(art.logo, Some(nested.join("library_logo_2x.png")));
    assert_eq!(art.header, Some(nested.join("library_header_2x.jpg")));

    std::fs::remove_file(nested.join("library_header_2x.jpg")).unwrap();
    let fallback = local_art(dir.path(), "620");
    assert_eq!(fallback.header, Some(nested.join("header_2x.jpg")));
}
