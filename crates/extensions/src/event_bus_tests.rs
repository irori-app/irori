use super::*;
use irori_addon_options::{
    BackgroundPermissions, ExtensionPermissions, LaunchPermissions, LibraryReadScope,
    PeerExtensionsPermissions, UiPermissions,
};
use serde_json::json;

fn make_manifest(
    id: &str,
    events: &[&str],
    permissions: ExtensionPermissions,
) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        options: None,
        manifest_version: 1,
        id: id.into(),
        name: id.into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        events: serde_json::from_value(json!(events)).unwrap(),
        permissions,
    }
}

#[test]
fn route_masking_hides_other_extensions_routes() {
    assert_eq!(route_seen_by("library", "ext.a"), "library");
    assert_eq!(
        route_seen_by("ext:ext.a/dashboard", "ext.a"),
        "ext:ext.a/dashboard"
    );
    assert_eq!(
        route_seen_by("ext:ext.b/secret", "ext.a"),
        OTHER_EXTENSION_ROUTE
    );
}

#[test]
fn echo_loop_suppression_blocks_self_mutations_and_notifies_peers() {
    let perms = ExtensionPermissions {
        library_read_scopes: vec![LibraryReadScope::Games],
        ..Default::default()
    };
    let ext_a = make_manifest(
        "ext.a",
        &[
            "games.changed",
            "game.status_changed",
            "achievement.unlocked",
        ],
        perms.clone(),
    );
    let ext_b = make_manifest(
        "ext.b",
        &[
            "games.changed",
            "game.status_changed",
            "achievement.unlocked",
        ],
        perms,
    );

    let ev_games = ExtEvent::GamesChanged {
        keys: vec!["steam:1".into()],
        changed: vec!["rating".into()],
        cause: EventCause::Ext("ext.a".into()),
    };
    assert!(!ev_games.allowed_for(&ext_a));
    assert!(ev_games.allowed_for(&ext_b));

    let ev_status = ExtEvent::GameStatusChanged {
        key: "steam:1".into(),
        from: None,
        to: Some("playing".into()),
        cause: EventCause::Ext("ext.a".into()),
    };
    assert!(!ev_status.allowed_for(&ext_a));
    assert!(ev_status.allowed_for(&ext_b));

    let ev_ach = ExtEvent::AchievementUnlocked {
        key: "steam:1".into(),
        achievement_id: "a1".into(),
        name: "Win".into(),
        by: Some("ext.a".into()),
    };
    assert!(!ev_ach.allowed_for(&ext_a));
    assert!(ev_ach.allowed_for(&ext_b));
}

#[test]
fn event_permission_gates_match_exact_scopes() {
    let empty = make_manifest(
        "ext.none",
        &[
            "games.changed",
            "game.started",
            "view.changed",
            "downloads.changed",
            "uri",
            "peer.data_changed",
            "ext.topic",
        ],
        ExtensionPermissions::default(),
    );
    assert!(
        !ExtEvent::GamesChanged {
            keys: vec!["steam:1".into()],
            changed: vec![],
            cause: EventCause::User,
        }
        .allowed_for(&empty)
    );
    assert!(
        !ExtEvent::GameStarted {
            key: "steam:1".into()
        }
        .allowed_for(&empty)
    );
    assert!(!ExtEvent::ViewChanged(json!({})).allowed_for(&empty));
    assert!(
        !ExtEvent::DownloadsChanged(DownloadsEventPayload {
            state: "running".into(),
            paused: false,
            queued: 1,
            current_key: Some("steam:1".into()),
            current_title: Some("Title".into()),
            percent: Some(50.0),
            speed_bps: Some(1000),
            eta_secs: Some(10),
            progress_only: false,
        })
        .allowed_for(&empty)
    );
    assert!(
        !ExtEvent::Uri {
            ext_id: "ext.none".into(),
            path: "/cb".into(),
            query: BTreeMap::new(),
        }
        .allowed_for(&empty)
    );

    let granted = make_manifest(
        "ext.full",
        &[
            "games.changed",
            "game.started",
            "view.changed",
            "downloads.changed",
            "uri",
            "peer.data_changed",
            "ext.topic",
        ],
        ExtensionPermissions {
            library_read_scopes: vec![LibraryReadScope::Games],
            downloads_read: true,
            launch: LaunchPermissions {
                observe: true,
                ..Default::default()
            },
            ui: UiPermissions {
                desktop: true,
                ..Default::default()
            },
            extensions: PeerExtensionsPermissions {
                read: vec!["ext.src@^2.0".into()],
                topics: vec!["ext.src".into()],
                ..Default::default()
            },
            contributes_uri: true,
            ..Default::default()
        },
    );
    assert!(
        ExtEvent::GameStarted {
            key: "steam:1".into()
        }
        .allowed_for(&granted)
    );
    assert!(ExtEvent::ViewChanged(json!({})).allowed_for(&granted));
    assert!(
        ExtEvent::Uri {
            ext_id: "ext.full".into(),
            path: "/cb".into(),
            query: BTreeMap::new(),
        }
        .allowed_for(&granted)
    );
    assert!(
        !ExtEvent::Uri {
            ext_id: "ext.other".into(),
            path: "/cb".into(),
            query: BTreeMap::new(),
        }
        .allowed_for(&granted)
    );
    assert!(
        ExtEvent::PeerDataChanged {
            ext_id: "ext.src".into(),
            version: Some("2.1.0".into()),
            keys: vec!["k".into()],
            game_keys: vec![],
        }
        .allowed_for(&granted)
    );
    // Semver mismatch (1.0.0 vs ^2.0) or missing version must be rejected.
    assert!(
        !ExtEvent::PeerDataChanged {
            ext_id: "ext.src".into(),
            version: Some("1.0.0".into()),
            keys: vec!["k".into()],
            game_keys: vec![],
        }
        .allowed_for(&granted)
    );
    assert!(
        !ExtEvent::PeerDataChanged {
            ext_id: "ext.src".into(),
            version: None,
            keys: vec!["k".into()],
            game_keys: vec![],
        }
        .allowed_for(&granted)
    );
    assert!(
        ExtEvent::ExtTopic {
            from: "ext.src".into(),
            topic: "ping".into(),
            payload: json!({}),
        }
        .allowed_for(&granted)
    );
}

#[test]
fn visibility_filtering_and_coalescing_work() {
    let ev = ExtEvent::GamesChanged {
        keys: vec!["steam:1".into(), "steam:hidden".into()],
        changed: vec!["rating".into()],
        cause: EventCause::User,
    };
    let filtered = ev
        .filter_for_visibility(false, &|k, _| k != "steam:hidden")
        .unwrap();
    assert_eq!(
        filtered,
        ExtEvent::GamesChanged {
            keys: vec!["steam:1".into()],
            changed: vec!["rating".into()],
            cause: EventCause::User,
        }
    );
    // Dropping event when all keys are hidden.
    assert!(
        ExtEvent::GameStarted {
            key: "steam:hidden".into()
        }
        .filter_for_visibility(false, &|k, _| k != "steam:hidden")
        .is_none()
    );

    // Coalescing GamesChanged of same cause unions keys & fields.
    let mut a = ExtEvent::GamesChanged {
        keys: vec!["steam:1".into()],
        changed: vec!["rating".into()],
        cause: EventCause::User,
    };
    let b = ExtEvent::GamesChanged {
        keys: vec!["steam:2".into()],
        changed: vec!["status".into()],
        cause: EventCause::User,
    };
    assert!(a.try_coalesce(&b));
    assert_eq!(
        a,
        ExtEvent::GamesChanged {
            keys: vec!["steam:1".into(), "steam:2".into()],
            changed: vec!["rating".into(), "status".into()],
            cause: EventCause::User,
        }
    );

    // Coalescing SettingsChanged merges keys for same ext_id.
    let mut s1 = ExtEvent::SettingsChanged {
        ext_id: "ext.a".into(),
        keys: vec!["k1".into()],
    };
    let s2 = ExtEvent::SettingsChanged {
        ext_id: "ext.a".into(),
        keys: vec!["k2".into()],
    };
    assert!(s1.try_coalesce(&s2));
    assert_eq!(
        s1,
        ExtEvent::SettingsChanged {
            ext_id: "ext.a".into(),
            keys: vec!["k1".into(), "k2".into()],
        }
    );
}

#[tokio::test]
async fn scheduler_has_zero_idle_loop_when_empty_and_cancels_playing_on_exit() {
    let host = Arc::new(ExtHostManager::new());
    let sched = Arc::new(ExtensionScheduler::new());

    // No background permissions -> zero background task started.
    assert!(sched.sync_manifests(&host, &[]).is_none());
    assert!(!sched.is_loop_running());

    let m = make_manifest(
        "ext.sched",
        &["background.tick", "background.playing"],
        ExtensionPermissions {
            background: BackgroundPermissions {
                every_secs: Some(900),
                while_playing: false,
                playing_secs: Some(15),
            },
            ..Default::default()
        },
    );
    let task = sched.sync_manifests(&host, &[m]).expect("starts scheduler");
    assert!(sched.is_loop_running());
    let handle = tokio::spawn(task);

    // Playing game arms `playing_secs` and pauses `every_secs` (while_playing=false).
    assert!(
        sched
            .notify_game_started(&host, "steam:42".into())
            .is_none()
    );
    {
        let st = sched.state.lock();
        assert!(st.entries["ext.sched"].next_playing.is_some());
    }
    // Stopping last game clears `next_playing` and cancels token.
    sched.notify_game_stopped("steam:42");
    {
        let st = sched.state.lock();
        assert!(st.entries["ext.sched"].next_playing.is_none());
        assert!(st.playing_cancel.is_cancelled());
    }

    sched.shutdown();
    tokio::time::timeout(Duration::from_secs(1), handle)
        .await
        .unwrap()
        .unwrap();
    assert!(!sched.is_loop_running());
}
