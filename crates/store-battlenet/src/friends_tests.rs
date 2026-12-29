// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline integration tests for opt-in Battle.net Friends (`iroriBattlenetFriends`),
//! presence sorting, 60-second caching, cache invalidation, and BGS auth errors.

use std::sync::Arc;
use std::time::{Duration, Instant};

use irori_battlenet_api::bgs::BgsOnlineState;
use irori_battlenet_api::bgs::mock::{MockBgsBehavior, MockBgsServer, MockFriend};
use irori_core::{
    AppSettings, Event, EventBus, LoginApproval, Runner, SessionExpired, SettingsFn, Store as _,
};
use parking_lot::RwLock;

use crate::friends::{BattleNetFriend, BattleNetFriends, BattleNetOnlineState};
use crate::{BattleNetStore, Endpoints, Layout};

const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456";

struct DynamicSettings {
    inner: Arc<RwLock<AppSettings>>,
}

impl DynamicSettings {
    fn new(enabled: bool, services: bool, friends: bool) -> Self {
        let app = AppSettings {
            battlenet: enabled,
            battlenet_services: services,
            battlenet_friends: friends,
            battlenet_region: "us".to_string(),
            ..AppSettings::default()
        };
        Self {
            inner: Arc::new(RwLock::new(app)),
        }
    }

    fn as_fn(&self) -> SettingsFn {
        let inner = Arc::clone(&self.inner);
        Arc::new(move || Arc::new(inner.read().clone()))
    }

    fn set_enabled(&self, on: bool) {
        self.inner.write().battlenet = on;
    }

    fn set_services(&self, on: bool) {
        self.inner.write().battlenet_services = on;
    }

    fn set_friends(&self, on: bool) {
        self.inner.write().battlenet_friends = on;
    }
}

fn services_payload(st_token: &str) -> String {
    serde_json::json!({
        "st_token": st_token,
        "cookies": []
    })
    .to_string()
}

fn temp_layout(dir: &tempfile::TempDir) -> Layout {
    Layout::new(dir.path().join("config"), dir.path().join("cache"))
}

fn mock_friend(
    account_id: u64,
    battle_tag: &str,
    state: BgsOnlineState,
    program: Option<&str>,
    favorite: bool,
) -> MockFriend {
    MockFriend {
        account_id,
        battle_tag: battle_tag.to_owned(),
        full_name: None,
        favorite,
        note: None,
        state,
        program: program.map(str::to_owned),
        last_online: None,
    }
}

#[tokio::test]
async fn disabled_without_flags_or_st_token_returns_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = DynamicSettings::new(true, true, false);
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        temp_layout(&dir),
        Endpoints {
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");

    // Missing st_token and battlenet_friends == false.
    assert!(!store.friends_enabled());
    assert!(store.friends(false).await.expect("ok").is_none());

    // battlenet_friends == true but missing st_token.
    settings.set_friends(true);
    assert!(!store.friends_enabled());
    assert!(store.friends(false).await.expect("ok").is_none());

    // Authorize st_token: now enabled.
    store
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("services login");
    assert!(store.friends_enabled());

    // Turning battlenet_friends off disables it and returns Ok(None).
    settings.set_friends(false);
    assert!(!store.friends_enabled());
    assert!(store.friends(false).await.expect("ok").is_none());

    // Turning battlenet_services off disables it and returns Ok(None).
    settings.set_friends(true);
    settings.set_services(false);
    assert!(!store.friends_enabled());
    assert!(store.friends(false).await.expect("ok").is_none());

    // Turning battlenet store off disables it and returns Ok(None).
    settings.set_services(true);
    settings.set_enabled(false);
    assert!(!store.friends_enabled());
    assert!(store.friends(false).await.expect("ok").is_none());
}

#[tokio::test]
async fn fetches_sorts_caches_and_refreshes_on_force_or_expiry() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fixtures = vec![
        mock_friend(1, "zeta#1001", BgsOnlineState::Offline, None, false),
        mock_friend(2, "Alpha#1002", BgsOnlineState::Offline, None, true),
        mock_friend(3, "beta#1003", BgsOnlineState::Away, Some("App"), false),
        mock_friend(4, "Gamma#1004", BgsOnlineState::Away, Some("App"), true),
        mock_friend(5, "delta#1005", BgsOnlineState::Busy, Some("App"), false),
        mock_friend(6, "Epsilon#1006", BgsOnlineState::Busy, Some("App"), true),
        mock_friend(7, "omega#1007", BgsOnlineState::Online, Some("App"), false),
        mock_friend(8, "Bravo#1008", BgsOnlineState::Online, Some("App"), false),
        mock_friend(9, "charlie#1009", BgsOnlineState::Online, Some("App"), true),
        mock_friend(10, "zara#1010", BgsOnlineState::Online, Some("Fen"), false),
        MockFriend {
            account_id: 11,
            battle_tag: "arthas#1011".to_owned(),
            full_name: Some("Arthas Menethil".to_owned()),
            favorite: false,
            note: Some("raid lead".to_owned()),
            state: BgsOnlineState::Online,
            program: Some("WoW".to_owned()),
            last_online: None,
        },
        mock_friend(
            12,
            "Thrall#1012",
            BgsOnlineState::Online,
            Some("WTCG"),
            true,
        ),
    ];

    let mock = MockBgsServer::start_with_friends(42, fixtures)
        .await
        .expect("start mock bgs");
    let settings = DynamicSettings::new(true, true, true);
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        temp_layout(&dir),
        Endpoints {
            bgs_ws_url: Some(mock.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    store
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("services login");

    let snap = store
        .friends(false)
        .await
        .expect("fetch friends")
        .expect("snapshot");
    let observed = mock.finish().await;
    assert_eq!(observed.verified_st_token.as_deref(), Some(SAMPLE_ST));
    assert_eq!(observed.friends_pages_requested, 1);

    let ordered_tags: Vec<&str> = snap.list.iter().map(|f| f.battle_tag.as_str()).collect();
    assert_eq!(
        ordered_tags,
        vec![
            // Tier 0 (playing a game): favorites first, then case-insensitive battle_tag
            "Thrall#1012",
            "arthas#1011",
            "zara#1010",
            // Tier 1 (Online, not playing): favorites first, then case-insensitive battle_tag
            "charlie#1009",
            "Bravo#1008",
            "omega#1007",
            // Tier 2 (Busy): favorites first
            "Epsilon#1006",
            "delta#1005",
            // Tier 3 (Away): favorites first
            "Gamma#1004",
            "beta#1003",
            // Tier 4 (Offline): favorites first
            "Alpha#1002",
            "zeta#1001",
        ]
    );
    assert_eq!(snap.list[0].playing.as_deref(), Some("Hearthstone"));
    assert_eq!(snap.list[1].full_name.as_deref(), Some("Arthas Menethil"));
    assert_eq!(snap.list[1].note.as_deref(), Some("raid lead"));
    assert_eq!(snap.list[1].playing.as_deref(), Some("World of Warcraft"));
    assert_eq!(snap.list[1].state, BattleNetOnlineState::Online);
    assert!(snap.is_fresh());

    // Mock server is now closed; force == false must return the fresh cache without I/O.
    let cached = store
        .friends(false)
        .await
        .expect("cache hit")
        .expect("cached snapshot");
    assert_eq!(cached.list, snap.list);
    assert_eq!(cached.read_at, snap.read_at);

    // Separate store pointed at a fresh mock with pre-seeded fresh cache:
    // force == false hits cache, force == true bypasses cache and fetches fresh data.
    let mock2 = MockBgsServer::start_with_friends(
        42,
        vec![mock_friend(
            99,
            "Jaina#9999",
            BgsOnlineState::Online,
            Some("WoW"),
            true,
        )],
    )
    .await
    .expect("start mock2");
    let store2 = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        Layout::new(dir.path().join("cfg2"), dir.path().join("cache2")),
        Endpoints {
            bgs_ws_url: Some(mock2.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store2.init().await.expect("init store2");
    store2
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("login store2");
    let first = store.friends_identity().unwrap();
    let second = store2.friends_identity().unwrap();
    assert_eq!(first.0, second.0, "same services-only placeholder");
    assert_ne!(first.1, second.1, "distinct account slots");
    store2.friends_cache.write().snapshot = Some(BattleNetFriends {
        list: vec![BattleNetFriend {
            account_id: 1,
            battle_tag: "Stale#0001".to_owned(),
            full_name: None,
            state: BattleNetOnlineState::Offline,
            playing: None,
            favorite: false,
            note: None,
        }],
        read_at: Instant::now(),
    });

    let before_force = store2
        .friends(false)
        .await
        .expect("cached before force")
        .expect("snapshot");
    assert_eq!(before_force.list[0].battle_tag, "Stale#0001");

    let after_force = store2
        .friends(true)
        .await
        .expect("forced refresh")
        .expect("fresh snapshot");
    let obs2 = mock2.finish().await;
    assert_eq!(obs2.friends_pages_requested, 1);
    assert_eq!(after_force.list.len(), 1);
    assert_eq!(after_force.list[0].battle_tag, "Jaina#9999");

    // Expired cache (> 60s old) is automatically re-fetched even when force == false.
    let mock3 = MockBgsServer::start_with_friends(
        42,
        vec![mock_friend(
            77,
            "Uther#7777",
            BgsOnlineState::Busy,
            Some("App"),
            false,
        )],
    )
    .await
    .expect("start mock3");
    let store3 = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        Layout::new(dir.path().join("cfg3"), dir.path().join("cache3")),
        Endpoints {
            bgs_ws_url: Some(mock3.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store3.init().await.expect("init store3");
    store3
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("login store3");
    let expired_at = Instant::now()
        .checked_sub(Duration::from_secs(61))
        .expect("expired instant");
    let expired_snap = BattleNetFriends {
        list: Vec::new(),
        read_at: expired_at,
    };
    assert!(!expired_snap.is_fresh());
    store3.friends_cache.write().snapshot = Some(expired_snap);

    let refreshed = store3
        .friends(false)
        .await
        .expect("expired refresh")
        .expect("snapshot");
    let obs3 = mock3.finish().await;
    assert_eq!(obs3.friends_pages_requested, 1);
    assert_eq!(refreshed.list[0].battle_tag, "Uther#7777");
}

#[tokio::test]
async fn cache_clears_on_settings_toggle_off_and_logout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bus = EventBus::new();
    let settings = DynamicSettings::new(true, true, true);
    let mock = MockBgsServer::start_with_friends(
        42,
        vec![mock_friend(
            1,
            "Sylvanas#1111",
            BgsOnlineState::Online,
            Some("WoW"),
            true,
        )],
    )
    .await
    .expect("start mock");

    let store = BattleNetStore::with_endpoints(
        bus.clone(),
        settings.as_fn(),
        temp_layout(&dir),
        Endpoints {
            bgs_ws_url: Some(mock.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    store
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("login");

    let snap = store.friends(false).await.expect("fetch").expect("snap");
    let original = store.friends_identity().unwrap();
    let _ = mock.finish().await;
    assert_eq!(snap.list.len(), 1);
    assert!(store.friends_cache.read().snapshot.is_some());

    // 1. Toggling battlenet_friends off clears friends_cache via Event::SettingsChanged
    //    while keeping st_token intact.
    settings.set_friends(false);
    bus.emit(Event::SettingsChanged);
    tokio::time::timeout(Duration::from_secs(2), async {
        while store.friends_cache.read().snapshot.is_some() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("friends_cache cleared on battlenet_friends toggle off");
    assert!(store.has_st_token());
    assert!(store.friends_identity().is_none());

    // 2. Re-enable and re-seed cache, then toggle battlenet_services off -> clears both.
    settings.set_friends(true);
    assert_ne!(store.friends_identity().unwrap(), original);
    store.friends_cache.write().snapshot = Some(snap.clone());
    settings.set_services(false);
    bus.emit(Event::SettingsChanged);
    tokio::time::timeout(Duration::from_secs(2), async {
        while store.friends_cache.read().snapshot.is_some() || store.has_st_token() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("cache and st_token cleared on battlenet_services toggle off");

    // 3. Re-enable, re-login, re-seed cache, then logout -> clears cache immediately.
    settings.set_services(true);
    store
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("re-login");
    store.friends_cache.write().snapshot = Some(snap);
    assert!(store.friends_cache.read().snapshot.is_some());

    store.logout().await.expect("logout");
    assert!(store.friends_cache.read().snapshot.is_none());
    assert!(!store.has_st_token());
}

#[tokio::test]
async fn stale_bgs_refusal_does_not_revoke_a_new_login_or_evict_its_cache() {
    let dir = tempfile::tempdir().unwrap();
    let mock = MockBgsServer::start(MockBgsBehavior::RefuseTokenNotFound)
        .await
        .unwrap();
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        DynamicSettings::new(true, true, true).as_fn(),
        temp_layout(&dir),
        Endpoints {
            bgs_ws_url: Some(mock.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.unwrap();
    store.login(&services_payload(SAMPLE_ST)).await.unwrap();
    let old = store.friends_identity().unwrap();
    let mut pending = std::pin::pin!(store.friends(true));
    tokio::select! {
        biased;
        _ = &mut pending => panic!("expected an in-flight read"),
        () = std::future::ready(()) => {}
    }

    store.login(&services_payload(SAMPLE_ST)).await.unwrap();
    assert_ne!(store.friends_identity().unwrap(), old);
    store.friends_cache.write().snapshot = Some(BattleNetFriends {
        list: Vec::new(),
        read_at: Instant::now(),
    });
    assert!(pending.await.unwrap().is_none());
    mock.finish().await;
    assert!(store.has_st_token());
    assert!(store.friends_cache.read().snapshot.is_some());
}

#[tokio::test]
async fn bgs_cannot_populate_the_wrong_web_accounts_friends() {
    let dir = tempfile::tempdir().unwrap();
    let mock = MockBgsServer::start_with_friends(42, Vec::new())
        .await
        .unwrap();
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        DynamicSettings::new(true, true, true).as_fn(),
        temp_layout(&dir),
        Endpoints {
            bgs_ws_url: Some(mock.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.unwrap();
    store.login(&services_payload(SAMPLE_ST)).await.unwrap();
    store.state.write().auth.as_mut().unwrap().account_id = "7".into();
    assert!(store.friends(true).await.is_err());
    mock.finish().await;
    assert!(store.friends_cache.read().snapshot.is_none());
}

#[tokio::test]
async fn refused_clears_st_token_and_checkpoint_returns_login_approval() {
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = DynamicSettings::new(true, true, true);

    // 1. Refused clears st_token + friends_cache and returns SessionExpired.
    let refused_mock = MockBgsServer::start(MockBgsBehavior::RefuseTokenNotFound)
        .await
        .expect("start refused mock");
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        temp_layout(&dir),
        Endpoints {
            bgs_ws_url: Some(refused_mock.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    store
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("login");
    store.friends_cache.write().snapshot = Some(BattleNetFriends {
        list: Vec::new(),
        read_at: Instant::now(),
    });

    let err = store
        .friends(true)
        .await
        .expect_err("refused must return SessionExpired");
    let _ = refused_mock.finish().await;
    let se = SessionExpired::of(&err).expect("SessionExpired in error chain");
    assert_eq!(se.runner, Runner::BattleNet);
    assert!(!store.has_st_token());
    assert!(store.friends_cache.read().snapshot.is_none());

    // 2. Checkpoint returns LoginApproval with challenge URL and preserves st_token.
    let challenge_url = "https://us.account.battle.net/login/challenge/friends-77";
    let cp_mock = MockBgsServer::start(MockBgsBehavior::Checkpoint(challenge_url.to_owned()))
        .await
        .expect("start checkpoint mock");
    let store_cp = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        Layout::new(dir.path().join("cfg-cp"), dir.path().join("cache-cp")),
        Endpoints {
            bgs_ws_url: Some(cp_mock.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store_cp.init().await.expect("init cp");
    store_cp
        .login(&services_payload(SAMPLE_ST))
        .await
        .expect("login cp");

    let err = store_cp
        .friends(false)
        .await
        .expect_err("checkpoint must return LoginApproval");
    let _ = cp_mock.finish().await;
    let approval = LoginApproval::of(&err).expect("LoginApproval in error chain");
    assert_eq!(approval.url, challenge_url);
    assert!(store_cp.has_st_token());
}
