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
#[path = "epic_tests.rs"]
mod tests;
