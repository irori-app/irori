use super::*;

#[tokio::test]
async fn an_offline_restart_cannot_spawn_a_critically_revoked_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let manifest = sample_manifest("community.revoked", false);
    let layout = || crate::host_api::ExtensionStorageLayout::under(tmp.path());
    let grants = ConsentStore::new(layout());
    grants
        .record_grant(&manifest, crate::sha256_hex(b"source"))
        .unwrap();
    grants
        .block_catalog_version(&manifest.id, &manifest.version)
        .unwrap();
    let (host, workers) = mock_manager(ExtHostConfig::default());
    host.set_consent_store(Arc::new(ConsentStore::new(layout())));
    assert!(host.load_extension(&manifest, "source").await.is_err());
    assert_eq!(workers.total_spawns.load(Ordering::Acquire), 0);
    host.shutdown().await;
}
