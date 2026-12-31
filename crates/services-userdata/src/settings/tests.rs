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
    let svc = super::SettingsService {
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

#[test]
fn reload_app_from_path_applies_valid_changes_fails_closed_and_preserves_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    let svc = super::SettingsService {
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
    let mut rx = svc.bus.subscribe();
    let firewall_events = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = firewall_events.clone();
    svc.set_firewall_reconcile(std::sync::Arc::new(move |action| {
        sink.lock().push(action);
    }));

    // Missing file fails without resetting in-memory state.
    assert!(svc.reload_app_from_path(&path).is_err());
    assert_eq!(svc.app().ui_language, "en");
    assert!(rx.try_recv().is_err());

    // Seed an override entry to verify reload preserves cached per-game overrides.
    let game_id = irori_core::GameId::new(irori_core::Runner::Gog, "reload-override-test");
    let mut game_ov = irori_settings_schema::GameSettingsOverrides::default();
    game_ov.set("steamAppId", serde_json::json!("400"));
    svc.overrides.write().insert(game_id.clone(), game_ov);

    // Valid UTF-8 BOM JSON with legacy secret key and sandbox enabled applies cleanly
    // while stripping the legacy key in memory and keeping the file untouched.
    let raw_bom = "\u{FEFF}{\"uiLanguage\":\"de\",\"steamGridDbApiKey\":\"top-secret-key\",\"iroriSandbox\":{\"noNetwork\":true,\"noHome\":false}}";
    std::fs::write(&path, raw_bom).expect("write settings");
    assert!(svc.reload_app_from_path(&path).expect("reload valid"));
    assert_eq!(svc.app().ui_language, "de");
    assert!(svc.app().legacy_steam_grid_db_api_key.is_empty());
    assert!(svc.app().game.sandbox.no_network);
    assert_eq!(
        svc.app_settings_rev
            .load(std::sync::atomic::Ordering::Acquire),
        2
    );
    assert!(matches!(
        rx.try_recv(),
        Ok(irori_core::Event::SettingsChanged)
    ));
    assert_eq!(
        std::fs::read_to_string(&path).expect("read back"),
        raw_bom,
        "reload must never rewrite or clobber settings.json"
    );
    assert!(
        svc.cached_overrides(&game_id).is_some(),
        "reload must preserve cached per-game overrides"
    );

    // Re-running with unchanged file is a clean no-op with no spurious event.
    assert!(!svc.reload_app_from_path(&path).expect("reload unchanged"));
    assert!(rx.try_recv().is_err());

    // Disabling sandbox via reload fires firewall reconciliation.
    std::fs::write(
        &path,
        r#"{"uiLanguage":"pt_BR","iroriSandbox":{"noNetwork":false,"noHome":false}}"#,
    )
    .expect("write updated");
    assert!(svc.reload_app_from_path(&path).expect("reload pt_BR"));
    assert_eq!(svc.app().ui_language, "pt_BR");
    assert_eq!(
        *firewall_events.lock(),
        vec![super::FirewallCleanupAction::ModeOrGlobalChanged {
            new_mode: super::FirewallMode::Persistent,
        }]
    );
    assert!(matches!(
        rx.try_recv(),
        Ok(irori_core::Event::SettingsChanged)
    ));

    // Corrupt JSON, non-object root, control-char uiLanguage, and oversized file fail closed.
    for bad in [
        "{ broken json",
        "[1, 2, 3]",
        "null",
        "{\"uiLanguage\":\"de\\u0000\"}",
    ] {
        std::fs::write(&path, bad).expect("write bad");
        assert!(svc.reload_app_from_path(&path).is_err(), "accepted: {bad}");
        assert_eq!(svc.app().ui_language, "pt_BR");
        assert_eq!(
            std::fs::read_to_string(&path).expect("keep bad"),
            bad,
            "corrupt file must not be overwritten"
        );
        assert!(rx.try_recv().is_err());
    }

    let huge = vec![b' '; (super::MAX_SETTINGS_RELOAD_BYTES as usize) + 16];
    std::fs::write(&path, &huge).expect("write huge");
    assert!(svc.reload_app_from_path(&path).is_err());
    assert_eq!(svc.app().ui_language, "pt_BR");

    // Directories are rejected.
    assert!(svc.reload_app_from_path(dir.path()).is_err());
}
