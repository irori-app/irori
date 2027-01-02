//! Hands the games of RomM's Windows platform, which the ROM library store
//! downloads, to the library of added PC games, which lists and plays them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{InstallInfo, Store as _};
use irori_emulation::{EmulationStore, RommPcGame, RommPcListener};
use irori_settings_schema::OpContext;
use irori_sideload::{PcCatalog, SideloadApp, SideloadPlatform, SideloadStore, is_catalog_app};

struct RommPcCatalog(Arc<EmulationStore>);

#[irori_core::async_trait]
impl PcCatalog for RommPcCatalog {
    fn games(&self) -> Option<Vec<(String, SideloadApp)>> {
        let games = self.0.romm_pc_games()?;
        Some(games.into_iter().map(uninstalled_app).collect())
    }

    fn install_info(&self, app_name: &str) -> Result<InstallInfo> {
        self.0.romm_pc_install_info(app_name)
    }

    async fn download(
        &self,
        app_name: &str,
        base: &Path,
        ctx: &OpContext,
    ) -> Result<Option<PathBuf>> {
        self.0.download_romm_pc_game(app_name, base, ctx).await
    }

    async fn exclude(&self, app_name: &str) -> Result<()> {
        self.0.exclude_romm_game(app_name).await
    }
}

fn uninstalled_app(game: RommPcGame) -> (String, SideloadApp) {
    let app = SideloadApp {
        title: game.title,
        platform: SideloadPlatform::Windows,
        cover_art: game.cover.map(|p| p.display().to_string()),
        description: game.description,
        developer: game.developer,
        release_date: game.release_date,
        genres: game.genres,
        ..Default::default()
    };
    (game.app_name, app)
}

/// Connect the two stores; call before either is initialised.
pub(super) fn connect(emulation: &Arc<EmulationStore>, sideload: &Arc<SideloadStore>) {
    sideload.set_catalog(Arc::new(RommPcCatalog(emulation.clone())));
    let sideload = Arc::downgrade(sideload);
    let listener: RommPcListener = Arc::new(move || {
        let sideload = sideload.upgrade();
        Box::pin(async move {
            if let Some(store) = sideload
                && let Err(e) = store.sync_catalog().await
            {
                tracing::warn!("listing the PC games of RomM: {e:#}");
            }
        })
    });
    emulation.set_romm_pc_listener(listener);
}

/// Installed PC games that came from RomM.
pub(crate) fn installed_count() -> usize {
    super::SIDELOAD.get().map_or(0, |store| {
        store
            .games()
            .iter()
            .filter(|g| g.is_installed && is_catalog_app(&g.app_name))
            .count()
    })
}
