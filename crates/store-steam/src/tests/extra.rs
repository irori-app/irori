use super::*;

#[tokio::test]
async fn connects_with_api_key_and_reads_library_and_friends() {
    use irori_depot::test_server::{Resp, TestServer};
    let steamid = 76561197960265729u64;
    let key = "0123456789ABCDEF0123456789ABCDEF";
    let server = TestServer::start(move |req| {
        let path = req.path.as_str();
        if path.starts_with("/IPlayerService/GetOwnedGames/")
            && path.contains(&format!("key={key}"))
        {
            Resp::json(serde_json::json!({"response": {"game_count": 1, "games": [
                {"appid": 620, "name": "Portal 2", "playtime_forever": 120}
            ]}}))
        } else if path.starts_with("/ISteamUser/GetFriendList/v1/") {
            Resp::json(serde_json::json!({"friendslist": {"friends": [
                {"steamid": "76561197960265730", "relationship": "friend"}
            ]}}))
        } else if path.starts_with("/ISteamUser/GetPlayerSummaries/v2/") {
            if path.contains("76561197960265730") {
                Resp::json(serde_json::json!({"response": {"players": [{
                    "steamid": "76561197960265730",
                    "personaname": "Ada",
                    "personastate": 1,
                    "gameid": "620",
                    "gameextrainfo": "Portal 2"
                }]}}))
            } else {
                Resp::json(serde_json::json!({"response": {"players": [{
                    "steamid": steamid.to_string(),
                    "personaname": "KeyPlayer",
                    "personastate": 1
                }]}}))
            }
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
    let s = store_at(&steam, AppSettings::default(), endpoints);
    s.init().await.unwrap();

    let input = account::api_key_login_input(steamid, key);
    let user = s.login(&input).await.unwrap();
    assert_eq!(user.display_name, "KeyPlayer");
    assert_eq!(s.games().len(), 1);
    assert_eq!(s.games()[0].title, "Portal 2");

    let friends = s.friends(false).await.unwrap().unwrap();
    assert_eq!(friends.list.len(), 1);
    assert_eq!(friends.list[0].name, "Ada");
    assert_eq!(friends.playing(620).count(), 1);
}

#[tokio::test]
async fn legacy_session_expires_cleanly_on_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    let s = store(&steam, AppSettings::default());
    std::fs::create_dir_all(s.files.session.parent().unwrap()).unwrap();
    std::fs::write(
        &s.files.session,
        r#"{"accountName":"legacy","steamid":"76561197960265729","refreshToken":"old","accessToken":"old"}"#,
    )
    .unwrap();
    s.init().await.unwrap();
    assert!(s.has_account());
    let err = s.refresh(true).await.unwrap_err();
    assert!(err.downcast_ref::<irori_core::SessionExpired>().is_some());
}

#[tokio::test]
async fn lists_and_launches_installed_games() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    let s = store(&steam, AppSettings::default());
    s.init().await.unwrap();
    assert!(s.user().is_none(), "no Steam folder, no local account");
    assert!(s.games().is_empty());

    write_manifest(&steam, "620", "Portal 2");
    let mut events = s.bus.subscribe();
    s.refresh(false).await.unwrap();
    assert!(matches!(
        events.try_recv(),
        Ok(Event::AccountChanged(Runner::Steam))
    ));
    assert!(matches!(
        events.try_recv(),
        Ok(Event::LibraryChanged(Runner::Steam))
    ));
    assert!(s.is_logged_in());
    let game = s.game("620").unwrap();
    assert_eq!(game.title, "Portal 2");
    assert!(game.is_installed && !game.installable);
    assert_eq!(
        game.installed_platform(),
        Some(HostPlatform::current().native())
    );
    assert_eq!(
        game.install_path().unwrap(),
        steam.join("steamapps/common/Portal 2")
    );
    assert!(s.is_available("620").await);
    assert!(
        game.cover_art()
            .unwrap()
            .ends_with("/620/library_600x900_2x.jpg")
    );

    // A refresh that finds nothing new stays quiet.
    s.refresh(false).await.unwrap();
    assert!(events.try_recv().is_err());

    let request = LaunchRequest {
        settings: Default::default(),
        environment: Default::default(),
        option: None,
        extra_args: vec!["-novid".into()],
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("log"),
    };
    let plan = s
        .launch("620", &request, OpContext::detached())
        .await
        .unwrap();
    let opened = |s: &SteamStore| -> Vec<String> {
        s.opener
            .opened()
            .last()
            .unwrap()
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    let args = opened(&s);
    // Steam was handed the game; the plan's own command only exits.
    assert_eq!(plan.command.to_string(), client::handed_over().to_string());
    // Silent launch is on by default: arguments go through `-silent -applaunch`,
    // or Steam's `run` link when its program isn't found.
    assert!(
        args.ends_with(&[
            "-silent".into(),
            "-applaunch".into(),
            "620".into(),
            "-novid".into()
        ]) || args.last().unwrap() == "steam://run/620//-novid/",
        "{args:?}"
    );
    assert!(plan.watch.is_some(), "the session follows the game");
    let plain = LaunchRequest {
        extra_args: Vec::new(),
        ..request.clone()
    };
    let plan = s
        .launch("620", &plain, OpContext::detached())
        .await
        .unwrap();
    let plain_args = opened(&s);
    assert!(
        plain_args.ends_with(&["-silent".into(), "-applaunch".into(), "620".into()])
            || plain_args.last().unwrap() == "steam://rungameid/620",
        "{plain_args:?}"
    );
    assert_eq!(plan.command.to_string(), client::handed_over().to_string());
    assert!(
        s.launch("1", &request, OpContext::detached())
            .await
            .is_err()
    );

    // Turning silent launch off restores the `steam://rungameid` opener path
    // when no launch arguments are set.
    let s_loud = store(
        &steam,
        AppSettings {
            steam_silent_launch: false,
            ..Default::default()
        },
    );
    s_loud.init().await.unwrap();
    s_loud
        .launch("620", &plain, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(opened(&s_loud).last().unwrap(), "steam://rungameid/620");
}

#[tokio::test]
async fn leaves_installs_to_steam() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(dir.path(), "400", "Portal");
    let s = store(dir.path(), AppSettings::default());
    s.init().await.unwrap();
    assert!(s.uninstall("400", RemoveArgs::default()).await.is_err());
    assert!(s.forget_install("400").await.is_err());
    assert!(
        s.set_install_path("400", Path::new("/elsewhere"))
            .await
            .is_err()
    );
    assert!(matches!(
        s.repair("400", OpContext::detached()).await.unwrap(),
        Outcome::Error(_)
    ));
    assert!(s.updatable_games().await.unwrap().is_empty());
    assert!(s.game("400").unwrap().is_installed);
}

/// Client links go through the opener, which starts them detached from
/// Irori, never through a run that waits on Steam's output.
#[tokio::test]
async fn client_links_go_through_the_opener() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(dir.path(), "400", "Portal");
    let s = store(dir.path(), AppSettings::default());
    s.init().await.unwrap();
    s.client_action("400", ClientAction::Verify).await.unwrap();
    s.open_friend_link(FriendLink::FriendsList).await.unwrap();
    let links: Vec<String> = s
        .opener
        .opened()
        .iter()
        .map(|c| c.args.last().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(links, ["steam://validate/400", "steam://open/friends"]);
}

#[tokio::test]
async fn an_unplayed_install_is_activity_but_not_play() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(dir.path(), "400", "Portal");
    let config = dir.path().join("userdata/42/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("localconfig.vdf"),
        "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \"400\" { \"LastPlayed\" \"1700000000\" } } } } } }",
    )
    .unwrap();
    let s = store(dir.path(), AppSettings::default());
    s.init().await.unwrap();
    assert_eq!(
        s.game("400").unwrap().last_activity.as_deref(),
        Some("2023-11-14T22:13:20Z")
    );
    assert!(s.remote_last_played().await.unwrap().is_empty());
    // `init()` (scan) and `remote_last_played()` share one single-pass VDF parse.
    assert_eq!(s.local_config_cache.lock().parse_count(), 1);
}

#[tokio::test]
async fn playtime_and_last_played_follow_the_sync_setting() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("userdata/42/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("localconfig.vdf"),
        "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \"400\" { \"Playtime\" \"61\" \"LastPlayed\" \"1700000000\" } \"10\" { \"Playtime\" \"5\" \"LastPlayed\" \"86400\" } \"20\" { \"Playtime\" \"5\" \"LastPlayed\" \"4102444800\" } } } } } }",
    )
    .unwrap();
    let s = store(dir.path(), AppSettings::default());
    assert_eq!(s.remote_playtime().await.unwrap()["400"], 61);
    let last_played = s.remote_last_played().await.unwrap();
    assert_eq!(
        last_played,
        HashMap::from([("400".to_string(), "2023-11-14T22:13:20Z".to_string())])
    );
    assert_eq!(s.local_config_cache.lock().parse_count(), 1);
    let off = store(
        dir.path(),
        AppSettings {
            disable_playtime_sync: true,
            ..Default::default()
        },
    );
    assert!(off.remote_playtime().await.unwrap().is_empty());
    assert!(off.remote_last_played().await.unwrap().is_empty());

    // Disabling steam_local skips reading localconfig.vdf altogether.
    let no_local = store(
        dir.path(),
        AppSettings {
            steam_local: false,
            ..Default::default()
        },
    );
    no_local.init().await.unwrap();
    assert!(no_local.remote_playtime().await.unwrap().is_empty());
    assert!(no_local.remote_last_played().await.unwrap().is_empty());
    assert_eq!(no_local.local_config_cache.lock().parse_count(), 0);
}

#[tokio::test]
async fn steam_local_off_skips_scan_until_activated_and_disconnect_clears() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest(&steam, "620", "Portal 2");
    let app = Arc::new(RwLock::new(Arc::new(AppSettings {
        steam_local: false,
        ..Default::default()
    })));
    let app_reader = app.clone();
    let s = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app_reader.read().clone()),
        steam.clone(),
        &steam.join("irori"),
        offline(),
    );
    s.init().await.unwrap();
    assert!(s.user().is_none(), "no local user when steam_local is off");
    assert!(
        s.games().is_empty(),
        "no local scan when steam_local is off"
    );

    *app.write() = Arc::new(AppSettings {
        steam_local: true,
        ..Default::default()
    });
    s.set_active(true).await.unwrap();
    assert!(
        s.user().is_some(),
        "local Steam user appears once activated"
    );
    assert_eq!(s.games().len(), 1);

    *app.write() = Arc::new(AppSettings {
        steam_local: false,
        ..Default::default()
    });
    s.disconnect().await.unwrap();
    assert!(s.user().is_none(), "disconnect clears local Steam user");
    assert!(s.games().is_empty(), "disconnect clears local Steam games");
    assert!(
        steam.join("steamapps/appmanifest_620.acf").is_file(),
        "disconnect never deletes installed game files on disk"
    );
}

#[tokio::test]
async fn multi_account_login_dedup_persistence_and_resolution() {
    use irori_depot::test_server::{Resp, TestServer};

    let alice_id = 76_561_198_000_000_001u64;
    let bob_id = 76_561_198_000_000_002u64;
    let server = TestServer::start(move |req| {
        let path = req.path.as_str();
        if path.starts_with("/IPlayerService/GetOwnedGames/v1") {
            if path.contains(&alice_id.to_string()) {
                return Resp::json(serde_json::json!({
                    "response": {
                        "games": [
                            { "appid": 620, "name": "Portal 2", "playtime_forever": 100 },
                            { "appid": 400, "name": "Portal", "playtime_forever": 20 }
                        ]
                    }
                }));
            }
            if path.contains(&bob_id.to_string()) {
                return Resp::json(serde_json::json!({
                    "response": {
                        "games": [
                            { "appid": 620, "name": "Portal 2", "playtime_forever": 50 },
                            { "appid": 70, "name": "Half-Life", "playtime_forever": 80 }
                        ]
                    }
                }));
            }
        }
        if path.starts_with("/ISteamUser/GetPlayerSummaries/v2") {
            let name = if path.contains(&alice_id.to_string()) {
                "Alice"
            } else {
                "Bob"
            };
            let sid = if path.contains(&alice_id.to_string()) {
                alice_id.to_string()
            } else {
                bob_id.to_string()
            };
            return Resp::json(serde_json::json!({
                "response": {
                    "players": [{ "steamid": sid, "personaname": name }]
                }
            }));
        }
        Resp::status(404)
    });

    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::write(
        steam.join("config/loginusers.vdf"),
        format!(
            "\"users\"\n{{\n\t\"{alice_id}\"\n\t{{\n\t\t\"PersonaName\"\t\t\"Alice\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}}\n\t\"{bob_id}\"\n\t{{\n\t\t\"PersonaName\"\t\t\"Bob\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"0\"\n\t}}\n}}\n"
        ),
    )
    .unwrap();
    write_manifest(&steam, "620", "Portal 2");

    let app_settings = Arc::new(RwLock::new(AppSettings::default()));
    let settings_reader: SettingsFn = {
        let app_settings = app_settings.clone();
        Arc::new(move || Arc::new(app_settings.read().clone()))
    };
    let endpoints = Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    };
    let s = SteamStore::with_layout(
        EventBus::new(),
        settings_reader.clone(),
        steam.clone(),
        &steam.join("irori"),
        endpoints.clone(),
    );
    s.init().await.unwrap();
    assert!(s.can_add_account());
    assert_eq!(s.local_remembered_steamids().len(), 2);

    let alice_in = account::api_key_login_input(alice_id, "0123456789abcdef0123456789abcdef");
    let bob_in = account::api_key_login_input(bob_id, "fedcba9876543210fedcba9876543210");
    s.account_login(None, &alice_in).await.unwrap();
    assert_eq!(s.accounts().len(), 1);
    assert!(s.game_owners().is_empty());

    // Duplicate SteamID is refused.
    assert!(s.account_login(None, &alice_in).await.is_err());

    // Second Steam account lands in slot "2" and merges libraries.
    s.account_login(None, &bob_in).await.unwrap();
    let accts = s.accounts();
    assert_eq!(accts.len(), 2);
    assert_eq!(accts[0].slot, MAIN_ACCOUNT);
    assert_eq!(accts[1].slot, "2");
    assert!(s.game("400").is_some());
    assert!(s.game("70").is_some());

    let owners = s.game_owners();
    assert_eq!(
        owners["620"],
        vec![alice_id.to_string(), bob_id.to_string()]
    );
    assert_eq!(owners["400"], vec![alice_id.to_string()]);
    assert_eq!(owners["70"], vec![bob_id.to_string()]);

    // Sole owner wins regardless of store default.
    assert_eq!(s.game_account("70").unwrap().account_id, bob_id.to_string());
    assert_eq!(
        s.game_account("400").unwrap().account_id,
        alice_id.to_string()
    );

    // Store default breaks ties for shared game 620.
    app_settings
        .write()
        .store_default_accounts
        .insert(Runner::Steam.id().to_string(), bob_id.to_string());
    assert_eq!(
        s.game_account("620").unwrap().account_id,
        bob_id.to_string()
    );

    // Per-game override beats store default.
    app_settings.write().game_accounts.insert(
        GameId::new(Runner::Steam, "620").key(),
        alice_id.to_string(),
    );
    assert_eq!(
        s.game_account("620").unwrap().account_id,
        alice_id.to_string()
    );

    // Reloading from disk preserves both accounts (main at root, slot 2 under accounts/2).
    let reloaded = SteamStore::with_layout(
        EventBus::new(),
        settings_reader,
        steam.clone(),
        &steam.join("irori"),
        endpoints,
    );
    reloaded.init().await.unwrap();
    assert_eq!(reloaded.accounts().len(), 2);
    assert!(reloaded.game("70").is_some());
    assert!(reloaded.game("400").is_some());

    // Logging out slot 2 leaves Alice intact.
    reloaded.account_logout("2").await.unwrap();
    assert_eq!(reloaded.accounts().len(), 1);
    assert_eq!(reloaded.accounts()[0].account_id, alice_id.to_string());
}

#[tokio::test]
async fn a_game_bought_after_sign_in_is_recent_activity() {
    use irori_depot::test_server::{Resp, TestServer};
    let bought = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let has_bought = bought.clone();
    let blank = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let answers_blank = blank.clone();
    let key = "0123456789ABCDEF0123456789ABCDEF";
    let server = TestServer::start(move |req| {
        if req.path.starts_with("/IPlayerService/GetOwnedGames/") {
            if answers_blank.load(std::sync::atomic::Ordering::SeqCst) {
                return Resp::json(serde_json::json!({"response": {}}));
            }
            let mut games = vec![serde_json::json!({"appid": 620, "name": "Portal 2"})];
            if has_bought.load(std::sync::atomic::Ordering::SeqCst) {
                games.push(serde_json::json!({"appid": 400, "name": "Portal"}));
            }
            Resp::json(serde_json::json!({"response": {"games": games}}))
        } else {
            Resp::json(serde_json::json!({"response": {"players": []}}))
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
    s.login(&account::api_key_login_input(76561197960265729, key))
        .await
        .unwrap();
    assert_eq!(
        s.game("620").unwrap().last_activity,
        None,
        "had it all along"
    );

    bought.store(true, std::sync::atomic::Ordering::SeqCst);
    let before = irori_core::util::unix_now();
    s.refresh(true).await.unwrap();
    let at = |id: &str| {
        s.game(id)
            .unwrap()
            .last_activity
            .as_deref()
            .and_then(irori_core::util::parse_rfc3339)
    };
    assert!(at("400").is_some_and(|t| t >= before as i64));
    assert_eq!(at("620"), None);

    let stamped = s.game("400").unwrap().last_activity.clone();

    // Kept across a restart and the next refresh.
    let again = store_at(&steam, AppSettings::default(), endpoints);
    again.init().await.unwrap();
    again.refresh(true).await.unwrap();
    assert_eq!(again.game("400").unwrap().last_activity, stamped);

    blank.store(true, std::sync::atomic::Ordering::SeqCst);
    again.refresh(true).await.unwrap();
    blank.store(false, std::sync::atomic::Ordering::SeqCst);
    again.refresh(true).await.unwrap();
    assert_eq!(again.game("400").unwrap().last_activity, stamped);

    again
        .account_login(
            Some(MAIN_ACCOUNT),
            &account::api_key_login_input(76561197960265729, key),
        )
        .await
        .unwrap();
    assert_eq!(again.game("400").unwrap().last_activity, stamped);
}

fn write_manifest_with_flags(lib: &Path, id: &str, name: &str, flags: u32) {
    std::fs::create_dir_all(lib.join("steamapps/common").join(name)).unwrap();
    std::fs::write(
        lib.join(format!("steamapps/appmanifest_{id}.acf")),
        format!(
            "\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"StateFlags\" \"{flags}\" \"installdir\" \"{name}\" \"SizeOnDisk\" \"2048\" \"buildid\" \"7\" }}"
        ),
    )
    .unwrap();
}

async fn recv_steam_library_changed(
    events: &mut tokio::sync::broadcast::Receiver<Event>,
    timeout: Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now()) else {
            return false;
        };
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(Event::LibraryChanged(Runner::Steam))) => return true,
            Ok(Ok(_)) => continue,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(_)) | Err(_) => return false,
        }
    }
}

#[tokio::test]
async fn watcher_detects_live_install_transition_from_downloading_to_installed() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    std::fs::create_dir_all(steam.join("config")).unwrap();

    let s = store(&steam, AppSettings::default());
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();
    assert!(s.game("400").is_none());

    let mut events = s.bus.subscribe();
    // Downloading (StateFlags = 1026): manifest is written, game is not yet installed.
    write_manifest_with_flags(&steam, "400", "Portal", 1026);
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(
        s.game("400").is_none(),
        "downloading app (StateFlags 1026) must not appear as installed"
    );

    // Finish install (StateFlags = 4): watcher detects the update and emits LibraryChanged.
    write_manifest_with_flags(&steam, "400", "Portal", 4);
    assert!(
        recv_steam_library_changed(&mut events, Duration::from_secs(10)).await,
        "expected Event::LibraryChanged(Runner::Steam) after StateFlags became 4"
    );
    let portal = s.game("400").expect("Portal should be in library");
    assert!(portal.is_installed);
}

#[tokio::test]
async fn watcher_rearms_when_libraryfolders_vdf_adds_a_new_library() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    let second = dir.path().join("SecondDrive");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::create_dir_all(second.join("steamapps")).unwrap();

    let s = store(&steam, AppSettings::default());
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();

    let second_steamapps = std::fs::canonicalize(second.join("steamapps"))
        .unwrap_or_else(|_| second.join("steamapps"));
    assert!(
        !s.watched_folders().iter().any(|p| {
            std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == second_steamapps
        }),
        "second library is not watched before libraryfolders.vdf lists it"
    );

    // Update config/libraryfolders.vdf while the watcher is running.
    let escaped = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        steam.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            escaped(&steam),
            escaped(&second)
        ),
    )
    .unwrap();

    // Wait for the watcher to re-arm onto the newly added library folder.
    let rearmed = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if s.watched_folders()
                .iter()
                .any(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == second_steamapps)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .is_ok();
    assert!(
        rearmed,
        "watcher should re-arm when config/libraryfolders.vdf adds a library"
    );

    // Writing a manifest into the newly added library is detected live.
    let mut events = s.bus.subscribe();
    write_manifest_with_flags(&second, "440", "Team Fortress 2", 4);
    assert!(
        recv_steam_library_changed(&mut events, Duration::from_secs(10)).await,
        "expected Event::LibraryChanged(Runner::Steam) for game in newly added library"
    );
    let tf2 = s.game("440").expect("TF2 should be detected live");
    assert!(tf2.is_installed);
}

#[tokio::test]
async fn signed_in_account_scans_and_watches_local_installs_even_when_steam_local_is_false() {
    use irori_depot::test_server::{Resp, TestServer};

    let steamid = 76_561_197_960_265_729u64;
    let key = "0123456789ABCDEF0123456789ABCDEF";
    let server = TestServer::start(move |req| {
        let path = req.path.as_str();
        if path.starts_with("/IPlayerService/GetOwnedGames/") {
            Resp::json(serde_json::json!({"response": {"game_count": 2, "games": [
                {"appid": 620, "name": "Portal 2", "playtime_forever": 10},
                {"appid": 400, "name": "Portal", "playtime_forever": 0}
            ]}}))
        } else if path.starts_with("/ISteamUser/GetPlayerSummaries/v2/") {
            Resp::json(serde_json::json!({"response": {"players": [{
                "steamid": steamid.to_string(),
                "personaname": "FreshUser",
                "personastate": 1
            }]}}))
        } else {
            Resp::status(404)
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest_with_flags(&steam, "620", "Portal 2", 4);
    std::fs::create_dir_all(steam.join("config")).unwrap();

    let endpoints = Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    };
    let s = store_at(
        &steam,
        AppSettings {
            steam_local: false,
            ..Default::default()
        },
        endpoints,
    );
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();
    assert!(
        s.games().is_empty(),
        "nothing scanned before login when steam_local is false"
    );

    // Sign in with steam_local still false (the fresh-install default).
    let input = account::api_key_login_input(steamid, key);
    s.login(&input).await.unwrap();
    assert!(
        s.game("620").expect("Portal 2 present").is_installed,
        "local manifest must be scanned when signed in even with steam_local = false"
    );
    assert!(
        !s.game("400").expect("Portal owned").is_installed,
        "Portal is not installed yet"
    );

    // Installing Portal in Steam is picked up live by the watcher armed during login.
    let mut events = s.bus.subscribe();
    write_manifest_with_flags(&steam, "400", "Portal", 4);
    assert!(
        recv_steam_library_changed(&mut events, Duration::from_secs(10)).await,
        "watcher should detect live installs when signed in even with steam_local = false"
    );
    assert!(s.game("400").expect("Portal present").is_installed);
}

#[tokio::test]
async fn client_action_rearms_watcher_and_rescan_local_detects_manifests_offline() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    // Steam directory does not exist yet at init().
    let s = store(&steam, AppSettings::default());
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();
    assert!(s.watched_folders().is_empty());

    // Steam gets installed/configured after Irori started, then user clicks Install.
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    s.client_action("400", ClientAction::Install).await.unwrap();
    assert!(
        !s.watched_folders().is_empty(),
        "client_action(Install) must re-arm watch_libraries"
    );

    // rescan_local detects newly installed manifests without touching the network.
    write_manifest_with_flags(&steam, "400", "Portal", 4);
    let mut events = s.bus.subscribe();
    let changed = s.rescan_local().await.unwrap();
    assert!(changed);
    assert!(s.game("400").expect("Portal detected").is_installed);
    assert!(matches!(
        events.try_recv(),
        Ok(Event::AccountChanged(Runner::Steam) | Event::LibraryChanged(Runner::Steam))
    ));
}
