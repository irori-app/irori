use super::*;
use irori_core::Runner;
use std::sync::Arc;

fn demo(app: &str) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Steam),
        app_name: app.to_owned(),
        title: "Solstice".into(),
        art_cover: Some("/private/cover.png".into()),
        store_url: Some("https://private.invalid/?token=secret".into()),
        ..Default::default()
    }
    .finalize()
}

#[test]
fn visibility_and_projection_exclude_inactive_or_private_fields() {
    let mut data = UserData::default();
    let game = demo("123");
    assert!(visible(&game, &data));
    let row = project(&game, &data);
    assert_eq!(row["key"], "steam:123");
    assert!(!row.to_string().contains("private"));
    for label in [
        "/home/person/private",
        "https://private.invalid/secure?token=3",
        r"C:\Users\private",
    ] {
        assert_eq!(safe_text(label, 240), "");
    }
    assert_eq!(safe_text("Rock / Roll", 240), "Rock / Roll");
    data.hidden.insert("steam:123".into());
    assert!(!visible(&game, &data));
    data.hidden.clear();
    data.removed.insert("steam:123".into(), Default::default());
    assert!(!visible(&game, &data));
    assert!(!visible(&demo("/home/user/foo"), &data));
    assert!(!visible(&demo(r"C:\Users\private\app.exe"), &data));
    assert!(!visible(
        &GameInfo {
            is_dlc: true,
            ..demo("7")
        },
        &data
    ));
}

#[test]
fn limits_and_edit_validation_are_strict() {
    let bounds = |v| serde_json::from_value::<Window>(v).unwrap().bounds();
    assert_eq!(bounds(json!({})).unwrap(), (0, 50));
    assert!(bounds(json!({"limit":0})).is_err());
    assert!(bounds(json!({"limit":101})).is_err());
    assert!(bounds(json!({"offset":1_000_001})).is_err());
    for edit in [
        json!({"key":"x","rating":6}),
        json!({"key":"x"}),
        json!({"key":"x","favourite":true,"delete":true}),
        json!({"key":"x","rating":-1}),
    ] {
        assert!(!serde_json::from_value::<Edit>(edit).is_ok_and(|e| e.check().is_ok()));
    }
}

fn full_scopes() -> ExtensionScopes {
    ExtensionScopes::from_bits(u16::MAX, u16::MAX)
}

fn init_test_paths() {
    static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = ROOT.get_or_init(|| tempfile::tempdir().unwrap());
    let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));
}

#[test]
fn query_hidden_pin_lock_apply_batch_undo_structure_sessions_and_live_achievements() {
    init_test_paths();
    let bus = irori_core::EventBus::new();
    let userdata = UserDataService::load(bus);
    let g1 = Arc::new(demo("101"));
    let g2 = Arc::new(demo("102"));
    let mut lib = LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries: vec![g1, g2],
            ..Default::default()
        },
        Default::default(),
    );
    userdata.update(None, |d| {
        d.hidden.insert("steam:102".into());
    });

    let scopes = full_scopes();
    let hash_fn = |b: &[u8]| format!("{:x}", b.len());
    let not_running = |_: &GameId| false;
    let call = |lib_ref: &LibrarySnapshot, method: &str, params: Value| {
        execute_scoped(
            &userdata,
            lib_ref,
            ScopedRequest {
                source: "ext.test",
                scopes,
                method,
                params,
                hash: hash_fn,
                running: &not_running,
                selected_keys: &["steam:101".into(), "steam:102".into()],
                files: None,
            },
        )
    };

    // Hidden games visible when read_hidden && !hidden_locked.
    let Operation::Reply(q_open) = call(&lib, "host.library.query", json!({})).unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(q_open["total"], 2);

    // PIN-locked hides hidden games from query, selected, and refuses write_hidden!
    lib.hidden_locked = true;
    let Operation::Reply(q_locked) = call(&lib, "host.library.query", json!({})).unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(q_locked["total"], 1);
    let Operation::Reply(sel) = call(&lib, "host.library.selected", json!({})).unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(sel["keys"], json!(["steam:101"]));
    assert!(
        call(
            &lib,
            "host.library.apply_batch",
            json!({"items": [{"key": "steam:101", "hidden": true}]})
        )
        .is_err()
    );
    lib.hidden_locked = false;

    // apply_batch with metadata overrides + status + category + rating + undo rollback.
    let Operation::Reply(batch) = call(
        &lib,
        "host.library.apply_batch",
        json!({
            "label": "Curate",
            "items": [{
                "key": "steam:101",
                "favourite": true,
                "rating": 5,
                "status": "playing",
                "add_categories": ["RPG"],
                "metadata": {
                    "sort_title": "Solstice 01",
                    "description": "Great game",
                    "series": "Solstice",
                    "critic_score": 92,
                    "age_ratings": ["PEGI:12"]
                }
            }]
        }),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(batch["changed"], 1);
    assert!(batch["undo_id"].is_string());
    assert_eq!(userdata.snapshot().ratings.get("steam:101"), Some(&5));
    assert_eq!(
        userdata.snapshot().overrides["steam:101"].critic_score,
        Some(92)
    );

    let Operation::Reply(undone) = call(&lib, "host.library.undo", json!({})).unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(undone["undone"], true);
    assert!(!userdata.snapshot().ratings.contains_key("steam:101"));
    assert!(!userdata.snapshot().overrides.contains_key("steam:101"));

    // Categories & SmartCategory ownership + rule validation.
    let Operation::Reply(cat) =
        call(&lib, "host.categories.create", json!({"name": "Indies"})).unwrap()
    else {
        panic!("expected reply");
    };
    assert_eq!(cat["created"], true);
    let Operation::Reply(ren) = call(
        &lib,
        "host.categories.rename",
        json!({"from": "Indies", "to": "Indie Gems"}),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(ren["renamed"], true);
    let Operation::Reply(del) = call(
        &lib,
        "host.categories.delete",
        json!({"name": "Indie Gems"}),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(del["deleted"], true);

    let Operation::Reply(sc) = call(
        &lib,
        "host.smart_categories.create",
        json!({"name": "Installed", "match": "all", "rules": [{"rule": "installed", "installed": true}]}),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    let sc_id = sc["id"].as_str().unwrap().to_owned();
    // Another extension cannot delete this smart category.
    assert!(
        execute_scoped(
            &userdata,
            &lib,
            ScopedRequest {
                source: "ext.other",
                scopes,
                method: "host.smart_categories.delete",
                params: json!({"id": sc_id}),
                hash: hash_fn,
                running: &not_running,
                selected_keys: &[],
                files: None,
            },
        )
        .is_err()
    );
    let Operation::Reply(sc_del) =
        call(&lib, "host.smart_categories.delete", json!({"id": sc_id})).unwrap()
    else {
        panic!("expected reply");
    };
    assert_eq!(sc_del["deleted"], true);

    // Statuses CRUD.
    let Operation::Reply(st_add) = call(
        &lib,
        "host.statuses.create",
        json!({"name": "100% Mastered"}),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(st_add["created"], true);

    // Sessions add_batch: rejects overlap within same call, dedups against existing, supports undo.
    assert!(
        call(
            &lib,
            "host.sessions.add_batch",
            json!({
                "items": [{
                    "key": "steam:101",
                    "sessions": [
                        {"id": "s1", "started": "2024-01-01T10:00:00Z", "seconds": 600},
                        {"id": "s2", "started": "2024-01-01T10:05:00Z", "seconds": 600}
                    ]
                }]
            })
        )
        .is_err()
    );
    let Operation::Reply(s_ok) = call(
        &lib,
        "host.sessions.add_batch",
        json!({
            "items": [{
                "key": "steam:101",
                "sessions": [
                    {"id": "s1", "started": "2024-01-01T10:00:00Z", "seconds": 600},
                    {"id": "s2", "started": "2024-01-01T12:00:00Z", "seconds": 1200}
                ]
            }]
        }),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(s_ok["added"], 2);
    // Re-importing overlapping session skips it cleanly.
    let Operation::Reply(s_dup) = call(
        &lib,
        "host.sessions.add_batch",
        json!({
            "items": [{
                "key": "steam:101",
                "sessions": [
                    {"id": "s3", "started": "2024-01-01T10:02:00Z", "seconds": 300}
                ]
            }]
        }),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(s_dup["added"], 0);
    assert_eq!(s_dup["skipped_overlap"], 1);

    // Achievements set_set + update_live monotonic + 10/min rate cap + empty [] removes set.
    let achs: Vec<Value> = (0..12)
        .map(|i| json!({"id": format!("ach_{i}"), "name": format!("Ach {i}"), "unlocked": false}))
        .collect();
    let Operation::Reply(set_res) = call(
        &lib,
        "host.achievements.set_set",
        json!({"items": [{"key": "steam:101", "achievements": achs}]}),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(set_res["updated"], 1);

    // unlocked_at forbidden when unlocked != true.
    assert!(
        call(
            &lib,
            "host.achievements.update_live",
            json!({"key": "steam:101", "updates": [{"id": "ach_0", "unlocked": false, "unlocked_at": "2024-01-01T00:00:00Z"}]})
        )
        .is_err()
    );

    // Unlock 12 achievements -> 10 announced, 2 rate-limited.
    let updates: Vec<Value> = (0..12)
        .map(|i| json!({"id": format!("ach_{i}"), "unlocked": true}))
        .collect();
    let Operation::LiveUnlock(_, _, fresh, ann, rl) = call(
        &lib,
        "host.achievements.update_live",
        json!({"key": "steam:101", "updates": updates}),
    )
    .unwrap() else {
        panic!("expected live unlock");
    };
    assert_eq!(fresh.len(), 12);
    assert_eq!(ann.len(), 10);
    assert!(rl);

    // Monotonicity: cannot revoke already-unlocked achievement.
    assert!(
        call(
            &lib,
            "host.achievements.update_live",
            json!({"key": "steam:101", "updates": [{"id": "ach_0", "unlocked": false}]})
        )
        .is_err()
    );

    // Single-game form `{ key, achievements }` is also accepted by `set_set`.
    let Operation::Reply(single_set) = call(
        &lib,
        "host.achievements.set_set",
        json!({"key": "steam:101", "achievements": [{"id": "solo_1", "name": "Solo", "unlocked": true}]}),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(single_set["updated"], 1);
    let solo_view = achievement_set_view(
        &irori_file_achievements::index::AchievementIndex::default(),
        "ext.test",
        "steam:101",
        Some("imported"),
    );
    assert_eq!(solo_view["total"], 1);
    assert_eq!(solo_view["unlocked"], 1);

    // Empty achievements: [] removes ext's imported set.
    let Operation::Reply(cleared) = call(
        &lib,
        "host.achievements.set_set",
        json!({"key": "steam:101", "achievements": []}),
    )
    .unwrap() else {
        panic!("expected reply");
    };
    assert_eq!(cleared["updated"], 1);
    let view = achievement_set_view(
        &irori_file_achievements::index::AchievementIndex::default(),
        "ext.test",
        "steam:101",
        Some("imported"),
    );
    assert_eq!(view["total"], 0);
    assert!(live_achievements::remove_ext_sets("ext.test").unwrap());
}

#[test]
fn set_art_protects_user_art_reverts_owned_add_local_and_find_by_path() {
    init_test_paths();
    let bus = irori_core::EventBus::new();
    let userdata = UserDataService::load(bus);
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let game_dir = home.join("Games").join("Hades");
    std::fs::create_dir_all(&game_dir).unwrap();
    let mut g1 = demo("501");
    g1.is_installed = true;
    g1.install = Some(irori_core::InstalledInfo {
        install_path: game_dir.to_string_lossy().into_owned(),
        ..Default::default()
    });
    let mut g2 = demo("502");
    g2.is_installed = true;
    g2.install = Some(irori_core::InstalledInfo {
        install_path: game_dir.to_string_lossy().into_owned(),
        ..Default::default()
    });
    userdata.update(None, |d| {
        d.hidden.insert("steam:502".into());
        d.overrides.entry("steam:501".into()).or_default().art_logo = Some("/user/logo.png".into());
    });
    let mut lib = LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries: vec![Arc::new(g1), Arc::new(g2)],
            ..Default::default()
        },
        Default::default(),
    );

    let irori_root = tmp.path().join("irori");
    let layout = Arc::new(irori_extensions::ExtensionStorageLayout::under(&irori_root));
    let policy = irori_extensions::ConfinedFsPolicy {
        irori_roots: vec![
            layout.config_dir.clone(),
            layout.data_dir.clone(),
            layout.cache_dir.clone(),
        ],
        extra_blocked_roots: Vec::new(),
        home_dir: Some(home),
    };
    let fs = Arc::new(irori_extensions::ConfinedFsCapability::new(policy.clone()));
    let files = irori_extensions::FileHandleStore::new(layout, fs, policy);
    let grant = files
        .issue_grant(
            "ext.art",
            &game_dir,
            &irori_extensions::FilePickPermission {
                id: "g".into(),
                purpose: "g".into(),
                kind: irori_extensions::FilePickKind::Folder,
                access: irori_extensions::FileAccess::ReadWrite,
                grant: irori_extensions::FileGrantTarget::SelfOnly,
            },
        )
        .unwrap();

    // Valid 1x1 PNG bytes via minimal valid PNG
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x0cIDATx\x9cc\xf8\xcf\xc0\x00\x00\x03\x01\x01\x00\x18\xdd\x8d\xb0\x00\x00\x00\x00IEND\xaeB`\x82";
    std::fs::write(game_dir.join("cover.png"), png).unwrap();
    std::fs::write(game_dir.join("bad.png"), b"not-a-png").unwrap();
    std::fs::write(game_dir.join("hades.exe"), b"MZ").unwrap();

    let scopes = full_scopes();
    let not_running = |_: &GameId| false;
    let call = |lib_ref: &LibrarySnapshot, method: &str, params: Value| {
        execute_scoped(
            &userdata,
            lib_ref,
            ScopedRequest {
                source: "ext.art",
                scopes,
                method,
                params,
                hash: irori_extensions::sha256_hex,
                running: &not_running,
                selected_keys: &[],
                files: Some(&files),
            },
        )
    };

    // 1. Set cover succeeds; attempting to overwrite user-owned logo is skipped
    let Operation::Reply(r1) = call(
        &lib,
        "host.library.set_art",
        json!({"items": [
            {"key": "steam:501", "kind": "cover", "source": {"handle": grant.id, "rel": "cover.png"}},
            {"key": "steam:501", "kind": "logo", "source": {"handle": grant.id, "rel": "cover.png"}}
        ]}),
    ).unwrap() else { panic!("reply"); };
    assert_eq!(r1["updated"], 1);
    assert_eq!(r1["skipped"], 1);
    assert!(
        userdata.snapshot().overrides["steam:501"]
            .art_cover
            .is_some()
    );
    assert_eq!(
        userdata.snapshot().overrides["steam:501"]
            .art_logo
            .as_deref(),
        Some("/user/logo.png")
    );

    // 2. Invalid magic bytes rejected
    assert!(call(&lib, "host.library.set_art", json!({"key": "steam:501", "kind": "hero", "source": {"handle": grant.id, "rel": "bad.png"}})).is_err());

    // 3. Reverting owned cover via null succeeds; reverting user logo is skipped
    let Operation::Reply(r2) = call(
        &lib,
        "host.library.set_art",
        json!({"key": "steam:501", "kind": "cover", "source": null}),
    )
    .unwrap() else {
        panic!("reply");
    };
    assert_eq!(r2["updated"], 1);
    assert!(
        userdata.snapshot().overrides["steam:501"]
            .art_cover
            .is_none()
    );
    let Operation::Reply(r3) = call(
        &lib,
        "host.library.set_art",
        json!({"key": "steam:501", "kind": "logo", "source": null}),
    )
    .unwrap() else {
        panic!("reply");
    };
    assert_eq!(r3["skipped"], 1);

    // 4. Undo restores cover
    let Operation::Reply(u) = call(&lib, "host.library.undo", json!({})).unwrap() else {
        panic!("reply");
    };
    assert_eq!(u["undone"], true);
    assert!(
        userdata.snapshot().overrides["steam:501"]
            .art_cover
            .is_some()
    );

    // 5. add_local returns Operation::AddLocal (wired to SideloadBridge in services) + undo returns RemoveLocal
    let Operation::AddLocal { title, path, label } = call(
        &lib,
        "host.library.add_local",
        json!({"title": "Hades Local", "handle": grant.id, "rel": "hades.exe"}),
    )
    .unwrap() else {
        panic!("expected Operation::AddLocal");
    };
    assert_eq!(title, "Hades Local");
    assert!(path.ends_with("hades.exe"));
    let _undo_id = record_local_add_undo("ext.art", &label, "sl-hades").unwrap();
    let Operation::RemoveLocal { app_name, .. } =
        call(&lib, "host.library.undo", json!({})).unwrap()
    else {
        panic!("expected Operation::RemoveLocal");
    };
    assert_eq!(app_name, "sl-hades");

    // 6. find_by_path respects PIN-locked hidden games
    let Operation::Reply(f_open) = call(
        &lib,
        "host.library.find_by_path",
        json!({"handle": grant.id}),
    )
    .unwrap() else {
        panic!("reply");
    };
    assert_eq!(f_open["matches"].as_array().unwrap().len(), 2);
    lib.hidden_locked = true;
    let Operation::Reply(f_locked) = call(
        &lib,
        "host.library.find_by_path",
        json!({"handle": grant.id}),
    )
    .unwrap() else {
        panic!("reply");
    };
    assert_eq!(f_locked["matches"].as_array().unwrap().len(), 1);
}
