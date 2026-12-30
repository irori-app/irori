use super::legacy_steam_was_hidden;

fn isolate_paths() {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| tempfile::tempdir().expect("tempdir"));
    let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));
}

#[test]
fn migrates_legacy_hidden_steam_only_when_steam_local_is_absent() {
    let legacy_hidden = serde_json::json!({
        "iroriUi": { "stores": { "steam": false } }
    });
    assert!(legacy_steam_was_hidden(&legacy_hidden));

    let legacy_shown = serde_json::json!({
        "iroriUi": { "stores": { "steam": true } }
    });
    assert!(!legacy_steam_was_hidden(&legacy_shown));

    let explicit_on = serde_json::json!({
        "iroriSteamLocal": true,
        "iroriUi": { "stores": { "steam": false } }
    });
    assert!(!legacy_steam_was_hidden(&explicit_on));

    let empty = serde_json::json!({});
    assert!(!legacy_steam_was_hidden(&empty));
}

#[test]
fn read_paths_do_not_insert_empty_overrides_into_cache() {
    let svc = empty_service();
    let id = irori_core::GameId::new(
        irori_core::Runner::Sideload,
        "definitely-missing-game-override-test",
    );
    assert!(svc.overrides(&id).0.is_empty());
    assert!(svc.game_string_override(&id, "winePrefix").is_none());
    assert!(svc.overrides.read().is_empty());
}

#[test]
fn settings_changes_emit_firewall_cleanup_actions() {
    isolate_paths();
    let svc = super::SettingsService {
        app_writer: parking_lot::Mutex::new(()),
        fresh_install: false,
        network_policy: std::sync::atomic::AtomicBool::new(false),
        app: parking_lot::RwLock::new(std::sync::Arc::new(
            irori_settings_schema::AppSettings::default(),
        )),
        app_settings_rev: std::sync::atomic::AtomicU64::new(1),
        overrides: parking_lot::RwLock::new(std::collections::HashMap::new()),
        missing_overrides: parking_lot::RwLock::new(std::collections::HashSet::new()),
        game_settings_rev: std::sync::atomic::AtomicU64::new(0),
        firewall_reconcile: parking_lot::Mutex::new(None),
        wine_version_changed: parking_lot::Mutex::new(None),
        prefix_resolve: std::sync::Arc::new(|_, _, _| None),
        bus: irori_core::EventBus::new(),
    };
    let events = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = events.clone();
    svc.set_firewall_reconcile(std::sync::Arc::new(move |action| {
        sink.lock().push(action);
    }));

    let id = irori_core::GameId::new(irori_core::Runner::Gog, "hades");
    svc.set_game_value(
        &id,
        "iroriSandbox",
        Some(serde_json::json!({"noNetwork": true, "noHome": false})),
    );
    assert!(events.lock().is_empty());

    svc.set_game_value(
        &id,
        "iroriSandbox",
        Some(serde_json::json!({"noNetwork": false, "noHome": false})),
    );
    assert_eq!(
        *events.lock(),
        vec![super::FirewallCleanupAction::GameDisabled { game_key: id.key() }]
    );

    events.lock().clear();
    svc.update_app(|a| a.game.sandbox.no_network = true);
    assert!(events.lock().is_empty());
    svc.update_app(|a| a.game.sandbox.no_network = false);
    assert_eq!(
        *events.lock(),
        vec![super::FirewallCleanupAction::ModeOrGlobalChanged {
            new_mode: super::FirewallMode::Persistent,
        }]
    );

    events.lock().clear();
    svc.update_app(|a| a.firewall_mode = super::FirewallMode::Temporary);
    assert_eq!(
        *events.lock(),
        vec![super::FirewallCleanupAction::ModeOrGlobalChanged {
            new_mode: super::FirewallMode::Temporary,
        }]
    );

    // Overriding `noHome = false` under default `{noNetwork: true, noHome: true}`
    // preserves `noNetwork = true` and emits `GameDisabled` so stale SID WFP rules
    // can be reconciled when moving to per-app WFP.
    svc.update_app(|a| {
        a.firewall_mode = super::FirewallMode::Persistent;
        a.game.sandbox = irori_settings_schema::SandboxSettings {
            no_network: true,
            no_home: true,
        };
    });
    let id2 = irori_core::GameId::new(irori_core::Runner::Gog, "celeste");
    events.lock().clear();
    svc.set_game_value(
        &id2,
        "iroriSandbox",
        Some(serde_json::json!({"noHome": false})),
    );
    assert_eq!(
        svc.game(&id2).sandbox,
        irori_settings_schema::SandboxSettings {
            no_network: true,
            no_home: false,
        }
    );
    assert_eq!(
        *events.lock(),
        vec![super::FirewallCleanupAction::GameDisabled {
            game_key: id2.key()
        }]
    );
}

#[test]
fn game_and_set_game_preserve_explicit_false_overrides_over_store_sandbox() {
    isolate_paths();
    let svc = super::SettingsService {
        app_writer: parking_lot::Mutex::new(()),
        fresh_install: false,
        network_policy: std::sync::atomic::AtomicBool::new(false),
        app: parking_lot::RwLock::new(std::sync::Arc::new(
            irori_settings_schema::AppSettings::default(),
        )),
        app_settings_rev: std::sync::atomic::AtomicU64::new(1),
        overrides: parking_lot::RwLock::new(std::collections::HashMap::new()),
        missing_overrides: parking_lot::RwLock::new(std::collections::HashSet::new()),
        game_settings_rev: std::sync::atomic::AtomicU64::new(0),
        firewall_reconcile: parking_lot::Mutex::new(None),
        wine_version_changed: parking_lot::Mutex::new(None),
        prefix_resolve: std::sync::Arc::new(|_, _, _| None),
        bus: irori_core::EventBus::new(),
    };
    let store_sb = irori_settings_schema::SandboxSettings {
        no_network: true,
        no_home: true,
    };
    svc.update_app(|a| {
        a.store_sandbox
            .insert(irori_core::Runner::Gog.id().to_string(), store_sb);
    });

    let id = irori_core::GameId::new(irori_core::Runner::Gog, "store-override-test");
    // Without a per-game override, `game(&id)` inherits `store_sandbox`.
    assert_eq!(svc.game(&id).sandbox, store_sb);

    // Explicitly disabling sandbox flags via `set_game` must persist the
    // `false` override even though `app.game.sandbox` is already false.
    let mut off = svc.game(&id);
    off.sandbox = irori_settings_schema::SandboxSettings::default();
    svc.set_game(&id, &off);

    assert!(svc.overrides(&id).is_overridden("iroriSandbox"));
    assert_eq!(
        svc.game(&id).sandbox,
        irori_settings_schema::SandboxSettings::default()
    );

    // Setting back to match `store_sandbox` drops the redundant override.
    let mut back = svc.game(&id);
    back.sandbox = store_sb;
    svc.set_game(&id, &back);
    assert!(!svc.overrides(&id).is_overridden("iroriSandbox"));
    assert_eq!(svc.game(&id).sandbox, store_sb);
}

#[test]
fn legacy_steam_china_migration_promotes_flag_and_stays_off_after_disable() {
    let raw: serde_json::Value = serde_json::json!({
        "iroriSteamClientArgs": "-steamchina -nochatui"
    });
    let mut app: irori_settings_schema::AppSettings =
        serde_json::from_value(raw.clone()).expect("parses legacy config");
    super::apply_legacy_migrations(&raw, &mut app);
    assert!(app.steam_china);
    assert_eq!(app.steam_client_args, "-nochatui");

    // Disabling Steam China and persisting drops both `iroriSteamChina`
    // and the legacy `-steamchina` token so reload does not re-enable it.
    app.steam_china = false;
    let saved: serde_json::Value = serde_json::to_value(&app).expect("serializes");
    assert!(saved.get("iroriSteamChina").is_none());
    let mut reloaded: irori_settings_schema::AppSettings =
        serde_json::from_value(saved.clone()).expect("reloads");
    super::apply_legacy_migrations(&saved, &mut reloaded);
    assert!(!reloaded.steam_china);
    assert_eq!(reloaded.steam_client_args, "-nochatui");

    // Explicit `iroriSteamChina: false` suppresses legacy migration even
    // if the user deliberately keeps `-steamchina` in freeform flags.
    let explicit_false: serde_json::Value = serde_json::json!({
        "iroriSteamChina": false,
        "iroriSteamClientArgs": "-steamchina"
    });
    let mut kept: irori_settings_schema::AppSettings =
        serde_json::from_value(explicit_false.clone()).expect("parses explicit false");
    super::apply_legacy_migrations(&explicit_false, &mut kept);
    assert!(!kept.steam_china);
    assert_eq!(kept.steam_client_args, "-steamchina");
}

#[test]
fn steam_link_choices_skips_missing_files_without_polluting_cache() {
    isolate_paths();
    let svc = super::SettingsService {
        app_writer: parking_lot::Mutex::new(()),
        fresh_install: false,
        network_policy: std::sync::atomic::AtomicBool::new(false),
        app: parking_lot::RwLock::new(std::sync::Arc::new(
            irori_settings_schema::AppSettings::default(),
        )),
        app_settings_rev: std::sync::atomic::AtomicU64::new(1),
        overrides: parking_lot::RwLock::new(std::collections::HashMap::new()),
        missing_overrides: parking_lot::RwLock::new(std::collections::HashSet::new()),
        game_settings_rev: std::sync::atomic::AtomicU64::new(0),
        firewall_reconcile: parking_lot::Mutex::new(None),
        wine_version_changed: parking_lot::Mutex::new(None),
        prefix_resolve: std::sync::Arc::new(|_, _, _| None),
        bus: irori_core::EventBus::new(),
    };
    let missing_a = irori_core::GameId::new(irori_core::Runner::Sideload, "no-override-a");
    let missing_b = irori_core::GameId::new(irori_core::Runner::Gog, "no-override-b");
    let linked = irori_core::GameId::new(irori_core::Runner::Gog, "has/slash/override");

    // Persist an override only for `linked` (with a sanitized filename) and clear cache.
    svc.set_game_value(
        &linked,
        super::STEAM_LINK_KEY,
        Some(serde_json::json!("620")),
    );
    svc.overrides.write().clear();
    svc.missing_overrides.write().clear();

    let choices = svc.steam_link_choices(&[missing_a.clone(), missing_b.clone(), linked.clone()]);
    assert_eq!(choices, vec![(linked.key(), "620".to_owned())]);
    assert!(
        svc.missing_overrides.read().is_empty(),
        "batch steam_link_choices must not probe or cache missing per-game files"
    );
}

fn empty_service() -> super::SettingsService {
    super::SettingsService {
        app_writer: parking_lot::Mutex::new(()),
        fresh_install: false,
        network_policy: std::sync::atomic::AtomicBool::new(false),
        app: parking_lot::RwLock::new(std::sync::Arc::new(
            irori_settings_schema::settings::AppSettings::default(),
        )),
        app_settings_rev: std::sync::atomic::AtomicU64::new(1),
        overrides: parking_lot::RwLock::new(std::collections::HashMap::new()),
        missing_overrides: parking_lot::RwLock::new(std::collections::HashSet::new()),
        game_settings_rev: std::sync::atomic::AtomicU64::new(0),
        firewall_reconcile: parking_lot::Mutex::new(None),
        wine_version_changed: parking_lot::Mutex::new(None),
        prefix_resolve: std::sync::Arc::new(|_, _, _| None),
        bus: irori_core::EventBus::new(),
    }
}

#[test]
fn failed_required_save_cannot_publish_a_new_slot_or_revision() {
    let svc = empty_service();
    let before = svc.app();
    let tmp = tempfile::tempdir().unwrap();
    let update = |s: &mut irori_settings_schema::AppSettings| {
        s.ui.pack_slots.primary_pack = Some("demo.keep".into());
        Ok(())
    };
    assert!(svc.commit_app(update, true, tmp.path()).is_err());
    assert!(std::sync::Arc::ptr_eq(&before, &svc.app()));
    assert_eq!(
        svc.app_settings_rev
            .load(std::sync::atomic::Ordering::Acquire),
        1
    );
    let path = tmp.path().join("settings.json");
    svc.commit_app(update, true, &path).unwrap();
    let disk: irori_settings_schema::AppSettings =
        irori_core_io::json_store::read(&path).unwrap().unwrap();
    assert_eq!(*svc.app(), disk);
    assert_eq!(
        disk.ui.pack_slots.primary_pack.as_deref(),
        Some("demo.keep")
    );
}

#[test]
fn appearance_conflict_or_write_error_leaves_profiles_and_current_look_unchanged() {
    use irori_settings_schema::settings::ThemeProfile;
    let svc = empty_service();
    let before = svc.app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let edit = |s: &mut irori_settings_schema::AppSettings| {
        s.ui.scenes
            .update("desktop.game", |choice| choice.layout = true);
        s.ui.theme_profiles
            .push(ThemeProfile::capture("Mesa".into(), &s.ui));
        Ok(())
    };
    assert!(
        svc.commit_app(
            |s| {
                edit(s)?;
                anyhow::bail!("conflict")
            },
            true,
            &path
        )
        .is_err()
    );
    assert!(!path.exists());
    assert!(svc.commit_app(edit, true, dir.path()).is_err());
    assert!(std::sync::Arc::ptr_eq(&before, &svc.app()));
    svc.commit_app(edit, true, &path).unwrap();
    let disk: irori_settings_schema::AppSettings =
        irori_core_io::json_store::read(&path).unwrap().unwrap();
    assert_eq!(*svc.app(), disk);
    assert_eq!(
        disk.ui.previous_look.as_deref(),
        Some(&ThemeProfile::capture(String::new(), &before.ui))
    );
    assert_eq!(disk.ui.theme_profiles[0].scenes, disk.ui.scenes);
    assert!(disk.ui.scenes.get("desktop.game").unwrap().layout);
}

#[test]
fn autosave_commits_the_active_look_only_after_a_successful_change() {
    use irori_settings_schema::settings::{ProfilePolicy, ThemeProfile};
    let svc = empty_service();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("appearance.json");
    svc.commit_app(
        |a| {
            let ui = &mut a.ui;
            ui.theme_profiles = ["Desk", "Couch"]
                .map(|s| ThemeProfile::capture(s.into(), ui))
                .into();
            ui.profile_policy = ProfilePolicy {
                active: Some("Desk".into()),
                autosave: true,
                ..Default::default()
            };
            Ok(())
        },
        true,
        &path,
    )
    .unwrap();
    let before = svc.app();
    let edit = |a: &mut irori_settings_schema::AppSettings| {
        a.ui.scenes.update("desktop.game", |s| {
            s.layout = true;
            s.cover_right = Some(true)
        });
        Ok(())
    };
    assert!(svc.commit_app(edit, true, dir.path()).is_err());
    assert_eq!(*svc.app(), *before);
    svc.commit_app(edit, true, &path).unwrap();
    let disk: irori_settings_schema::AppSettings =
        irori_core_io::json_store::read(&path).unwrap().unwrap();
    assert_eq!(
        disk.ui.previous_look.as_deref(),
        Some(&ThemeProfile::capture(String::new(), &before.ui))
    );
    assert_eq!(disk.ui.theme_profiles[0].scenes, disk.ui.scenes);
    assert_ne!(disk.ui.scenes, before.ui.scenes);
    assert_eq!(disk.ui.theme_profiles[1], before.ui.theme_profiles[1]);
    svc.commit_app(
        |a| {
            a.ui.profile_policy.autosave = false;
            a.ui.scenes
                .update("desktop.game", |s| s.cover_right = Some(false));
            Ok(())
        },
        true,
        &path,
    )
    .unwrap();
    assert_eq!(svc.app().ui.theme_profiles, disk.ui.theme_profiles);
}
