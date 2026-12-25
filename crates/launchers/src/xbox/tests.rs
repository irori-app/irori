use super::*;

const MICROSOFT: &str =
    "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US";

fn no_strings(_: &Identity, _: &str) -> Option<String> {
    None
}

pub(crate) fn gaming_root_bytes(folders: &[&str]) -> Vec<u8> {
    let mut bytes = GAMING_ROOT_MAGIC.to_vec();
    bytes.extend((folders.len() as u32).to_le_bytes());
    for f in folders {
        bytes.extend(f.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    bytes
}

pub(crate) const CONFIG: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Game configVersion="1">
  <Identity Name="Studio.SkyRacer" Publisher="CN=A4954634-DF4B-47C7-AB70-D3215D246AF1" Version="1.6.0.0"/>
  <MSAAppId>0000000000000000</MSAAppId>
  <TitleId>1A2B3C4D</TitleId>
  <StoreId>9NZTKMP36L8J</StoreId>
  <ExecutableList>
    <Executable Name="SkyRacer_Console.exe" TargetDeviceFamily="Scarlett" Id="Console"/>
    <Executable Name="SkyRacer_Debug.exe" TargetDeviceFamily="PC" IsDevOnly="true" Id="Debug"/>
    <Executable Name="SkyRacer.exe" TargetDeviceFamily="PC" Id="Game"/>
  </ExecutableList>
  <ShellVisuals DefaultDisplayName="Sky Racer: Tom &amp; Jerry's Cup"
    PublisherDisplayName="Example Studio"
    StoreLogo="StoreLogo.png"
    Square150x150Logo="Logo.png"
    Square44x44Logo="SmallLogo.png"
    Square480x480Logo="Logo480.png"
    Description="Race the clouds"
    SplashScreenImage="SplashScreen.png"/>
</Game>"#;

pub(crate) const MANIFEST: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10">
  <Identity Name="Studio.SkyRacer" Publisher="CN=A4954634-DF4B-47C7-AB70-D3215D246AF1"
            Version="1.6.0.0" ProcessorArchitecture="x64"/>
  <Properties>
    <DisplayName>ms-resource:AppDisplayName</DisplayName>
    <PublisherDisplayName>Example Studio</PublisherDisplayName>
    <Logo>StoreLogo.png</Logo>
  </Properties>
  <Applications>
    <Application Id="Game" Executable="gamelaunchhelper.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="ms-resource:AppDisplayName" Square150x150Logo="Logo.png"
          Square44x44Logo="SmallLogo.png" Description="Sky Racer" BackgroundColor="#000000">
        <uap:DefaultTile Wide310x150Logo="WideLogo.png"/>
        <uap:SplashScreen Image="SplashScreen.png"/>
      </uap:VisualElements>
    </Application>
  </Applications>
</Package>"##;

const UWP_MANIFEST: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10">
  <Identity Name="Microsoft.MicrosoftSolitaireCollection" Publisher="CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US" Version="4.12.0.0"/>
  <Properties>
    <DisplayName>ms-resource:Resources/AppStoreName</DisplayName>
    <PublisherDisplayName>Microsoft Studios</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Applications>
    <Application Id="App" Executable="Solitaire.exe">
      <uap:VisualElements DisplayName="ms-resource:AppTitle" Square150x150Logo="Assets\Tile.png" Square44x44Logo="Assets\Icon.png">
        <uap:DefaultTile Square310x310Logo="Assets\LargeTile.png"/>
      </uap:VisualElements>
    </Application>
  </Applications>
</Package>"#;

const MINECRAFT_UWP_MANIFEST: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10">
  <Identity Name="Microsoft.MinecraftUWP" Publisher="CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US" Version="1.21.4401.0"/>
  <Properties>
    <DisplayName>Minecraft</DisplayName>
    <PublisherDisplayName>Mojang</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Applications>
    <Application Id="App" Executable="Minecraft.Windows.exe">
      <uap:VisualElements DisplayName="Minecraft" Square150x150Logo="Assets\Tile.png" Square44x44Logo="Assets\Icon.png"/>
    </Application>
    <Application Id="HiddenHelper" Executable="Helper.exe">
      <uap:VisualElements DisplayName="Helper" AppListEntry="none"/>
    </Application>
  </Applications>
</Package>"#;

#[test]
fn reads_gaming_roots() {
    let bytes = gaming_root_bytes(&["XboxGames"]);
    // The size Windows reports for the default file.
    assert_eq!(bytes.len(), 28);
    assert_eq!(parse_gaming_root(&bytes).unwrap(), ["XboxGames"]);
    assert_eq!(
        parse_gaming_root(&gaming_root_bytes(&["XboxGames", r"Games\Xbox"])).unwrap(),
        ["XboxGames", r"Games\Xbox"]
    );
    // The count limits the entries; trailing garbage is ignored.
    let mut extra = gaming_root_bytes(&["XboxGames"]);
    extra.extend("Other".encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(parse_gaming_root(&extra).unwrap(), ["XboxGames"]);
    assert!(parse_gaming_root(b"XXXX\x01\0\0\0").is_err());
    assert!(parse_gaming_root(b"RGBX\x01").is_err());

    let drive = Path::new("/d");
    assert_eq!(
        gaming_folder(drive, "XboxGames"),
        Some(PathBuf::from("/d/XboxGames"))
    );
    assert_eq!(
        gaming_folder(drive, r"D:\Games\Xbox\"),
        Some(PathBuf::from("/d/Games/Xbox"))
    );
    assert_eq!(gaming_folder(drive, r"..\Windows"), None);
    assert_eq!(gaming_folder(drive, r"a\C:\b"), None);
    assert_eq!(gaming_folder(drive, r"\"), None);
}

#[test]
fn derives_package_family_names() {
    assert_eq!(publisher_id(MICROSOFT), "8wekyb3d8bbwe");
    assert_eq!(
        family_name("Microsoft.GamingApp", MICROSOFT),
        XBOX_APP_FAMILY
    );
    let full = PackageFullName::parse(
        "Microsoft.MicrosoftSolitaireCollection_4.12.0.0_x64__8wekyb3d8bbwe",
    )
    .unwrap();
    assert_eq!(full.version, "4.12.0.0");
    assert_eq!(full.architecture, "x64");
    assert_eq!(full.resource_id, "");
    assert_eq!(
        full.family_name(),
        "Microsoft.MicrosoftSolitaireCollection_8wekyb3d8bbwe"
    );
    assert_eq!(PackageFullName::parse("Name_1.0_x64_8wekyb3d8bbwe"), None);
    assert_eq!(PackageFullName::parse("a_b_c_d_short"), None);
}

#[test]
fn reads_game_configs() {
    let c = parse_game_config(CONFIG.as_bytes()).unwrap();
    assert_eq!(c.identity.name, "Studio.SkyRacer");
    assert_eq!(c.identity.version, "1.6.0.0");
    assert_eq!(c.store_id.as_deref(), Some("9NZTKMP36L8J"));
    assert_eq!(c.title_id.as_deref(), Some("1A2B3C4D"));
    assert_eq!(
        c.display_name.as_deref(),
        Some("Sky Racer: Tom & Jerry's Cup")
    );
    assert_eq!(c.executables.len(), 3);
    assert!(c.executables[1].dev_only);
    assert!(!c.executables[0].is_pc_game() && !c.executables[1].is_pc_game());
    assert!(c.executables[2].is_pc_game());
    assert_eq!(c.square480.as_deref(), Some("Logo480.png"));
    assert_eq!(c.splash.as_deref(), Some("SplashScreen.png"));
    assert!(parse_game_config(b"<Package/>").is_err());
    assert!(parse_game_config(b"<Game><Identity").is_err());
}

#[test]
fn reads_appx_manifests() {
    let m = parse_appx_manifest(MANIFEST.as_bytes()).unwrap();
    assert_eq!(m.identity.name, "Studio.SkyRacer");
    assert_eq!(
        m.display_name.as_deref(),
        Some("ms-resource:AppDisplayName")
    );
    assert_eq!(m.publisher_display_name.as_deref(), Some("Example Studio"));
    assert!(!m.is_framework);
    let app = &m.applications[0];
    assert_eq!(app.id, "Game");
    assert_eq!(app.executable.as_deref(), Some("gamelaunchhelper.exe"));
    assert_eq!(app.square44.as_deref(), Some("SmallLogo.png"));
    assert_eq!(app.wide310.as_deref(), Some("WideLogo.png"));
    assert_eq!(app.splash.as_deref(), Some("SplashScreen.png"));

    let uwp = parse_appx_manifest(UWP_MANIFEST.as_bytes()).unwrap();
    assert_eq!(
        uwp.identity.family_name(),
        "Microsoft.MicrosoftSolitaireCollection_8wekyb3d8bbwe"
    );
    assert_eq!(
        uwp.applications[0].square310.as_deref(),
        Some(r"Assets\LargeTile.png")
    );

    let mc = parse_appx_manifest(MINECRAFT_UWP_MANIFEST.as_bytes()).unwrap();
    assert_eq!(mc.applications.len(), 2);
    assert_eq!(mc.applications[0].app_list_entry, None);
    assert_eq!(mc.applications[1].app_list_entry.as_deref(), Some("none"));

    let framework = parse_appx_manifest(
        br#"<Package><Identity Name="Microsoft.VCLibs.140.00" Publisher="CN=Microsoft"/>
            <Properties><Framework>true</Framework></Properties></Package>"#,
    )
    .unwrap();
    assert!(framework.is_framework && framework.applications.is_empty());
    assert!(parse_appx_manifest(b"<Package><Properties/></Package>").is_err());

    // Manifests written as UTF-16 with a byte-order mark read the same.
    let utf16: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(MANIFEST.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    assert_eq!(parse_appx_manifest(&utf16).unwrap(), m);
}

#[test]
fn resolves_resource_addresses() {
    assert!(is_resource_ref("ms-resource:AppName"));
    assert!(is_resource_ref("MS-RESOURCE:AppName"));
    assert!(!is_resource_ref("Halo"));
    assert_eq!(
        resource_uri("Pkg.Name", "ms-resource:AppName").as_deref(),
        Some("ms-resource://Pkg.Name/Resources/AppName")
    );
    assert_eq!(
        resource_uri("Pkg.Name", "ms-resource:Resources/AppStoreName").as_deref(),
        Some("ms-resource://Pkg.Name/Resources/AppStoreName")
    );
    assert_eq!(
        resource_uri("Pkg.Name", "ms-resource:/Strings/Title").as_deref(),
        Some("ms-resource://Pkg.Name/Strings/Title")
    );
    assert_eq!(
        resource_uri("Pkg.Name", "ms-resource://Other/Resources/X").as_deref(),
        Some("ms-resource://Other/Resources/X")
    );
    assert_eq!(resource_uri("Pkg.Name", "Halo"), None);
    assert_eq!(
        parse_indirect_string(
            "@{Pkg.Name_1.0.0.0_x64__8wekyb3d8bbwe? ms-resource://Pkg.Name/Resources/AppName}"
        ),
        Some((
            "Pkg.Name_1.0.0.0_x64__8wekyb3d8bbwe".into(),
            "ms-resource://Pkg.Name/Resources/AppName".into()
        ))
    );
    assert_eq!(parse_indirect_string("Pkg"), None);
}

#[test]
fn picks_the_largest_asset() {
    let files: Vec<String> = [
        "StoreLogo.png",
        "StoreLogo.scale-100.png",
        "StoreLogo.scale-400.png",
        "StoreLogo.scale-200.png",
        "StoreLogo.scale-400_contrast-black.png",
        "Icon.targetsize-48.png",
        "Icon.targetsize-256_altform-unplated.png",
        "Icon.png",
        "Other.scale-400.png",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
        best_asset(r"Assets\StoreLogo.png", &files).as_deref(),
        Some("Assets/StoreLogo.scale-400.png")
    );
    assert_eq!(
        best_asset("Icon.png", &files).as_deref(),
        Some("Icon.targetsize-256_altform-unplated.png")
    );
    assert_eq!(
        best_asset("Plain.png", &["plain.PNG".to_string()]).as_deref(),
        Some("plain.PNG")
    );
    assert_eq!(best_asset("Missing.png", &files), None);
    assert_eq!(best_asset("NoExtension", &files), None);
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
}

#[test]
fn games_come_from_config_and_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for f in [
        "Logo480.png",
        "SplashScreen.png",
        "SmallLogo.scale-200.png",
        "SmallLogo.png",
    ] {
        write(&dir.join(f), b"png");
    }
    let config = parse_game_config(CONFIG.as_bytes()).unwrap();
    let manifest = parse_appx_manifest(MANIFEST.as_bytes()).unwrap();
    let game = game_from_package(
        dir,
        Some(&manifest),
        Some(&config),
        Source::GamingRoot,
        Some("Sky Racer"),
        &no_strings,
    )
    .unwrap();
    assert_eq!(game.title, "Sky Racer: Tom & Jerry's Cup");
    assert_eq!(game.publisher.as_deref(), Some("Example Studio"));
    assert_eq!(game.app_id, "Game");
    assert_eq!(game.executable.as_deref(), Some("SkyRacer.exe"));
    assert_eq!(game.store_id.as_deref(), Some("9NZTKMP36L8J"));
    assert_eq!(game.version.as_deref(), Some("1.6.0.0"));
    let family = family_name("Studio.SkyRacer", "CN=A4954634-DF4B-47C7-AB70-D3215D246AF1");
    assert_eq!(game.family_name, family);
    assert_eq!(game.app_name(), format!("xbox:{family}"));
    assert_eq!(
        game.launch_uri(),
        format!("shell:AppsFolder\\{family}!Game")
    );
    assert_eq!(
        game.store_link(),
        "ms-windows-store://pdp/?ProductId=9NZTKMP36L8J"
    );
    assert_eq!(
        game.store_web_url().as_deref(),
        Some("https://apps.microsoft.com/detail/9NZTKMP36L8J")
    );
    assert_eq!(game.art.square, Some(dir.join("Logo480.png")));
    assert_eq!(game.art.wide, Some(dir.join("SplashScreen.png")));
    assert_eq!(game.art.icon, Some(dir.join("SmallLogo.scale-200.png")));

    let resolve = |i: &Identity, r: &str| {
        (i.name == "Studio.SkyRacer" && r == "ms-resource:AppDisplayName")
            .then(|| "Sky Racer Deluxe".to_string())
    };
    let from_manifest = game_from_package(
        dir,
        Some(&manifest),
        None,
        Source::GamingRoot,
        Some("Folder"),
        &resolve,
    )
    .unwrap();
    assert_eq!(from_manifest.title, "Sky Racer Deluxe");
    assert_eq!(
        from_manifest.executable.as_deref(),
        Some("gamelaunchhelper.exe")
    );
    assert_eq!(from_manifest.store_id, None);
    assert!(
        from_manifest
            .store_link()
            .ends_with(&format!("?PFN={family}"))
    );
    let untitled = game_from_package(
        dir,
        Some(&manifest),
        None,
        Source::GamingRoot,
        Some("Folder"),
        &no_strings,
    )
    .unwrap();
    assert_eq!(untitled.title, "Folder");

    let config_only =
        game_from_package(dir, None, Some(&config), Source::Other, None, &no_strings).unwrap();
    assert_eq!(config_only.app_id, "Game");
}

#[test]
fn ordinary_apps_dlc_and_the_platform_are_not_games() {
    let dir = Path::new("/nonexistent");
    let uwp = parse_appx_manifest(UWP_MANIFEST.as_bytes()).unwrap();
    assert_eq!(
        game_from_package(dir, Some(&uwp), None, Source::Other, None, &no_strings),
        None
    );
    let listed = game_from_package(
        dir,
        Some(&uwp),
        None,
        Source::GamingServices,
        None,
        &no_strings,
    )
    .unwrap();
    assert_eq!(listed.title, "Microsoft.MicrosoftSolitaireCollection");
    assert_eq!(listed.publisher.as_deref(), Some("Microsoft Studios"));
    assert_eq!(listed.app_id, "App");

    let mut dlc = uwp.clone();
    dlc.applications.clear();
    assert_eq!(
        game_from_package(
            dir,
            Some(&dlc),
            None,
            Source::GamingServices,
            None,
            &no_strings
        ),
        None
    );
    let mut app = uwp.clone();
    app.identity.name = "Microsoft.GamingApp".into();
    assert_eq!(
        game_from_package(
            dir,
            Some(&app),
            None,
            Source::GamingServices,
            None,
            &no_strings
        ),
        None
    );
    let console = parse_game_config(
        br#"<Game configVersion="1"><Identity Name="A.B" Publisher="CN=X" Version="1.0.0.0"/>
            <ExecutableList><Executable Name="b.exe" TargetDeviceFamily="Scarlett"/></ExecutableList></Game>"#,
    )
    .unwrap();
    assert_eq!(
        game_from_package(
            dir,
            None,
            Some(&console),
            Source::GamingRoot,
            None,
            &no_strings
        ),
        None
    );
}

#[test]
fn scans_gaming_roots_and_package_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let drive = tmp.path().join("D");
    write(&drive.join(GAMING_ROOT), &gaming_root_bytes(&["XboxGames"]));
    let games = drive.join("XboxGames");
    let sky = games.join("Sky Racer/Content");
    write(&sky.join("MicrosoftGame.config"), CONFIG.as_bytes());
    write(&sky.join("appxmanifest.xml"), MANIFEST.as_bytes());
    write(&sky.join("SkyRacer.exe"), b"MZ0123456789");
    fs::create_dir_all(games.join("Downloading/Content")).unwrap();
    fs::create_dir_all(games.join("GameSave")).unwrap();
    write(
        &games.join("Broken/Content/MicrosoftGame.config"),
        b"<Game><Identity",
    );

    let other = tmp.path().join("E");
    fs::create_dir_all(&other).unwrap();

    let scan = scan_gaming_roots(&[drive.clone(), other], &no_strings);
    assert_eq!(scan.games.len(), 1, "{:?}", scan.warnings);
    assert_eq!(scan.games[0].install_dir, sky);
    assert_eq!(scan.warnings.len(), 1);
    assert!(scan.warnings[0].contains("Broken"), "{:?}", scan.warnings);
    assert_eq!(
        folder_size(&sky),
        (CONFIG.len() + MANIFEST.len() + 12) as u64
    );
    write(&games.join("Sky Racer/Shaders/cache.bin"), b"0123");
    assert_eq!(game_folder(&sky), games.join("Sky Racer"));
    assert_eq!(
        game_size(&sky),
        (CONFIG.len() + MANIFEST.len() + 12 + 4) as u64
    );

    let uwp = tmp.path().join("WindowsApps/Solitaire");
    write(&uwp.join("AppxManifest.xml"), UWP_MANIFEST.as_bytes());
    let listed = scan_packages(&[uwp, tmp.path().join("gone")], &no_strings);
    assert_eq!(listed.games.len(), 1);
    assert!(listed.warnings.is_empty());

    let mut merged = XboxScan::default();
    let mut seen = HashSet::new();
    scan_gaming_roots_into(&mut merged, &mut seen, &[drive], &no_strings);
    scan_packages_into(
        &mut merged,
        &mut seen,
        std::slice::from_ref(&sky),
        &no_strings,
    );
    assert_eq!(merged.games.len(), 1);
}

#[test]
fn validates_aumids_strictly() {
    assert!(validate_aumid("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App"));
    assert!(validate_aumid(
        "Microsoft.624F8B84B80_8wekyb3d8bbwe!ForzaHorizon5"
    ));
    assert!(validate_aumid("Studio.Sky-Racer_0123456789abc!Game_1.0"));
    assert!(!validate_aumid(""));
    assert!(!validate_aumid("NoBangHere_8wekyb3d8bbwe"));
    assert!(!validate_aumid("Microsoft.MinecraftUWP_8wekyb3d8bbwe!"));
    assert!(!validate_aumid("!App"));
    assert!(!validate_aumid(
        "Microsoft.MinecraftUWP_8wekyb3d8bbwe!App!Extra"
    ));
    // Publisher ID must be 13 Crockford base32 characters (no i, l, o, u).
    assert!(!validate_aumid("Microsoft.MinecraftUWP_short!App"));
    assert!(!validate_aumid("Microsoft.MinecraftUWP_8wekyb3d8bbwi!App"));
    // Reject whitespace, quotes, slashes, and shell metacharacters.
    assert!(!validate_aumid(
        "Microsoft.MinecraftUWP_8wekyb3d8bbwe!App & calc"
    ));
    assert!(!validate_aumid(
        "Microsoft.MinecraftUWP_8wekyb3d8bbwe!App\"calc"
    ));
    assert!(!validate_aumid(
        "Microsoft.MinecraftUWP_8wekyb3d8bbwe!..\\App"
    ));
}

#[test]
fn scans_general_store_apps_filters_system_and_sorts_games_first() {
    let tmp = tempfile::tempdir().unwrap();
    let drive = tmp.path().join("D");
    write(&drive.join(GAMING_ROOT), &gaming_root_bytes(&["XboxGames"]));
    let sky = drive.join("XboxGames/Sky Racer/Content");
    write(&sky.join("MicrosoftGame.config"), CONFIG.as_bytes());
    write(&sky.join("AppxManifest.xml"), MANIFEST.as_bytes());

    let mc = tmp.path().join("WindowsApps/Minecraft");
    write(
        &mc.join("AppxManifest.xml"),
        MINECRAFT_UWP_MANIFEST.as_bytes(),
    );

    let calc = tmp.path().join("WindowsApps/Calc");
    write(
        &calc.join("AppxManifest.xml"),
        br#"<Package><Identity Name="Microsoft.WindowsCalculator" Publisher="CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US" Version="11.0.0.0"/>
            <Applications><Application Id="App" Executable="CalculatorApp.exe">
              <uap:VisualElements DisplayName="Calculator"/>
            </Application></Applications></Package>"#,
    );

    // Duplicate of Sky Racer in user_package_dirs should keep the gaming-root
    // game entry (with `is_game = true` and `store_id`).
    let found = scan_store_apps(&[drive], &[], &[mc.clone(), calc, sky.clone()], &no_strings);
    assert_eq!(found.len(), 2, "{found:?}");

    // Detected game (`Sky Racer`) sorts before non-GamingServices UWP (`Minecraft`)
    // even though "Minecraft" precedes "Sky Racer" alphabetically.
    assert!(found[0].is_game);
    assert_eq!(found[0].title, "Sky Racer: Tom & Jerry's Cup");
    assert_eq!(found[0].store_id.as_deref(), Some("9NZTKMP36L8J"));

    assert!(!found[1].is_game);
    assert_eq!(found[1].title, "Minecraft");
    assert_eq!(found[1].aumid, "Microsoft.MinecraftUWP_8wekyb3d8bbwe!App");
    assert_eq!(
        found[1].executable.as_deref(),
        Some("Minecraft.Windows.exe")
    );
    assert_eq!(
        found[1].launch_uri(),
        "shell:AppsFolder\\Microsoft.MinecraftUWP_8wekyb3d8bbwe!App"
    );
}

#[test]
fn a_package_outside_the_gaming_layout_is_its_own_folder() {
    let uwp = Path::new("/WindowsApps/Solitaire");
    assert_eq!(game_folder(uwp), uwp);
    assert_eq!(game_folder(Path::new("/Content")), Path::new("/Content"));
    assert_eq!(
        game_folder(Path::new("/XboxGames/Halo/content")),
        Path::new("/XboxGames/Halo")
    );
}

#[cfg(not(windows))]
#[test]
fn finds_nothing_outside_windows() {
    assert_eq!(scan_windows(), XboxScan::default());
    assert!(scan_store_apps_windows().is_empty());
    assert!(gaming_root_folders_windows().is_empty());
}
