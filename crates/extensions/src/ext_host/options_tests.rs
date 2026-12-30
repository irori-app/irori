use super::*;

fn configurable_manifest() -> ExtensionManifest {
    let mut m = sample_manifest("community.option", true);
    m.options=Some(serde_json::from_value(json!({"version":1,"fields":[{"id":"rating","target":"setting","label":"Minimum score","control":{"type":"number","min":0,"max":10,"step":1,"default":6}}]})).unwrap());
    m
}

#[test]
fn manifest_rejects_non_settings_or_invalid_control_values() {
    for (ptr, value) in [
        ("/options/fields/0/target", json!("seed.accent")),
        ("/options/fields/0/control/default", json!(11)),
        ("/options/fields/0/id", json!("constructor")),
    ] {
        let mut v = serde_json::to_value(configurable_manifest()).unwrap();
        *v.pointer_mut(ptr).unwrap() = value;
        assert!(serde_json::from_value::<ExtensionManifest>(v).is_err());
    }
    assert!(
        serde_json::to_value(sample_manifest("legacy", false))
            .unwrap()
            .get("options")
            .is_none()
    );
}

#[tokio::test]
async fn saving_settings_preserves_consent_and_only_reloads_the_next_invocation() {
    let (mgr, stats) = mock_manager(ExtHostConfig::default());
    let tmp = tempfile::tempdir().unwrap();
    let layout = crate::host_api::ExtensionStorageLayout::under(tmp.path());
    let consent = Arc::new(ConsentStore::new(layout));
    mgr.set_consent_store(consent.clone());
    let m = configurable_manifest();
    let src = tmp.path().join("source");
    let js = "irori.registerHook('metadata.resolve',()=>({}));";
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("index.js"), js).unwrap();
    std::fs::write(src.join("extension.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(mgr.load_options(&m).is_err());
    let (dir, _) = consent.install_with_consent(&src).unwrap();
    let grant = consent.layout().grants_path(&m.id);
    let before = std::fs::read(&grant).unwrap();
    let field = &m.options.as_ref().unwrap().fields[0];
    assert_eq!(mgr.load_options(&m).unwrap().get(field), 6);
    mgr.register_extension(DEFAULT_SLOT_ID, m.clone(), js.into());
    let key = WorkerKey::default_slot(&m.id);
    let guard = mgr
        .pool
        .acquire_worker(&key, &CancellationToken::new())
        .await
        .unwrap();
    let rev_before = mgr.extension_revision();
    let edits = [("rating".to_owned(), Some(json!(8)))].into();
    mgr.save_options(&m, &edits).unwrap();
    assert!(
        mgr.extension_revision() > rev_before,
        "saving extension options must advance extension_revision to invalidate cached queries"
    );
    assert_eq!(mgr.load_options(&m).unwrap().get(field), 8);
    assert_eq!(stats.total_spawns.load(Ordering::Acquire), 1);
    assert_eq!(stats.shutdown_count.load(Ordering::Acquire), 0);
    let cancel = CancellationToken::new();
    let pending = mgr.pool.acquire_worker(&key, &cancel);
    tokio::pin!(pending);
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut pending)
            .await
            .is_err()
    );
    drop(guard);
    let second = tokio::time::timeout(Duration::from_secs(2), pending)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stats.total_spawns.load(Ordering::Acquire), 2);
    drop(second);
    assert_eq!(std::fs::read(&grant).unwrap(), before);
    let mut changed = m.clone();
    changed.version = "2.0.0".into();
    assert!(mgr.save_options(&changed, &edits).is_err());
    std::fs::write(dir.join("index.js"), "changed").unwrap();
    assert!(mgr.save_options(&m, &edits).is_err());
    mgr.shutdown().await;
}
