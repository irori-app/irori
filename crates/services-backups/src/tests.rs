//! Integration tests for library backups, Ludusavi save backups, and sync
//! migrated from `irori-services`.

use std::sync::Once;

use irori_core::Paths;

pub(crate) fn isolate_paths() {
    static ONCE: Once = Once::new();
    let root = std::env::temp_dir().join(format!("irori-services-backups-{}", std::process::id()));
    ONCE.call_once(|| {
        let _ = irori_core_io::fs_guard::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
}

#[cfg(unix)]
mod unix_tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use anyhow::{Result, bail};
    use irori_core::{
        Event, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
        InstallRequest, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest,
        UserInfo, async_trait,
    };
    use irori_services::Backend;
    use irori_services::backup_paths::{BackupOrigin, Remap};
    use irori_settings_schema::{LaunchRequest, OpContext, SyncMode};

    use super::isolate_paths;
    use crate::BackupsServiceExt as _;
    use crate::Svc;
    use crate::backup::{Backup, BackupParts, InstallRecord, PathKind};

    fn eventually(mut pred: impl FnMut() -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if pred() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        pred()
    }

    #[cfg(unix)]
    struct PlayStore {
        game: Arc<GameInfo>,
        command: irori_core::cmd_spec::CommandSpec,
    }

    #[cfg(unix)]
    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for PlayStore {
        fn runner(&self) -> Runner {
            self.game.runner()
        }
        async fn init(&self) -> Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            Some(UserInfo::default())
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> Result<UserInfo> {
            bail!("not supported")
        }
        async fn logout(&self) -> Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            vec![self.game.clone()]
        }
        fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
            (app == self.game.app_name).then(|| self.game.clone())
        }
        async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> Result<InstallInfo> {
            bail!("not supported")
        }
        async fn updatable_games(&self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
            bail!("not supported")
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
            bail!("not supported")
        }
        async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
            Ok(LaunchPlan {
                command: self.command.clone(),
                watch: None,
                track_wineserver: false,
            })
        }
    }

    #[cfg(unix)]
    struct ImportStore {
        game: Arc<GameInfo>,
        imported: parking_lot::Mutex<Vec<(String, std::path::PathBuf)>>,
    }

    #[cfg(unix)]
    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for ImportStore {
        fn runner(&self) -> Runner {
            Runner::Zoom
        }
        async fn init(&self) -> Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            Some(UserInfo::default())
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> Result<UserInfo> {
            bail!("not supported")
        }
        async fn logout(&self) -> Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            vec![self.game.clone()]
        }
        fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
            (app == self.game.app_name).then(|| self.game.clone())
        }
        async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> Result<InstallInfo> {
            bail!("not supported")
        }
        async fn updatable_games(&self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
            Ok(())
        }
        async fn import(&self, app: &str, path: &Path, _: InstallPlatform) -> Result<()> {
            self.imported
                .lock()
                .push((app.to_string(), path.to_path_buf()));
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
            bail!("not supported")
        }
        async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
            bail!("not supported")
        }
    }

    #[test]
    fn syncs_now_matches_network_mode() {
        assert!(crate::sync::syncs_now(SyncMode::Folder, true));
        assert!(!crate::sync::syncs_now(SyncMode::Webdav, true));
        assert!(!crate::sync::syncs_now(SyncMode::Rclone, true));
        assert!(crate::sync::syncs_now(SyncMode::Rclone, false));
        assert!(!crate::sync::syncs_now(SyncMode::Off, false));
    }

    #[cfg(unix)]
    #[test]
    fn backups_while_playing_repeat_tell_one_failure_and_stop_with_the_session() {
        isolate_paths();
        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Gog),
                app_name: "backups-while-playing".into(),
                title: "Backups".into(),
                is_installed: true,
                install: Some(irori_core::InstalledInfo {
                    install_path: std::env::temp_dir().display().to_string(),
                    platform: InstallPlatform::Linux,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        );
        let id: GameId = game.id();
        let store: irori_settings_schema::DynStore = Arc::new(PlayStore {
            game,
            command: irori_core::cmd_spec::CommandSpec::new("sh").args(["-c", "exit 0"]),
        });
        let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
        assert!(eventually(|| b.game(&id).is_some()));
        b.settings
            .update_app(|a| a.ludusavi_path = "/nonexistent/irori-test/ludusavi".into());
        let mut rx = b.subscribe();
        let stop = irori_core::cmd_spec::CancellationToken::new();
        let task = b.spawn({
            let (b, id, stop) = (b.clone(), id.clone(), stop.clone());
            async move {
                Svc(b.clone())
                    .back_up_while_playing(
                        id,
                        "Backups".into(),
                        std::time::Duration::from_millis(20),
                        stop,
                    )
                    .await
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        stop.cancel();
        let ended = b.runtime().block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), task).await
        });
        assert!(ended.is_ok(), "the backups end with the session");
        let mut notices = 0;
        while let Ok(event) = rx.try_recv() {
            if let Event::Notice(n) = event
                && n.title_key == Some("shell.notice.ludusavi_backup_failed")
                && n.game.as_ref() == Some(&id)
            {
                notices += 1;
            }
        }
        assert_eq!(notices, 1, "a failure is told once per session");
        assert_eq!(
            crate::ludusavi::backup_interval(0),
            std::time::Duration::from_secs(60)
        );
        assert_eq!(
            crate::ludusavi::backup_interval(15),
            std::time::Duration::from_secs(900)
        );
    }

    #[cfg(unix)]
    #[test]
    fn emulated_games_find_their_manifest_name_once() {
        use std::os::unix::fs::PermissionsExt as _;
        isolate_paths();
        let dir = tempfile::tempdir().unwrap();
        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: "ludusavi-emulated".into(),
                title: "Crash Bandicoot (USA)".into(),
                is_installed: true,
                install: Some(irori_core::InstalledInfo {
                    install_path: dir.path().display().to_string(),
                    executable: dir
                        .path()
                        .join("Crash Bandicoot (USA).cue")
                        .display()
                        .to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        );
        let id = game.id();
        let store: irori_settings_schema::DynStore = Arc::new(PlayStore {
            game,
            command: irori_core::cmd_spec::CommandSpec::new("true"),
        });
        let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
        let calls = dir.path().join("calls");
        let script = dir.path().join("ludusavi");
        std::fs::write(
            &script,
            format!(
                r#"#!/bin/sh
[ "$1" = --version ] && {{ echo "ludusavi 0.31.0"; exit 0; }}
echo "$*" >> '{calls}'
case "$*" in
  *--fuzzy*) echo '{{"games": {{"Crash Bandicoot (RetroArch)": {{"score": 0.95}},
    "Crash Bandicoot (PS1)": {{"score": 0.9}}, "Crash Team Racing (PS1)": {{"score": 0.8}}}}}}' ;;
  *) echo '{{"errors": {{"unknownGames": ["x"]}}, "games": {{}}}}'; exit 1 ;;
esac
"#,
                calls = calls.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        b.settings
            .update_app(|a| a.ludusavi_path = script.display().to_string());
        b.settings.set_game_value(
            &id,
            "iroriEngine",
            Some(serde_json::Value::String("duckstation".into())),
        );
        let rt = b.runtime();
        let title = rt.block_on(b.ludusavi_title(&id)).unwrap();
        assert_eq!(title.as_deref(), Some("Crash Bandicoot (PS1)"));
        assert!(
            !b.settings
                .overrides(&id)
                .is_overridden("iroriLudusaviTitle")
        );

        let fuzzy = || {
            std::fs::read_to_string(&calls)
                .unwrap()
                .lines()
                .filter(|l| l.contains("--fuzzy"))
                .count()
        };
        let asked = fuzzy();
        crate::ludusavi::forget_matches_for_test();
        let again = rt.block_on(b.ludusavi_title(&id)).unwrap();
        assert_eq!(again.as_deref(), Some("Crash Bandicoot (PS1)"));
        assert_eq!(fuzzy(), asked, "the kept name needs no search");

        b.set_ludusavi_title(&id, Some("Crash Bandicoot (RetroArch)"));
        let chosen = rt.block_on(b.ludusavi_title(&id)).unwrap();
        assert_eq!(chosen.as_deref(), Some("Crash Bandicoot (RetroArch)"));
    }

    #[cfg(unix)]
    #[test]
    fn a_backup_from_another_computer_finds_its_installs_again() {
        isolate_paths();
        let dir = tempfile::tempdir().unwrap();
        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Zoom),
                app_name: "restore-attach".into(),
                title: "Restore Attach".into(),
                ..Default::default()
            }
            .finalize(),
        );
        let id = game.id();
        let store = Arc::new(ImportStore {
            game,
            imported: Default::default(),
        });
        let dyn_store: irori_settings_schema::DynStore = store.clone();
        let b = Backend::start_headless(move |_, _| vec![dyn_store]).unwrap();
        assert!(eventually(|| b.game(&id).is_some()));

        let old_home = "/home/someone-else";
        let backup = Backup {
            format: "irori-backup".into(),
            version: 1,
            origin: Some(BackupOrigin {
                os: "linux".into(),
                home: old_home.into(),
                ..Default::default()
            }),
            installs: vec![InstallRecord {
                game: id.key(),
                title: "Restore Attach".into(),
                path: format!("{old_home}/Games/Restore Attach"),
                platform: InstallPlatform::Windows,
            }],
            game_settings: [(
                id.key(),
                serde_json::json!({
                    "winePrefix": format!("{old_home}/Prefixes/Restore Attach"),
                    "targetExe": r"C:\Games\restore.exe",
                    "launcherArgs": "-windowed",
                }),
            )]
            .into(),
            ..Default::default()
        };
        let here = dir.path().join("home");
        std::fs::create_dir_all(here.join("Games/Restore Attach")).unwrap();
        let remaps = [Remap::new(old_home, here.to_string_lossy())];
        let parts = BackupParts {
            settings: false,
            library: false,
            playtime: false,
            ..BackupParts::ALL
        };

        let plan = b
            .runtime()
            .block_on(b.plan_restore(&backup, parts, &remaps));
        let found = |kind: PathKind| plan.iter().find(|c| c.kind == kind).map(|c| c.found);
        assert_eq!(found(PathKind::Install), Some(true));
        assert_eq!(found(PathKind::Prefix), Some(false));

        let summary = b
            .runtime()
            .block_on(b.restore_backup_with(&backup, parts, &remaps))
            .unwrap();
        assert_eq!(summary.installs_attached, 1);
        assert_eq!(
            *store.imported.lock(),
            [(
                "restore-attach".to_string(),
                here.join("Games/Restore Attach")
            )]
        );
        assert_eq!(summary.paths_dropped, 1, "the Windows program path");
        assert_eq!(
            summary.missing.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [PathKind::Prefix]
        );
        let restored = b.settings.overrides(&id);
        assert_eq!(
            restored.0.get("winePrefix").and_then(|v| v.as_str()),
            Some(here.join("Prefixes/Restore Attach").to_str().unwrap())
        );
        assert!(restored.0.get("targetExe").is_none());
        assert_eq!(
            restored.0.get("launcherArgs").and_then(|v| v.as_str()),
            Some("-windowed")
        );
    }

    #[test]
    fn custom_save_folders_validate_dedupe_persist_and_resolve_find_save_folder() {
        isolate_paths();
        let dir = tempfile::tempdir().unwrap();
        let saves_a = dir.path().join("Forza Horizon 2 Azimuth").join("Saves");
        let saves_b = dir.path().join("Forza Horizon 2 Azimuth").join("Profile");
        std::fs::create_dir_all(&saves_a).unwrap();
        std::fs::create_dir_all(&saves_b).unwrap();

        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: "fh2-azimuth".into(),
                title: "Forza Horizon 2 Azimuth".into(),
                is_installed: true,
                ..Default::default()
            }
            .finalize(),
        );
        let id = game.id();
        let store: irori_settings_schema::DynStore = Arc::new(PlayStore {
            game,
            command: irori_core::cmd_spec::CommandSpec::new("true"),
        });
        let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
        assert!(eventually(|| b.game(&id).is_some()));
        let rt = b.runtime();

        // Reject relative / traversal / missing folders.
        assert!(
            rt.block_on(b.add_custom_save_path(&id, PathBuf::from("relative/saves")))
                .is_err()
        );
        assert!(
            rt.block_on(b.add_custom_save_path(&id, dir.path().join("does-not-exist")))
                .is_err()
        );

        // Add first folder, verify idempotent deduplication, then add second.
        let list = rt
            .block_on(b.add_custom_save_path(&id, saves_a.clone()))
            .unwrap();
        assert_eq!(list.len(), 1);
        let dup = rt
            .block_on(b.add_custom_save_path(&id, saves_a.clone()))
            .unwrap();
        assert_eq!(dup.len(), 1);
        let two = rt
            .block_on(b.add_custom_save_path(&id, saves_b.clone()))
            .unwrap();
        assert_eq!(two.len(), 2);

        // find_save_folder opens the custom folder immediately without needing Ludusavi.
        let found = rt.block_on(b.find_save_folder(&id, || {})).unwrap();
        assert_eq!(found.as_deref(), Some(saves_a.as_path()));

        // Remove folders and confirm override clears cleanly when empty.
        let left = b.remove_custom_save_path(&id, &saves_a).unwrap();
        assert_eq!(left.len(), 1);
        let empty = b.remove_custom_save_path(&id, &saves_b).unwrap();
        assert!(empty.is_empty());
        assert!(
            !b.settings
                .overrides(&id)
                .is_overridden("iroriLudusaviSavePaths")
        );
    }

    #[cfg(unix)]
    #[test]
    fn custom_save_folders_drive_unmapped_backup_preview_and_restore_via_temp_config() {
        use std::os::unix::fs::PermissionsExt as _;
        isolate_paths();
        let dir = tempfile::tempdir().unwrap();
        let saves = dir.path().join("FH2 Azimuth").join("Saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("slot1.sav"), b"save-data").unwrap();
        let own_cfg_dir = dir.path().join("ludusavi-cfg");
        std::fs::create_dir_all(&own_cfg_dir).unwrap();
        let own_cfg = own_cfg_dir.join("config.yaml");
        std::fs::write(&own_cfg, "backup:\n  path: /tmp/unused\n").unwrap();

        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: "fh2-custom-backup".into(),
                title: "Forza Horizon 2 Azimuth".into(),
                is_installed: true,
                ..Default::default()
            }
            .finalize(),
        );
        let id = game.id();
        let store: irori_settings_schema::DynStore = Arc::new(PlayStore {
            game,
            command: irori_core::cmd_spec::CommandSpec::new("true"),
        });
        let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
        assert!(eventually(|| b.game(&id).is_some()));

        let seen_cfg = dir.path().join("seen-config.yaml");
        let script = dir.path().join("ludusavi");
        std::fs::write(
            &script,
            format!(
                r#"#!/bin/sh
if [ "$1" = --version ]; then echo "ludusavi 0.31.0"; exit 0; fi
if [ "$1" = config ] && [ "$2" = path ]; then echo '{own_cfg}'; exit 0; fi
CFG=""
prev=""
for a in "$@"; do
  if [ "$prev" = "--config" ]; then CFG="$a"; fi
  prev="$a"
done
if [ -n "$CFG" ] && [ -f "$CFG/config.yaml" ]; then
  cp "$CFG/config.yaml" '{seen_cfg}'
fi
case "$*" in
  *" find "*) echo '{{"errors": {{"unknownGames": ["Forza Horizon 2 Azimuth"]}}, "games": {{}}}}'; exit 1 ;;
  *" backup "*) echo '{{"games": {{"Forza Horizon 2 Azimuth": {{"decision": "Processed", "change": "New",
    "files": {{"{save_file}": {{"bytes": 9, "change": "New", "failed": false, "ignored": false, "duplicatedBy": []}}}},
    "registry": {{}}}}}}}}' ;;
  *" backups "*) echo '{{"games": {{}}}}' ;;
  *) echo '{{"games": {{}}}}' ;;
esac
"#,
                own_cfg = own_cfg.display(),
                seen_cfg = seen_cfg.display(),
                save_file = saves.join("slot1.sav").display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        b.settings
            .update_app(|a| a.ludusavi_path = script.display().to_string());
        let rt = b.runtime();

        // Initially unmapped -> no Ludusavi title.
        assert_eq!(rt.block_on(b.ludusavi_title(&id)).unwrap(), None);

        // Adding a custom folder immediately unlocks title resolution, preview, and backup.
        rt.block_on(b.add_custom_save_path(&id, saves.clone()))
            .unwrap();
        assert_eq!(
            rt.block_on(b.ludusavi_title(&id)).unwrap().as_deref(),
            Some("Forza Horizon 2 Azimuth")
        );
        let backups = rt.block_on(b.ludusavi_backups(&id)).unwrap();
        assert!(backups.using_custom_title);
        assert_eq!(backups.custom_save_paths.len(), 1);
        assert!(backups.custom_save_paths[0].exists);

        let preview = rt
            .block_on(crate::Svc(b.clone()).preview_saves(&id))
            .unwrap();
        assert_eq!(preview.files, 1);
        assert_eq!(preview.bytes, 9);

        let done = rt.block_on(b.back_up_saves(&id)).unwrap();
        assert_eq!(done.files, 1);
        assert_eq!(done.bytes, 9);

        // The temporary config passed to Ludusavi injected customGames, and own config stayed untouched.
        let passed_yaml = std::fs::read_to_string(&seen_cfg).unwrap();
        assert!(passed_yaml.contains("Forza Horizon 2 Azimuth"));
        assert!(passed_yaml.contains("integration: extend"));
        assert!(passed_yaml.contains(&saves.to_string_lossy().replace('\\', "/")));
        assert!(
            !std::fs::read_to_string(&own_cfg)
                .unwrap()
                .contains("customGames")
        );

        // Temporary config dir was cleaned up on drop.
        let custom_cache = irori_core::Paths::get().cache.join("ludusavi-custom");
        let leftover = std::fs::read_dir(&custom_cache)
            .map(|r| r.count())
            .unwrap_or(0);
        assert_eq!(leftover, 0);

        // Removing the folder reverts title back to None (manifest cache stayed None).
        b.remove_custom_save_path(&id, &saves).unwrap();
        assert_eq!(rt.block_on(b.ludusavi_title(&id)).unwrap(), None);
    }
}
