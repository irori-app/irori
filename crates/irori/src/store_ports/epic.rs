//! `EpicToolsPort` implementation backed by `irori_epic::EpicStore`.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use irori_core::Outcome;
use irori_settings_schema::OpContext;
use irori_epic::EpicStore;
use irori_ui::store_ports::epic::{EosOverlayStatus, EpicToolsPort};

struct EpicToolsPortImpl(Arc<EpicStore>);

pub(super) fn new(store: Arc<EpicStore>) -> Arc<dyn EpicToolsPort> {
    Arc::new(EpicToolsPortImpl(store))
}

#[irori_core::async_trait]
impl EpicToolsPort for EpicToolsPortImpl {
    async fn eos_overlay_status(&self) -> EosOverlayStatus {
        let s = self.0.eos_overlay_status().await;
        EosOverlayStatus {
            installed: s.installed,
            version: s.version,
            install_path: s.install_path,
        }
    }

    async fn eos_overlay_refresh_info(&self) -> Result<()> {
        self.0.eos_overlay_refresh_info().await
    }

    async fn eos_overlay_latest_version(&self) -> Result<Option<String>> {
        self.0.eos_overlay_latest_version().await
    }

    async fn eos_overlay_is_enabled(&self, prefix: &Path) -> Result<bool> {
        self.0.eos_overlay_is_enabled(prefix).await
    }

    async fn eos_overlay_install(&self, ctx: OpContext) -> Result<Outcome> {
        self.0.eos_overlay_install(ctx).await
    }

    async fn eos_overlay_update(&self, ctx: OpContext) -> Result<Outcome> {
        self.0.eos_overlay_update(ctx).await
    }

    async fn eos_overlay_enable(&self, prefix: &Path) -> Result<()> {
        self.0.eos_overlay_enable(prefix).await
    }

    async fn eos_overlay_disable(&self, prefix: &Path) -> Result<()> {
        self.0.eos_overlay_disable(prefix).await
    }

    async fn eos_overlay_remove(&self) -> Result<()> {
        self.0.eos_overlay_remove().await
    }

    async fn egl_sync(&self, wine_prefix: Option<&Path>) -> Result<String> {
        self.0.egl_sync(wine_prefix).await
    }
}

#[cfg(test)]
mod tests {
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
}
