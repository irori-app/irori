//! Sync and scheduled backups through a real backend and folders.

use super::merge::{PlaytimeShare, Reg};
use super::*;
use crate::BackupsServiceExt as _;
use crate::tests::isolate_paths;
use crate::{BackupKind, BackupParts};
use irori_services::Backend;

const GAME: &str = "gog:sync-test";

fn other_device() -> DeviceFile {
    let reg = |value| Reg {
        value,
        at: 1_790_000_000_000,
        by: "deck".into(),
        over: 0,
    };
    let mut shared = Shared::default();
    shared.registers.favourites.insert(GAME.into(), reg(true));
    shared.registers.ratings.insert(
        GAME.into(),
        Reg {
            value: Some(4),
            at: 1_790_000_000_000,
            by: "deck".into(),
            over: 0,
        },
    );
    shared.sessions.push(sessions::Session {
        game: GAME.into(),
        started: "2026-10-30T20:00:00Z".into(),
        seconds: 5400,
        ..Default::default()
    });
    shared
        .playtime
        .insert(GAME.into(), PlaytimeShare::default());
    DeviceFile {
        format: FORMAT.into(),
        version: VERSION,
        device: SyncDevice {
            id: "deck".into(),
            name: "Steam Deck".into(),
            os: "linux".into(),
            irori_version: "0.1.0".into(),
            updated: "2026-10-30T22:00:00Z".into(),
        },
        shared,
        sideloads: Vec::new(),
    }
}

#[test]
fn syncs_with_another_device_through_a_folder() {
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    let _ = std::fs::remove_file(state_file());
    let _ = sessions::replace_all(&[]);
    let b = Backend::start_headless(|_, _| vec![]).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().join(target::DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("deck.json"),
        serde_json::to_vec(&other_device()).unwrap(),
    )
    .unwrap();
    // A device running a newer Irori is left alone, and said so.
    let mut newer = other_device();
    newer.version = VERSION + 1;
    newer.device.id = "laptop".into();
    newer.device.name = "Laptop".into();
    std::fs::write(dir.join("laptop.json"), serde_json::to_vec(&newer).unwrap()).unwrap();
    std::fs::write(dir.join("broken.json"), "{ not json").unwrap();

    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Folder;
        a.sync.folder = folder.path().to_string_lossy().into_owned();
        a.sync.device_name = "Desk".into();
    });
    let report = b.runtime().block_on(b.sync_now()).unwrap();
    assert_eq!(report.error, None);
    assert_eq!(
        report
            .devices
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>(),
        ["Steam Deck"]
    );
    assert!(report.newer_version);
    assert_eq!(report.skipped, ["broken.json", "Laptop"]);
    assert_eq!(report.sessions_added, 1);

    let data = b.userdata.snapshot();
    assert!(data.favourites.contains(GAME));
    assert_eq!(data.ratings[GAME], 4);
    assert_eq!(data.playtime[GAME].total_minutes, 90);
    assert!(
        sessions::read_all()
            .iter()
            .any(|s| s.game == GAME && s.seconds == 5400)
    );

    // This device's own file, with what it now knows.
    let status = b.sync_status();
    let own: DeviceFile = serde_json::from_slice(
        &std::fs::read(dir.join(format!("{}.json", status.device_id))).unwrap(),
    )
    .unwrap();
    assert_eq!(own.device.name, "Desk");
    assert!(own.shared.registers.favourites[GAME].value);
    assert_eq!(status.last_success, Some(report.at.clone()));

    // Nothing new: nothing changes and the playtime isn't added again.
    let again = b.runtime().block_on(b.sync_now()).unwrap();
    assert_eq!((again.changed, again.sessions_added), (0, 0));
    assert_eq!(b.userdata.snapshot().playtime[GAME].total_minutes, 90);

    // A folder that isn't there fails, and says why.
    b.settings.update_app(|a| {
        a.sync.folder = folder.path().join("gone").to_string_lossy().into_owned();
    });
    assert!(b.runtime().block_on(b.sync_now()).is_err());
    let status = b.sync_status();
    assert!(
        status
            .last
            .unwrap()
            .error
            .unwrap()
            .contains("isn’t available")
    );
    // The devices seen last time stay listed.
    b.settings.update_app(|a| a.sync.mode = SyncMode::Off);
}

#[test]
fn scheduled_backups_land_in_the_chosen_folder_without_this_computers_setup() {
    isolate_paths();
    let b = Backend::start_headless(|_, _| vec![]).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let chosen = folder.path().to_string_lossy().into_owned();
    b.settings.update_app(|a| {
        a.backups.folder = chosen.clone();
        a.backups.keep = 2;
    });
    let mut made = Vec::new();
    for _ in 0..3 {
        made.push(b.runtime().block_on(b.back_up_now()).unwrap());
        // Names are made to the second.
        std::thread::sleep(std::time::Duration::from_millis(1100));
    }
    let listed = b.scheduled_backups();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|e| e.kind == BackupKind::Scheduled));
    assert!(!made[0].exists() && made[2].exists());
    let status = b.backup_status();
    assert!(status.last_ok.is_some() && status.last_error.is_none());

    // Where this computer backs up and syncs never travels.
    let backup = irori_services::Backend::read_backup(&made[2]).unwrap();
    let settings = backup.settings.clone().unwrap();
    assert!(settings.get("iroriBackups").is_none());
    assert!(settings.get("iroriSync").is_none());
    b.restore_backup(
        &backup,
        BackupParts {
            settings: true,
            ..BackupParts::ALL
        },
    )
    .unwrap();
    assert_eq!(b.settings.app().backups.folder, chosen);

    // A chosen folder that isn't there is reported, not created.
    let gone = folder.path().join("unplugged");
    b.settings
        .update_app(|a| a.backups.folder = gone.to_string_lossy().into_owned());
    assert!(b.runtime().block_on(b.back_up_now()).is_err());
    assert!(!gone.exists());
    assert!(b.backup_status().last_error.is_some());
    b.settings.update_app(|a| a.backups.folder = String::new());
}

#[test]
fn backups_go_to_the_cloud_once_and_come_back_on_another_computer() {
    use super::copies::CopyKind;
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    let b = Backend::start_headless(|_, _| vec![]).unwrap();
    let cloud = tempfile::tempdir().unwrap();
    let backups = tempfile::tempdir().unwrap();
    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Folder;
        a.sync.folder = cloud.path().to_string_lossy().into_owned();
        a.sync.copies.backups = irori_settings_schema::CopyMode::Manual;
        a.backups.folder = backups.path().to_string_lossy().into_owned();
    });
    let made = b.runtime().block_on(b.back_up_now()).unwrap();
    let name = made.file_name().unwrap().to_string_lossy().into_owned();

    let reports = b.runtime().block_on(b.send_cloud_copies(None)).unwrap();
    assert_eq!((reports.len(), reports[0].sent), (1, 1));
    let me = b.sync_status().device_id;
    let devices = cloud.path().join(target::DIR).join("devices");
    assert!(devices.join(&me).join("backups").join(&name).is_file());
    assert!(devices.join(&me).join("device.json").is_file());
    // Unchanged, it isn't sent again.
    let reports = b.runtime().block_on(b.send_cloud_copies(None)).unwrap();
    assert_eq!((reports[0].sent, reports[0].unchanged), (0, 1));
    let status = b.cloud_copies_status();
    assert_eq!(status[0].kind, CopyKind::Backups);
    assert_eq!(status[0].last.as_ref().unwrap().unchanged, 1);

    // Another computer's copies, brought back here without replacing
    // anything.
    let laptop = devices.join("laptop");
    std::fs::create_dir_all(laptop.join("backups")).unwrap();
    std::fs::write(
        laptop.join("device.json"),
        r#"{"id": "laptop", "name": "Laptop", "os": "windows", "updated": "2026-11-01T10:00:00Z"}"#,
    )
    .unwrap();
    std::fs::write(laptop.join("backups").join("irori-laptop.json"), b"{}").unwrap();
    std::fs::write(laptop.join("backups").join(&name), b"theirs").unwrap();
    let found = b.runtime().block_on(b.cloud_devices()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Laptop");
    let came = b
        .runtime()
        .block_on(b.bring_back_cloud_copies(&found[0], CopyKind::Backups))
        .unwrap();
    assert_eq!(came, 1);
    assert!(backups.path().join("irori-laptop.json").is_file());
    assert_ne!(
        std::fs::read(backups.path().join(&name)).unwrap(),
        b"theirs"
    );

    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Off;
        a.sync.copies.backups = irori_settings_schema::CopyMode::Off;
        a.backups.folder = String::new();
    });
}

fn test_png_bytes(rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

struct MockSideloadBridge {
    apps: parking_lot::Mutex<Vec<LocalSideloadApp>>,
    created: parking_lot::Mutex<Vec<SyncedSideloadCreate>>,
}

impl MockSideloadBridge {
    fn new(apps: Vec<LocalSideloadApp>) -> Arc<Self> {
        Arc::new(Self {
            apps: parking_lot::Mutex::new(apps),
            created: parking_lot::Mutex::new(Vec::new()),
        })
    }
}

#[irori_core::async_trait]
impl SideloadSyncBridge for MockSideloadBridge {
    fn list_apps(&self) -> Vec<LocalSideloadApp> {
        self.apps.lock().clone()
    }

    async fn add_synced_app(
        &self,
        entry: SyncedSideloadCreate,
    ) -> anyhow::Result<irori_core::GameId> {
        let id = irori_core::GameId::new(irori_core::Runner::Sideload, entry.app_name.clone());
        self.created.lock().push(entry.clone());
        self.apps.lock().push(LocalSideloadApp {
            app_name: entry.app_name,
            title: entry.title,
            platform: entry.platform,
            browser_url: entry.browser_url,
            custom_user_agent: entry.custom_user_agent,
            launch_fullscreen: entry.launch_fullscreen,
            cover_art: entry.cover_art,
            background_art: entry.background_art,
            icon_art: entry.icon_art,
            description: entry.description,
            developer: entry.developer,
            release_date: entry.release_date,
            genres: entry.genres,
            remote_path_hint: entry.remote_path_hint,
            ..Default::default()
        });
        Ok(id)
    }
}

#[test]
fn sideloads_and_artwork_sync_respect_all_three_modes_and_security_guards() {
    use irori_core::{InstallPlatform, game::GameOverrides};
    use irori_settings_schema::SyncArtworkMode;
    let _guard = SYNC_TEST_LOCK.lock();

    isolate_paths();
    let folder = tempfile::tempdir().unwrap();
    let art_dir = tempfile::tempdir().unwrap();
    let local_banner = art_dir.path().join("banner.png");
    let local_override = art_dir.path().join("ov-cover.png");
    let bad_svg = art_dir.path().join("bad.svg");
    std::fs::write(&local_banner, test_png_bytes([10, 20, 30])).unwrap();
    std::fs::write(&local_override, test_png_bytes([40, 50, 60])).unwrap();
    std::fs::write(&bad_svg, b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();

    // 1. Device A publishes a sideload with https cover + local banner + invalid SVG icon,
    // plus a custom override with a local cover file.
    let b = Backend::start_headless(|_, _| vec![]).unwrap();
    let bridge_a = MockSideloadBridge::new(vec![LocalSideloadApp {
        app_name: "sid12345".into(),
        title: "Hollow Knight".into(),
        platform: InstallPlatform::Windows,
        executable: Some(PathBuf::from("/games/hk/hollow_knight.exe")),
        cover_art: Some("https://cdn.example/hk-cover.jpg".into()),
        background_art: Some(local_banner.to_string_lossy().into_owned()),
        icon_art: Some(bad_svg.to_string_lossy().into_owned()),
        ..Default::default()
    }]);
    b.set_sideload_sync_bridge(bridge_a);
    let gog_id = irori_core::GameId::new(irori_core::Runner::Gog, "art-ov-test");
    b.userdata.set_overrides(
        &gog_id,
        GameOverrides {
            title: Some("Custom GOG".into()),
            art_cover: Some(local_override.to_string_lossy().into_owned()),
            ..Default::default()
        },
    );

    // Off mode publishes zero art.
    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Folder;
        a.sync.folder = folder.path().to_string_lossy().into_owned();
        a.sync.device_name = "Desktop".into();
        a.sync.artwork = SyncArtworkMode::Off;
    });
    b.runtime().block_on(b.sync_now()).unwrap();
    let dev_a_id = b.sync_status().device_id;
    let file_path = folder
        .path()
        .join(target::DIR)
        .join(format!("{dev_a_id}.json"));
    let published_off: DeviceFile =
        serde_json::from_slice(&std::fs::read(&file_path).unwrap()).unwrap();
    assert_eq!(published_off.sideloads.len(), 1);
    assert_eq!(published_off.sideloads[0].cover_art, None);
    assert_eq!(published_off.sideloads[0].background_art, None);
    assert!(published_off.shared.registers.art_files.is_empty());

    // LinksOnly publishes the https cover, skips local banner and SVG.
    b.settings
        .update_app(|a| a.sync.artwork = SyncArtworkMode::LinksOnly);
    b.runtime().block_on(b.sync_now()).unwrap();
    let published_links: DeviceFile =
        serde_json::from_slice(&std::fs::read(&file_path).unwrap()).unwrap();
    assert!(matches!(
        published_links.sideloads[0].cover_art,
        Some(art::SyncedArt::Url { .. })
    ));
    assert_eq!(published_links.sideloads[0].background_art, None);
    assert!(
        !folder
            .path()
            .join(target::DIR)
            .join("devices")
            .join(&dev_a_id)
            .join("art")
            .exists()
    );

    // LinksAndFiles uploads valid PNGs (banner + override cover) and skips SVG.
    b.settings
        .update_app(|a| a.sync.artwork = SyncArtworkMode::LinksAndFiles);
    b.runtime().block_on(b.sync_now()).unwrap();
    let published_files: DeviceFile =
        serde_json::from_slice(&std::fs::read(&file_path).unwrap()).unwrap();
    assert!(matches!(
        published_files.sideloads[0].background_art,
        Some(art::SyncedArt::File { .. })
    ));
    assert_eq!(published_files.sideloads[0].icon_art, None);
    assert!(
        published_files
            .shared
            .registers
            .art_files
            .contains_key(&gog_id.key())
    );

    // 2. Simulate receiving from another computer ("deck") with a synced sideload
    // that has both web art and a local art file, plus a tampered file reference.
    let remote_png = test_png_bytes([90, 100, 110]);
    let remote_sha = art::sha256_hex(&remote_png);
    let remote_art_dir = folder.path().join(target::DIR).join("devices/deck/art");
    std::fs::create_dir_all(&remote_art_dir).unwrap();
    std::fs::write(
        remote_art_dir.join(format!("{remote_sha}.png")),
        &remote_png,
    )
    .unwrap();
    std::fs::write(remote_art_dir.join("tampered.png"), b"not matching hash").unwrap();

    let mut remote_file = other_device();
    remote_file.shared.sessions.clear();
    remote_file.sideloads.push(sideload::SyncedSideload {
        app_name: "remote99".into(),
        title: "Celeste Modded".into(),
        platform: InstallPlatform::Linux,
        cover_art: Some(art::SyncedArt::Url {
            url: "https://cdn.example/celeste.png".into(),
        }),
        background_art: Some(art::SyncedArt::File {
            device: "deck".into(),
            file: format!("{remote_sha}.png"),
            sha256: remote_sha.clone(),
        }),
        icon_art: Some(art::SyncedArt::File {
            device: "deck".into(),
            file: "../escape.png".into(),
            sha256: remote_sha,
        }),
        executable_hint: Some("~/Games/Celeste/Celeste".into()),
        ..Default::default()
    });
    std::fs::write(
        folder.path().join(target::DIR).join("deck.json"),
        serde_json::to_vec(&remote_file).unwrap(),
    )
    .unwrap();

    b.runtime().block_on(b.sync_now()).unwrap();
    let status = b.sync_status();
    assert_eq!(status.remote_sideloads.len(), 1);
    assert_eq!(status.remote_sideloads[0].app_name, "remote99");
    assert_eq!(
        status.remote_sideloads[0].hint.as_deref(),
        Some("~/Games/Celeste/Celeste")
    );

    // Dismiss hides it; restore brings it back.
    b.dismiss_remote_sideload("remote99");
    assert!(b.sync_status().remote_sideloads.is_empty());
    assert_eq!(b.sync_status().dismissed_sideload_count, 1);
    b.restore_dismissed_sideloads();
    assert_eq!(b.sync_status().remote_sideloads.len(), 1);

    // Adding preserves id, downloads verified PNG, drops path-traversal icon.
    let bridge_b = MockSideloadBridge::new(Vec::new());
    b.set_sideload_sync_bridge(bridge_b.clone());
    let created_id = b
        .runtime()
        .block_on(b.add_remote_sideload("remote99"))
        .unwrap();
    assert_eq!(
        created_id,
        irori_core::GameId::new(irori_core::Runner::Sideload, "remote99")
    );
    let created = bridge_b.created.lock();
    assert_eq!(created.len(), 1);
    assert_eq!(
        created[0].cover_art.as_deref(),
        Some("https://cdn.example/celeste.png")
    );
    assert!(
        created[0]
            .background_art
            .as_deref()
            .is_some_and(|p| PathBuf::from(p).is_file())
    );
    assert_eq!(created[0].icon_art, None);
    assert_eq!(
        created[0].remote_path_hint.as_deref(),
        Some("~/Games/Celeste/Celeste")
    );
    assert!(b.sync_status().remote_sideloads.is_empty());

    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Off;
        a.sync.artwork = SyncArtworkMode::LinksOnly;
    });
}

#[test]
fn artwork_off_does_not_apply_remote_art_or_erase_other_devices_art() {
    use irori_core::game::GameOverrides;
    use irori_settings_schema::SyncArtworkMode;

    let mut remote_shared = Shared::default();
    remote_shared.registers.overrides.insert(
        "steam:1".into(),
        Reg {
            value: Some(GameOverrides {
                title: Some("Remote Title".into()),
                art_cover: Some("https://cdn.example/remote.png".into()),
                ..Default::default()
            }),
            at: 2_000,
            by: "pc-a".into(),
            over: 0,
        },
    );

    let mut local_data = UserData::default();
    local_data.overrides.insert(
        "steam:1".into(),
        GameOverrides {
            art_cover: Some("/local/my-cover.png".into()),
            ..Default::default()
        },
    );

    let merged = merge::merge_with_artwork(
        Local {
            device: "pc-b",
            data: &local_data,
            sessions: &[],
            registers: &Registers::default(),
            known_playtime: &BTreeSet::new(),
            now: 3_000,
            clock: 0,
            synced: Some(1_000),
        },
        &[&remote_shared],
        SyncArtworkMode::Off,
        None,
    );

    // Local computer gets the remote title, keeps its own local art, and does
    // not overwrite pc-a's art in the register.
    let applied = &merged.data.overrides["steam:1"];
    assert_eq!(applied.title.as_deref(), Some("Remote Title"));
    assert_eq!(applied.art_cover.as_deref(), Some("/local/my-cover.png"));
    assert_eq!(
        merged.registers.overrides["steam:1"]
            .value
            .as_ref()
            .and_then(|o| o.art_cover.as_deref()),
        Some("https://cdn.example/remote.png")
    );
}

#[test]
fn sync_exchanges_portable_game_settings_and_preserves_local_paths() {
    let _guard = SYNC_TEST_LOCK.lock();
    crate::tests::isolate_paths();
    let sync_root = tempfile::tempdir().unwrap();
    let sync_dir = sync_root.path().join(target::DIR);
    std::fs::create_dir_all(&sync_dir).unwrap();

    let id = irori_core::GameId::new(irori_core::Runner::Gog, "sync-gs-hades");
    let mut remote_gs = BTreeMap::new();
    let mut game_regs = BTreeMap::new();
    game_regs.insert(
        "launcherArgs".to_string(),
        Reg {
            value: Some(serde_json::json!("-dx11 -skipintro")),
            at: 10_000,
            by: "other-pc".into(),
            over: 0,
        },
    );
    game_regs.insert(
        "iroriLudusaviTitle".to_string(),
        Reg {
            value: Some(serde_json::json!("Hades")),
            at: 10_000,
            by: "other-pc".into(),
            over: 0,
        },
    );
    // Hostile/local-only key injected in remote file must be ignored.
    game_regs.insert(
        "beforeLaunchScriptPath".to_string(),
        Reg {
            value: Some(serde_json::json!("/tmp/evil.sh")),
            at: 10_000,
            by: "other-pc".into(),
            over: 0,
        },
    );
    remote_gs.insert(id.key(), game_regs);

    let remote_file = DeviceFile {
        format: FORMAT.into(),
        version: VERSION,
        device: SyncDevice {
            id: "other-pc".into(),
            name: "Desktop".into(),
            os: "linux".into(),
            irori_version: "1.6.8".into(),
            updated: "2026-12-01T10:00:00Z".into(),
        },
        shared: Shared {
            registers: Registers {
                game_settings: remote_gs,
                ..Default::default()
            },
            ..Default::default()
        },
        sideloads: Vec::new(),
    };
    std::fs::write(
        sync_dir.join("other-pc.json"),
        serde_json::to_vec(&remote_file).unwrap(),
    )
    .unwrap();

    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    b.settings
        .set_game_value(&id, "winePrefix", Some(serde_json::json!("/home/deck/pfx")));
    b.settings.set_game_value(
        &id,
        "iroriLudusaviAutoBackup",
        Some(serde_json::json!(true)),
    );
    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Folder;
        a.sync.folder = sync_root.path().to_string_lossy().into_owned();
        a.sync.game_settings = true;
        a.sync.playtime_only = false;
    });

    b.runtime().block_on(b.sync_now()).unwrap();

    let local = b.settings.overrides(&id);
    assert_eq!(
        local.0.get("launcherArgs"),
        Some(&serde_json::json!("-dx11 -skipintro"))
    );
    assert_eq!(
        local.0.get("iroriLudusaviTitle"),
        Some(&serde_json::json!("Hades"))
    );
    assert_eq!(
        local.0.get("winePrefix"),
        Some(&serde_json::json!("/home/deck/pfx"))
    );
    assert_eq!(
        local.0.get("iroriLudusaviAutoBackup"),
        Some(&serde_json::json!(true))
    );
    assert!(!local.0.contains_key("beforeLaunchScriptPath"));

    // Verify our published device file includes portable keys and excludes winePrefix.
    let own_id = b.sync_status().device_id;
    let published: DeviceFile =
        serde_json::from_slice(&std::fs::read(sync_dir.join(format!("{own_id}.json"))).unwrap())
            .unwrap();
    let published_game = &published.shared.registers.game_settings[&id.key()];
    assert!(published_game.contains_key("iroriLudusaviAutoBackup"));
    assert!(!published_game.contains_key("winePrefix"));

    b.settings.remove_game(&id);
    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Off;
    });
}
