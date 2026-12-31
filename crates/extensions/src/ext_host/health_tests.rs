use super::*;

#[tokio::test]
async fn missing_host_does_not_disable_extensions() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = ExtHostManager::with_binary_path(tmp.path().join("absent"));
    let manifest = sample_manifest("test.valid", true);
    mgr.register_extension(DEFAULT_SLOT_ID, manifest, String::new());
    for _ in 0..4 {
        assert!(
            mgr.invoke_hook("test.valid", "ui.slot", json!({}))
                .await
                .is_err()
        );
    }
    assert!(mgr.auto_disabled_extensions().is_empty());
}
#[tokio::test]
async fn concurrent_missing_host_is_one_probe_and_no_strikes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("worker");
    let mgr = ExtHostManager::with_binary_path(path.clone());
    assert_eq!(mgr.probes(), 0);
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        sample_manifest("test.valid", true),
        String::new(),
    );
    let replies = futures::future::join_all(
        (0..100).map(|_| mgr.invoke_hook("test.valid", "ui.slot", json!({}))),
    )
    .await;
    assert!(
        replies
            .iter()
            .all(|r| r.as_ref().is_err_and(HostFailure::is_in))
    );
    assert_eq!(mgr.host_failure(), Some(HostFailure::Missing));
    assert_eq!(mgr.probes(), 1);
    assert_eq!(mgr.active_worker_count(), 0);
    assert!(mgr.auto_disabled_extensions().is_empty());
    std::fs::create_dir(&path).unwrap();
    assert!(mgr.check_host().await.is_err());
    assert_eq!(mgr.host_failure(), Some(HostFailure::NotExecutable));
    assert_eq!(mgr.probes(), 2);
    mgr.set_suppressed(true);
    assert!(mgr.check_host().await.is_err());
    assert_eq!(mgr.probes(), 2);
}

#[tokio::test]
async fn missing_during_eager_loading_is_not_a_bad_bundle() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = ExtHostManager::with_binary_path(tmp.path().join("missing"));
    for _ in 0..5 {
        assert!(
            mgr.load_extension(&sample_manifest("test.eager", true), "")
                .await
                .is_err()
        );
    }
    assert_eq!(mgr.probes(), 1);
    assert!(mgr.auto_disabled_extensions().is_empty());
}

#[test]
fn command_index_never_invokes_a_hook_and_respects_the_slot_and_grant() {
    let (mgr, behavior) = mock_manager(ExtHostConfig::default());
    let mut manifest: ExtensionManifest = serde_json::from_str(include_str!(
        "../../../../examples/extensions/compass/extension.json"
    ))
    .unwrap();
    manifest.validate_commands().unwrap();
    mgr.register_extension(DEFAULT_SLOT_ID, manifest.clone(), String::new());
    let rows = mgr.commands(CommandTarget::Palette, "pt-BR");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].label.contains("Restaurar"));
    assert!(mgr.commands(CommandTarget::GameMenu, "en").is_empty());
    manifest.commands[0].target = CommandTarget::GameMenu;
    assert!(manifest.validate_commands().is_err());
    manifest.permissions.ui_slots = vec!["game_page_section".into()];
    manifest.validate_commands().unwrap();
    mgr.register_extension(DEFAULT_SLOT_ID, manifest.clone(), String::new());
    assert!(mgr.commands(CommandTarget::Palette, "en").is_empty());
    assert_eq!(mgr.commands(CommandTarget::GameMenu, "en").len(), 1);
    mgr.set_enabled_extensions(Vec::new());
    assert!(mgr.commands(CommandTarget::GameMenu, "en").is_empty());
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 0);
    manifest.commands.push(manifest.commands[0].clone());
    assert!(manifest.validate_commands().is_err());
}
