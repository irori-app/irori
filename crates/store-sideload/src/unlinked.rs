//! Unlinked / uninstalled and synced sideload app lifecycle operations.

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Runner};

use crate::SideloadStore;
use crate::app::{self, SideloadApp, SideloadPlatform, StoredApp, generate_app_name};

impl SideloadStore {
    /// Add an app synced from another computer, preserving its `app_name` id.
    /// Non-browser entries are stored without a local executable so they stay
    /// marked as not installed until the user locates the local program.
    pub async fn add_synced_app(&self, app_name: String, app: SideloadApp) -> Result<GameId> {
        if !app::is_valid_synced_id(&app_name) {
            bail!("Invalid synced game id");
        }
        let app = app.normalized_synced()?;
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        if apps.iter().any(|a| a.app_name == app_name) {
            return Ok(GameId::new(Runner::Sideload, app_name));
        }
        apps.push(StoredApp {
            app_name: app_name.clone(),
            prefix_name: None,
            app,
        });
        self.commit(apps).await?;
        Ok(GameId::new(Runner::Sideload, app_name))
    }

    /// Update metadata/artwork of an unlinked synced app without requiring a
    /// local executable yet.
    pub async fn edit_synced_app(&self, app_name: &str, app: SideloadApp) -> Result<()> {
        let app = app.normalized_synced()?;
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let entry = apps
            .iter_mut()
            .find(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        if entry.app.platform != SideloadPlatform::Browser && entry.app.presence_path().is_some() {
            bail!("This app already has a local program");
        }
        entry.app = app;
        self.commit(apps).await
    }

    /// Add a manually tracked app without a local executable (`is_installed: false`).
    pub async fn add_uninstalled_app(&self, app: SideloadApp) -> Result<GameId> {
        let app = app.normalized_uninstalled()?;
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let app_name = loop {
            let id = generate_app_name();
            if !apps.iter().any(|a| a.app_name == id) {
                break id;
            }
        };
        apps.push(StoredApp {
            app_name: app_name.clone(),
            prefix_name: None,
            app,
        });
        self.commit(apps).await?;
        Ok(GameId::new(Runner::Sideload, app_name))
    }

    /// Update an existing app and mark it as uninstalled (clearing any local
    /// executable/install folder while keeping its id, prefix name, artwork,
    /// and metadata).
    pub async fn edit_uninstalled_app(&self, app_name: &str, app: SideloadApp) -> Result<()> {
        let app = app.normalized_uninstalled()?;
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let entry = apps
            .iter_mut()
            .find(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        entry.app = app;
        self.commit(apps).await
    }

    /// Uninstall an app's local link (and optionally delete its install folder)
    /// while keeping the entry in `library.json` as uninstalled (`is_installed: false`).
    /// Runs the same folder safety checks as [`Self::remove_app`] before mutating state.
    pub async fn unlink_app(&self, app_name: &str, delete_files: bool) -> Result<()> {
        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let index = apps
            .iter()
            .position(|a| a.app_name == app_name)
            .with_context(|| format!("{app_name} is not in the library"))?;
        if apps[index].app.platform == SideloadPlatform::Browser {
            bail!("Web apps cannot be kept as uninstalled; remove the app instead");
        }
        let to_delete = match apps[index].app.install_dir() {
            Some(dir)
                if delete_files
                    && apps[index].app.launch_link.is_none()
                    && apps[index].app.flatpak_id.is_none()
                    && apps[index].app.ms_store_aumid.is_none()
                    && apps[index].app.desktop_entry_id.is_none() =>
            {
                self.deletable_dir(&dir, &apps, app_name).await?
            }
            _ => None,
        };
        let title = apps[index].app.title.clone();
        let unlinked = apps[index].app.clone().normalized_uninstalled()?;
        apps[index].app = unlinked;
        self.commit(apps).await?;
        if let Some(dir) = to_delete {
            irori_core::task::spawn_blocking({
                let dir = dir.clone();
                move || irori_core_io::fs_guard::remove_dir_all(&dir)
            })
            .await?
            .with_context(|| {
                format!(
                    "{title} was marked as uninstalled, but deleting {} failed",
                    dir.display()
                )
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "unlinked_tests.rs"]
mod tests;
