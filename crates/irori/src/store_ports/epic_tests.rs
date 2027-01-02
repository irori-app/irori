use super::*;
use irori_ui::store_ports::epic::{EGL2_DATA_DIR, EOS_OVERLAY_APP_NAME};

#[test]
fn constants_match_concrete_epic_store() {
    assert_eq!(EOS_OVERLAY_APP_NAME, irori_epic::EOS_OVERLAY_APP_NAME);
    assert_eq!(EGL2_DATA_DIR, irori_epic::EGL2_DATA_DIR);
}

#[tokio::test]
async fn eos_overlay_status_and_prefix_checks_round_trip() {
    let _ = super::super::tests::ensure_test_paths();
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let cache = dir.path().join("cache");
    let store = EpicStore::for_account(
        irori_core::EventBus::new(),
        Arc::new(|| Arc::new(irori_settings_schema::AppSettings::default())),
        config.clone(),
        cache,
    );
    let port = new(store);

    let initial = port.eos_overlay_status().await;
    assert_eq!(initial, EosOverlayStatus::default());

    // Seed a valid overlay install record and marker binary in `overlay_dir`.
    let overlay_dir = dir.path().join("eos-overlay");
    std::fs::create_dir_all(&overlay_dir).unwrap();
    std::fs::write(overlay_dir.join("EOSOVH-Win64-Shipping.dll"), b"").unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let overlay_json = serde_json::json!({
        "install_path": overlay_dir.to_string_lossy(),
        "version": "1.2.3-test"
    });
    std::fs::write(
        config.join("overlay.json"),
        serde_json::to_vec(&overlay_json).unwrap(),
    )
    .unwrap();

    let status = port.eos_overlay_status().await;
    assert!(status.installed);
    assert_eq!(status.version.as_deref(), Some("1.2.3-test"));
    assert_eq!(
        status.install_path.as_deref(),
        Some(overlay_dir.to_string_lossy().as_ref())
    );

    port.eos_overlay_refresh_info().await.unwrap();

    let prefix = dir.path().join("prefix");
    std::fs::create_dir_all(&prefix).unwrap();
    assert!(!port.eos_overlay_is_enabled(&prefix).await.unwrap());

    port.eos_overlay_remove().await.unwrap();
    assert!(!port.eos_overlay_status().await.installed);
}
