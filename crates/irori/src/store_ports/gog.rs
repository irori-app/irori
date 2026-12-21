//! `GogToolsPort` implementation backed by `MultiAccountStore<irori_gog::GogStore>`.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use irori_gog::GogStore;
use irori_services::MultiAccountStore;
use irori_ui::store_ports::gog::{CyberpunkConfig, FoundInstaller, GogToolsPort};
use serde_json::Value;

struct GogToolsPortImpl(Arc<MultiAccountStore<GogStore>>);

pub(super) fn new(store: Arc<MultiAccountStore<GogStore>>) -> Arc<dyn GogToolsPort> {
    Arc::new(GogToolsPortImpl(store))
}

#[irori_core::async_trait]
impl GogToolsPort for GogToolsPortImpl {
    async fn scan_installers(&self, folder: &Path) -> Result<Vec<FoundInstaller>> {
        let found = self.0.main().scan_installers(folder).await?;
        Ok(found
            .into_iter()
            .map(|f| FoundInstaller {
                path: f.path,
                platform: f.platform,
                app_name: f.app_name,
                missing_tool: f.missing_tool,
            })
            .collect())
    }

    async fn cyberpunk_mods(&self, app_name: &str) -> Result<Vec<String>> {
        self.0.store_for(app_name).cyberpunk_mods(app_name).await
    }

    async fn saved_cyberpunk_config(&self, app_name: &str) -> CyberpunkConfig {
        let path = self.0.store_for(app_name).paths().installed_file();
        let Ok(bytes) = tokio::fs::read(&path).await else {
            return CyberpunkConfig::default();
        };
        serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| {
                v.get("installed")?
                    .as_array()?
                    .iter()
                    .find(|r| r.get("appName").and_then(Value::as_str) == Some(app_name))?
                    .get("cyberpunk")
                    .and_then(|c| serde_json::from_value(c.clone()).ok())
            })
            .unwrap_or_default()
    }

    async fn set_cyberpunk_mod_config(
        &self,
        app_name: &str,
        config: CyberpunkConfig,
    ) -> Result<()> {
        let gog_cfg = irori_gog::CyberpunkConfig {
            mods_enabled: config.mods_enabled,
            mods_to_load: config.mods_to_load,
        };
        self.0
            .store_for(app_name)
            .set_cyberpunk_mod_config(app_name, gog_cfg)
            .await
    }
}
