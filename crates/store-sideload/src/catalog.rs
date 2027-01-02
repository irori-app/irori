//! PC games listed by a server the user connected (RomM's Windows platform).
//! They live in this library like any added program, under the server's own id,
//! so settings, Wine, saves and playtime work the same; the server only
//! provides the list and the download.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{InstallInfo, InstallRequest, Outcome, Runner};
use irori_settings_schema::OpContext;

use crate::app::{SideloadApp, StoredApp};
use crate::{SideloadStore, scan};

/// Prefix of the ids of games that come from RomM.
const ROMM_PREFIX: &str = "romm:";

/// Whether `app_name` is a game a [`PcCatalog`] can download.
pub fn is_catalog_app(app_name: &str) -> bool {
    app_name.starts_with(ROMM_PREFIX)
}

/// A server listing PC games and sending their files.
#[async_trait]
pub trait PcCatalog: Send + Sync {
    /// The listed games by id, or `None` while the list is not known yet.
    fn games(&self) -> Option<Vec<(String, SideloadApp)>>;
    fn install_info(&self, app_name: &str) -> Result<InstallInfo>;
    /// Download a game into a new folder inside `base` and return the folder;
    /// `None` when cancelled.
    async fn download(
        &self,
        app_name: &str,
        base: &Path,
        ctx: &OpContext,
    ) -> Result<Option<PathBuf>>;
    /// The user removed the game from the library: stop listing it.
    async fn exclude(&self, app_name: &str) -> Result<()>;
}

/// Bring `apps` in line with `listed`: new games are added, details still
/// blank are filled in, and games no longer listed leave unless they are
/// installed. What the user edited stays. Returns whether anything changed.
pub(crate) fn reconcile(apps: &mut Vec<StoredApp>, listed: Vec<(String, SideloadApp)>) -> bool {
    let mut listed: HashMap<String, SideloadApp> = listed.into_iter().collect();
    let before = apps.len();
    apps.retain(|a| {
        !is_catalog_app(&a.app_name)
            || a.app.executable.is_some()
            || listed.contains_key(&a.app_name)
    });
    let mut changed = apps.len() != before;
    for entry in apps.iter_mut() {
        let Some(new) = listed.remove(&entry.app_name) else {
            continue;
        };
        let app = &mut entry.app;
        for (mine, theirs) in [
            (&mut app.cover_art, new.cover_art),
            (&mut app.description, new.description),
            (&mut app.developer, new.developer),
            (&mut app.release_date, new.release_date),
        ] {
            if mine.is_none() && theirs.is_some() {
                *mine = theirs;
                changed = true;
            }
        }
        if app.genres.is_empty() && !new.genres.is_empty() {
            app.genres = new.genres;
            changed = true;
        }
    }
    let mut added: Vec<StoredApp> = listed
        .into_iter()
        .filter_map(|(app_name, app)| {
            let app = app
                .normalized_uninstalled()
                .inspect_err(|e| tracing::warn!("skipping {app_name}: {e:#}"))
                .ok()?;
            Some(StoredApp {
                app_name,
                prefix_name: None,
                app,
            })
        })
        .collect();
    irori_core::util::sort_by_key(&mut added, |a| a.app.title.to_lowercase());
    changed |= !added.is_empty();
    apps.append(&mut added);
    changed
}

impl SideloadStore {
    /// Connect the server whose PC games this library lists.
    pub fn set_catalog(&self, catalog: Arc<dyn PcCatalog>) {
        *self.catalog.write() = Some(catalog);
    }

    pub(crate) fn catalog_for(&self, app_name: &str) -> Option<Arc<dyn PcCatalog>> {
        self.catalog
            .read()
            .clone()
            .filter(|_| is_catalog_app(app_name))
    }

    /// Follow the server's current list. Does nothing until this library and
    /// the server's list are both loaded, so neither is taken for empty.
    pub async fn sync_catalog(&self) -> Result<()> {
        let Some(catalog) = self.catalog.read().clone() else {
            return Ok(());
        };
        let _write = self.write_lock.lock().await;
        if !self.loaded.load(Ordering::Acquire) {
            return Ok(());
        }
        let Some(listed) = catalog.games() else {
            return Ok(());
        };
        let mut apps = self.state.read().all_stored();
        if reconcile(&mut apps, listed) {
            self.commit(apps).await?;
        }
        Ok(())
    }

    /// Download a listed game and point its entry at the program inside.
    pub(crate) async fn install_from_catalog(
        &self,
        catalog: Arc<dyn PcCatalog>,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let base = if request.path.as_os_str().is_empty() {
            let folder = (self.settings)().install_folder(&Runner::Sideload);
            irori_core::paths::expand_home(&folder)
        } else {
            request.path.clone()
        };
        let Some(dir) = catalog.download(app_name, &base, &ctx).await? else {
            return Ok(Outcome::Abort);
        };
        let root = dir.clone();
        let program = irori_core::task::spawn_blocking(move || scan::scan_extracted_game(&root))
            .await
            .context("looking for the game's program stopped")?;
        let Some(program) = program else {
            bail!(
                "No program to run was found in the download. Its files are in {}; if the game starts from one of them, choose it with Locate program.",
                dir.display()
            );
        };

        let _write = self.write_lock.lock().await;
        let mut apps = self.state.read().all_stored();
        let entry = apps
            .iter_mut()
            .find(|a| a.app_name == app_name)
            .with_context(|| {
                format!(
                    "The game left the library while it downloaded. Its files are in {}",
                    dir.display()
                )
            })?;
        let app = &mut entry.app;
        app.executable = Some(program.executable);
        app.platform = program.platform;
        app.install_folder = Some(dir);
        if app.launcher_args.is_empty() {
            app.launcher_args = program.args;
        }
        self.commit(apps).await?;
        Ok(Outcome::Done)
    }
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
