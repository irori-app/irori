// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline end-to-end tests for classic Battle.net (`d2` / `d2lod`) install,
//! import, local rescan, and cross-platform launch in [`BattleNetStore`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use irori_battlenet_api::classic::installer::{build_test_stub, file_in_archive};
use irori_battlenet_api::classic::{self, OWNER_FILE, PROGRAM, TOME, key, mpq};
use irori_core::{
    EventBus, HostPlatform, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchEnvironment,
    Outcome, Store as _, WineKind, WineLaunch,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext, SettingsFn};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use crate::{BattleNetStore, Endpoints, Layout};

const TEST_D2_KEY: &str = "2468BCDFGHJKMNPRTVWXZ24678";
const TEST_LOD_KEY: &str = "8642BCDFGHJKMNPRTVWXZ24678";
const TEST_COOKIE: &str = "demo=expires=1~access=/x/*~md5=00";
const PIECE_SIZE: usize = 256;

struct MockHttp {
    base_url: String,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockHttp {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockHttp {
    async fn start<F>(build_routes: F) -> Self
    where
        F: FnOnce(&str) -> HashMap<String, (String, Vec<u8>)>,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base_url = format!("http://{addr}");
        let routes = Arc::new(build_routes(&base_url));
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let routes = Arc::clone(&routes);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_owned();
                    let (status, ct, body) = match routes.get(&path) {
                        Some((ct, body)) => ("200 OK", ct.as_str(), body.as_slice()),
                        None => ("404 Not Found", "text/plain", b"not found".as_slice()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    if stream.write_all(head.as_bytes()).await.is_ok() {
                        let _ = stream.write_all(body).await;
                    }
                });
            }
        });
        Self { base_url, handle }
    }
}

fn make_settings(root: &std::path::Path, services: bool) -> SettingsFn {
    let cfg = AppSettings {
        battlenet: true,
        battlenet_services: services,
        default_install_path: root.join("Games").to_string_lossy().into_owned(),
        ..Default::default()
    };
    let shared = Arc::new(cfg);
    Arc::new(move || Arc::clone(&shared))
}

fn make_layout(root: &std::path::Path) -> Layout {
    Layout {
        config: root.join("config"),
        cache: root.join("cache"),
    }
}

fn make_mpq_bytes(tmp: &std::path::Path, name: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let path = tmp.join(name);
    mpq::create_test_archive(&path, files).expect("create mpq");
    let bytes = std::fs::read(&path).expect("read mpq");
    std::fs::remove_file(&path).expect("rm mpq");
    bytes
}

fn make_game_exe_with_version() -> Vec<u8> {
    let mut program = b"MZ......".to_vec();
    program.extend(0xfeef_04bd_u32.to_le_bytes());
    for half in [0u16, 1, 14, 1, 71, 3] {
        program.extend(half.to_le_bytes());
    }
    program
}

#[tokio::test]
async fn install_info_exposes_classic_locales_and_d2lod_default_when_owned() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let server = MockHttp::start(|_| {
        let mut routes = HashMap::new();
        routes.insert(
            "/api/".to_owned(),
            (
                "application/json".to_owned(),
                br#"{"authenticated":true,"accountId":99}"#.to_vec(),
            ),
        );
        routes.insert(
            "/api/overview".to_owned(),
            (
                "application/json".to_owned(),
                br#"{"accountId":99,"battleTag":"Deckard#1234"}"#.to_vec(),
            ),
        );
        routes.insert(
            "/api/games-and-subs".to_owned(),
            ("application/json".to_owned(), br#"{"gameAccounts":[]}"#.to_vec()),
        );
        routes.insert(
            "/api/classic-games".to_owned(),
            (
                "application/json".to_owned(),
                serde_json::json!({
                    "classicGames": [
                        {"localizedGameName": "Diablo\u{ae}\u{a0}II", "cdKeys": [TEST_D2_KEY]},
                        {"localizedGameName": "Diablo\u{ae}\u{a0}II: Lord of Destruction\u{ae}", "cdKeys": [TEST_LOD_KEY]}
                    ]
                })
                .to_string()
                .into_bytes(),
            ),
        );
        routes
    })
    .await;

    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        make_settings(tmp.path(), false),
        make_layout(tmp.path()),
        Endpoints {
            account_base: Some(server.base_url.clone()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store.init().await.expect("init");

    // Signed out: d2lod is offered as optional SDL but not default-selected.
    let info_out = store
        .install_info(
            "d2",
            InstallPlatform::Windows,
            &InstallInfoQuery {
                language: Some("deDE".to_owned()),
                ..Default::default()
            },
        )
        .await
        .expect("install_info signed out");
    assert_eq!(info_out.languages.len(), classic::LOCALES.len());
    assert_eq!(info_out.languages[0], "deDE");
    assert_eq!(info_out.sdl.len(), 1);
    assert_eq!(info_out.sdl[0].id, "d2lod");
    assert!(!info_out.sdl[0].default_selected);

    // Sign in + refresh -> library surfaces d2 (not standalone d2lod), and
    // install_info default-selects d2lod.
    store
        .login(r#"{"cookies":[{"name":"JSESSIONID","value":"ok","domain":"account.battle.net"}]}"#)
        .await
        .expect("login");
    store.refresh(true).await.expect("refresh");

    let games = store.games();
    assert!(games.iter().any(|g| g.app_name == "d2"));
    assert!(!games.iter().any(|g| g.app_name == "d2lod"));

    let info_in = store
        .install_info("d2", InstallPlatform::Windows, &InstallInfoQuery::default())
        .await
        .expect("install_info signed in");
    assert_eq!(info_in.sdl.len(), 1);
    assert_eq!(info_in.sdl[0].id, "d2lod");
    assert!(info_in.sdl[0].default_selected);
    assert!(info_in.disk_size >= classic::find("d2").expect("d2").space);
}

#[tokio::test]
async fn install_classic_requires_key_with_actionable_url() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        make_settings(tmp.path(), false),
        make_layout(tmp.path()),
        Endpoints {
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");

    let err = store
        .install(
            "d2",
            &InstallRequest {
                path: tmp.path().join("Diablo II"),
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .expect_err("must require signed-in key");
    assert!(
        err.to_string().contains(classic::KEYS_PAGE),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn installs_classic_d2_and_d2lod_end_to_end_without_caching_cd_keys() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let scratch = tmp.path().join("fixtures");
    std::fs::create_dir_all(&scratch).expect("mkdir fixtures");

    let inner_data = make_mpq_bytes(&scratch, "d2data.mpq", &[("base.txt", b"base")]);
    let inner_char = make_mpq_bytes(&scratch, "d2char.mpq", &[("char.txt", b"char")]);
    let game_exe = make_game_exe_with_version();

    let base_tome = make_mpq_bytes(
        &scratch,
        "base_tome.mpq",
        &[
            ("Common\\d2data.mpq", &inner_data),
            ("Common\\d2char.mpq", &inner_char),
            ("PC\\Diablo II.exe", b"MZ base"),
            ("PC\\Game.exe", &game_exe),
            ("PC-100\\patch.bin", b"d2-part"),
        ],
    );
    let lod_tome = make_mpq_bytes(
        &scratch,
        "lod_tome.mpq",
        &[
            ("Common\\d2exp.mpq", b"lod-exp"),
            ("PC\\Diablo II.exe", b"MZ lod"),
            ("PC-100x\\lod_part.bin", b"lod-part"),
        ],
    );

    let server = MockHttp::start(move |base| {
        let mut routes = HashMap::new();
        routes.insert(
            "/api/".to_owned(),
            (
                "application/json".to_owned(),
                br#"{"authenticated":true,"accountId":7}"#.to_vec(),
            ),
        );
        routes.insert(
            "/api/overview".to_owned(),
            (
                "application/json".to_owned(),
                br#"{"accountId":7,"battleTag":"Tyrael#7777"}"#.to_vec(),
            ),
        );
        routes.insert(
            "/api/classic-games".to_owned(),
            (
                "application/json".to_owned(),
                serde_json::json!({
                    "classicGames": [
                        {"localizedGameName": "Diablo\u{ae}\u{a0}II", "cdKeys": [TEST_D2_KEY]},
                        {"localizedGameName": "Diablo\u{ae}\u{a0}II: Lord of Destruction\u{ae}", "cdKeys": [TEST_LOD_KEY]}
                    ]
                })
                .to_string()
                .into_bytes(),
            ),
        );

        let d2_stub = build_test_stub(
            &[(&[TOME], &base_tome)],
            &format!("{base}/pieces/d2"),
            TEST_COOKIE,
            PIECE_SIZE,
        );
        routes.insert(
            "/download/getLegacy?os=win&locale=enUS&product=D2DV".to_owned(),
            ("application/octet-stream".to_owned(), d2_stub),
        );
        for (i, piece) in base_tome.chunks(PIECE_SIZE).enumerate() {
            routes.insert(
                format!("/pieces/d2/{i}"),
                ("application/octet-stream".to_owned(), piece.to_vec()),
            );
        }

        let lod_stub = build_test_stub(
            &[(&[TOME], &lod_tome)],
            &format!("{base}/pieces/d2lod"),
            TEST_COOKIE,
            PIECE_SIZE,
        );
        routes.insert(
            "/download/getLegacy?os=win&locale=enUS&product=D2XP".to_owned(),
            ("application/octet-stream".to_owned(), lod_stub),
        );
        for (i, piece) in lod_tome.chunks(PIECE_SIZE).enumerate() {
            routes.insert(
                format!("/pieces/d2lod/{i}"),
                ("application/octet-stream".to_owned(), piece.to_vec()),
            );
        }
        routes
    })
    .await;

    let layout = make_layout(tmp.path());
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        make_settings(tmp.path(), false),
        layout.clone(),
        Endpoints {
            account_base: Some(server.base_url.clone()),
            legacy_base: Some(server.base_url.clone()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    store
        .login(r#"{"cookies":[{"name":"JSESSIONID","value":"ok","domain":"account.battle.net"}]}"#)
        .await
        .expect("login");

    let progress_hits = Arc::new(AtomicUsize::new(0));
    let steps = Arc::new(Mutex::new(Vec::<String>::new()));
    let hits_cb = Arc::clone(&progress_hits);
    let steps_cb = Arc::clone(&steps);
    let mut ctx = OpContext::detached();
    ctx.progress = Arc::new(move |_| {
        hits_cb.fetch_add(1, Ordering::Relaxed);
    });
    ctx.step = Arc::new(move |s| {
        steps_cb
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(s.to_owned());
    });

    let install_base = tmp.path().join("games");
    let outcome = store
        .install(
            "d2",
            &InstallRequest {
                path: install_base.clone(),
                platform: InstallPlatform::Windows,
                language: Some("enUS".to_owned()),
                sdl: vec!["d2lod".to_owned()],
                ..Default::default()
            },
            ctx,
        )
        .await
        .expect("install classic");
    assert_eq!(outcome, Outcome::Done);
    assert!(progress_hits.load(Ordering::Relaxed) > 0);

    let rec = store.record("d2").expect("installed record");
    let install_dir = PathBuf::from(&rec.install_path);
    assert_eq!(install_dir, install_base.join("Diablo II"));

    let d2 = classic::find("d2").expect("d2");
    let d2lod = classic::find("d2lod").expect("d2lod");
    assert_eq!(d2.version_in(&install_dir).as_deref(), Some("1.14.3.71"));
    assert_eq!(d2lod.version_in(&install_dir).as_deref(), Some("1.14.3.71"));
    assert_eq!(
        file_in_archive(&install_dir.join("d2data.mpq"), d2.key_file).expect("d2 key"),
        key::encrypted(TEST_D2_KEY).expect("enc d2")
    );
    assert_eq!(
        file_in_archive(&install_dir.join("d2char.mpq"), d2lod.key_file).expect("lod key"),
        key::encrypted(TEST_LOD_KEY).expect("enc lod")
    );
    assert_eq!(
        file_in_archive(&install_dir.join("d2data.mpq"), OWNER_FILE).expect("owner"),
        key::encrypted("Tyrael#7777").expect("enc owner")
    );

    assert_eq!(rec.executable, PROGRAM);
    assert_eq!(rec.version, "1.14.3.71");
    assert_eq!(rec.locale, "enUS");
    assert_eq!(rec.selected_packs, vec!["d2lod"]);

    // Verify zero CD key persistence on disk in installed.json or account.json.
    let installed_json = std::fs::read_to_string(layout.installed_file()).expect("installed.json");
    assert!(!installed_json.contains(TEST_D2_KEY));
    assert!(!installed_json.contains(TEST_LOD_KEY));
}

#[tokio::test]
async fn adopts_existing_classic_dir_without_cd_key_and_launches_cross_platform() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let d2_dir = tmp.path().join("Diablo II");
    std::fs::create_dir_all(&d2_dir).expect("mkdir d2");
    std::fs::write(d2_dir.join("d2data.mpq"), b"mpq").expect("d2data");
    std::fs::write(d2_dir.join("Diablo II.exe"), b"MZ").expect("exe");
    std::fs::write(d2_dir.join("Game.exe"), make_game_exe_with_version()).expect("game.exe");

    // Signed out: rescan_local + import work without any CD key or account.
    let linux_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        make_settings(tmp.path(), true),
        make_layout(tmp.path()),
        Endpoints {
            extra_scan_dirs: vec![d2_dir.clone()],
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    linux_store.init().await.expect("init");
    assert!(linux_store.rescan_local().await.expect("rescan"));

    let rec = linux_store.record("d2").expect("adopted d2");
    assert_eq!(rec.executable, "Diablo II.exe");
    assert_eq!(rec.version, "1.14.3.71");
    assert!(rec.adopted);

    let make_launch_req = |wine: Option<WineLaunch>| LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment {
            wine,
            ..Default::default()
        },
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: tmp.path().join("launch.log"),
    };

    // Linux launch runs Diablo II.exe via Wine/Proton directly (never BGS auto-login).
    let linux_plan = linux_store
        .launch(
            "d2",
            &make_launch_req(Some(WineLaunch {
                bin: PathBuf::from("/usr/bin/wine"),
                build_bin: PathBuf::from("/usr/bin/wine"),
                kind: WineKind::Wine,
                prefix: tmp.path().join("pfx"),
                uses_umu: false,
                proton_verb: "waitforexitandrun",
            })),
            OpContext::detached(),
        )
        .await
        .expect("linux launch");
    assert!(linux_plan.track_wineserver);
    assert_eq!(linux_plan.command.program, PathBuf::from("/usr/bin/wine"));
    assert!(
        linux_plan
            .command
            .args
            .iter()
            .any(|arg| arg.to_string_lossy().ends_with("Diablo II.exe"))
    );

    // Windows host launch runs Diablo II.exe directly natively via import().
    let win_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        make_settings(tmp.path(), true),
        Layout {
            config: tmp.path().join("win_cfg"),
            cache: tmp.path().join("win_cache"),
        },
        Endpoints {
            skip_host_scan: true,
            host_override: Some(HostPlatform::Windows),
            ..Default::default()
        },
    );
    win_store.init().await.expect("init win");
    win_store
        .import("d2", &d2_dir, InstallPlatform::Windows)
        .await
        .expect("import d2");

    let win_plan = win_store
        .launch("d2", &make_launch_req(None), OpContext::detached())
        .await
        .expect("windows launch");
    assert!(!win_plan.track_wineserver);
    assert_eq!(win_plan.command.program, d2_dir.join("Diablo II.exe"));

    // macOS host launch runs Diablo II.exe via Wine.
    let mac_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        make_settings(tmp.path(), false),
        Layout {
            config: tmp.path().join("mac_cfg"),
            cache: tmp.path().join("mac_cache"),
        },
        Endpoints {
            skip_host_scan: true,
            host_override: Some(HostPlatform::Mac),
            ..Default::default()
        },
    );
    mac_store.init().await.expect("init mac");
    mac_store
        .import("d2", &d2_dir, InstallPlatform::Windows)
        .await
        .expect("import mac");
    let mac_plan = mac_store
        .launch(
            "d2",
            &make_launch_req(Some(WineLaunch {
                bin: PathBuf::from("/opt/wine/bin/wine"),
                build_bin: PathBuf::from("/opt/wine/bin/wine"),
                kind: WineKind::Wine,
                prefix: tmp.path().join("mac_pfx"),
                uses_umu: false,
                proton_verb: "waitforexitandrun",
            })),
            OpContext::detached(),
        )
        .await
        .expect("mac launch");
    assert!(mac_plan.track_wineserver);
    assert_eq!(
        mac_plan.command.program,
        PathBuf::from("/opt/wine/bin/wine")
    );
}

#[tokio::test]
async fn classic_d2_registry_imports_once_and_skips_when_already_registered() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d2_dir = dir.path().join("Diablo II");
    std::fs::create_dir_all(&d2_dir).expect("mkdir d2");
    std::fs::write(d2_dir.join("Diablo II.exe"), b"MZ").expect("exe");
    std::fs::write(d2_dir.join("d2data.mpq"), b"mpq").expect("mpq");

    // Verify .reg content includes InstallPath, GamePath, and Direct3D VideoConfig.
    let reg_text = crate::classic::registration_reg(&d2_dir, true);
    assert!(reg_text.contains("HKEY_CURRENT_USER\\Software\\Blizzard Entertainment\\Diablo II"));
    assert!(
        reg_text.contains(
            "HKEY_LOCAL_MACHINE\\Software\\Wow6432Node\\Blizzard Entertainment\\Diablo II"
        )
    );
    assert!(reg_text.contains("\"InstallPath\"="));
    assert!(reg_text.contains("\"GamePath\"="));
    assert!(reg_text.contains("VideoConfig]"));
    assert!(reg_text.contains("\"Render\"=dword:00000001"));

    // Proton `<prefix>/pfx/user.reg` detection works as well as plain `<prefix>/user.reg`.
    let proton_pfx = dir.path().join("proton-d2");
    std::fs::create_dir_all(proton_pfx.join("pfx")).expect("mkdir pfx");
    assert!(!crate::classic::is_prefix_registered(&proton_pfx, &d2_dir));
    let win_escaped = crate::autologin::format_windows_path(&d2_dir, true).replace('\\', "\\\\");
    std::fs::write(
        proton_pfx.join("pfx/user.reg"),
        format!(
            "WINE REGISTRY Version 2\n\n\
             [Software\\\\Blizzard Entertainment\\\\Diablo II]\n\
             \"InstallPath\"=\"{win_escaped}\\\\\"\n\n\
             [Software\\\\Blizzard Entertainment\\\\Diablo II\\\\VideoConfig]\n\
             \"Render\"=dword:00000001\n"
        ),
    )
    .expect("write user.reg");
    assert!(crate::classic::is_prefix_registered(&proton_pfx, &d2_dir));

    // End-to-end Wine launch runs regedit.exe /S when unregistered, then skips once registered.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let wine_pfx = dir.path().join("wine-d2");
        std::fs::create_dir_all(&wine_pfx).expect("mkdir wine_pfx");
        let marker = dir.path().join("regedit-calls.log");
        let fake_wine = dir.path().join("fake-wine.sh");
        let clean_script = format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\ncat <<'EOF' > '{}/user.reg'\nWINE REGISTRY Version 2\n\n[Software\\\\Blizzard Entertainment\\\\Diablo II]\n\"InstallPath\"=\"{win_escaped}\\\\\"\n\n[Software\\\\Blizzard Entertainment\\\\Diablo II\\\\VideoConfig]\n\"Render\"=dword:00000001\nEOF\n",
            marker.display(),
            wine_pfx.display(),
        );
        std::fs::write(&fake_wine, clean_script).expect("write fake wine");
        std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let store = BattleNetStore::with_endpoints(
            EventBus::new(),
            make_settings(dir.path(), false),
            make_layout(dir.path()),
            Endpoints {
                skip_host_scan: true,
                host_override: Some(HostPlatform::Linux),
                data_dir_override: Some(dir.path().join("data")),
                ..Default::default()
            },
        );
        store.init().await.expect("init");
        store
            .import("d2", &d2_dir, InstallPlatform::Windows)
            .await
            .expect("import d2");

        let req = LaunchRequest {
            settings: GameSettings::default(),
            environment: LaunchEnvironment {
                wine: Some(WineLaunch {
                    bin: fake_wine.clone(),
                    build_bin: fake_wine.clone(),
                    kind: WineKind::Wine,
                    prefix: wine_pfx.clone(),
                    uses_umu: false,
                    proton_verb: "waitforexitandrun",
                }),
                ..Default::default()
            },
            option: None,
            extra_args: Vec::new(),
            offline: false,
            skip_version_check: false,
            log_file: dir.path().join("launch.log"),
        };

        store
            .launch("d2", &req, OpContext::detached())
            .await
            .expect("first launch");
        let calls_after_first = std::fs::read_to_string(&marker).expect("read marker");
        assert!(calls_after_first.contains("regedit.exe /S"));
        assert_eq!(calls_after_first.lines().count(), 1);

        // Second launch sees user.reg matches InstallPath + VideoConfig and skips regedit.
        store
            .launch("d2", &req, OpContext::detached())
            .await
            .expect("second launch");
        let calls_after_second = std::fs::read_to_string(&marker).expect("read marker");
        assert_eq!(calls_after_second.lines().count(), 1);
    }
}
