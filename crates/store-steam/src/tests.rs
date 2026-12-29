use super::*;
use irori_core::{AppSettings, HostPlatform};

fn write_manifest(lib: &Path, id: &str, name: &str) {
    std::fs::create_dir_all(lib.join("steamapps/common").join(name)).unwrap();
    std::fs::write(
        lib.join(format!("steamapps/appmanifest_{id}.acf")),
        format!(
            "\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"StateFlags\" \"4\" \"installdir\" \"{name}\" \"SizeOnDisk\" \"2048\" \"buildid\" \"7\" }}"
        ),
    )
    .unwrap();
}

/// Nothing listens there, so store art requests fail at once.
fn offline() -> Endpoints {
    let dead = "http://127.0.0.1:9".to_string();
    Endpoints {
        api: dead.clone(),
        store: dead.clone(),
        login: dead.clone(),
        assets: dead,
    }
}

fn store(steam: &Path, settings: AppSettings) -> Arc<SteamStore> {
    store_at(steam, settings, offline())
}

fn store_at(steam: &Path, settings: AppSettings, endpoints: Endpoints) -> Arc<SteamStore> {
    let settings = Arc::new(settings);
    SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || settings.clone()),
        steam.to_path_buf(),
        &steam.join("irori"),
        endpoints,
    )
}

/// An access token valid for an hour.
fn token(steamid: u64) -> String {
    use base64::Engine as _;
    let b64 = |v: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v);
    let exp = irori_core::util::unix_now() + 3600;
    format!(
        "{}.{}.sig",
        b64(r#"{"alg":"EdDSA"}"#),
        b64(&format!(
            r#"{{"sub":"{steamid}","exp":{exp},"aud":["web","client"]}}"#
        ))
    )
}

#[tokio::test]
async fn signs_in_lists_owned_and_family_games_and_signs_out() {
    use irori_depot::test_server::{Resp, TestServer};
    let server = TestServer::start(|req| {
        let path = req.path.as_str();
        if path.starts_with("/IPlayerService/GetOwnedGames/") {
            Resp::json(serde_json::json!({"response": {"game_count": 2, "games": [
                {"appid": 620, "name": "Portal 2", "playtime_forever": 300},
                {"appid": 70, "name": "Half-Life", "playtime_forever": 42, "rtime_last_played": 1600000000}
            ]}}))
        } else if path.starts_with("/IFamilyGroupsService/GetFamilyGroupForUser/") {
            Resp::json(serde_json::json!({"response": {"family_groupid": "9"}}))
        } else if path.starts_with("/IFamilyGroupsService/GetSharedLibraryApps/") {
            Resp::json(serde_json::json!({"response": {"apps": [
                {"appid": 400, "name": "Portal", "owner_steamids": ["2"]}
            ]}}))
        } else if path.starts_with("/IStoreBrowseService/GetItems/") {
            Resp::json(serde_json::json!({"response": {"store_items": [
                {"appid": 70, "assets": {
                    "asset_url_format": "steam/apps/70/abc/${FILENAME}",
                    "library_capsule": "library_capsule.jpg"
                }, "platforms": {
                    "windows": true,
                    "mac": false,
                    "steamos_linux": true
                }}
            ]}}))
        } else if path.starts_with("/IPlayerService/GetPlayerLinkDetails/") {
            Resp::json(serde_json::json!({"response": {"accounts": [{
                "public_data": {"steamid": "76561197960265729", "persona_name": "player"}
            }]}}))
        } else {
            Resp::status(404)
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest(&steam, "620", "Portal 2");
    let endpoints = Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    };
    let s = store_at(&steam, AppSettings::default(), endpoints.clone());
    s.init().await.unwrap();
    assert_eq!(s.games().len(), 1);
    assert!(s.accounts().is_empty());
    assert_eq!(s.login_flow(), LoginFlow::InApp);

    let input = account::web_login_input(&format!(
        r#"{{"steamid":"76561197960265729","accessToken":"{}","refreshCookie":"76561197960265729%7C%7C{}"}}"#,
        token(76561197960265729),
        token(76561197960265729)
    ))
    .unwrap();
    let user = s.login(&input).await.unwrap();
    assert_eq!(user.account_id, "76561197960265729");
    assert_eq!(user.display_name, "player");
    let ids: Vec<String> = s.games().iter().map(|g| g.app_name.clone()).collect();
    assert_eq!(ids, ["400", "620", "70"]);
    assert!(s.game("620").unwrap().is_installed);
    let half_life = s.game("70").unwrap();
    assert!(!half_life.is_installed && half_life.installable);
    assert_eq!(
        half_life.platforms,
        vec![InstallPlatform::Windows, InstallPlatform::Linux]
    );
    assert!(half_life.is_linux_native);
    assert!(!half_life.is_mac_native);
    // Newer apps' art comes from the store's hashed address.
    assert!(
        half_life
            .cover_art()
            .unwrap()
            .ends_with("/steam/apps/70/abc/library_capsule.jpg")
    );
    let accounts = s.accounts();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].games, 3);
    assert_eq!(accounts[0].installed, 1);
    // The account's playtime counts where this computer has none.
    assert_eq!(s.remote_playtime().await.unwrap()["70"], 42);
    assert_eq!(
        s.remote_last_played().await.unwrap()["70"],
        "2020-09-13T12:26:40Z"
    );
    assert!(
        s.launch(
            "70",
            &LaunchRequest {
                settings: Default::default(),
                environment: Default::default(),
                option: None,
                extra_args: Vec::new(),
                offline: false,
                skip_version_check: false,
                log_file: dir.path().join("log"),
            },
            OpContext::detached()
        )
        .await
        .is_err(),
        "games that aren't installed don't start"
    );

    // A new start reads the account and cached platforms from disk without the network.
    let again = store(&steam, AppSettings::default());
    again.init().await.unwrap();
    assert_eq!(again.games().len(), 3);
    assert_eq!(again.user().unwrap().display_name, "player");
    assert_eq!(
        again.game("70").unwrap().platforms,
        vec![InstallPlatform::Windows, InstallPlatform::Linux]
    );

    s.logout().await.unwrap();
    assert_eq!(s.games().len(), 1);
    assert!(s.accounts().is_empty());
    assert_eq!(s.user().unwrap().account_id, "local");
    assert!(s.login("a pasted code").await.is_err());
}

/// The arguments after `-applaunch <id>` of what Steam was last handed,
/// or those of Steam's `run` link when Steam's program isn't found.
#[cfg(not(target_os = "macos"))]
fn launched_args(s: &SteamStore) -> Vec<String> {
    let argv: Vec<String> = s
        .opener
        .opened()
        .last()
        .expect("Steam was handed the game")
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if let Some(i) = argv.iter().position(|a| a == "-applaunch") {
        return argv[i + 2..].to_vec();
    }
    let link = argv.last().unwrap();
    let encoded = link
        .strip_prefix("steam://run/620//")
        .and_then(|l| l.strip_suffix('/'))
        .unwrap_or_else(|| panic!("{link}"));
    let joined: String = url::form_urlencoded::parse(format!("a={encoded}").as_bytes())
        .next()
        .unwrap()
        .1
        .into_owned();
    irori_core::process::split_program_args(true, &joined)
}

// Steam runs Windows builds natively on Windows and via Proton on Linux, not on macOS.
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn launch_options_reach_a_windows_build_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("steamapps/common/Portal 2")).unwrap();
    // A game Steam runs through Proton, as its manifest says.
    std::fs::write(
        steam.join("steamapps/appmanifest_620.acf"),
        "\"AppState\" { \"appid\" \"620\" \"name\" \"Portal 2\" \"StateFlags\" \"4\" \"installdir\" \"Portal 2\" \"UserConfig\" { \"platform_override_dest\" \"linux\" \"platform_override_source\" \"windows\" } }",
    )
    .unwrap();
    let s = store(&steam, AppSettings::default());
    s.init().await.unwrap();
    let request = LaunchRequest {
        settings: irori_core::GameSettings {
            launcher_args: r#"-savedir C:\Users\me\saves "+connect 10.0.0.2:27015""#.into(),
            ..Default::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: vec!["-novid".into()],
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("log"),
    };
    s.launch("620", &request, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(
        launched_args(&s),
        [
            "-savedir",
            r"C:\Users\me\saves",
            "+connect 10.0.0.2:27015",
            "-novid"
        ]
    );
}

#[tokio::test]
async fn flags_the_games_hidden_in_steam() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest(&steam, "620", "Portal 2");
    write_manifest(&steam, "400", "Portal");
    let user = steam.join("userdata/5/config");
    std::fs::create_dir_all(user.join("cloudstorage")).unwrap();
    std::fs::write(user.join("localconfig.vdf"), "\"UserLocalConfigStore\" { }").unwrap();
    let write_hidden = |ids: &str| {
        let value = serde_json::to_string(&format!(
            r#"{{"id":"hidden","added":[{ids}],"removed":[]}}"#
        ))
        .unwrap();
        std::fs::write(
            user.join("cloudstorage/cloud-storage-namespace-1.json"),
            format!(
                r#"[["user-collections.hidden", {{"key": "user-collections.hidden", "timestamp": 1, "value": {value}, "version": "1"}}]]"#
            ),
        )
        .unwrap();
    };

    // Without the files Irori can't tell, and says so.
    let s = store(&steam, AppSettings::default());
    s.init().await.unwrap();
    assert!(s.games().iter().all(|g| !g.store_hidden));
    assert!(!s.hidden_games().known);

    write_hidden("620");
    let mut events = s.bus.subscribe();
    s.refresh(false).await.unwrap();
    assert!(s.game("620").unwrap().store_hidden, "still listed, flagged");
    assert!(!s.game("400").unwrap().store_hidden);
    assert_eq!(
        s.hidden_games(),
        SteamHiddenGames {
            known: true,
            count: 1,
            signed_in: false,
            steam_found: true,
        }
    );
    assert!(matches!(
        events.try_recv(),
        Ok(Event::LibraryChanged(Runner::Steam))
    ));

    // Unhidden in Steam: the flag goes, and the library changes.
    write_hidden("");
    s.refresh(false).await.unwrap();
    assert!(!s.game("620").unwrap().store_hidden);
    assert!(matches!(
        events.try_recv(),
        Ok(Event::LibraryChanged(Runner::Steam))
    ));

    // A signed-in account never takes another user's hidden games.
    write_hidden("620");
    s.set_test_session(Some(
        account::parse_login_input(&account::api_key_login_input(
            76_561_197_960_265_728u64 + 9,
            "0123456789abcdef0123456789abcdef",
        ))
        .unwrap(),
    ));
    s.scan().await.unwrap();
    assert!(!s.game("620").unwrap().store_hidden);
    let state = s.hidden_games();
    assert!(!state.known && state.signed_in);
}

#[tokio::test]
async fn reads_friends_briefly_cached_and_only_with_an_account() {
    use irori_depot::test_server::{Resp, TestServer};
    let refuse = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let refusing = refuse.clone();
    let server = TestServer::start(move |req| {
        let path = req.path.as_str();
        if path.starts_with("/IPlayerService/GetOwnedGames/") {
            Resp::json(serde_json::json!({"response": {"games": []}}))
        } else if path.starts_with("/IFriendsListService/GetFriendsList/") {
            if refusing.load(std::sync::atomic::Ordering::SeqCst) {
                return Resp::status(401);
            }
            Resp::json(serde_json::json!({"response": {"friendslist": {"friends": [
                {"ulfriendid": "76561197960265730", "efriendrelationship": 3}
            ]}}}))
        } else if path.starts_with("/IPlayerService/GetPlayerLinkDetails/") {
            Resp::json(serde_json::json!({"response": {"accounts": [{
                "public_data": {"steamid": "76561197960265730", "persona_name": "Ada"},
                "private_data": {"persona_state": 1, "game_id": "620",
                                 "game_extra_info": "Portal 2"}
            }]}}))
        } else {
            Resp::json(serde_json::json!({"response": {}}))
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    let endpoints = Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    };
    let s = store_at(&steam, AppSettings::default(), endpoints);
    s.init().await.unwrap();
    assert!(s.friends(false).await.unwrap().is_none());
    let asked = |server: &TestServer| {
        server
            .requests()
            .iter()
            .filter(|r| r.path.starts_with("/IFriendsListService/GetFriendsList/"))
            .count()
    };
    assert_eq!(asked(&server), 0, "no account, no request");

    let input = account::web_login_input(&format!(
        r#"{{"steamid":"76561197960265729","accessToken":"{}"}}"#,
        token(76561197960265729)
    ))
    .unwrap();
    s.login(&input).await.unwrap();
    let friends = s.friends(false).await.unwrap().unwrap();
    assert_eq!(friends.list.len(), 1);
    assert_eq!(friends.list[0].name, "Ada");
    assert_eq!(friends.playing(620).count(), 1);
    s.friends(false).await.unwrap();
    assert_eq!(asked(&server), 1, "a fresh list is reused");
    s.friends(true).await.unwrap();
    assert_eq!(asked(&server), 2);

    // Steam refusing the friends list leaves the sign-in alone.
    refuse.store(true, std::sync::atomic::Ordering::SeqCst);
    let e = s.friends(true).await.unwrap_err();
    assert!(e.downcast_ref::<irori_core::SessionExpired>().is_none());
    assert!(format!("{e:#}").contains("didn't share"), "{e:#}");
    assert!(s.has_account());
    assert!(s.friends(false).await.is_err(), "cache dropped");

    s.logout().await.unwrap();
    assert!(s.friends(false).await.unwrap().is_none());
}

/// The Web API refusing an access token whose claims still look valid
/// renews it with the web refresh cookie instead of asking to sign in again
/// (issue #165), and a refresh cookie Steam replaced is kept.
#[tokio::test]
async fn renews_a_refused_access_token_instead_of_signing_out() {
    use irori_depot::test_server::{Resp, TestServer};
    let steamid = 76561197960265729u64;
    let old = token(steamid);
    // Another token: same claims, another signature.
    let new = old.replace(".sig", ".renewed");
    let rotated_jwt = old.replace(".sig", ".rot");
    let rotated_cookie = format!("{steamid}%7C%7C{rotated_jwt}");
    let (old_t, new_t, rot_c) = (old.clone(), new.clone(), rotated_cookie.clone());
    let server = TestServer::start(move |req| {
        let path = req.path.as_str();
        if path.starts_with("/jwt/refresh") {
            Resp {
                status: 302,
                headers: vec![
                    ("location".into(), "/login/settoken?nonce=1".into()),
                    (
                        "set-cookie".into(),
                        format!("steamRefresh_steam={rot_c}; Path=/; HttpOnly"),
                    ),
                ],
                ..Default::default()
            }
        } else if path.starts_with("/login/settoken") {
            Resp {
                status: 302,
                headers: vec![
                    ("location".into(), "/".into()),
                    (
                        "set-cookie".into(),
                        format!("steamLoginSecure={steamid}%7C%7C{new_t}; Path=/; HttpOnly"),
                    ),
                ],
                ..Default::default()
            }
        } else if path.starts_with("/IPlayerService/GetOwnedGames/") {
            if path.contains(&old_t) {
                Resp::status(401)
            } else {
                Resp::json(serde_json::json!({"response": {"games": [
                    {"appid": 620, "name": "Portal 2", "playtime_forever": 300}
                ]}}))
            }
        } else if path.starts_with("/IFamilyGroupsService/GetFamilyGroupForUser/") {
            Resp::json(serde_json::json!({"response": {}}))
        } else if path.starts_with("/IPlayerService/GetPlayerLinkDetails/") {
            Resp::json(serde_json::json!({"response": {"accounts": [{
                "public_data": {"steamid": steamid.to_string(), "persona_name": "player"}
            }]}}))
        } else {
            Resp::status(404)
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    let endpoints = Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    };
    let s = store_at(&steam, AppSettings::default(), endpoints.clone());
    s.init().await.unwrap();
    let initial_refresh = format!("{steamid}%7C%7C{old}");
    let input = account::web_login_input(&format!(
        r#"{{"steamid":"{steamid}","accessToken":"{old}","refreshCookie":"{initial_refresh}"}}"#
    ))
    .unwrap();
    s.login(&input).await.unwrap();
    assert_eq!(s.merged_account_games().len(), 1);
    let saved = s.files.read_session().unwrap();
    assert_eq!(
        saved.auth(),
        Some(irori_steam_api::SteamAuth::WebSession(&new))
    );
    match &saved.auth {
        account::SessionAuth::WebSession { refresh_cookie, .. } => {
            assert_eq!(refresh_cookie.as_deref(), Some(rotated_cookie.as_str()));
        }
        other => panic!("expected WebSession, got {other:?}"),
    }

    // After a restart, the saved (now refused) token is renewed too.
    s.files
        .write_session(&Session {
            auth: account::SessionAuth::WebSession {
                access_token: old.clone(),
                refresh_cookie: Some(rotated_cookie.clone()),
            },
            ..saved
        })
        .unwrap();
    let again = store_at(&steam, AppSettings::default(), endpoints);
    again.init().await.unwrap();
    again.refresh(true).await.unwrap();
    assert!(again.has_account());
    assert_eq!(
        again.files.read_session().unwrap().auth(),
        Some(irori_steam_api::SteamAuth::WebSession(&new))
    );
}

#[test]
fn details_cache_evicts_least_recently_used_and_clears() {
    let mut cache = DetailsCache::new(2);
    let mk = |url: &str| ExtraInfo {
        store_url: Some(url.to_string()),
        ..Default::default()
    };
    cache.insert("1".into(), mk("u1"));
    cache.insert("2".into(), mk("u2"));
    // Touch "1" so "2" becomes LRU.
    assert_eq!(cache.get("1").and_then(|e| e.store_url), Some("u1".into()));
    cache.insert("3".into(), mk("u3"));
    assert!(cache.get("2").is_none());
    assert_eq!(cache.get("1").and_then(|e| e.store_url), Some("u1".into()));
    assert_eq!(cache.get("3").and_then(|e| e.store_url), Some("u3".into()));
    cache.clear();
    assert!(cache.get("1").is_none());
    assert!(cache.get("3").is_none());
}

#[tokio::test]
async fn sealed_unreadable_session_keeps_cached_library_and_local_scan() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest(&steam, "620", "Portal 2");

    // Disable steam_local so scanning depends on having a saved Steam account.
    let settings = AppSettings {
        steam_local: false,
        ..Default::default()
    };
    let s = store(&steam, settings.clone());

    // Without session.json, steam_local=false lists nothing.
    s.init().await.unwrap();
    assert!(!s.scans_local());
    assert!(s.games().is_empty());

    // Write a sealed session.json (unreadable without keyring) and a cached library.
    std::fs::create_dir_all(s.files.session.parent().unwrap()).unwrap();
    std::fs::write(
        &s.files.session,
        r#"{"irori_sealed":1,"nonce":"AAAAAAAAAAAAAAAA","data":"AAAA"}"#,
    )
    .unwrap();
    s.files
        .write_library(&account::LibraryCache {
            steamid: "76561197960265729".into(),
            games: vec![account::LibraryGame {
                app_id: "70".into(),
                name: "Half-Life".into(),
                ..Default::default()
            }],
            art: HashMap::new(),
        })
        .unwrap();

    let locked = store(&steam, settings);
    locked.init().await.unwrap();
    assert!(locked.user().is_none());
    assert!(locked.scans_local());
    let ids: Vec<String> = locked.games().iter().map(|g| g.app_name.clone()).collect();
    assert_eq!(ids, ["620", "70"]);
    assert!(locked.game("620").unwrap().is_installed);
    assert!(!locked.game("70").unwrap().is_installed);
}

#[tokio::test]
async fn disabling_steam_silent_launch_restores_rungameid_link() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest(&steam, "620", "Portal 2");
    let s = store(
        &steam,
        AppSettings {
            steam_silent_launch: false,
            ..Default::default()
        },
    );
    s.init().await.unwrap();
    let request = LaunchRequest {
        settings: Default::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("log"),
    };
    s.launch("620", &request, OpContext::detached())
        .await
        .unwrap();
    let last = s
        .opener
        .opened()
        .last()
        .unwrap()
        .args
        .last()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(last, "steam://rungameid/620");
}

#[tokio::test]
async fn steam_client_args_flow_into_launch_relaunch_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest(&steam, "620", "Portal 2");
    let s = store(
        &steam,
        AppSettings {
            steam_silent_launch: true,
            steam_china: true,
            steam_client_args: "-nochatui".into(),
            ..Default::default()
        },
    );
    assert_eq!(
        s.steam_client_args(),
        vec!["-steamchina".to_string(), "-nochatui".to_string()]
    );
    s.init().await.unwrap();
    let request = LaunchRequest {
        settings: Default::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("log"),
    };
    let has_steam = client::steam_program(&steam).await.is_some();

    s.launch("620", &request, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(s.relaunch_steam_silent().await.is_ok(), has_steam);
    s.client_action("620", ClientAction::Verify).await.unwrap();
    s.open_friend_link(FriendLink::FriendsList).await.unwrap();
    s.open_client_url("steam://open/main").await.unwrap();
    assert!(s.open_client_url("https://example.com").await.is_err());

    let opened: Vec<Vec<String>> = s
        .opener
        .opened()
        .into_iter()
        .map(|cmd| {
            cmd.args
                .into_iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        })
        .collect();
    if has_steam {
        assert_eq!(opened.len(), 5);
        assert!(
            opened[0].ends_with(&[
                "-steamchina".into(),
                "-nochatui".into(),
                "-silent".into(),
                "-applaunch".into(),
                "620".into(),
            ]),
            "{opened:?}"
        );
        assert!(
            opened[1].ends_with(&["-steamchina".into(), "-nochatui".into(), "-silent".into()]),
            "{opened:?}"
        );
        assert!(
            opened[2].ends_with(&[
                "-steamchina".into(),
                "-nochatui".into(),
                "steam://validate/620".into(),
            ]),
            "{opened:?}"
        );
        assert!(
            opened[3].ends_with(&[
                "-steamchina".into(),
                "-nochatui".into(),
                "steam://open/friends".into(),
            ]),
            "{opened:?}"
        );
        assert!(
            opened[4].ends_with(&[
                "-steamchina".into(),
                "-nochatui".into(),
                "steam://open/main".into(),
            ]),
            "{opened:?}"
        );
    } else {
        assert_eq!(opened.len(), 4);
        assert_eq!(opened[0].last().unwrap(), "steam://rungameid/620");
        assert_eq!(opened[1].last().unwrap(), "steam://validate/620");
        assert_eq!(opened[2].last().unwrap(), "steam://open/friends");
        assert_eq!(opened[3].last().unwrap(), "steam://open/main");
    }
}

#[test]
fn remote_cover_url_prefers_store_cover_then_header_then_legacy_cdn() {
    let both = account::RemoteArt {
        cover: Some("https://shared.example/capsule.jpg".into()),
        header: Some("https://shared.example/header.jpg".into()),
        ..Default::default()
    };
    assert_eq!(
        account::RemoteArt::remote_cover_url("620", Some(&both)).as_deref(),
        Some("https://shared.example/capsule.jpg")
    );

    let header_only = account::RemoteArt {
        cover: Some("http://insecure.example/capsule.jpg".into()),
        header: Some("https://shared.example/header.jpg".into()),
        ..Default::default()
    };
    assert_eq!(
        account::RemoteArt::remote_cover_url("620", Some(&header_only)).as_deref(),
        Some("https://shared.example/header.jpg")
    );

    assert_eq!(
        account::RemoteArt::remote_cover_url("620", None).as_deref(),
        Some("https://cdn.cloudflare.steamstatic.com/steam/apps/620/header.jpg")
    );
    assert_eq!(account::RemoteArt::remote_cover_url("0", None), None);
    assert_eq!(
        account::RemoteArt::remote_cover_url("not-an-id", None),
        None
    );
}

#[tokio::test]
async fn remote_cover_url_exposes_https_art_when_local_cache_uses_file_urls() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest(&steam, "620", "Portal 2");
    write_manifest(&steam, "70", "Half-Life");

    // Populate Steam's local librarycache for both apps so GameInfo art uses file:// URLs.
    for id in ["620", "70"] {
        let cache = steam.join("appcache/librarycache").join(id);
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("library_600x900_2x.jpg"), "cover").unwrap();
        std::fs::write(cache.join("header.jpg"), "header").unwrap();
    }

    let s = store(&steam, AppSettings::default());
    let mut art = HashMap::new();
    art.insert(
        "620".into(),
        account::RemoteArt {
            cover: Some(
                "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/620/abc/library_capsule.jpg"
                    .into(),
            ),
            header: Some(
                "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/620/def/header.jpg"
                    .into(),
            ),
            ..Default::default()
        },
    );
    s.files
        .write_library(&account::LibraryCache {
            art,
            ..Default::default()
        })
        .unwrap();

    s.init().await.unwrap();

    let portal = s.game("620").unwrap();
    assert!(portal.art_cover.as_deref().unwrap().starts_with("file://"));
    assert!(portal.art_square.as_deref().unwrap().starts_with("file://"));
    assert!(portal.art_wide.as_deref().unwrap().starts_with("file://"));
    assert_eq!(
        s.remote_cover_url("620").as_deref(),
        Some(
            "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/620/abc/library_capsule.jpg"
        )
    );

    // Without cached RemoteArt yet, falls back to Steam's legacy CDN header URL.
    let hl = s.game("70").unwrap();
    assert!(hl.art_cover.as_deref().unwrap().starts_with("file://"));
    assert_eq!(
        s.remote_cover_url("70").as_deref(),
        Some("https://cdn.cloudflare.steamstatic.com/steam/apps/70/header.jpg")
    );
}

mod extra;
mod friends_cache;
