use super::*;
use irori_settings_schema::WineInstallation;
use serde_json::json;

fn linux_origin(home: &str) -> BackupOrigin {
    BackupOrigin {
        os: "linux".into(),
        home: home.into(),
        config: format!("{home}/.config/irori"),
        data: format!("{home}/.local/share/irori"),
        cache: format!("{home}/.cache/irori"),
        flatpak: false,
    }
}

#[test]
fn parses_native_export_single_game_backup_and_bare_overrides() {
    let native = serde_json::to_string(&GameSettingsExport {
        format: GAME_SETTINGS_FORMAT.into(),
        version: GAME_SETTINGS_VERSION,
        source_game: Some("gog:1".into()),
        source_title: Some("Hades".into()),
        game_settings: serde_json::from_value(json!({"launcherArgs": "-dx11"})).unwrap(),
        merged_lists: true,
        ..Default::default()
    })
    .unwrap();
    let parsed = parse_game_settings_json(&native).unwrap();
    assert_eq!(parsed.source_game.as_deref(), Some("gog:1"));
    assert_eq!(
        parsed.game_settings.get("launcherArgs"),
        Some(&json!("-dx11"))
    );

    let backup = json!({
        "format": "irori-backup",
        "version": 1,
        "merged_lists": true,
        "game_settings": {
            "gog:1": { "useGameMode": true }
        }
    })
    .to_string();
    let from_backup = parse_game_settings_json(&backup).unwrap();
    assert_eq!(from_backup.source_game.as_deref(), Some("gog:1"));
    assert_eq!(
        from_backup.game_settings.get("useGameMode"),
        Some(&json!(true))
    );

    let multi_backup = json!({
        "format": "irori-backup",
        "version": 1,
        "game_settings": {
            "gog:1": { "useGameMode": true },
            "gog:2": { "useGameMode": false }
        }
    })
    .to_string();
    assert!(parse_game_settings_json(&multi_backup).is_err());

    let bare = json!({"launcherArgs": "--vulkan", "enableFsync": true}).to_string();
    let from_bare = parse_game_settings_json(&bare).unwrap();
    assert_eq!(from_bare.game_settings.len(), 2);

    let unrelated = json!({"hello": "world"}).to_string();
    assert!(parse_game_settings_json(&unrelated).is_err());
}

#[test]
fn import_plan_remaps_paths_matches_wine_build_and_filters_incompatible_keys() {
    let installed_proton = WineInstallation {
        bin: "/home/bo/.local/share/irori/tools/proton/GE-Proton9-20/proton".into(),
        name: "GE-Proton9-20".into(),
        kind: irori_core::WineKind::Proton,
        ..Default::default()
    };
    let export = GameSettingsExport {
        format: GAME_SETTINGS_FORMAT.into(),
        version: GAME_SETTINGS_VERSION,
        origin: Some(linux_origin("/home/ana")),
        source_game: Some("gog:source".into()),
        source_title: Some("Source Game".into()),
        game_settings: serde_json::from_value(json!({
            "targetExe": "/home/ana/Games/Source/game.exe",
            "winePrefix": "/home/ana/Games/Prefixes/Source",
            "beforeLaunchScriptPath": "/home/ana/scripts/prep.sh",
            "launcherArgs": "-dx12",
            "enableFsync": true,
            "wineVersion": {
                "bin": "/home/ana/missing/GE-Proton9-20/proton",
                "name": "GE-Proton9-20",
                "type": "proton"
            }
        }))
        .unwrap(),
        merged_lists: true,
        ..Default::default()
    };

    let defaults = GameSettings::default();
    let current = GameSettingsOverrides(
        serde_json::from_value(json!({
            "targetExe": "/home/bo/Games/Target/target.exe",
            "winePrefix": "/home/bo/Games/Prefixes/Target",
        }))
        .unwrap(),
    );
    let target_id = GameId::new(Runner::Gog, "target");

    // Wine target: keeps remapped script, launcherArgs, enableFsync, matched wineVersion;
    // skips source targetExe and winePrefix while preserving target's own!
    let wine_plan = build_import_plan(ImportPlanInput {
        target_id: &target_id,
        target_title: "Target Wine",
        target_info: SettingTransferTarget {
            same_game: false,
            uses_wine: true,
            is_emulation: false,
        },
        defaults: &defaults,
        current_overrides: &current,
        export: &export,
        here: &linux_origin("/home/bo"),
        builds: &[irori_runtime::DiscoveredWine {
            installation: installed_proton.clone(),
            source: irori_runtime::WineSource::Irori,
        }],
        windows_host: false,
    });

    assert_eq!(
        wine_plan.wine_build_matched.as_deref(),
        Some("GE-Proton9-20")
    );
    assert_eq!(
        wine_plan.next_overrides.0.get("targetExe"),
        Some(&json!("/home/bo/Games/Target/target.exe")),
        "target's own targetExe stays intact"
    );
    assert_eq!(
        wine_plan.next_overrides.0.get("winePrefix"),
        Some(&json!("/home/bo/Games/Prefixes/Target")),
        "target's own winePrefix stays intact"
    );
    assert_eq!(
        wine_plan.next_overrides.0.get("beforeLaunchScriptPath"),
        Some(&json!("/home/bo/scripts/prep.sh")),
        "origin home path was remapped"
    );
    assert!(wine_plan.changes.iter().any(|c| c.key == "launcherArgs"));
    assert!(wine_plan.changes.iter().any(|c| c.key == "wineVersion"));
    assert!(
        wine_plan
            .skipped
            .iter()
            .any(|s| s.key == "targetExe" && s.reason == SettingSkipReason::OtherGame)
    );
    assert!(
        wine_plan
            .skipped
            .iter()
            .any(|s| s.key == "winePrefix" && s.reason == SettingSkipReason::OtherGame)
    );

    // Native target: also skips wineVersion and enableFsync as WineOnly.
    let native_plan = build_import_plan(ImportPlanInput {
        target_id: &target_id,
        target_title: "Target Native",
        target_info: SettingTransferTarget {
            same_game: false,
            uses_wine: false,
            is_emulation: false,
        },
        defaults: &defaults,
        current_overrides: &GameSettingsOverrides::default(),
        export: &export,
        here: &linux_origin("/home/bo"),
        builds: &[],
        windows_host: false,
    });
    assert!(!native_plan.next_overrides.0.contains_key("wineVersion"));
    assert!(!native_plan.next_overrides.0.contains_key("enableFsync"));
    assert!(
        native_plan
            .skipped
            .iter()
            .any(|s| s.key == "wineVersion" && s.reason == SettingSkipReason::WineOnly)
    );
    assert!(
        native_plan
            .skipped
            .iter()
            .any(|s| s.key == "enableFsync" && s.reason == SettingSkipReason::WineOnly)
    );
}

#[test]
fn foreign_windows_paths_are_dropped_on_linux_and_reported() {
    let export = GameSettingsExport {
        format: GAME_SETTINGS_FORMAT.into(),
        version: GAME_SETTINGS_VERSION,
        origin: Some(BackupOrigin {
            os: "windows".into(),
            home: r"C:\Users\Ana".into(),
            ..Default::default()
        }),
        source_game: Some("gog:1".into()),
        game_settings: serde_json::from_value(json!({
            "beforeLaunchScriptPath": r"D:\Tools\prep.bat",
            "launcherArgs": "-windowed"
        }))
        .unwrap(),
        merged_lists: true,
        ..Default::default()
    };
    let plan = build_import_plan(ImportPlanInput {
        target_id: &GameId::new(Runner::Gog, "1"),
        target_title: "Hades",
        target_info: SettingTransferTarget {
            same_game: true,
            uses_wine: true,
            is_emulation: false,
        },
        defaults: &GameSettings::default(),
        current_overrides: &GameSettingsOverrides::default(),
        export: &export,
        here: &linux_origin("/home/bo"),
        builds: &[],
        windows_host: false,
    });
    assert_eq!(plan.changes.len(), 1);
    assert_eq!(plan.changes[0].key, "launcherArgs");
    assert!(
        plan.skipped.iter().any(
            |s| s.key == "beforeLaunchScriptPath" && s.reason == SettingSkipReason::ForeignPath
        )
    );
}

struct MemoryStore(Vec<std::sync::Arc<GameInfo>>);

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for MemoryStore {
    fn runner(&self) -> Runner {
        Runner::Gog
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        None
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<irori_core::UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<std::sync::Arc<GameInfo>> {
        self.0.clone()
    }
    fn game(&self, app: &str) -> Option<std::sync::Arc<GameInfo>> {
        self.0.iter().find(|g| g.app_name == app).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<irori_core::ExtraInfo> {
        Ok(irori_core::ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> Result<irori_core::InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        bail!("not supported")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        bail!("not supported")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_settings_schema::LaunchRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::LaunchPlan> {
        bail!("not supported")
    }
}

fn make_game(app: &str, title: &str, platform: InstallPlatform) -> std::sync::Arc<GameInfo> {
    std::sync::Arc::new(GameInfo {
        app_name: app.to_string(),
        runner: Some(Runner::Gog),
        title: title.to_string(),
        is_installed: true,
        platforms: vec![platform],
        install: Some(irori_core::InstalledInfo {
            platform,
            install_path: format!("/games/{app}"),
            ..Default::default()
        }),
        ..Default::default()
    })
}

#[test]
fn backend_export_import_copy_and_undo_round_trip() {
    crate::tests::isolate_paths();
    let src_id = GameId::new(Runner::Gog, "src_transfer");
    let dst_win_id = GameId::new(Runner::Gog, "dst_win_transfer");
    let dst_nat_id = GameId::new(Runner::Gog, "dst_nat_transfer");
    let store: irori_settings_schema::DynStore = std::sync::Arc::new(MemoryStore(vec![
        make_game("src_transfer", "Source Title", InstallPlatform::Windows),
        make_game(
            "dst_win_transfer",
            "Target Windows",
            InstallPlatform::Windows,
        ),
        make_game(
            "dst_nat_transfer",
            "Target Native",
            HostPlatform::current().native(),
        ),
    ]));
    let b = Backend::start_for_tests(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    b.settings.replace_overrides(
        &src_id,
        GameSettingsOverrides(
            serde_json::from_value(json!({
                "targetExe": "/games/src_transfer/src.exe",
                "winePrefix": "/prefixes/src_transfer",
                "launcherArgs": "-vulkan",
                "enableFsync": false,
                "useGameMode": true
            }))
            .unwrap(),
        ),
    );
    b.settings.replace_overrides(
        &dst_win_id,
        GameSettingsOverrides(
            serde_json::from_value(json!({
                "targetExe": "/games/dst_win_transfer/win.exe"
            }))
            .unwrap(),
        ),
    );

    // Export to a temporary file and read back.
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("exported.json");
    let count = b.write_game_settings(&src_id, &file).unwrap();
    assert_eq!(count, 5);
    let loaded = Backend::read_game_settings(&file).unwrap();
    assert_eq!(loaded.source_game.as_deref(), Some("gog:src_transfer"));
    assert_eq!(loaded.source_title.as_deref(), Some("Source Title"));

    // Sources list includes src_transfer and dst_win_transfer, excludes target when filtered.
    let sources = b.copy_settings_sources(&[dst_win_id.clone(), dst_nat_id.clone()]);
    assert!(
        sources
            .iter()
            .any(|s| s.id == src_id && s.override_count == 5)
    );
    assert!(!sources.iter().any(|s| s.id == dst_win_id));

    // Plan & apply to both Windows and native targets at once.
    let plans = rt
        .block_on(b.plan_game_settings_import(&[dst_win_id.clone(), dst_nat_id.clone()], &loaded));
    assert_eq!(plans.len(), 2);
    let summary = b.apply_game_settings_plans(&plans);
    assert_eq!(summary.updated_games, 2);

    let win_after = b.settings.overrides(&dst_win_id);
    assert_eq!(
        win_after.0.get("targetExe"),
        Some(&json!("/games/dst_win_transfer/win.exe")),
        "targetExe was preserved"
    );
    assert_eq!(win_after.0.get("launcherArgs"), Some(&json!("-vulkan")));
    assert_eq!(win_after.0.get("useGameMode"), Some(&json!(true)));
    assert!(!win_after.0.contains_key("winePrefix"));

    let nat_after = b.settings.overrides(&dst_nat_id);
    assert_eq!(nat_after.0.get("launcherArgs"), Some(&json!("-vulkan")));
    assert_eq!(nat_after.0.get("useGameMode"), Some(&json!(true)));
    assert!(
        !nat_after.0.contains_key("enableFsync"),
        "Wine-only fields are omitted on native games"
    );

    // 1-click Undo restores both targets cleanly.
    b.restore_game_settings_undo(&summary.undo);
    assert_eq!(
        b.settings.overrides(&dst_win_id).0.get("launcherArgs"),
        None
    );
    assert_eq!(
        b.settings.overrides(&dst_win_id).0.get("targetExe"),
        Some(&json!("/games/dst_win_transfer/win.exe"))
    );
    assert!(b.settings.overrides(&dst_nat_id).0.is_empty());
}

#[test]
fn mistyped_json_value_is_omitted_and_native_target_skips_wine_build_check() {
    crate::tests::isolate_paths();
    let nat_id = GameId::new(Runner::Gog, "native_check");
    let win_id = GameId::new(Runner::Gog, "win_check");
    let store: irori_settings_schema::DynStore = std::sync::Arc::new(MemoryStore(vec![
        make_game("native_check", "Native", HostPlatform::current().native()),
        make_game("win_check", "Win", InstallPlatform::Windows),
    ]));
    let b = Backend::start_for_tests(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    let payload = GameSettingsExport {
        format: GAME_SETTINGS_FORMAT.into(),
        version: GAME_SETTINGS_VERSION,
        source_game: Some("gog:src".into()),
        source_title: Some("Src".into()),
        game_settings: serde_json::from_value(json!({
            "launcherArgs": "-dx12",
            "useGameMode": "not-a-bool",
            "wineVersion": { "name": "GE-Proton-Missing", "bin": "/no/such/wine", "type": "proton" }
        }))
        .unwrap(),
        ..Default::default()
    };

    let plans =
        rt.block_on(b.plan_game_settings_import(&[nat_id.clone(), win_id.clone()], &payload));
    assert_eq!(plans.len(), 2);

    // Native game must filter out wineVersion BEFORE checking installed Wine builds.
    assert_eq!(
        plans[0].wine_build_matched, None,
        "native target should not report a matched/missing Wine build"
    );
    // Mistyped `useGameMode` must be excluded so applying settings never breaks deserialization.
    assert!(
        !plans[1].next_overrides.0.contains_key("useGameMode"),
        "mistyped field should be rejected during planning"
    );
    assert_eq!(
        plans[1].next_overrides.0.get("launcherArgs"),
        Some(&json!("-dx12"))
    );

    let summary = b.apply_game_settings_plans(&plans);
    assert_eq!(summary.updated_games, 2);
    // Effective GameSettings deserialization succeeds cleanly after apply.
    assert_eq!(b.settings.game(&win_id).launcher_args, "-dx12");
}

#[test]
fn read_game_settings_rejects_oversized_file() {
    let tmp = tempfile::tempdir().unwrap();
    let huge = tmp.path().join("huge.json");
    let f = std::fs::File::create(&huge).unwrap();
    f.set_len(5 * 1024 * 1024).unwrap();
    let err = Backend::read_game_settings(&huge).unwrap_err();
    assert!(
        err.to_string().contains("too large"),
        "expected size limit error, got: {err:#}"
    );
}
