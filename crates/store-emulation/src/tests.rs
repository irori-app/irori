use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{
    AppSettings, GameSettings, LaunchEnvironment, LaunchRequest, OpContext, RemoveArgs, Store,
};
use irori_engines::{BiosMissing, EngineMissing};
use once_cell::sync::Lazy;

use super::*;

static ROOT: Lazy<tempfile::TempDir> = Lazy::new(|| {
    let dir = tempfile::tempdir().expect("temp dir");
    Paths::init(Paths::under(dir.path()));
    dir
});

/// Serializes tests in this binary that mutate process-global `irori_engines`
/// state (`bios-index.json`, `engines.json`, or `overrides/` + `reload()`).
static ENGINE_STATE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A fresh folder under the test root, with Paths pointing there.
pub(crate) fn test_dir(name: &str) -> PathBuf {
    let root = ROOT.path();
    assert!(Paths::get().config.starts_with(root));
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A shared fake `dosbox-staging` binary under the test root so parallel tests
/// never race over `engines.json`.
pub(crate) fn test_dosbox() -> PathBuf {
    static BIN: Lazy<PathBuf> = Lazy::new(|| register_fake_engine("dosbox-staging", "dosbox"));
    BIN.clone()
}

pub(crate) fn test_dosbox_x() -> PathBuf {
    static BIN: Lazy<PathBuf> = Lazy::new(|| register_fake_engine("dosbox-x", "dosbox-x"));
    BIN.clone()
}

pub(crate) fn test_86box() -> PathBuf {
    static BIN: Lazy<PathBuf> = Lazy::new(|| register_fake_engine("86box", "86Box"));
    BIN.clone()
}

pub(crate) fn test_gsplus() -> PathBuf {
    static BIN: Lazy<PathBuf> = Lazy::new(|| register_fake_engine("gsplus", "gsplus"));
    BIN.clone()
}

pub(crate) fn test_dreamm() -> PathBuf {
    static BIN: Lazy<PathBuf> = Lazy::new(|| register_fake_engine("dreamm", "dreamm"));
    BIN.clone()
}

pub(crate) fn test_gargoyle() -> PathBuf {
    static BIN: Lazy<PathBuf> = Lazy::new(|| register_fake_engine("gargoyle", "gargoyle"));
    BIN.clone()
}

fn register_fake_engine(id: &str, bin_name: &str) -> PathBuf {
    let bin = test_dir("shared-engines").join(bin_name);
    touch(&bin, b"#!/bin/sh");
    irori_engines::install::set_custom(id, Some(&bin)).unwrap();
    bin
}

fn touch(path: &std::path::Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn store(dir: &std::path::Path, app: AppSettings) -> Arc<EmulationStore> {
    let app = Arc::new(app);
    EmulationStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    )
}

fn request(settings: GameSettings, dir: &std::path::Path) -> LaunchRequest {
    LaunchRequest {
        settings,
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.join("game.log"),
    }
}

#[tokio::test]
async fn scans_folders_and_remembers_removals() {
    let dir = test_dir("scan");
    let roms = dir.join("roms");
    touch(
        &roms.join("SNES/Super Metroid (Japan, USA) (En,Ja).sfc"),
        b"x",
    );
    touch(&roms.join("GBA/Golden Sun (USA).gba"), b"x");
    let app = AppSettings {
        rom_folders: vec![roms.display().to_string()],
        ..Default::default()
    };
    let s = store(&dir, app.clone());
    s.init().await.unwrap();
    assert!(s.games().is_empty());
    s.refresh(false).await.unwrap();
    let games = s.games();
    assert_eq!(games.len(), 2);
    let metroid = games.iter().find(|g| g.title == "Super Metroid").unwrap();
    assert_eq!(metroid.system.as_deref(), Some("snes"));
    assert_eq!(metroid.tags, ["Japan, USA"]);
    assert!(metroid.is_installed);
    assert_eq!(metroid.runner(), Runner::Emulation);
    let art = metroid.art_cover.as_deref().unwrap();
    assert!(art.starts_with(
        "https://thumbnails.libretro.com/Nintendo%20-%20Super%20Nintendo%20Entertainment%20System/Named_Boxarts/"
    ));
    assert!(s.is_available(&metroid.app_name).await);

    // Removing keeps the file and survives a rescan and a restart.
    s.uninstall(&metroid.app_name, RemoveArgs::default())
        .await
        .unwrap();
    assert!(
        roms.join("SNES/Super Metroid (Japan, USA) (En,Ja).sfc")
            .exists()
    );
    s.refresh(false).await.unwrap();
    assert_eq!(s.games().len(), 1);
    let again = store(&dir, app);
    again.init().await.unwrap();
    assert_eq!(again.games().len(), 1);
}

#[tokio::test]
async fn launches_with_the_chosen_emulator_and_checks_bios() {
    let _guard = ENGINE_STATE_LOCK.lock().await;
    let dir = test_dir("launch");
    let roms = dir.join("roms");
    touch(&roms.join("DOS/Keen/KEEN1.EXE"), b"MZ");
    touch(&roms.join("PS1/Game (USA).chd"), b"x");
    let dosbox = test_dosbox();
    let duck_dir = dir.join("managed/duckstation/1.0");
    let duck = duck_dir.join("duckstation");
    touch(&duck, b"#!/bin/sh");
    let override_path = irori_engines::dirs::overrides().join("duckstation.json");
    touch(
        &override_path,
        br#"{"biosDir": {"linux": "{engine_dir}/bios", "macos": "{engine_dir}/bios"}}"#,
    );
    irori_engines::reload();
    irori_engines::state::update(|s| {
        s.managed.insert(
            "duckstation".into(),
            vec![irori_engines::state::ManagedInstall {
                version: "1.0".into(),
                dir: duck_dir.clone(),
                program: duck.clone(),
                size: 1,
                installed_at: String::new(),
                url: String::new(),
            }],
        );
        s.preferred
            .insert("duckstation".into(), "managed:1.0".into());
    })
    .unwrap();
    let bios_dir = dir.join("bios");
    std::fs::create_dir_all(&bios_dir).unwrap();
    let app = AppSettings {
        rom_folders: vec![roms.display().to_string()],
        bios_folder: bios_dir.display().to_string(),
        ..Default::default()
    };
    let s = store(&dir, app);
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();
    let keen = s.games().into_iter().find(|g| g.title == "Keen").unwrap();
    let plan = s
        .launch(
            &keen.app_name,
            &request(GameSettings::default(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(plan.command.program, dosbox);
    assert!(
        plan.command
            .args
            .iter()
            .any(|a| a.to_string_lossy().ends_with("KEEN1.EXE"))
    );

    // PS1 needs a BIOS: without one the launch says so, typed.
    let ps1 = s.games().into_iter().find(|g| g.title == "Game").unwrap();
    let err = s
        .launch(
            &ps1.app_name,
            &request(GameSettings::default(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap_err();
    let missing = BiosMissing::of(&err).expect("typed BIOS error");
    assert_eq!(missing.system, "psx");
    assert!(missing.files.contains(&"scph5501.bin".to_string()));

    // A file with the expected name is used even when its digest is unknown.
    touch(&bios_dir.join("scph5501.bin"), b"dump");
    irori_engines::bios::scan(&bios_dir, &irori_engines::bios::BiosIndex::default()).unwrap();
    let plan = s
        .launch(
            &ps1.app_name,
            &request(GameSettings::default(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(plan.command.program, duck);

    // A game pinned to a version that is gone fails with a typed error.
    let pinned = GameSettings {
        engine_version: "managed:0.1".into(),
        ..Default::default()
    };
    let err = s
        .launch(&ps1.app_name, &request(pinned, &dir), OpContext::detached())
        .await
        .unwrap_err();
    assert_eq!(
        EngineMissing::of(&err)
            .and_then(|m| m.pinned.clone())
            .as_deref(),
        Some("0.1")
    );
    let _ = std::fs::remove_file(&override_path);
    irori_engines::reload();
}

#[tokio::test]
async fn adds_games_outside_the_folders() {
    let dir = test_dir("add");
    let rom = dir.join("elsewhere/Kirby's Dream Land (USA, Europe).gb");
    touch(&rom, b"x");
    let keen = dir.join("elsewhere/Keen");
    touch(&keen.join("KEEN4E.EXE"), b"MZ");
    let s = store(&dir, AppSettings::default());
    s.init().await.unwrap();
    let id = s.add_game(&rom, None, None).await.unwrap();
    let game = s.game(&id.app_name).unwrap();
    assert_eq!(game.title, "Kirby's Dream Land");
    assert_eq!(game.system.as_deref(), Some("gb"));
    // Folders need their system; DOS folders get their program.
    assert!(s.add_game(&keen, None, None).await.is_err());
    let keen_id = s
        .add_game(&keen, Some("dos"), Some("Commander Keen 4".into()))
        .await
        .unwrap();
    assert!(
        s.entry(&keen_id.app_name)
            .unwrap()
            .path
            .ends_with("KEEN4E.EXE")
    );
    // Adding twice keeps one entry; a rescan keeps added games.
    s.add_game(&rom, None, None).await.unwrap();
    s.refresh(false).await.unwrap();
    assert_eq!(s.games().len(), 2);
    // Removing an added game forgets it.
    s.uninstall(&id.app_name, RemoveArgs::default())
        .await
        .unwrap();
    assert_eq!(s.games().len(), 1);
    let again = store(&dir, AppSettings::default());
    again.init().await.unwrap();
    assert_eq!(again.games().len(), 1);
}

/// LaunchBox's database as served: a zip holding `Metadata.xml`.
fn launchbox_archive(xml: &str) -> Vec<u8> {
    use std::io::Write as _;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        w.start_file("Metadata.xml", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(xml.as_bytes()).unwrap();
        w.finish().unwrap();
    }
    buf.into_inner()
}

const LAUNCHBOX_XML: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Name>Super Mario Bros. 3</Name>
    <DatabaseID>10</DatabaseID>
    <Platform>Nintendo Entertainment System</Platform>
  </Game>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>us-box.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>eu-box.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>Europe</Region>
  </GameImage>
</LaunchBox>"#;

/// The game titled `title` once its cover is `cover`, waiting for the
/// background download and lookup.
async fn cover_of(s: &EmulationStore, title: &str, cover: &str) -> Arc<GameInfo> {
    for _ in 0..200 {
        if let Some(g) = s.games().into_iter().find(|g| g.title == title)
            && g.art_cover.as_deref() == Some(cover)
        {
            return g;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("{title} never got {cover}: {:?}", s.games());
}

#[tokio::test]
async fn covers_are_launchboxs_box_of_the_games_region() {
    use irori_depot::test_server::{Resp, TestServer};
    let dir = test_dir("launchbox");
    let roms = dir.join("roms");
    touch(
        &roms.join("NES/Super Mario Bros. 3 (Europe).nes"),
        b"NES\x1a",
    );
    touch(&roms.join("NES/Homebrew Quest (World).nes"), b"NES\x1a");
    let body = launchbox_archive(LAUNCHBOX_XML);
    let server = TestServer::start(move |_| Resp {
        status: 200,
        body: body.clone(),
        ..Default::default()
    });
    let app = Arc::new(AppSettings {
        rom_folders: vec![roms.display().to_string()],
        launchbox: true,
        ..Default::default()
    });
    let make = || {
        let app = app.clone();
        EmulationStore::with_parts(
            EventBus::new(),
            Arc::new(move || app.clone()),
            dir.join("config"),
            dir.join("cache"),
            Some(server.url("/Metadata.zip")),
        )
    };
    let s = make();
    s.init().await.unwrap();
    // Nothing is downloaded while the library is empty.
    assert!(server.requests().is_empty());
    assert_eq!(s.launchbox_status(), LaunchBoxStatus::Missing);

    // Once it has games, the database comes on its own.
    s.refresh(false).await.unwrap();
    let mario = cover_of(
        &s,
        "Super Mario Bros. 3",
        "https://images.launchbox-app.com/eu-box.jpg",
    )
    .await;
    assert_eq!(s.launchbox_status(), LaunchBoxStatus::Ready);
    // A game LaunchBox doesn't have keeps libretro's thumbnail.
    let other = s
        .games()
        .into_iter()
        .find(|g| g.title == "Homebrew Quest")
        .unwrap();
    assert!(
        other
            .art_cover
            .as_deref()
            .unwrap()
            .starts_with("https://thumbnails.libretro.com/")
    );

    // The picker gets every box, the game's region first.
    let game = s.launchbox_game(&mario.app_name).unwrap();
    let files: Vec<&str> = game.boxes.iter().map(|b| b.file.as_str()).collect();
    assert_eq!(files, ["eu-box.jpg", "us-box.jpg"]);
    let found = s.search_launchbox(&other.app_name, "mario").await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Super Mario Bros. 3");
    let by_sys = s.search_launchbox_system("nes", "mario").await.unwrap();
    assert_eq!(by_sys.len(), 1);
    assert_eq!(by_sys[0].name, "Super Mario Bros. 3");
    assert_eq!(by_sys[0].boxes[0].file, "us-box.jpg");
    assert!(s.launchbox_game(&other.app_name).is_none());

    // A week isn't over: a rescan asks nothing.
    s.refresh(false).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(server.requests().len(), 1);

    // After a restart the covers come from the index on disk.
    let again = make();
    again.init().await.unwrap();
    cover_of(
        &again,
        "Super Mario Bros. 3",
        "https://images.launchbox-app.com/eu-box.jpg",
    )
    .await;
    assert_eq!(server.requests().len(), 1);

    // Removed, the covers go back to libretro's and nothing is stored.
    assert!(again.launchbox_stored().await.is_some());
    again.remove_launchbox().await.unwrap();
    assert!(again.launchbox_stored().await.is_none());
    assert_eq!(again.launchbox_status(), LaunchBoxStatus::Missing);
    let mario = again
        .games()
        .into_iter()
        .find(|g| g.title == "Super Mario Bros. 3")
        .unwrap();
    assert!(
        mario
            .art_cover
            .as_deref()
            .unwrap()
            .starts_with("https://thumbnails.libretro.com/")
    );
}

/// LaunchBox's database with its list of MAME machines.
fn launchbox_archive_with_mame(xml: &str, mame: &str) -> Vec<u8> {
    use std::io::Write as _;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        for (name, body) in [("Metadata.xml", xml), ("Mame.xml", mame)] {
            w.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }
    buf.into_inner()
}

#[tokio::test]
async fn arcade_sets_take_their_machines_game_name_and_box() {
    use irori_depot::test_server::{Resp, TestServer};
    const XML: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Name>3 Count Bout</Name>
    <DatabaseID>20</DatabaseID>
    <Platform>Arcade</Platform>
  </Game>
  <GameImage>
    <DatabaseID>20</DatabaseID>
    <FileName>bout-box.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>20</DatabaseID>
    <FileName>bout-box-jp.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>Japan</Region>
  </GameImage>
</LaunchBox>"#;
    const MAME: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <MameFile><FileName>3countb</FileName><Name>3 Count Bout</Name></MameFile>
  <MameFile>
    <FileName>fswords</FileName><Name>3 Count Bout</Name>
    <CloneOf>3countb</CloneOf><Version>(Japan)</Version>
  </MameFile>
  <MameFile><FileName>mslug</FileName><Name>Metal Slug</Name></MameFile>
</LaunchBox>"#;
    let dir = test_dir("launchbox-mame");
    let roms = dir.join("roms");
    touch(&roms.join("arcade/3countb.zip"), b"PK\x05\x06");
    touch(&roms.join("arcade/fswords.zip"), b"PK\x05\x06");
    touch(&roms.join("arcade/unknownset.zip"), b"PK\x05\x06");
    let body = launchbox_archive_with_mame(XML, MAME);
    let server = TestServer::start(move |_| Resp {
        status: 200,
        body: body.clone(),
        ..Default::default()
    });
    let app = Arc::new(AppSettings {
        rom_folders: vec![roms.display().to_string()],
        launchbox: true,
        ..Default::default()
    });
    let s = EmulationStore::with_parts(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
        Some(server.url("/Metadata.zip")),
    );
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();

    // The set is named after its machine's game, and LaunchBox's box for
    // that name is its cover.
    let bout = cover_of(
        &s,
        "3 Count Bout",
        "https://images.launchbox-app.com/bout-box.jpg",
    )
    .await;
    assert!(bout.tags.is_empty(), "{:?}", bout.tags);
    assert_eq!(bout.sort_title, irori_core::sort_key("3 Count Bout"));
    // A clone shares the name, says what sets it apart, and picks its region's box.
    let clone = s
        .games()
        .into_iter()
        .find(|g| g.tags.iter().any(|t| t == "Japan"))
        .unwrap();
    assert_eq!(clone.title, "3 Count Bout");
    assert_eq!(
        clone.art_cover.as_deref(),
        Some("https://images.launchbox-app.com/bout-box-jp.jpg")
    );
    // A set MAME doesn't know keeps its file name.
    assert!(s.games().iter().any(|g| g.title == "unknownset"));

    // A title the user gave wins over the machine's.
    let mslug = dir.join("mslug.zip");
    touch(&mslug, b"PK\x05\x06");
    s.add_game(&mslug, Some("arcade"), Some("My Slug".into()))
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(s.games().iter().any(|g| g.title == "My Slug"));
    assert!(!s.games().iter().any(|g| g.title == "Metal Slug"));

    // Without LaunchBox's index the sets go back to their file names.
    s.remove_launchbox().await.unwrap();
    for _ in 0..200 {
        if s.games().iter().any(|g| g.title == "3countb") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(
        s.games().iter().any(|g| g.title == "3countb"),
        "{:?}",
        s.games()
    );
}

#[tokio::test]
async fn launchbox_off_never_downloads_on_its_own() {
    use irori_depot::test_server::{Resp, TestServer};
    let dir = test_dir("launchbox-off");
    let roms = dir.join("roms");
    touch(
        &roms.join("NES/Super Mario Bros. 3 (Europe).nes"),
        b"NES\x1a",
    );
    let body = launchbox_archive(LAUNCHBOX_XML);
    let server = TestServer::start(move |_| Resp {
        status: 200,
        body: body.clone(),
        ..Default::default()
    });
    let app = Arc::new(AppSettings {
        rom_folders: vec![roms.display().to_string()],
        launchbox: false,
        ..Default::default()
    });
    let s = EmulationStore::with_parts(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
        Some(server.url("/Metadata.zip")),
    );
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();
    let rom = dir.join("roms/Other (USA).nes");
    touch(&rom, b"NES\x1a");
    s.add_game(&rom, None, None).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(server.requests().is_empty());
    assert_eq!(s.launchbox_status(), LaunchBoxStatus::Missing);

    // Asked for, it downloads all the same.
    s.download_launchbox().await.unwrap();
    assert_eq!(server.requests().len(), 1);
    assert_eq!(s.launchbox_status(), LaunchBoxStatus::Ready);
}

#[tokio::test]
async fn init_preserves_game_added_before_disk_load_finishes() {
    let dir = test_dir("init-merge-added");
    let rom = dir.join("chrono.sfc");
    touch(&rom, b"snes");
    let s = store(&dir, AppSettings::default());
    let id = s
        .add_game(&rom, Some("snes"), Some("Chrono".into()))
        .await
        .unwrap();
    s.publish_file(LibraryFile::default(), true);
    assert!(s.games().iter().any(|g| g.id() == id));
    let e = s.state.read().added[0].clone();
    s.publish(vec![e.clone()], Vec::new(), Default::default());
    s.uninstall(&id.app_name, RemoveArgs::default())
        .await
        .unwrap();
    let stale = LibraryFile {
        entries: vec![e],
        ..Default::default()
    };
    s.publish_file(stale, true);
    assert!(s.games().is_empty());
}

#[tokio::test]
async fn test_stores_never_download_launchbox() {
    let dir = test_dir("launchbox-offline");
    let roms = dir.join("roms");
    touch(
        &roms.join("NES/Super Mario Bros. 3 (Europe).nes"),
        b"NES\x1a",
    );
    let s = store(
        &dir,
        AppSettings {
            rom_folders: vec![roms.display().to_string()],
            ..Default::default()
        },
    );
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();
    assert!(s.download_launchbox().await.is_err());
    assert_eq!(s.launchbox_status(), LaunchBoxStatus::Missing);
}

#[test]
fn flatpak_launch_injects_hud_flags_before_app_id_and_strips_outer_mangohud() {
    use irori_core::LaunchEnvironment;
    use irori_core::process::CommandSpec;

    let mut env = LaunchEnvironment::default();
    env.env.insert("MANGOHUD".into(), "1".into());
    env.env.insert(
        "MANGOHUD_CONFIGFILE".into(),
        "/home/u/.local/state/irori/mangohud/emulation-snes.conf".into(),
    );
    env.env.insert(
        "MANGOHUD_PRESETSFILE".into(),
        "/home/u/.local/share/irori/mangohud/global_presets.conf".into(),
    );
    env.env_remove.push("MANGOHUD_CONFIG".into());
    env.env_remove.push("DISABLE_MANGOHUD".into());
    env.wrappers = vec![
        vec!["/usr/bin/mangohud".into(), "--dlsym".into()],
        vec!["/usr/bin/gamemoderun".into()],
    ];

    let mut spec = CommandSpec::new("flatpak").args([
        "run",
        "--filesystem=/roms",
        "org.libretro.RetroArch",
        "--fullscreen",
        "/roms/game.sfc",
    ]);

    let wrappers = apply_hud_to_flatpak_launch(&mut spec, &env);
    assert_eq!(wrappers, vec![vec!["/usr/bin/gamemoderun"]]);

    let wrapped = spec.wrapped(&wrappers);
    assert_eq!(wrapped.program, PathBuf::from("/usr/bin/gamemoderun"));

    let args: Vec<String> = wrapped
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let run_idx = args.iter().position(|a| a == "run").unwrap();
    let app_idx = args
        .iter()
        .position(|a| a == "org.libretro.RetroArch")
        .unwrap();
    let state_fs_idx = args
        .iter()
        .position(|a| a == "--filesystem=/home/u/.local/state/irori/mangohud:ro")
        .unwrap();
    let data_fs_idx = args
        .iter()
        .position(|a| a == "--filesystem=/home/u/.local/share/irori/mangohud:ro")
        .unwrap();
    let env_idx = args.iter().position(|a| a == "--env=MANGOHUD=1").unwrap();
    let cfg_idx = args
        .iter()
        .position(|a| {
            a == "--env=MANGOHUD_CONFIGFILE=/home/u/.local/state/irori/mangohud/emulation-snes.conf"
        })
        .unwrap();
    let presets_idx = args
        .iter()
        .position(|a| {
            a == "--env=MANGOHUD_PRESETSFILE=/home/u/.local/share/irori/mangohud/global_presets.conf"
        })
        .unwrap();
    let unset_idx = args
        .iter()
        .position(|a| a == "--unset-env=DISABLE_MANGOHUD")
        .unwrap();

    assert!(run_idx < state_fs_idx && state_fs_idx < app_idx);
    assert!(run_idx < data_fs_idx && data_fs_idx < app_idx);
    assert!(run_idx < env_idx && env_idx < app_idx);
    assert!(run_idx < cfg_idx && cfg_idx < app_idx);
    assert!(run_idx < presets_idx && presets_idx < app_idx);
    assert!(run_idx < unset_idx && unset_idx < app_idx);
}

#[test]
fn classifies_rom_cover_slots_by_aspect_ratio() {
    assert_eq!(cover_slot_for_dimensions(600, 900), CoverSlot::Cover);
    assert_eq!(cover_slot_for_dimensions(840, 1000), CoverSlot::Cover);
    assert_eq!(cover_slot_for_dimensions(1000, 1000), CoverSlot::Square);
    assert_eq!(cover_slot_for_dimensions(1200, 1000), CoverSlot::Square);
    assert_eq!(cover_slot_for_dimensions(1330, 1000), CoverSlot::Wide);
    assert_eq!(cover_slot_for_dimensions(2100, 1500), CoverSlot::Wide);
    assert_eq!(cover_slot_for_dimensions(100, 0), CoverSlot::Cover);
}

#[tokio::test]
async fn launch_bios_check_respects_engine_system_bios_override() {
    let _guard = ENGINE_STATE_LOCK.lock().await;
    let dir = test_dir("launch-bios-override");
    let roms = dir.join("roms");
    let saturn_rom = roms.join("Saturn/Nights.chd");
    let atari_rom = roms.join("Atari 2600/Pitfall.a26");
    touch(&saturn_rom, b"chd");
    touch(&atari_rom, b"a26");

    let custom_id = "test-bios-override";
    let override_path = irori_engines::dirs::overrides().join(format!("{custom_id}.json"));
    let manifest_json = r#"{
        "id": "test-bios-override",
        "name": "Test BIOS Override",
        "license": "MIT",
        "systems": ["saturn", "atari2600"],
        "sources": [],
        "launch": { "args": ["{rom}"] },
        "biosDir": {
            "linux": "{engine_dir}/bios",
            "macos": "{engine_dir}/bios",
            "windows": "{engine_dir}/bios"
        },
        "biosLayout": {
            "systemBios": {
                "saturn": { "rule": "optional", "files": [] },
                "atari2600": {
                    "rule": "anyOf",
                    "files": [{ "name": "test_2600_bios.rom" }]
                }
            }
        }
    }"#;
    touch(&override_path, manifest_json.as_bytes());
    irori_engines::reload();

    let bin_dir = dir.join("managed/test-bios-override/1.0");
    let bin = bin_dir.join("test-bios-override");
    touch(&bin, b"#!/bin/sh");
    irori_engines::state::update(|s| {
        s.managed.insert(
            custom_id.into(),
            vec![irori_engines::state::ManagedInstall {
                version: "1.0".into(),
                dir: bin_dir.clone(),
                program: bin.clone(),
                size: 1,
                installed_at: String::new(),
                url: String::new(),
            }],
        );
        s.preferred.insert(custom_id.into(), "managed:1.0".into());
    })
    .unwrap();

    let empty_bios = dir.join("empty-bios");
    std::fs::create_dir_all(&empty_bios).unwrap();
    let s = store(
        &dir,
        AppSettings {
            bios_folder: empty_bios.display().to_string(),
            ..Default::default()
        },
    );
    s.init().await.unwrap();
    let saturn_id = s
        .add_game(&saturn_rom, Some("saturn"), Some("Nights".into()))
        .await
        .unwrap();
    let atari_id = s
        .add_game(&atari_rom, Some("atari2600"), Some("Pitfall".into()))
        .await
        .unwrap();

    let use_custom = || GameSettings {
        engine: custom_id.into(),
        ..Default::default()
    };

    // Saturn normally requires a BIOS, but this engine overrides it to optional.
    let plan = s
        .launch(
            &saturn_id.app_name,
            &request(use_custom(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(plan.command.program, bin);

    // Atari 2600 normally requires no BIOS, but this engine requires one.
    let err = s
        .launch(
            &atari_id.app_name,
            &request(use_custom(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap_err();
    let missing = BiosMissing::of(&err).expect("typed BIOS error from engine override");
    assert_eq!(missing.system, "atari2600");
    assert_eq!(missing.files, vec!["test_2600_bios.rom".to_string()]);

    let _ = std::fs::remove_file(&override_path);
    irori_engines::reload();
}

#[tokio::test]
async fn launch_rescans_stale_bios_index_and_recognizes_ps2_rom0() {
    let _guard = ENGINE_STATE_LOCK.lock().await;
    let dir = test_dir("launch-ps2-rom0-stale-cache");
    let rom = dir.join("roms/ps2/TestGame.iso");
    touch(&rom, b"ps2-iso");

    let custom_id = "test-pcsx2-rom0";
    let override_path = irori_engines::dirs::overrides().join(format!("{custom_id}.json"));
    let bios_target = dir.join("engine-bios");
    let manifest_json = serde_json::json!({
        "id": custom_id,
        "name": "Test PCSX2",
        "license": "MIT",
        "systems": ["ps2"],
        "sources": [],
        "launch": { "args": ["{rom}"] },
        "biosDir": {
            "linux": bios_target.display().to_string(),
            "macos": bios_target.display().to_string(),
            "windows": bios_target.display().to_string(),
        }
    })
    .to_string();
    touch(&override_path, manifest_json.as_bytes());
    irori_engines::reload();

    let bin_dir = dir.join("managed/test-pcsx2-rom0/1.0");
    let bin = bin_dir.join("test-pcsx2");
    touch(&bin, b"#!/bin/sh");
    irori_engines::state::update(|s| {
        s.managed.insert(
            custom_id.into(),
            vec![irori_engines::state::ManagedInstall {
                version: "1.0".into(),
                dir: bin_dir.clone(),
                program: bin.clone(),
                size: 1,
                installed_at: String::new(),
                url: String::new(),
            }],
        );
        s.preferred.insert(custom_id.into(), "managed:1.0".into());
    })
    .unwrap();

    // Build a 4 MiB PS2 `.rom0` image with a valid ROMDIR (RESET + ROMVER) plus `.rom1`.
    let bios_dir = dir.join("bios-ps2");
    std::fs::create_dir_all(&bios_dir).unwrap();
    let rom0 = bios_dir.join("SCPH-90001_BIOS_V18_USA_230.rom0");
    let mut data = vec![0u8; 4 << 20];
    data[0x20000..0x2000A].copy_from_slice(b"RESET\0\0\0\0\0");
    data[0x2000C..0x20010].copy_from_slice(&0x20000u32.to_le_bytes());
    data[0x20010..0x2001A].copy_from_slice(b"ROMVER\0\0\0\0");
    data[0x2001C..0x20020].copy_from_slice(&14u32.to_le_bytes());
    std::fs::write(&rom0, data).unwrap();
    touch(&bios_dir.join("SCPH-90001_BIOS_V18_USA_230.rom1"), b"rom1");

    // Seed a legacy v0 cache (same root, zero indexed files) mimicking an upgrade from 1.2.2.
    let stale_cache = irori_engines::dirs::cache().join("bios-index.json");
    let legacy_json = serde_json::json!({
        "root": bios_dir,
        "roots": [bios_dir],
        "files": []
    });
    irori_core::json_store::write(&stale_cache, &legacy_json).unwrap();

    let mut per_system = std::collections::BTreeMap::new();
    per_system.insert("ps2".to_string(), bios_dir.display().to_string());
    let s = store(
        &dir,
        AppSettings {
            system_bios_folders: per_system,
            ..Default::default()
        },
    );
    s.init().await.unwrap();
    let id = s
        .add_game(&rom, Some("ps2"), Some("Test PS2".into()))
        .await
        .unwrap();

    let plan = s
        .launch(
            &id.app_name,
            &request(
                GameSettings {
                    engine: custom_id.into(),
                    ..Default::default()
                },
                &dir,
            ),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(plan.command.program, bin);
    assert!(
        bios_target
            .join("SCPH-90001_BIOS_V18_USA_230.rom0")
            .exists()
    );
    assert!(
        bios_target
            .join("SCPH-90001_BIOS_V18_USA_230.rom1")
            .exists()
    );

    let _ = std::fs::remove_file(&override_path);
    irori_engines::reload();
}

#[tokio::test]
async fn custom_emulator_program_and_own_settings_skip_bios_gate_on_launch() {
    let _guard = ENGINE_STATE_LOCK.lock().await;
    let dir = test_dir("custom-skips-bios");
    let rom = dir.join("ROMs/ps2/Shadow.iso");
    touch(&rom, b"x");
    let empty_bios = dir.join("empty-bios");
    std::fs::create_dir_all(&empty_bios).unwrap();

    // 1a. When both PCSX2 (installable here) and BIOS are missing with default
    //     settings, launch reports BiosMissing first so the UI resolves BIOS
    //     once and auto-installs PCSX2 right after (no double popup).
    irori_engines::state::update(|s| {
        s.managed.remove("pcsx2");
        s.custom.remove("pcsx2");
        s.preferred.remove("pcsx2");
    })
    .unwrap();
    let s = store(
        &dir,
        AppSettings {
            bios_folder: empty_bios.display().to_string(),
            ..Default::default()
        },
    );
    s.init().await.unwrap();
    let ps2_id = s
        .add_game(&rom, Some("ps2"), Some("Shadow".into()))
        .await
        .unwrap();
    let err = s
        .launch(
            &ps2_id.app_name,
            &request(GameSettings::default(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap_err();
    let pcsx2 = irori_engines::engine("pcsx2").unwrap();
    let host = irori_engines::Host::current();
    let can_install = pcsx2.installable_via_flatpak(host, irori_engines::flatpak::is_available())
        || irori_engines::EngineUnavailable::no_build(&pcsx2, host).is_none();
    if can_install {
        assert!(
            BiosMissing::of(&err).is_some(),
            "expected BiosMissing first when both installable emulator and BIOS are missing, got: {err:#}"
        );
    } else {
        assert!(
            irori_engines::EngineUnavailable::of(&err).is_some(),
            "expected EngineUnavailable on hosts without a build, got: {err:#}"
        );
    }

    // 1b. With `engine_own_settings = true`, launch skips the BIOS pre-check
    //     and reports the missing emulator directly.
    let err_own = s
        .launch(
            &ps2_id.app_name,
            &request(
                GameSettings {
                    engine_own_settings: true,
                    ..Default::default()
                },
                &dir,
            ),
            OpContext::detached(),
        )
        .await
        .unwrap_err();
    assert!(
        EngineMissing::of(&err_own).is_some()
            || irori_engines::EngineUnavailable::of(&err_own).is_some(),
        "expected EngineMissing/EngineUnavailable with own_settings, got: {err_own:#}"
    );
    assert!(
        BiosMissing::of(&err_own).is_none(),
        "own_settings must not surface BiosMissing"
    );

    // 2. Pointing PCSX2 at an existing user executable (`Origin::Custom`)
    //    must launch directly without requiring Irori-managed BIOS files.
    let custom_pcsx2 = dir.join("portable-pcsx2/pcsx2-qt.exe");
    touch(&custom_pcsx2, b"MZ");
    irori_engines::install::set_custom("pcsx2", Some(&custom_pcsx2)).unwrap();
    irori_engines::install::set_preferred("pcsx2", "custom").unwrap();
    let plan = s
        .launch(
            &ps2_id.app_name,
            &request(GameSettings::default(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(plan.command.program, custom_pcsx2);

    // 3. Managed PCSX2 with `engine_own_settings = true` also skips the BIOS gate.
    let managed_dir = dir.join("managed/pcsx2/2.0");
    let managed_exe = managed_dir.join("pcsx2-qt.exe");
    touch(&managed_exe, b"MZ");
    irori_engines::state::update(|s| {
        s.custom.remove("pcsx2");
        s.managed.insert(
            "pcsx2".into(),
            vec![irori_engines::state::ManagedInstall {
                version: "2.0".into(),
                dir: managed_dir.clone(),
                program: managed_exe.clone(),
                size: 1,
                installed_at: String::new(),
                url: String::new(),
            }],
        );
        s.preferred.insert("pcsx2".into(), "managed:2.0".into());
    })
    .unwrap();
    let own = GameSettings {
        engine_own_settings: true,
        ..Default::default()
    };
    let plan = s
        .launch(&ps2_id.app_name, &request(own, &dir), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(plan.command.program, managed_exe);

    // 4. Managed PCSX2 without `engine_own_settings` still gates on missing BIOS.
    let err = s
        .launch(
            &ps2_id.app_name,
            &request(GameSettings::default(), &dir),
            OpContext::detached(),
        )
        .await
        .unwrap_err();
    assert!(
        BiosMissing::of(&err).is_some(),
        "managed PCSX2 without BIOS must still return BiosMissing, got: {err:#}"
    );
}

#[tokio::test]
async fn rom_extra_info_uses_launchbox_layer2_and_libretro_direct_probe() {
    use irori_depot::test_server::{Resp, TestServer};
    use irori_extras::libretro_thumbs::{Endpoints as GhEndpoints, probe::ProbeEndpoints};
    use std::io::Write as _;

    let tmp = tempfile::tempdir().unwrap();
    let roms = tmp.path().join("roms");
    let snes_rom = roms.join("snes/Super Metroid (USA).sfc");
    let gb_rom = roms.join("gb/Tetris (World).gb");
    touch(&snes_rom, b"snes");
    touch(&gb_rom, b"gb");

    let xml = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Name>Super Metroid</Name>
    <Overview>Samus explores Zebes.</Overview>
    <ReleaseDate>1994-03-19T00:00:00Z</ReleaseDate>
    <Developer>Nintendo R&amp;D1</Developer>
    <Publisher>Nintendo</Publisher>
    <Series>Metroid</Series>
    <Genres>Action; Adventure</Genres>
    <CommunityRating>4.8</CommunityRating>
    <DatabaseID>501</DatabaseID>
    <Platform>Super Nintendo Entertainment System</Platform>
  </Game>
  <GameImage>
    <DatabaseID>501</DatabaseID>
    <FileName>sm-box.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>501</DatabaseID>
    <FileName>sm-logo.png</FileName>
    <Type>Clear Logo</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>501</DatabaseID>
    <FileName>sm-cart-us.png</FileName>
    <Type>Cart - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>501</DatabaseID>
    <FileName>sm-fanart.jpg</FileName>
    <Type>Fanart - Background</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>501</DatabaseID>
    <FileName>sm-shot.png</FileName>
    <Type>Screenshot - Gameplay</Type>
  </GameImage>
</LaunchBox>"#;
    let mut zip_buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut zip_buf);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("Metadata.xml", opts).unwrap();
        w.write_all(xml.as_bytes()).unwrap();
        w.finish().unwrap();
    }
    let zip_bytes = zip_buf.into_inner();
    let mut png_head = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png_head.extend_from_slice(&13u32.to_be_bytes());
    png_head.extend_from_slice(b"IHDR");
    png_head.extend_from_slice(&512u32.to_be_bytes());
    png_head.extend_from_slice(&512u32.to_be_bytes());
    png_head.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);

    let server = TestServer::start(move |req| {
        if req.path == "/Metadata.zip" {
            Resp {
                status: 200,
                body: zip_bytes.clone(),
                ..Default::default()
            }
        } else if req.path.contains("Tetris%20(World).png") {
            Resp {
                status: 206,
                body: png_head.clone(),
                ..Default::default()
            }
        } else {
            Resp::status(404)
        }
    });

    let rom_dir = roms.display().to_string();
    let settings: irori_core::SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            rom_folders: vec![rom_dir.clone()],
            launchbox: false,
            ..Default::default()
        })
    });
    let s = EmulationStore::with_parts(
        EventBus::new(),
        settings,
        tmp.path().join("cfg"),
        tmp.path().join("cache"),
        Some(server.url("/Metadata.zip")),
    );
    let pin_state: Arc<parking_lot::RwLock<Option<String>>> =
        Arc::new(parking_lot::RwLock::new(None));
    let pin_reader = Arc::clone(&pin_state);
    s.set_launchbox_pin_lookup(Arc::new(move |_| pin_reader.read().clone()));
    s.set_libretro_endpoints(ProbeEndpoints {
        thumbnails_base: server.url("/thumbs"),
        github: GhEndpoints {
            api_base: server.url("/gh-api"),
            raw_base: server.url("/gh-raw"),
        },
        pace: std::time::Duration::ZERO,
    });
    s.init().await.unwrap();
    s.refresh(true).await.unwrap();
    s.download_launchbox().await.unwrap();
    assert!(s.launchbox_has_physical_media().await);

    let games = s.games();
    let sm = games.iter().find(|g| g.title == "Super Metroid").unwrap();
    assert_eq!(
        sm.art_logo.as_deref(),
        Some("https://images.launchbox-app.com/sm-logo.png")
    );
    assert_eq!(
        sm.art_media,
        ["https://images.launchbox-app.com/sm-cart-us.png"]
    );
    assert_eq!(
        sm.art_background.as_deref(),
        Some("https://images.launchbox-app.com/sm-fanart.jpg")
    );

    let sm_extra = s.extra_info(&sm.app_name).await.unwrap();
    assert_eq!(
        sm_extra.description.as_deref(),
        Some("Samus explores Zebes.")
    );
    assert_eq!(sm_extra.developers, ["Nintendo R&D1"]);
    assert_eq!(sm_extra.publishers, ["Nintendo"]);
    assert_eq!(sm_extra.series.as_deref(), Some("Metroid"));
    assert_eq!(
        sm_extra.screenshots,
        ["https://images.launchbox-app.com/sm-shot.png"]
    );
    assert_eq!(sm_extra.details_from.as_deref(), Some("LaunchBox"));

    // Pinning "none" suppresses LaunchBox details and Layer 1 art for Super Metroid.
    *pin_state.write() = Some("none".into());
    let suppressed = s.extra_info(&sm.app_name).await.unwrap();
    assert!(suppressed.description.is_none());
    assert!(suppressed.art_logo.is_none());

    // Pinning DatabaseID "501" resolves Super Metroid again even when auto-matching is bypassed.
    *pin_state.write() = Some("501".into());
    let repinned = s.extra_info(&sm.app_name).await.unwrap();
    assert_eq!(
        repinned.description.as_deref(),
        Some("Samus explores Zebes.")
    );
    *pin_state.write() = None;

    let tetris = games.iter().find(|g| g.title == "Tetris").unwrap();
    let tetris_extra = s.extra_info(&tetris.app_name).await.unwrap();
    assert_eq!(tetris_extra.details_from.as_deref(), Some("Libretro"));
    assert_eq!(tetris_extra.screenshots.len(), 2);
    assert!(tetris_extra.art_logo.is_some());
    // Square 512x512 boxart from PNG IHDR probe republishes into art_square.
    let tetris_after = s.game(&tetris.app_name).unwrap();
    assert!(tetris_after.art_square.is_some());
    assert!(tetris_after.art_logo.is_some());
}

#[tokio::test]
async fn add_games_batch_inserts_all_unique_roms_in_one_save() {
    let dir = test_dir("add-games-batch");
    let s = store(&dir, AppSettings::default());
    s.init().await.unwrap();
    let entries: Vec<RomEntry> = (0..12)
        .map(|ix| {
            let p = dir.join(format!("roms/n64/Game {ix}.z64"));
            touch(&p, b"n64");
            RomEntry {
                app_name: format!("n64-game-{ix}"),
                system: "n64".into(),
                title: format!("Game {ix}"),
                tags: Vec::new(),
                path: p,
                discs: Vec::new(),
                size: 3,
                stem: format!("Game {ix}"),
                root: dir.join("roms/n64"),
                exo: None,
                romm: None,
                scummvm: None,
            }
        })
        .collect();
    let ids = s.add_games_batch(entries.clone()).await.unwrap();
    assert_eq!(ids.len(), 12);
    assert_eq!(s.games().len(), 12);
    // Re-adding the same batch is idempotent and creates no duplicates.
    let ids_again = s.add_games_batch(entries).await.unwrap();
    assert_eq!(ids_again.len(), 12);
    assert_eq!(s.games().len(), 12);
}

#[tokio::test]
async fn preview_system_hint_is_only_for_this_scan() {
    let dir = test_dir("preview-system-hint");
    let s = store(&dir, AppSettings::default());
    s.init().await.unwrap();
    let folder = dir.join("discs");
    touch(&folder.join("Game.iso"), b"disc");
    let before = s.folder_overrides();
    let (roms, _) = s.preview_for_system(&folder, Some("ps2"));
    assert_eq!(roms.len(), 1);
    assert_eq!(roms[0].system, "ps2");
    assert_eq!(s.folder_overrides(), before);
}

#[tokio::test]
async fn scan_folder_and_files_preview_support_inline_system_override() {
    let dir = test_dir("preview-system-override");
    let s = store(&dir, AppSettings::default());
    s.init().await.unwrap();

    let arbitrary_folder = dir.join("My Random Discs");
    let iso_a = arbitrary_folder.join("Shadow of the Colossus (USA).iso");
    let iso_b = arbitrary_folder.join("Okami (USA).iso");
    touch(&iso_a, b"not-a-header");
    touch(&iso_b, b"not-a-header");

    // Without a console-named folder or override, generic .iso files are unrecognized.
    let (entries_none, unrec_none) =
        s.scan_folder_preview_report_for_system(&arbitrary_folder, None);
    assert!(entries_none.is_empty());
    assert_eq!(unrec_none, 2);

    // Passing an inline system override discovers both games as PS2 with 0 unrecognized.
    let (entries_ps2, unrec_ps2) =
        s.scan_folder_preview_report_for_system(&arbitrary_folder, Some("ps2"));
    assert_eq!(entries_ps2.len(), 2);
    assert_eq!(unrec_ps2, 0);
    assert!(entries_ps2.iter().all(|e| e.system == "ps2"));

    // Multi-file preview supports the exact same inline override flow.
    let dropped = vec![iso_a, iso_b];
    let (files_none, files_unrec) = s.scan_files_preview_report_for_system(&dropped, None);
    assert!(files_none.is_empty());
    assert_eq!(files_unrec, 2);

    let (files_ps2, files_unrec_ps2) =
        s.scan_files_preview_report_for_system(&dropped, Some("ps2"));
    assert_eq!(files_ps2.len(), 2);
    assert_eq!(files_unrec_ps2, 0);
    assert!(files_ps2.iter().all(|e| e.system == "ps2"));
}

#[tokio::test]
async fn watcher_coalesces_a_burst_while_playing_and_honors_manual_scans() {
    use irori_core::activity::{Origin, Publisher};
    use std::time::Duration;
    use tokio::time::{sleep, timeout};
    let dir = test_dir("deferred_watcher");
    let roms = dir.join("roms");
    std::fs::create_dir_all(roms.join("SNES")).unwrap();
    let store = store(
        &dir,
        AppSettings {
            rom_folders: vec![roms.display().to_string()],
            ..Default::default()
        },
    );
    let (publisher, activity) = Publisher::new(false);
    store.set_activity(activity);
    let id = irori_core::GameId::new(Runner::Steam, "7");
    let session = publisher.begin(&id, Origin::Recovered, None).unwrap();
    store.init().await.unwrap();
    touch(&roms.join("SNES/Manual.sfc"), b"m");
    timeout(Duration::from_secs(5), async {
        while store.changes.revision.load(Ordering::Acquire) == 0 {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the filesystem watcher is armed during play");
    timeout(Duration::from_secs(5), store.refresh(false))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(store.games().len(), 1);
    for n in 0..32 {
        touch(&roms.join(format!("SNES/Automatic {n}.sfc")), b"b");
    }
    sleep(Duration::from_millis(2300)).await;
    assert_eq!(store.changes.auto_scans.load(Ordering::Relaxed), 0);
    assert_eq!(store.games().len(), 1);
    drop(session);
    timeout(Duration::from_secs(10), async {
        while store.games().len() != 33 {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("one reconciliation should find all new files");
    sleep(Duration::from_millis(2150)).await;
    assert_eq!(
        store.changes.auto_scans.load(Ordering::Relaxed),
        1,
        "later notifications (kind, has extension): {:?}",
        store.changes.late_events.lock()
    );

    // Coalescing must not suppress a separate, later change.
    touch(&roms.join("SNES/Later.sfc"), b"new");
    timeout(Duration::from_secs(10), async {
        while store.games().len() != 34 {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("a later edit still wakes the watcher");
    assert_eq!(store.changes.auto_scans.load(Ordering::Relaxed), 2);
}
