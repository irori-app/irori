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
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return CyberpunkConfig::default();
            }
            Err(e) => {
                tracing::warn!("reading GOG installed.json at {}: {e}", path.display());
                return CyberpunkConfig::default();
            }
        };
        let value = match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("parsing GOG installed.json at {}: {e}", path.display());
                return CyberpunkConfig::default();
            }
        };
        let Some(raw_cfg) = value
            .get("installed")
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter()
                    .find(|r| r.get("appName").and_then(Value::as_str) == Some(app_name))
            })
            .and_then(|r| r.get("cyberpunk"))
            .filter(|c| !c.is_null())
        else {
            return CyberpunkConfig::default();
        };
        match serde_json::from_value::<CyberpunkConfig>(raw_cfg.clone()) {
            Ok(cfg) => cfg,
            Err(e) => {
                tracing::warn!("invalid GOG cyberpunk config for {app_name}: {e}");
                CyberpunkConfig::default()
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{EventBus, InstallPlatform, Store as _};
    use irori_settings_schema::AppSettings;
    use irori_services::SlotDirs;

    fn make_multi_gog(root: &Path) -> (Arc<GogStore>, Arc<dyn GogToolsPort>) {
        let bus = EventBus::new();
        let settings: irori_settings_schema::SettingsFn = Arc::new(|| Arc::new(AppSettings::default()));
        let paths = irori_gog::GogPaths {
            config: root.join("config"),
            cache: root.join("cache"),
            redist: root.join("redist"),
        };
        let main_store = GogStore::with_paths(bus.clone(), settings.clone(), paths);
        let slot_bus = bus.clone();
        let slot_settings = settings.clone();
        let multi = MultiAccountStore::new(
            main_store.clone(),
            bus,
            Arc::new(move |dirs: &SlotDirs| {
                GogStore::with_paths(
                    slot_bus.clone(),
                    slot_settings.clone(),
                    irori_gog::GogPaths {
                        config: dirs.config.clone(),
                        cache: dirs.cache.clone(),
                        redist: dirs.cache.join("redist"),
                    },
                )
            }),
        );
        (main_store, new(multi))
    }

    #[tokio::test]
    async fn saved_cyberpunk_config_handles_missing_null_malformed_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let (main_store, port) = make_multi_gog(dir.path());
        let installed_path = main_store.paths().installed_file();

        // Missing installed.json -> default.
        assert_eq!(
            port.saved_cyberpunk_config("1423049311").await,
            CyberpunkConfig::default()
        );

        // Corrupt JSON -> default (no panic).
        std::fs::create_dir_all(installed_path.parent().unwrap()).unwrap();
        std::fs::write(&installed_path, b"{not json").unwrap();
        assert_eq!(
            port.saved_cyberpunk_config("1423049311").await,
            CyberpunkConfig::default()
        );

        // Null cyberpunk config -> default.
        let install_dir = dir.path().join("cp2077");
        std::fs::create_dir_all(&install_dir).unwrap();
        let seeded = serde_json::json!({
            "installed": [{
                "appName": "1423049311",
                "platform": "windows",
                "executable": "bin/x64/Cyberpunk2077.exe",
                "install_path": install_dir.to_string_lossy(),
                "install_size": "1.0 GiB",
                "is_dlc": false,
                "version": "2.1",
                "installedDLCs": [],
                "pinnedVersion": false,
                "cyberpunk": null
            }]
        });
        std::fs::write(&installed_path, serde_json::to_vec(&seeded).unwrap()).unwrap();
        main_store.init().await.unwrap();
        assert_eq!(
            port.saved_cyberpunk_config("1423049311").await,
            CyberpunkConfig::default()
        );

        // Persist via port and read back via port.
        let want = CyberpunkConfig {
            mods_enabled: true,
            mods_to_load: vec!["mod_b".into(), "mod_a".into()],
        };
        port.set_cyberpunk_mod_config("1423049311", want.clone())
            .await
            .unwrap();
        assert_eq!(port.saved_cyberpunk_config("1423049311").await, want);

        // Malformed cyberpunk field -> default.
        let bad_field = serde_json::json!({
            "installed": [{ "appName": "1423049311", "cyberpunk": "oops" }]
        });
        std::fs::write(&installed_path, serde_json::to_vec(&bad_field).unwrap()).unwrap();
        assert_eq!(
            port.saved_cyberpunk_config("1423049311").await,
            CyberpunkConfig::default()
        );

        // Unreadable installed.json (e.g. directory in place of file) -> default without panic.
        std::fs::remove_file(&installed_path).unwrap();
        std::fs::create_dir_all(&installed_path).unwrap();
        assert_eq!(
            port.saved_cyberpunk_config("1423049311").await,
            CyberpunkConfig::default()
        );

        // Reading Cyberpunk mods from an installed directory without a `mods/` folder returns empty.
        assert_eq!(
            port.cyberpunk_mods("1423049311").await.unwrap(),
            Vec::<String>::new()
        );
    }

    #[tokio::test]
    async fn scan_installers_maps_found_installer_fields() {
        let dir = tempfile::tempdir().unwrap();
        let (_, port) = make_multi_gog(dir.path());
        let folder = dir.path().join("installers");
        std::fs::create_dir_all(&folder).unwrap();
        let linux_sh = folder.join("my_game_1.0.sh");
        let win_exe = folder.join("setup_my_game_1.0.exe");
        std::fs::write(&linux_sh, b"#!/bin/sh\n").unwrap();
        std::fs::write(&win_exe, b"MZ").unwrap();
        // Patch files must be ignored by GOG scanner.
        std::fs::write(folder.join("patch_my_game_1.0_to_1.1.exe"), b"MZ").unwrap();

        let found = port.scan_installers(&folder).await.unwrap();
        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .any(|f| f.path == linux_sh && f.platform == InstallPlatform::Linux)
        );
        assert!(
            found
                .iter()
                .any(|f| f.path == win_exe && f.platform == InstallPlatform::Windows)
        );
    }
}
