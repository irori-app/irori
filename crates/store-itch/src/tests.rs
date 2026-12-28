//! End-to-end tests against an in-process itch.io server.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Once};

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, LaunchEnvironment, Outcome, Paths, RemoveArgs,
    SessionExpired, Store, UpdateRequest, WineKind, WineLaunch,
};
use irori_depot::test_server::{Resp, TestServer, serve_bytes};
use irori_settings_schema::{AppSettings, OpContext};
use serde_json::json;

use super::*;
use crate::extract::tests::zip_bytes;

const KEY: &str = "Ab3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7cDe0f";

fn isolate_paths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let root = std::env::temp_dir().join(format!("irori-itch-{}", std::process::id()));
        Paths::init(Paths::under(&root));
    });
}

struct Fixture {
    _dir: tempfile::TempDir,
    games: PathBuf,
    store: Arc<ItchStore>,
    _server: TestServer,
    /// Bumped to publish a new version of the upload.
    version: Arc<AtomicU8>,
    revoked: Arc<AtomicBool>,
}

fn archive(version: u8) -> Vec<u8> {
    let exe = format!("MZ game v{version}");
    zip_bytes(&[
        ("Game/Game.exe", exe.as_bytes()),
        ("Game/unins000.exe", &[0u8; 64]),
        ("Game/data/level.dat", &[version; 32]),
    ])
}

fn fixture() -> Fixture {
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("games");
    let version = Arc::new(AtomicU8::new(1));
    let revoked = Arc::new(AtomicBool::new(false));
    let (v, r) = (version.clone(), revoked.clone());
    let server = TestServer::start(move |req| {
        let n = v.load(Ordering::SeqCst);
        if req.path.starts_with("/files/") {
            return serve_bytes(req, &archive(n), true);
        }
        if req.header("authorization") != Some(KEY) || r.load(Ordering::SeqCst) {
            return Resp {
                status: 401,
                ..Resp::json(json!({"errors": ["invalid key"]}))
            };
        }
        match req.path.as_str() {
            "/profile" => Resp::json(
                json!({"user": {"id": 42, "username": "player", "display_name": "Player One"}}),
            ),
            p if p.starts_with("/profile/owned-keys?page=1") => Resp::json(json!({"owned_keys": [
                {"id": 500, "game_id": 7, "created_at": "2024-03-01T10:00:00Z", "game": {
                    "id": 7, "title": "Tiny Dungeon", "url": "https://dev.itch.io/tiny-dungeon",
                    "short_text": "A small roguelike", "classification": "game", "type": "default",
                    "cover_url": "https://img.itch.zone/cover.png",
                    "platforms": {"windows": "all", "linux": "all"},
                    "user": {"id": 1, "username": "dev", "display_name": "Dev"}}},
                {"id": 501, "game_id": 8, "game": {"id": 8, "title": "Soundtrack Only",
                    "classification": "soundtrack", "type": "default"}}
            ]})),
            "/games/7/uploads?download_key_id=500" => Resp::json(json!({"uploads": [
                {"id": 3, "storage": "hosted", "filename": "tiny-dungeon-win.zip", "type": "default",
                 "size": archive(n).len(), "platforms": {"windows": "all"},
                 "updated_at": format!("2024-04-0{n}T00:00:00Z")},
                {"id": 4, "storage": "hosted", "filename": "ost.zip", "type": "soundtrack",
                 "size": 10, "platforms": {"windows": "all"}}
            ]})),
            "/uploads/3/download?download_key_id=500" => Resp {
                status: 302,
                headers: vec![(
                    "Location".into(),
                    format!("/files/{n}/tiny-dungeon-win.zip"),
                )],
                ..Default::default()
            },
            _ => Resp::status(404),
        }
    });
    let settings_games = games.clone();
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            itch_io: true,
            default_install_path: settings_games.to_string_lossy().into_owned(),
            ..Default::default()
        })
    });
    let store = ItchStore::with_layout(
        EventBus::new(),
        settings,
        Layout {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
        },
        &server.base(),
    );
    Fixture {
        _dir: dir,
        games,
        store,
        _server: server,
        version,
        revoked,
    }
}

fn request(f: &Fixture) -> LaunchRequest {
    LaunchRequest {
        settings: Default::default(),
        environment: LaunchEnvironment {
            without_wine: false,
            env: Default::default(),
            env_remove: Vec::new(),
            wrappers: vec![],
            wine: Some(WineLaunch {
                bin: "/opt/wine/bin/wine".into(),
                build_bin: "/opt/wine/bin/wine".into(),
                kind: WineKind::Wine,
                prefix: f.games.join("prefix"),
                uses_umu: false,
                proton_verb: "waitforexitandrun",
            }),
        },
        option: None,
        extra_args: vec![],
        offline: false,
        skip_version_check: false,
        log_file: f.games.join("launch.log"),
    }
}

#[tokio::test]
async fn logs_in_installs_updates_and_uninstalls() {
    let f = fixture();
    let s = &f.store;
    s.init().await.unwrap();
    assert!(s.user().is_none());
    assert!(s.login("not a key").await.is_err());
    let wrong = s
        .login("Zz3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7cDe0f")
        .await
        .unwrap_err();
    assert!(wrong.to_string().contains("did not accept"), "{wrong:#}");
    let user = s.login(&format!("key: {KEY} View")).await.unwrap();
    assert_eq!(user.display_name, "Player One");

    // Regression for #833: sign-in page text that includes hidden Lapis CSRF
    // tokens ahead of the 40-character API key must still log in with the key.
    let csrf = "WyJOdzduIiwxNzk3NzIxNjIyLCJ5bjhmVzhvZWxiclUzTEoiXQ==.c4lIimdbM+Q7r52xelTc89fE9PU=";
    let with_csrf = format!("API keys\nGenerate new API key\n{csrf}\n{csrf}\n{KEY}\n{csrf}");
    let user = s.login(&with_csrf).await.unwrap();
    assert_eq!(user.display_name, "Player One");

    s.refresh(false).await.unwrap();
    let games = s.games();
    assert_eq!(games.len(), 1, "the soundtrack is not a game");
    let game = s.game("7").unwrap();
    assert_eq!(game.title, "Tiny Dungeon");
    assert_eq!(game.developer.as_deref(), Some("Dev"));
    assert!(game.installable && !game.is_installed);
    assert!(game.platforms.contains(&InstallPlatform::Linux));
    assert!(
        s.install_info("7", InstallPlatform::Mac, &Default::default())
            .await
            .is_err()
    );
    let info = s
        .install_info("7", InstallPlatform::Windows, &Default::default())
        .await
        .unwrap();
    assert_eq!(info.download_size, archive(1).len() as u64);

    let outcome = s
        .install(
            "7",
            &InstallRequest {
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    let dir = f.games.join("Tiny Dungeon");
    assert_eq!(
        std::fs::read(dir.join("Game/Game.exe")).unwrap(),
        b"MZ game v1"
    );
    assert!(!f.games.join(".itch-download").join("7").exists());
    let installed = s.game("7").unwrap();
    assert!(installed.is_installed);
    let install = installed.install.as_ref().unwrap();
    assert_eq!(
        install.executable,
        Path::new("Game").join("Game.exe").to_string_lossy()
    );
    assert_eq!(install.version, "2024-04-01");
    assert!(s.updatable_games().await.unwrap().is_empty());

    let plan = s
        .launch("7", &request(&f), OpContext::detached())
        .await
        .unwrap();
    if !cfg!(windows) {
        assert_eq!(plan.command.program, PathBuf::from("/opt/wine/bin/wine"));
    }

    // A new upload date is an update; pinning hides it.
    f.version.store(2, Ordering::SeqCst);
    assert_eq!(s.updatable_games().await.unwrap(), ["7"]);
    s.set_version_pinned("7", true).await.unwrap();
    assert!(s.updatable_games().await.unwrap().is_empty());
    s.set_version_pinned("7", false).await.unwrap();
    let outcome = s
        .update("7", &UpdateRequest::default(), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    assert_eq!(
        std::fs::read(dir.join("Game/Game.exe")).unwrap(),
        b"MZ game v2"
    );
    assert_eq!(
        std::fs::read(dir.join("Game/data/level.dat")).unwrap(),
        [2; 32]
    );
    assert!(!f.games.join(".Tiny Dungeon.itch-new").exists());
    assert!(!f.games.join(".Tiny Dungeon.itch-old").exists());
    assert!(s.updatable_games().await.unwrap().is_empty());

    // A restarted store knows the install and the library without network.
    let again = ItchStore::with_layout(
        EventBus::new(),
        s.settings.clone(),
        s.layout.clone(),
        "http://127.0.0.1:1",
    );
    again.init().await.unwrap();
    assert!(again.is_logged_in());
    assert!(again.game("7").unwrap().is_installed);

    s.uninstall(
        "7",
        RemoveArgs {
            delete_files: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(!dir.exists());
    assert!(!s.game("7").unwrap().is_installed);

    s.logout().await.unwrap();
    assert!(s.user().is_none());
    assert!(s.games().is_empty());
}

#[tokio::test]
async fn a_revoked_key_asks_to_log_in_again() {
    let f = fixture();
    f.store.init().await.unwrap();
    f.store.login(KEY).await.unwrap();
    f.revoked.store(true, Ordering::SeqCst);
    let e = f.store.refresh(false).await.unwrap_err();
    assert_eq!(SessionExpired::of(&e).unwrap().runner, Runner::Itch);
}

#[tokio::test]
async fn refuses_to_install_into_a_folder_with_files() {
    let f = fixture();
    f.store.init().await.unwrap();
    f.store.login(KEY).await.unwrap();
    f.store.refresh(false).await.unwrap();
    let dir = f.games.join("Tiny Dungeon");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("keep.txt"), b"mine").unwrap();
    let outcome = f
        .store
        .install(
            "7",
            &InstallRequest {
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(matches!(outcome, Outcome::Error(e) if e.contains("not empty")));
    assert_eq!(std::fs::read(dir.join("keep.txt")).unwrap(), b"mine");
}

#[tokio::test]
async fn turned_off_means_no_login_or_install() {
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let store = ItchStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        Layout {
            config: dir.path().join("c"),
            cache: dir.path().join("k"),
        },
        "http://127.0.0.1:1",
    );
    store.init().await.unwrap();
    assert!(store.login(KEY).await.is_err());
    store.refresh(false).await.unwrap();
    assert!(store.games().is_empty());
    assert!(store.user().is_none());
}

#[tokio::test]
async fn a_folder_the_itch_app_installed_keeps_its_updates() {
    use std::io::Write as _;
    let f = fixture();
    let s = &f.store;
    s.init().await.unwrap();
    s.login(KEY).await.unwrap();
    s.refresh(false).await.unwrap();
    let receipt = |dir: &Path, json: &[u8]| {
        std::fs::create_dir_all(dir.join("Game")).unwrap();
        std::fs::write(dir.join("Game/Game.exe"), b"MZ game v1").unwrap();
        std::fs::create_dir_all(dir.join(".itch")).unwrap();
        let file = std::fs::File::create(dir.join(".itch/receipt.json.gz")).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        gz.write_all(json).unwrap();
        gz.finish().unwrap();
    };

    // Another game's receipt (a folder copied over) says nothing here.
    let copied = f.games.join("Copied");
    receipt(
        &copied,
        br#"{"game":{"id":99},"upload":{"id":3,"buildId":12}}"#,
    );
    s.import("7", &copied, InstallPlatform::Windows)
        .await
        .unwrap();
    f.version.store(2, Ordering::SeqCst);
    assert!(
        s.updatable_games().await.unwrap().is_empty(),
        "without a receipt of its own, no updates are offered"
    );
    s.uninstall("7", RemoveArgs::default()).await.unwrap();
    f.version.store(1, Ordering::SeqCst);

    // As the itch app writes it: Go's time, without fractions.
    let dir = f.games.join("From the itch app");
    receipt(
        &dir,
        br#"{"game":{"id":7},"upload":{"id":3,"updatedAt":"2024-04-01T00:00:00Z"},"build":null}"#,
    );
    s.import("7", &dir, InstallPlatform::Windows).await.unwrap();
    assert!(s.game("7").unwrap().is_installed);
    assert!(
        s.updatable_games().await.unwrap().is_empty(),
        "the installed upload is the newest"
    );
    f.version.store(2, Ordering::SeqCst);
    assert_eq!(s.updatable_games().await.unwrap(), ["7"]);
}

#[tokio::test]
async fn syncs_playtime_uploads_offline_queue_and_reads_summaries() {
    use std::sync::Mutex;
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("games");
    let fail_posts = Arc::new(AtomicBool::new(false));
    let scope_denied = Arc::new(AtomicBool::new(false));
    let posted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let summary_hits = Arc::new(AtomicU8::new(0));
    let total_secs = Arc::new(std::sync::atomic::AtomicU64::new(1680));

    let (fp, sd, po, sh, ts) = (
        fail_posts.clone(),
        scope_denied.clone(),
        posted.clone(),
        summary_hits.clone(),
        total_secs.clone(),
    );
    let server = TestServer::start(move |req| {
        if req.path.starts_with("/files/") {
            return serve_bytes(req, &archive(1), true);
        }
        if req.header("authorization") != Some(KEY) {
            return Resp {
                status: 401,
                ..Resp::json(json!({"errors": ["invalid key"]}))
            };
        }
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/profile") => Resp::json(
                json!({"user": {"id": 42, "username": "player", "display_name": "Player One"}}),
            ),
            ("GET", p) if p.starts_with("/profile/owned-keys?page=1") => {
                Resp::json(json!({"owned_keys": [
                    {"id": 500, "game_id": 7, "game": {
                        "id": 7, "title": "Tiny Dungeon", "classification": "game", "type": "default",
                        "platforms": {"windows": "all", "linux": "all"}}}
                ]}))
            }
            ("GET", "/games/7/uploads?download_key_id=500") => Resp::json(json!({"uploads": [
                {"id": 3, "storage": "hosted", "filename": "tiny-dungeon-win.zip", "type": "default",
                 "size": archive(1).len(), "platforms": {"windows": "all"},
                 "updated_at": "2024-04-01T00:00:00Z"}
            ]})),
            ("GET", "/uploads/3/download?download_key_id=500") => Resp {
                status: 302,
                headers: vec![("Location".into(), "/files/1/tiny-dungeon-win.zip".into())],
                ..Default::default()
            },
            ("GET", "/profile/game-sessions/summaries/7") => {
                sh.fetch_add(1, Ordering::SeqCst);
                if sd.load(Ordering::SeqCst) {
                    return Resp {
                        status: 403,
                        ..Resp::json(json!({"errors": ["invalid scope"]}))
                    };
                }
                let secs = ts.load(Ordering::SeqCst);
                Resp::json(json!({
                    "summary": {
                        "seconds_run": secs,
                        "last_run_at": "2026-11-27T18:00:00Z"
                    }
                }))
            }
            ("POST", "/profile/game-sessions") => {
                if sd.load(Ordering::SeqCst) {
                    return Resp {
                        status: 403,
                        ..Resp::json(json!({"errors": ["invalid scope"]}))
                    };
                }
                if fp.load(Ordering::SeqCst) {
                    return Resp::status(503);
                }
                let body = String::from_utf8_lossy(&req.body).into_owned();
                po.lock().unwrap().push(body);
                let secs = ts.fetch_add(180, Ordering::SeqCst) + 180;
                Resp::json(json!({
                    "summary": {
                        "seconds_run": secs,
                        "last_run_at": "2026-11-27T18:30:00Z"
                    }
                }))
            }
            _ => Resp::status(404),
        }
    });

    let sync_disabled = Arc::new(AtomicBool::new(false));
    let sync_flag = sync_disabled.clone();
    let settings_games = games.clone();
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            itch_io: true,
            disable_playtime_sync: sync_flag.load(Ordering::SeqCst),
            default_install_path: settings_games.to_string_lossy().into_owned(),
            ..Default::default()
        })
    });
    let layout = Layout {
        config: dir.path().join("config"),
        cache: dir.path().join("cache"),
    };
    let store = ItchStore::with_layout(EventBus::new(), settings, layout.clone(), &server.base());
    store.init().await.unwrap();
    store.login(KEY).await.unwrap();
    store.refresh(false).await.unwrap();
    store
        .install(
            "7",
            &InstallRequest {
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();

    // Reading remote playtime populates both minutes and last-played from one summary call.
    let minutes = store.remote_playtime().await.unwrap();
    assert_eq!(minutes.get("7"), Some(&28));
    let last_played = store.remote_last_played().await.unwrap();
    assert_eq!(
        last_played.get("7").map(String::as_str),
        Some("2026-11-27T18:00:00Z")
    );
    assert_eq!(summary_hits.load(Ordering::SeqCst), 1);

    // A second call inside the 6-hour throttle window reuses the cache with zero requests.
    assert_eq!(store.remote_playtime().await.unwrap().get("7"), Some(&28));
    assert_eq!(summary_hits.load(Ordering::SeqCst), 1);

    // Transient upload failure keeps the session queued; refresh flushes it later.
    fail_posts.store(true, Ordering::SeqCst);
    store.after_exit("7", 180).await.unwrap();
    assert!(posted.lock().unwrap().is_empty());
    let queued: Vec<playtime::QueuedSession> =
        irori_core_io::json_store::read_or_default(&layout.playtime_queue_file());
    assert_eq!(queued.len(), 1);

    fail_posts.store(false, Ordering::SeqCst);
    store.refresh(false).await.unwrap();
    assert_eq!(posted.lock().unwrap().len(), 1);
    let queued: Vec<playtime::QueuedSession> =
        irori_core_io::json_store::read_or_default(&layout.playtime_queue_file());
    assert!(queued.is_empty());
    // Summary from POST updated the cached playtime immediately (1680 + 180 = 1860s = 31 min).
    assert_eq!(store.remote_playtime().await.unwrap().get("7"), Some(&31));
    assert_eq!(
        store
            .remote_last_played()
            .await
            .unwrap()
            .get("7")
            .map(String::as_str),
        Some("2026-11-27T18:30:00Z")
    );

    // Disabling playtime sync suppresses both reads and uploads.
    sync_disabled.store(true, Ordering::SeqCst);
    assert!(store.remote_playtime().await.unwrap().is_empty());
    store.after_exit("7", 240).await.unwrap();
    assert_eq!(posted.lock().unwrap().len(), 1);
    sync_disabled.store(false, Ordering::SeqCst);

    // A 403 scope refusal degrades cleanly without triggering SessionExpired.
    scope_denied.store(true, Ordering::SeqCst);
    store.after_exit("7", 120).await.unwrap();
    assert!(store.is_logged_in());
    assert!(store.sessions_unsupported.load(Ordering::Acquire));
}

#[tokio::test]
async fn installs_native_linux_archive_offline_skips_updates_and_keeps_source() {
    isolate_paths();
    let f = fixture();
    let s = &f.store;
    s.init().await.unwrap();
    s.login(KEY).await.unwrap();
    s.refresh(false).await.unwrap();

    let archive_path = f._dir.path().join("downloads/tiny-dungeon-linux.zip");
    std::fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
    std::fs::write(
        &archive_path,
        zip_bytes(&[
            ("Game/tiny-dungeon.x86_64", b"\x7fELFlinux"),
            ("Game/data/world.dat", b"assets"),
        ]),
    )
    .unwrap();

    // Point a restarted store at an unreachable API base to prove zero network
    // traffic occurs during offline installation.
    let offline_store = ItchStore::with_layout(
        EventBus::new(),
        s.settings.clone(),
        s.layout.clone(),
        "http://127.0.0.1:1",
    );
    offline_store.init().await.unwrap();

    let outcome = offline_store
        .install(
            "7",
            &InstallRequest {
                path: f.games.clone(),
                platform: InstallPlatform::Linux,
                installer: Some(archive_path.clone()),
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);

    let game = offline_store.game("7").unwrap();
    assert!(game.is_installed);
    let inst = game.install.as_ref().unwrap();
    let install_dir = f.games.join("Tiny Dungeon");
    assert_eq!(inst.platform, InstallPlatform::Linux);
    assert_eq!(inst.install_path, install_dir.to_string_lossy());
    assert_eq!(
        Path::new(&inst.executable),
        Path::new("Game").join("tiny-dungeon.x86_64")
    );
    assert!(install_dir.join("Game/data/world.dat").is_file());
    assert!(
        archive_path.is_file(),
        "original offline archive must remain untouched on disk"
    );

    // Offline install records upload_id = 0, so update checks skip it cleanly
    // without falsely prompting an update or touching the unreachable API.
    assert_eq!(offline_store.record("7").unwrap().upload_id, 0);
    assert!(offline_store.updatable_games().await.unwrap().is_empty());
}

#[tokio::test]
async fn insufficient_free_space_leaves_no_staging_dir() {
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("Games");
    std::fs::create_dir_all(&games).unwrap();
    let server = TestServer::start(move |req| {
        let p = req.path.split('?').next().unwrap_or("");
        match p {
            "/profile" => Resp::json(json!({"user": {"id": 1, "username": "player"}})),
            "/profile/owned-keys" => Resp::json(json!({
                "owned_keys": [{
                    "id": 42,
                    "game_id": 7,
                    "game": {
                        "id": 7,
                        "title": "Huge Game",
                        "classification": "game",
                        "type": "default",
                        "platforms": {"windows": "all"}
                    }
                }]
            })),
            "/games/7/uploads" => Resp::json(json!({
                "uploads": [{
                    "id": 100,
                    "filename": "huge.zip",
                    "platforms": {"windows": "all"},
                    "size": u64::MAX / 4,
                    "storage": "hosted",
                    "type": "default"
                }]
            })),
            _ => Resp::status(404),
        }
    });
    let games_cfg = games.clone();
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            itch_io: true,
            default_install_path: games_cfg.to_string_lossy().into_owned(),
            ..Default::default()
        })
    });
    let layout = Layout {
        config: dir.path().join("config"),
        cache: dir.path().join("cache"),
    };
    let store = ItchStore::with_layout(EventBus::new(), settings, layout, &server.base());
    store.init().await.unwrap();
    store.login(KEY).await.unwrap();
    store.refresh(false).await.unwrap();

    let outcome = store
        .install(
            "7",
            &InstallRequest {
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    match outcome {
        Outcome::Error(msg) => assert!(
            msg.contains("Not enough free disk space"),
            "unexpected error: {msg}"
        ),
        other => panic!("expected insufficient-space error, got {other:?}"),
    }
    assert!(
        !games.join(".itch-download").exists(),
        "refused install must not leave .itch-download behind"
    );
    assert!(
        !games.join("Huge Game").exists(),
        "refused install must not create empty game folder"
    );
}
