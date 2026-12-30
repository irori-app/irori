use super::*;
use crate::{DownloadItem, DownloadKind, DownloadState};

#[test]
fn restore_queued_statuses_skips_running_downloads() {
    let statuses = crate::StatusRegistry::new(irori_core::EventBus::new());
    let running_id = irori_core::GameId::new(Runner::Gog, "running-game");
    let queued_id = irori_core::GameId::new(Runner::Gog, "queued-game");
    let paused_id = irori_core::GameId::new(Runner::Gog, "paused-game");
    let active = vec![
        DownloadItem {
            id: running_id.clone(),
            title: "Running".into(),
            kind: DownloadKind::Install(Default::default()),
            state: DownloadState::Running,
            added_at: 0,
            started_at: Some(1),
            finished_at: None,
            download_size: 100,
            error: None,
            progress: None,
        },
        DownloadItem {
            id: queued_id.clone(),
            title: "Queued".into(),
            kind: DownloadKind::Install(Default::default()),
            state: DownloadState::Queued,
            added_at: 0,
            started_at: None,
            finished_at: None,
            download_size: 100,
            error: None,
            progress: None,
        },
        DownloadItem {
            id: paused_id.clone(),
            title: "Paused".into(),
            kind: DownloadKind::Install(Default::default()),
            state: DownloadState::Paused,
            added_at: 0,
            started_at: None,
            finished_at: None,
            download_size: 100,
            error: None,
            progress: None,
        },
    ];
    statuses.set(&running_id, irori_core::StatusKind::Installing);

    apply_restored_queued_statuses(&active, &statuses);

    assert_eq!(
        statuses.get(&running_id).map(|s| s.kind),
        Some(irori_core::StatusKind::Installing),
        "running download must not be reset to Queued"
    );
    assert_eq!(
        statuses.get(&queued_id).map(|s| s.kind),
        Some(irori_core::StatusKind::Queued)
    );
    assert_eq!(
        statuses.get(&paused_id).map(|s| s.kind),
        Some(irori_core::StatusKind::Queued)
    );
}

#[test]
fn preload_optional_secrets_populates_unreadable_notice_deterministically() {
    let _guard = crate::keyring_unlock::KEYRING_SECRET_TEST_LOCK
        .lock()
        .unwrap();
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let sgdb_path = irori_core::Paths::get().config.join("steamgriddb.json");
    let sealed_dummy =
        r#"{"irori_sealed":1,"nonce":"AAAAAAAAAAAAAAAA","data":"AAAAAAAAAAAAAAAAAAAAAA=="}"#;
    std::fs::write(&sgdb_path, sealed_dummy).unwrap();

    backend.rt.block_on(async {
        while !backend.stores_ready() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let _ = irori_secrets::retry_unlock();
        backend.preload_optional_secrets().await;
        let notice = crate::keyring_unlock::current_unreadable_notice()
            .expect("unreadable steamgriddb.json must surface a notice after preload");
        assert_eq!(notice.title_key, Some(crate::LOGINS_LOCKED_NOTICE));
        assert_eq!(
            notice.message_key,
            Some("shell.notice.logins_locked_message")
        );
        let _ = std::fs::remove_file(&sgdb_path);
        let _ = irori_secrets::retry_unlock();
    });
}

struct StubBattleNetStore(Vec<std::sync::Arc<irori_core::GameInfo>>);

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for StubBattleNetStore {
    fn runner(&self) -> Runner {
        Runner::BattleNet
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        None
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
        anyhow::bail!("unused")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<std::sync::Arc<irori_core::GameInfo>> {
        self.0.clone()
    }
    fn game(&self, app_name: &str) -> Option<std::sync::Arc<irori_core::GameInfo>> {
        self.0.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
        Ok(irori_core::ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: irori_core::InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> anyhow::Result<irori_core::InstallInfo> {
        anyhow::bail!("unused")
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_core::OpContext<irori_settings_schema::GameSettings>,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_core::OpContext<irori_settings_schema::GameSettings>,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_core::OpContext<irori_settings_schema::GameSettings>,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
        anyhow::bail!("unused")
    }
    async fn import(
        &self,
        _: &str,
        _: &std::path::Path,
        _: irori_core::InstallPlatform,
    ) -> anyhow::Result<()> {
        anyhow::bail!("unused")
    }
    async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
        anyhow::bail!("unused")
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_core::LaunchRequest<irori_settings_schema::GameSettings>,
        _: irori_core::OpContext<irori_settings_schema::GameSettings>,
    ) -> anyhow::Result<irori_core::LaunchPlan> {
        anyhow::bail!("unused")
    }
}

#[test]
fn migrates_legacy_battlenet_userdata_overrides_and_wine_once() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| {
        vec![std::sync::Arc::new(StubBattleNetStore(vec![
            std::sync::Arc::new(irori_core::GameInfo {
                runner: Some(Runner::BattleNet),
                app_name: "lazr".into(),
                title: "Call of Duty: Modern Warfare II".into(),
                is_installed: true,
                ..Default::default()
            }),
            std::sync::Arc::new(irori_core::GameInfo {
                runner: Some(Runner::BattleNet),
                app_name: "pro".into(),
                title: "Overwatch 2".into(),
                is_installed: true,
                ..Default::default()
            }),
        ]))]
    })
    .unwrap();
    backend.settings.update_app(|a| a.battlenet = true);

    let legacy_lazr = irori_core::GameId::new(Runner::Launchers, "battlenet:lazarus");
    let native_lazr = irori_core::GameId::new(Runner::BattleNet, "lazr");
    let native_pro = irori_core::GameId::new(Runner::BattleNet, "pro");

    backend.userdata.update(Some(&legacy_lazr), |d| {
        d.favourites.insert(legacy_lazr.key());
        d.categories
            .entry("Shooters".into())
            .or_default()
            .insert(legacy_lazr.key());
        d.playtime.insert(
            legacy_lazr.key(),
            irori_core::game::PlaytimeRecord {
                total_minutes: 95,
                ..Default::default()
            },
        );
    });
    backend.settings.set_game_value(
        &legacy_lazr,
        "launcherArgs",
        Some(serde_json::json!("-d3d11")),
    );
    // Native pro already has an explicit wineVersion that must not be overwritten.
    backend.settings.set_game_value(
        &native_pro,
        "wineVersion",
        Some(serde_json::json!({"name": "Custom", "bin": "/custom/wine", "type": "wine"})),
    );
    let launchers_dir = Paths::get().store_config_dir(Runner::Launchers);
    std::fs::create_dir_all(&launchers_dir).unwrap();
    std::fs::write(
        launchers_dir.join("launchers.json"),
        r#"{"setups":{"battlenet":{"prefix":"/tmp/bnet","wine":{"name":"GE-Proton","bin":"/opt/proton/wine","type":"proton"}}}}"#,
    )
    .unwrap();

    assert!(backend.migrate_legacy_battlenet_userdata());
    let ud = backend.userdata.snapshot();
    assert!(ud.favourites.contains(&native_lazr.key()));
    assert!(!ud.favourites.contains(&legacy_lazr.key()));
    assert!(
        ud.categories
            .get("Shooters")
            .is_some_and(|s| s.contains(&native_lazr.key()))
    );
    assert_eq!(
        ud.playtime.get(&native_lazr.key()).map(|p| p.total_minutes),
        Some(95)
    );
    assert_eq!(
        backend
            .settings
            .game_string_override(&native_lazr, "launcherArgs")
            .as_deref(),
        Some("-d3d11")
    );
    assert_eq!(
        backend
            .settings
            .overrides(&native_lazr)
            .0
            .get("wineVersion")
            .and_then(|v| v.get("bin"))
            .and_then(|v| v.as_str()),
        Some("/opt/proton/wine")
    );
    assert_eq!(
        backend
            .settings
            .overrides(&native_pro)
            .0
            .get("wineVersion")
            .and_then(|v| v.get("bin"))
            .and_then(|v| v.as_str()),
        Some("/custom/wine")
    );
    // Second pass is a no-op.
    assert!(!backend.migrate_legacy_battlenet_userdata());
}
