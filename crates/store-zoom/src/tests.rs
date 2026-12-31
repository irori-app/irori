//! Store-level tests against an in-process fake of the ZOOM API.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, LaunchEnvironment, Outcome, RemoveArgs, Store,
    cmd_spec::CancellationToken,
};
use irori_settings_schema::{AppSettings, LaunchRequest, OpContext};
use md5::{Digest as _, Md5};
use serde_json::json;

use super::*;
use crate::extract::tests::make_tar_gz;
use crate::test_server::{Req, Resp, TestServer, serve_bytes};

struct Fixture {
    _dir: tempfile::TempDir,
    games_dir: PathBuf,
    server: TestServer,
    store: Arc<ZoomStore>,
    new_build: Arc<AtomicBool>,
    slow: Arc<AtomicBool>,
    archive_len: usize,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let archive_path = dir.path().join("src.tar.gz");
    // Incompressible payload so the archive is large enough to interrupt.
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let big: Vec<u8> = (0..600_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    make_tar_gz(
        &archive_path,
        &[
            ("Game/start.sh", b"#!/bin/sh\necho hi\n", 0o644),
            ("Game/data.bin", &big, 0o644),
        ],
    );
    let archive = Arc::new(std::fs::read(&archive_path).unwrap());
    let archive_len = archive.len();
    let md5 = hex::encode(Md5::digest(&*archive));
    let new_build = Arc::new(AtomicBool::new(false));
    let slow = Arc::new(AtomicBool::new(false));
    let (nb, sl) = (new_build.clone(), slow.clone());
    let server = TestServer::start(move |req: &Req| {
        let authed = req.header("authorization") == Some("Bearer good-token-123456");
        let host = req.header("host").unwrap_or_default().to_string();
        match req.path.as_str() {
            p if p.starts_with("/li/") && !authed => Resp::status(401),
            "/li/loggedin" => Resp::json(json!({"name": "player"})),
            "/li/games" => Resp::json(json!({"current_page": 1, "total_pages": 2, "games": [
                {"id": 1, "slug": "first-game", "name": "First Game", "poster_url": "https://p/1.jpg",
                 "description": "One", "store_url": "https://s/1", "operating_systems": ["linux", "windows"],
                 "developers": ["Dev"], "publishers": ["Pub"]}
            ]})),
            "/li/games?page=2" => {
                Resp::json(json!({"current_page": 2, "total_pages": 2, "games": [
                    {"id": 2, "slug": "second", "name": "Second", "poster_url": null, "description": null,
                     "store_url": "", "operating_systems": ["windows"], "developers": [], "publishers": []}
                ]}))
            }
            "/li/game/1/files" => {
                let id = if nb.load(Ordering::SeqCst) {
                    "f2"
                } else {
                    "f1"
                };
                Resp::json(
                    json!({"manual": [], "misc": [], "soundtrack": [], "windows": [],
                    "linux": [{"id": id, "name": "first_game_1.0.2.tar.gz",
                               "size": format!("{archive_len} bytes"), "filename": "first_game_1.0.2.tar.gz",
                               "total_size": archive_len, "md5": md5}]}),
                )
            }
            p if p.starts_with("/li/download/") => {
                Resp::json(json!({"url": format!("http://{host}/bin/game.tar.gz")}))
            }
            "/bin/game.tar.gz" => {
                let mut r = serve_bytes(req, &archive, true);
                if sl.load(Ordering::SeqCst) {
                    r.chunk_delay = Some(Duration::from_millis(15));
                }
                r
            }
            _ => Resp::status(404),
        }
    });
    let games_dir = dir.path().join("Games");
    let app = Arc::new(AppSettings {
        default_install_path: games_dir.to_string_lossy().into_owned(),
        ..Default::default()
    });
    let settings: SettingsFn = Arc::new(move || app.clone());
    let opts = ZoomOptions {
        api_base: server.base(),
        layout: Layout {
            config_dir: dir.path().join("config"),
            cache_dir: dir.path().join("cache"),
        },
        page_delay: Duration::from_millis(1),
    };
    let store = ZoomStore::with_options(EventBus::new(), settings, opts);
    Fixture {
        _dir: dir,
        games_dir,
        server,
        store,
        new_build,
        slow,
        archive_len,
    }
}

fn ctx_with(cancel: CancellationToken, progress: irori_core::ProgressSink) -> OpContext {
    OpContext {
        progress,
        cancel,
        step: Arc::new(|_| {}),
        log_file: None,
        settings: None,
        rate_limiter: None,
    }
}

fn linux_request(f: &Fixture) -> InstallRequest {
    InstallRequest {
        path: f.games_dir.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    }
}

#[cfg(unix)]
#[test]
fn deletion_guard() {
    let protected = [PathBuf::from("/home/u/Games/Irori")];
    assert!(is_safe_to_delete(
        Path::new("/home/u/Games/Irori/game"),
        &protected
    ));
    assert!(!is_safe_to_delete(
        Path::new("/home/u/Games/Irori"),
        &protected
    ));
    assert!(!is_safe_to_delete(Path::new("/home"), &protected));
    assert!(!is_safe_to_delete(Path::new("relative/x/y"), &protected));
}

#[test]
fn extracts_login_token() {
    assert_eq!(
        extract_token("https://www.zoom-platform.com/x?foo=1&li_token=abc%2Bdef&z=2").as_deref(),
        Some("abc+def")
    );
    assert_eq!(
        extract_token("  https://zoom/#li_token=TOKEN123  ").as_deref(),
        Some("TOKEN123")
    );
    assert_eq!(
        extract_token("abcdef0123456789abcdef").as_deref(),
        Some("abcdef0123456789abcdef")
    );
    assert_eq!(extract_token("https://www.zoom-platform.com/login"), None);
    assert_eq!(extract_token("short"), None);
}

#[test]
fn sign_in_window_waits_for_the_redirect() {
    // The window's pattern is matched against every address it visits,
    // starting with the login page, which asks for `return_li_token=true`.
    let re = regex::Regex::new(LI_TOKEN_CAPTURE).unwrap();
    assert!(!re.is_match(api::LOGIN_URL));
    let redirect = "https://www.zoom-platform.com/?li_token=TOKEN123456";
    assert_eq!(&re.captures(redirect).unwrap()[1], "TOKEN123456");
    assert_eq!(extract_token(redirect).as_deref(), Some("TOKEN123456"));
}

#[tokio::test]
async fn login_refresh_install_update_uninstall() {
    let f = fixture();
    let store = &f.store;
    store.init().await.unwrap();
    assert!(store.user().is_none());

    let err = store
        .login("https://www.zoom-platform.com/?li_token=bad-token-0000000")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("did not accept"));

    let user = store
        .login("https://www.zoom-platform.com/?li_token=good-token-123456&x=1")
        .await
        .unwrap();
    assert_eq!(user.display_name, "player");

    store.refresh(false).await.unwrap();
    let games = store.games();
    assert_eq!(games.len(), 2);
    let g1 = store.game("1").unwrap();
    assert_eq!(g1.title, "First Game");
    assert!(g1.is_linux_native);
    assert_eq!(store.game("2").unwrap().art_cover, None);
    assert_eq!(
        store.extra_info("1").await.unwrap().description.as_deref(),
        Some("One")
    );

    let info = store
        .install_info("1", InstallPlatform::Linux, &InstallInfoQuery::default())
        .await
        .unwrap();
    assert_eq!(info.download_size, f.archive_len as u64);
    assert_eq!(info.version.as_deref(), Some("1.0.2"));
    let err = store
        .install_info("1", InstallPlatform::Windows, &InstallInfoQuery::default())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no Windows build"));

    let outcome = store
        .install("1", &linux_request(&f), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    let g1 = store.game("1").unwrap();
    assert!(g1.is_installed);
    let install_dir = f.games_dir.join("first-game");
    let inst = g1.install.as_ref().unwrap();
    assert_eq!(inst.install_path, install_dir.to_string_lossy());
    assert_eq!(
        Path::new(&inst.executable),
        install_dir.join("Game/start.sh")
    );
    assert_eq!(inst.version, "1.0.2");
    assert!(install_dir.join("Game/data.bin").is_file());
    assert!(!f.games_dir.join(".zoom-download").exists());
    assert!(store.is_available("1").await);

    // Launch plan for the native build.
    let req = LaunchRequest {
        settings: Default::default(),
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: vec![],
        offline: false,
        skip_version_check: false,
        log_file: f.games_dir.join("log"),
    };
    let plan = store
        .launch("1", &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(plan.command.program, install_dir.join("Game/start.sh"));

    // Same build → no update; a new file id after a full refresh → update.
    assert!(store.updatable_games().await.unwrap().is_empty());
    f.new_build.store(true, Ordering::SeqCst);
    store.refresh(true).await.unwrap();
    assert_eq!(
        store.updatable_games().await.unwrap(),
        vec!["1".to_string()]
    );
    store.set_version_pinned("1", true).await.unwrap();
    assert!(store.updatable_games().await.unwrap().is_empty());
    store.set_version_pinned("1", false).await.unwrap();
    let outcome = store
        .update("1", &UpdateRequest::default(), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    assert!(store.updatable_games().await.unwrap().is_empty());

    // Moving the install only changes the recorded path.
    let moved = f.games_dir.join("moved");
    std::fs::rename(&install_dir, &moved).unwrap();
    store.set_install_path("1", &moved).await.unwrap();
    assert_eq!(
        Path::new(
            &store
                .game("1")
                .unwrap()
                .install
                .as_ref()
                .unwrap()
                .executable
        ),
        moved.join("Game/start.sh")
    );

    store
        .uninstall(
            "1",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!moved.exists());
    assert!(!store.game("1").unwrap().is_installed);

    store.logout().await.unwrap();
    assert!(store.user().is_none());
    assert!(store.games().is_empty());
}

#[tokio::test]
async fn paused_install_resumes_with_range() {
    let f = fixture();
    let store = &f.store;
    store.init().await.unwrap();
    store.login("li_token=good-token-123456").await.unwrap();
    store.refresh(false).await.unwrap();
    f.slow.store(true, Ordering::SeqCst);

    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    let progress: irori_core::ProgressSink = Arc::new(move |p: irori_core::InstallProgress| {
        if p.bytes_done.unwrap_or(0) > 40_000 {
            c2.cancel();
        }
    });
    let outcome = store
        .install("1", &linux_request(&f), ctx_with(cancel, progress))
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Abort);
    assert!(!store.game("1").unwrap().is_installed);
    let info = store
        .install_info("1", InstallPlatform::Linux, &InstallInfoQuery::default())
        .await
        .unwrap();
    assert!(info.resumable);

    f.slow.store(false, Ordering::SeqCst);
    let outcome = store
        .install("1", &linux_request(&f), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    let ranged_count = f
        .server
        .requests()
        .iter()
        .filter(|r| r.path == "/bin/game.tar.gz")
        .filter(|r| r.header("range").is_some())
        .count();
    assert_eq!(ranged_count, 1, "resume should use one ranged request");
    assert!(f.games_dir.join("first-game/Game/start.sh").is_file());
}

#[tokio::test]
async fn cancelled_install_cleanup() {
    let f = fixture();
    let store = &f.store;
    store.init().await.unwrap();
    store.login("li_token=good-token-123456").await.unwrap();
    store.refresh(false).await.unwrap();
    f.slow.store(true, Ordering::SeqCst);
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    let progress: irori_core::ProgressSink = Arc::new(move |p: irori_core::InstallProgress| {
        if p.bytes_done.unwrap_or(0) > 20_000 {
            c2.cancel();
        }
    });
    let outcome = store
        .install("1", &linux_request(&f), ctx_with(cancel, progress))
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Abort);
    assert!(f.games_dir.join(".zoom-download/1").is_dir());

    // The queue's "cancel and delete files" path.
    store
        .uninstall(
            "1",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!f.games_dir.join(".zoom-download").exists());
}

#[tokio::test]
async fn import_detects_executable() {
    let f = fixture();
    let store = &f.store;
    store.init().await.unwrap();
    let dir = f.games_dir.join("imported");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/Second.exe"), b"MZ").unwrap();
    std::fs::write(dir.join("unins000.exe"), b"MZ").unwrap();
    store
        .import("2", &dir, InstallPlatform::Windows)
        .await
        .unwrap();
    let g = store.game("2").unwrap();
    assert!(g.is_installed);
    assert_eq!(
        Path::new(&g.install.as_ref().unwrap().executable),
        dir.join("bin/Second.exe")
    );
    assert!(
        store
            .import("2", &dir.join("nope"), InstallPlatform::Windows)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn expired_token_logs_out() {
    let f = fixture();
    let store = &f.store;
    store.init().await.unwrap();
    records::save_auth(
        store.layout(),
        &Auth {
            token: "stale-token-0000000".into(),
            username: "old".into(),
        },
    )
    .unwrap();
    store.init().await.unwrap();
    assert!(store.is_logged_in());
    let e = store.refresh(false).await.unwrap_err();
    assert_eq!(
        irori_core::SessionExpired::of(&e).map(|s| s.runner.clone()),
        Some(Runner::Zoom)
    );
    assert!(!store.is_logged_in());
    assert!(!store.layout().auth_file().exists());
}

/// A store against a fake whose library pages count from 0 and refuses the
/// page after the last one (#154).
#[tokio::test]
async fn reads_every_page_of_a_library_counted_from_zero() {
    let dir = tempfile::tempdir().unwrap();
    let game = |id: u32, name: &str| json!({"id": id, "slug": name, "name": name, "operating_systems": ["windows"]});
    let server = TestServer::start(move |req: &Req| match req.path.as_str() {
        "/li/loggedin" => Resp::json(json!({"name": "player"})),
        "/li/games" => Resp::json(
            json!({"current_page": 0, "total_pages": 2, "games": [game(1, "Alien Trilogy")]}),
        ),
        "/li/games?page=1" => Resp::json(
            json!({"current_page": 1, "total_pages": 2, "games": [game(2, "Hatred"), game(1, "Alien Trilogy")]}),
        ),
        _ => Resp::status(404),
    });
    let app = Arc::new(AppSettings {
        default_install_path: dir.path().join("Games").to_string_lossy().into_owned(),
        ..Default::default()
    });
    let settings: SettingsFn = Arc::new(move || app.clone());
    let opts = ZoomOptions {
        api_base: server.base(),
        layout: Layout {
            config_dir: dir.path().join("config"),
            cache_dir: dir.path().join("cache"),
        },
        page_delay: Duration::from_millis(1),
    };
    let store = ZoomStore::with_options(EventBus::new(), settings, opts);
    store.init().await.unwrap();
    store.login("li_token=good-token-123456").await.unwrap();
    store.refresh(false).await.unwrap();
    let mut titles: Vec<String> = store.games().iter().map(|g| g.title.clone()).collect();
    titles.sort();
    assert_eq!(titles, ["Alien Trilogy", "Hatred"]);
}

#[tokio::test]
async fn hides_user_and_games_while_disabled_and_shows_them_when_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(move |req: &Req| match req.path.as_str() {
        "/li/loggedin" => Resp::json(json!({"name": "player"})),
        "/li/games" => Resp::json(json!({
            "current_page": 0,
            "total_pages": 1,
            "games": [{"id": 1, "slug": "test-game", "name": "Test Game", "operating_systems": ["windows"]}]
        })),
        _ => Resp::status(404),
    });
    let enabled = Arc::new(AtomicBool::new(false));
    let enabled_ref = enabled.clone();
    let install_path = dir.path().join("Games").to_string_lossy().into_owned();
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            default_install_path: install_path.clone(),
            zoom_platform: enabled_ref.load(Ordering::SeqCst),
            ..Default::default()
        })
    });
    let opts = ZoomOptions {
        api_base: server.base(),
        layout: Layout {
            config_dir: dir.path().join("config"),
            cache_dir: dir.path().join("cache"),
        },
        page_delay: Duration::from_millis(1),
    };
    let store = ZoomStore::with_options(EventBus::new(), settings, opts);
    store.init().await.unwrap();

    // Turning ZOOM on live without recreating the store lets the user log in
    // and load their library immediately.
    assert!(store.login("li_token=good-token-123456").await.is_err());
    enabled.store(true, Ordering::SeqCst);
    store.login("li_token=good-token-123456").await.unwrap();
    store.refresh(false).await.unwrap();
    assert!(store.user().is_some());
    assert_eq!(store.games().len(), 1);
    assert!(store.game("1").is_some());

    // Turning ZOOM back off hides the account and games again.
    enabled.store(false, Ordering::SeqCst);
    assert!(store.user().is_none());
    assert!(store.games().is_empty());
    assert!(store.game("1").is_none());

    // Re-enabling restores them without restarting or re-logging in.
    enabled.store(true, Ordering::SeqCst);
    assert_eq!(
        store.user().map(|u| u.display_name),
        Some("player".to_string())
    );
    assert_eq!(store.games().len(), 1);
    assert!(store.game("1").is_some());
}

#[tokio::test]
async fn installs_native_linux_archive_offline_without_deleting_source() {
    let dir = tempfile::tempdir().unwrap();
    let games_dir = dir.path().join("Games");
    let archive_path = dir.path().join("downloads/first_game_linux.tar.gz");
    std::fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
    make_tar_gz(
        &archive_path,
        &[
            ("Game/start.sh", b"#!/bin/sh\necho hi\n", 0o644),
            ("Game/data.pak", b"payload", 0o644),
        ],
    );

    let layout = Layout {
        config_dir: dir.path().join("config"),
        cache_dir: dir.path().join("cache"),
    };
    let cache = LibraryCache {
        fetched_at: 1,
        games: vec![ZoomGame {
            id: "1".into(),
            slug: "first-game".into(),
            name: "First Game".into(),
            poster_url: String::new(),
            description: String::new(),
            store_url: String::new(),
            operating_systems: vec!["linux".into(), "windows".into()],
            developers: Vec::new(),
            publishers: Vec::new(),
        }],
    };
    irori_core_io::json_store::write(&layout.library_cache(), &cache).unwrap();

    let app = Arc::new(AppSettings {
        default_install_path: games_dir.to_string_lossy().into_owned(),
        ..Default::default()
    });
    let settings: SettingsFn = Arc::new(move || app.clone());
    let opts = ZoomOptions {
        // Unreachable endpoint proves zero network calls occur during offline install.
        api_base: "http://127.0.0.1:1".into(),
        layout,
        page_delay: Duration::from_millis(1),
    };
    let store = ZoomStore::with_options(EventBus::new(), settings, opts);
    store.init().await.unwrap();

    let req = InstallRequest {
        path: games_dir.clone(),
        platform: InstallPlatform::Linux,
        installer: Some(archive_path.clone()),
        ..Default::default()
    };
    let outcome = store
        .install("1", &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);

    let g1 = store.game("1").unwrap();
    assert!(g1.is_installed);
    let inst = g1.install.as_ref().unwrap();
    let install_dir = games_dir.join("first-game");
    assert_eq!(inst.platform, InstallPlatform::Linux);
    assert_eq!(inst.install_path, install_dir.to_string_lossy());
    assert_eq!(
        Path::new(&inst.executable),
        install_dir.join("Game/start.sh")
    );
    assert!(install_dir.join("Game/data.pak").is_file());
    assert!(
        archive_path.is_file(),
        "original offline archive must remain untouched on disk"
    );
}

#[tokio::test]
async fn insufficient_free_space_leaves_no_staging_or_pending() {
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("Games");
    std::fs::create_dir_all(&games).unwrap();
    let server = TestServer::start(move |req: &Req| {
        let p = req.path.split('?').next().unwrap_or("");
        match p {
            "/li/loggedin" => Resp::json(json!({"name": "player"})),
            "/li/games" => Resp::json(json!({
                "current_page": 0,
                "total_pages": 1,
                "games": [{"id": 1, "slug": "huge-game", "name": "Huge Game", "operating_systems": ["windows"]}]
            })),
            "/li/game/1/files" => Resp::json(json!({
                "windows": [{
                    "id": "f1",
                    "name": "setup.exe",
                    "size": "9999999 TB",
                    "total_size": u64::MAX / 4
                }]
            })),
            _ => Resp::status(404),
        }
    });
    let install_path = games.to_string_lossy().into_owned();
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            default_install_path: install_path.clone(),
            zoom_platform: true,
            ..Default::default()
        })
    });
    let layout = Layout {
        config_dir: dir.path().join("config"),
        cache_dir: dir.path().join("cache"),
    };
    let pending_file = layout.pending_file();
    let store = ZoomStore::with_options(
        EventBus::new(),
        settings,
        ZoomOptions {
            api_base: server.base(),
            layout,
            page_delay: Duration::from_millis(1),
        },
    );
    store.init().await.unwrap();
    store.login("li_token=good-token-123456").await.unwrap();
    store.refresh(false).await.unwrap();

    let outcome = store
        .install(
            "1",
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
        !games.join(".zoom-download").exists(),
        "refused install must not leave .zoom-download behind"
    );
    assert!(
        !pending_file.exists(),
        "refused install must not write pending.json"
    );
}
