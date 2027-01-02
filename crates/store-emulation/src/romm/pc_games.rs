//! Games of RomM's Windows platform. They are PC games, so this store never
//! lists them among its ROMs: it keeps their catalog entries, downloads them,
//! and hands them to the library of added PC games, which owns their installed
//! state, settings and launch.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result};
use irori_core::{InstallInfo, InstallPlatform, RemoveArgs};
use irori_settings_schema::OpContext;

use crate::romm::{PC_TARGET, install};
use crate::{EmulationStore, RomEntry};

/// Called after the list of PC games may have changed.
pub type RommPcListener = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// A game of RomM's Windows platform, as the library shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommPcGame {
    pub app_name: String,
    pub title: String,
    pub cover: Option<PathBuf>,
    pub description: Option<String>,
    pub developer: Option<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
}

impl EmulationStore {
    /// Register the callback told about changes to [`Self::romm_pc_games`].
    pub fn set_romm_pc_listener(&self, listener: RommPcListener) {
        *self.romm.pc_listener.write() = Some(listener);
    }

    pub(crate) fn notify_pc_listener(&self) {
        let Some(listener) = self.romm.pc_listener.read().clone() else {
            return;
        };
        if let Some(runtime) = self.runtime.lock().clone() {
            runtime.spawn(listener());
        }
    }

    /// The PC games of the enabled RomM platforms, or `None` until the saved
    /// catalog has been read.
    pub fn romm_pc_games(&self) -> Option<Vec<RommPcGame>> {
        if !self.romm.loaded.load(Ordering::Acquire) {
            return None;
        }
        if !(self.settings)().romm {
            return Some(Vec::new());
        }
        let games = self
            .romm
            .visible_entries()
            .into_iter()
            .filter(|e| e.system == PC_TARGET)
            .filter_map(|e| {
                let meta = e.romm?;
                Some(RommPcGame {
                    app_name: e.app_name,
                    title: e.title,
                    cover: meta.local_cover,
                    description: meta.summary,
                    developer: meta.developer,
                    release_date: meta.release_date,
                    genres: meta.genres,
                })
            })
            .collect();
        Some(games)
    }

    fn romm_pc_entry(&self, app_name: &str) -> Result<RomEntry> {
        self.romm
            .entry(app_name)
            .filter(|e| e.system == PC_TARGET)
            .context("This game is no longer on the RomM server; sync RomM and try again")
    }

    /// Sizes and default folder for the install dialog.
    pub fn romm_pc_install_info(&self, app_name: &str) -> Result<InstallInfo> {
        let entry = self.romm_pc_entry(app_name)?;
        let mut info = install::install_info(self, &entry, InstallPlatform::Windows)?;
        if install::pc_game::is_archive_name(&entry) {
            // The archive and what comes out of it share the disk for a while.
            info.disk_size = info.download_size.saturating_mul(2);
        }
        Ok(info)
    }

    /// Download a PC game into a new folder of its own inside `base`, unpacked,
    /// and return that folder; `None` when cancelled.
    pub async fn download_romm_pc_game(
        &self,
        app_name: &str,
        base: &Path,
        ctx: &OpContext,
    ) -> Result<Option<PathBuf>> {
        let entry = self.romm_pc_entry(app_name)?;
        install::pc_game::download(self, &entry, base, ctx).await
    }

    /// Keep a game the user removed out of future syncs, listed among the
    /// removed RomM games. Does nothing once RomM no longer lists it.
    pub async fn exclude_romm_game(&self, app_name: &str) -> Result<()> {
        let Some(entry) = self.romm.entry(app_name) else {
            return Ok(());
        };
        install::uninstall(self, &entry, RemoveArgs::default()).await
    }
}
