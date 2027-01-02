use super::*;
use crate::BackupsServiceExt as _;
use irori_core::{GameInfo, InstallPlatform, Runner};
use irori_services::Backend;
use serde_json::json;

struct SingleGameStore(std::sync::Arc<GameInfo>);

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for SingleGameStore {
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
        vec![self.0.clone()]
    }
    fn game(&self, app: &str) -> Option<std::sync::Arc<GameInfo>> {
        (self.0.app_name == app).then(|| self.0.clone())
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

#[test]
fn backend_prefix_backup_inspect_and_restore_attaches_prefix_and_settings() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let src_prefix = tmp.path().join("HadesPrefix");
    std::fs::create_dir_all(src_prefix.join("dosdevices")).unwrap();
    std::fs::create_dir_all(src_prefix.join("drive_c/windows/temp")).unwrap();
    std::fs::write(
        src_prefix.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .unwrap();
    std::fs::write(src_prefix.join("user.reg"), "WINE REGISTRY Version 2\n").unwrap();
    std::fs::write(src_prefix.join("drive_c/windows/temp/tmp.bin"), b"junk").unwrap();

    let game_id = GameId::new(Runner::Gog, "hades_pfx_test");
    let game = std::sync::Arc::new(GameInfo {
        app_name: "hades_pfx_test".into(),
        runner: Some(Runner::Gog),
        title: "Hades".into(),
        is_installed: true,
        platforms: vec![InstallPlatform::Windows],
        install: Some(irori_core::InstalledInfo {
            platform: InstallPlatform::Windows,
            install_path: tmp.path().join("HadesGame").display().to_string(),
            ..Default::default()
        }),
        ..Default::default()
    });
    let store: irori_settings_schema::DynStore = std::sync::Arc::new(SingleGameStore(game));
    let b = Backend::start_for_tests(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    b.settings.replace_overrides(
        &game_id,
        irori_settings_schema::GameSettingsOverrides(
            serde_json::from_value(json!({
                "winePrefix": src_prefix.display().to_string(),
                "launcherArgs": "-dx11",
                "enableEsync": false,
                "useGameMode": true
            }))
            .unwrap(),
        ),
    );

    let archive = tmp.path().join("hades-prefix.tar.zst");
    let inspection = rt
        .block_on(b.inspect_prefix_for_backup(&src_prefix))
        .unwrap();
    assert_eq!(inspection.arch.as_deref(), Some("win64"));
    assert!(!inspection.is_busy());
    assert!(inspection.games.iter().any(|(id, _)| id == &game_id));

    let task_id = rt
        .block_on(b.start_prefix_backup(PrefixBackupRequest {
            prefix: src_prefix.clone(),
            dest_archive: archive.clone(),
            options: PrefixBackupOptions::default(),
            stop_running: false,
        }))
        .unwrap();

    // Wait for background backup task to finish.
    rt.block_on(async {
        for _ in 0..100 {
            if b.local_tasks()
                .finished
                .iter()
                .any(|t| t.id == task_id && t.state == LocalTaskState::Done)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("backup task did not finish in time");
    });
    assert!(archive.is_file());

    // Attaching the prefix without applying saved options must leave live
    // choices untouched. A locked destination must not be replaced either.
    let mut current = b.settings.overrides(&game_id);
    current.set("enableEsync", json!(true));
    current.set("launcherArgs", json!("-live"));
    b.settings.replace_overrides(&game_id, current);
    let files_only = tmp.path().join("FilesOnly");
    let request = || PrefixRestoreRequest {
        archive: archive.clone(),
        dest_dir: files_only.clone(),
        overwrite: false,
        attach_games: vec![game_id.clone()],
        apply_settings_games: Vec::new(),
        recreate_external_symlinks: Vec::new(),
    };
    let guard = b.prefix_lock(&files_only).try_lock_owned().unwrap();
    assert!(rt.block_on(b.start_prefix_restore(request())).is_err());
    assert!(!files_only.exists());
    drop(guard);
    let files_id = rt.block_on(b.start_prefix_restore(request())).unwrap();
    rt.block_on(async {
        for _ in 0..100 {
            if b.local_tasks()
                .finished
                .iter()
                .any(|t| t.id == files_id && t.state == LocalTaskState::Done)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("files-only restore failed");
    });
    assert!(files_only.join("system.reg").is_file());
    let preserved = b.settings.overrides(&game_id);
    assert_eq!(preserved.0.get("enableEsync"), Some(&json!(true)));
    assert_eq!(preserved.0.get("launcherArgs"), Some(&json!("-live")));
    assert_eq!(
        preserved.0.get("winePrefix"),
        Some(&json!(files_only.display().to_string()))
    );

    let plan = rt.block_on(b.inspect_prefix_archive(&archive)).unwrap();
    assert_eq!(plan.matched_games.len(), 1);
    assert!(plan.matched_games[0].in_library);
    assert!(plan.matched_games[0].has_settings);

    let restored_dir = tmp.path().join("HadesRestored");
    let restore_id = rt
        .block_on(b.start_prefix_restore(PrefixRestoreRequest {
            archive: archive.clone(),
            dest_dir: restored_dir.clone(),
            overwrite: false,
            attach_games: vec![game_id.clone()],
            apply_settings_games: vec![game_id.clone()],
            recreate_external_symlinks: Vec::new(),
        }))
        .unwrap();

    rt.block_on(async {
        for _ in 0..100 {
            if b.local_tasks()
                .finished
                .iter()
                .any(|t| t.id == restore_id && t.state == LocalTaskState::Done)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("restore task did not finish in time");
    });

    assert!(restored_dir.join("system.reg").is_file());
    assert!(!restored_dir.join("drive_c/windows/temp/tmp.bin").exists());
    let restored_overrides = b.settings.overrides(&game_id);
    assert_eq!(
        restored_overrides.0.get("winePrefix"),
        Some(&json!(restored_dir.display().to_string()))
    );
    assert_eq!(
        restored_overrides.0.get("launcherArgs"),
        Some(&json!("-dx11"))
    );
    assert_eq!(restored_overrides.0.get("useGameMode"), Some(&json!(true)));
    assert_eq!(restored_overrides.0.get("enableEsync"), Some(&json!(false)));

    // Restoring with overwrite into a protected directory (e.g. the configured library root)
    // must be rejected by `fs_guard::ensure_deletable` before touching any files.
    let protected = tmp.path().join("ProtectedLibrary");
    std::fs::create_dir_all(&protected).unwrap();
    let sentinel = protected.join("keep.txt");
    std::fs::write(&sentinel, b"precious").unwrap();
    b.settings
        .update_app(|a| a.default_install_path = protected.display().to_string());
    let err = rt
        .block_on(b.start_prefix_restore(PrefixRestoreRequest {
            archive: archive.clone(),
            dest_dir: protected.clone(),
            overwrite: true,
            attach_games: Vec::new(),
            apply_settings_games: Vec::new(),
            recreate_external_symlinks: Vec::new(),
        }))
        .unwrap_err();
    assert!(
        sentinel.is_file(),
        "protected directory must remain untouched (err: {err:#})"
    );
}

#[cfg(unix)]
#[test]
fn prefix_backup_records_external_symlinks_and_restore_recreates_only_on_opt_in() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let external_mods = tmp.path().join("ExternalMods");
    std::fs::create_dir_all(&external_mods).unwrap();
    std::fs::write(external_mods.join("pack.esp"), b"mod-data").unwrap();

    let src_prefix = tmp.path().join("ModdedPrefix");
    std::fs::create_dir_all(src_prefix.join("dosdevices")).unwrap();
    std::fs::create_dir_all(src_prefix.join("drive_c")).unwrap();
    std::fs::write(
        src_prefix.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(&external_mods, src_prefix.join("drive_c/Mods")).unwrap();

    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    let inspection = rt
        .block_on(b.inspect_prefix_for_backup(&src_prefix))
        .unwrap();
    assert_eq!(inspection.external_symlinks.len(), 1);
    assert_eq!(inspection.external_symlinks[0].rel_path, "drive_c/Mods");

    let archive = tmp.path().join("modded.tar.zst");
    let task_id = rt
        .block_on(b.start_prefix_backup(PrefixBackupRequest {
            prefix: src_prefix.clone(),
            dest_archive: archive.clone(),
            options: PrefixBackupOptions::default(),
            stop_running: false,
        }))
        .unwrap();
    rt.block_on(async {
        for _ in 0..100 {
            if b.local_tasks()
                .finished
                .iter()
                .any(|t| t.id == task_id && t.state == LocalTaskState::Done)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("backup task did not finish");
    });

    let plan = rt.block_on(b.inspect_prefix_archive(&archive)).unwrap();
    assert_eq!(plan.external_symlinks.len(), 1);
    assert!(plan.external_symlinks[0].target_exists);

    // Default restore (empty recreate_external_symlinks) must NOT recreate the symlink.
    let restored_default = tmp.path().join("RestoredDefault");
    let r1 = rt
        .block_on(b.start_prefix_restore(PrefixRestoreRequest {
            archive: archive.clone(),
            dest_dir: restored_default.clone(),
            overwrite: false,
            attach_games: Vec::new(),
            apply_settings_games: Vec::new(),
            recreate_external_symlinks: Vec::new(),
        }))
        .unwrap();
    rt.block_on(async {
        for _ in 0..100 {
            if b.local_tasks()
                .finished
                .iter()
                .any(|t| t.id == r1 && t.state == LocalTaskState::Done)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("default restore task did not finish");
    });
    assert!(
        std::fs::symlink_metadata(restored_default.join("drive_c/Mods")).is_err(),
        "external symlink must not be recreated without explicit opt-in"
    );

    // Explicit opt-in recreates the symlink pointing to the existing target.
    let restored_opt_in = tmp.path().join("RestoredOptIn");
    let r2 = rt
        .block_on(b.start_prefix_restore(PrefixRestoreRequest {
            archive: archive.clone(),
            dest_dir: restored_opt_in.clone(),
            overwrite: false,
            attach_games: Vec::new(),
            apply_settings_games: Vec::new(),
            recreate_external_symlinks: vec!["drive_c/Mods".into()],
        }))
        .unwrap();
    rt.block_on(async {
        for _ in 0..100 {
            if b.local_tasks()
                .finished
                .iter()
                .any(|t| t.id == r2 && t.state == LocalTaskState::Done)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("opt-in restore task did not finish");
    });
    let link_meta = std::fs::symlink_metadata(restored_opt_in.join("drive_c/Mods")).unwrap();
    assert!(link_meta.file_type().is_symlink());
    assert_eq!(
        std::fs::read_link(restored_opt_in.join("drive_c/Mods")).unwrap(),
        external_mods
    );
}

#[cfg(unix)]
#[test]
fn backup_and_restore_ignore_wine_file_symlinks_including_legacy_manifests() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let external_mods = tmp.path().join("ExternalMods");
    let host_dll = tmp.path().join("host-wine/kernel32.dll");
    std::fs::create_dir_all(&external_mods).unwrap();
    std::fs::create_dir_all(host_dll.parent().unwrap()).unwrap();
    std::fs::write(&host_dll, b"dll").unwrap();

    let src_prefix = tmp.path().join("WineFilesPrefix");
    std::fs::create_dir_all(src_prefix.join("drive_c/windows/system32")).unwrap();
    std::fs::create_dir_all(src_prefix.join("drive_c/Program Files")).unwrap();
    std::fs::write(
        src_prefix.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(
        &host_dll,
        src_prefix.join("drive_c/windows/system32/kernel32.dll"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        &host_dll,
        src_prefix.join("drive_c/Program Files/extra.dll"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&external_mods, src_prefix.join("drive_c/Mods")).unwrap();

    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    let inspection = rt
        .block_on(b.inspect_prefix_for_backup(&src_prefix))
        .unwrap();
    assert_eq!(inspection.external_symlinks.len(), 1);
    assert_eq!(inspection.external_symlinks[0].rel_path, "drive_c/Mods");

    // Simulate a legacy pre-fix backup archive whose manifest already recorded Wine/file symlinks.
    let legacy_archive = tmp.path().join("legacy.tar.zst");
    let legacy_manifest = irori_runtime::prefix::PrefixManifest {
        layout: "flat".into(),
        original_path: src_prefix.display().to_string(),
        external_symlinks: vec![
            irori_runtime::ExternalSymlinkEntry {
                rel_path: "drive_c/windows/system32/kernel32.dll".into(),
                target: "/nix/store/old-wine/lib/wine/x86_64-windows/kernel32.dll".into(),
            },
            irori_runtime::ExternalSymlinkEntry {
                rel_path: "drive_c/Program Files/extra.dll".into(),
                target: host_dll.display().to_string(),
            },
            irori_runtime::ExternalSymlinkEntry {
                rel_path: "drive_c/Mods".into(),
                target: external_mods.display().to_string(),
            },
        ],
        ..Default::default()
    };
    irori_runtime::prefix::pack_prefix(
        &src_prefix,
        &legacy_archive,
        &legacy_manifest,
        &[],
        &PrefixBackupOptions::default(),
        &irori_core::cmd_spec::CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();

    let plan = rt
        .block_on(b.inspect_prefix_archive(&legacy_archive))
        .unwrap();
    assert_eq!(plan.external_symlinks.len(), 1);
    assert_eq!(plan.external_symlinks[0].rel_path, "drive_c/Mods");
    assert!(plan.external_symlinks[0].target_exists);
}
