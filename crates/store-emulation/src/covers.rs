//! LaunchBox cover matching, refresh, and search methods for [`EmulationStore`].

use anyhow::{Context as _, Result};

use crate::cover::ranked;
use crate::{EmulationStore, LAUNCHBOX_RESULTS, LaunchBoxStatus, launchbox};

impl EmulationStore {
    /// Look the games up in LaunchBox's index (only those not looked up
    /// yet) and publish the covers that changed.
    pub(crate) async fn update_covers(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let entries = self.shown_entries();
        let changed =
            irori_core::task::spawn_blocking(move || me.launchbox.match_entries(&entries))
                .await
                .unwrap_or(false);
        if changed {
            self.republish();
        }
    }

    /// Download LaunchBox's database in the background when the user turned
    /// it on (`iroriLaunchBox`), the library has games and the index is due
    /// (weekly); never otherwise.
    pub(crate) fn launchbox_when_due(&self) {
        if !(self.settings)().launchbox || self.state.read().games.is_empty() {
            return;
        }
        let Some(runtime) = self.runtime.lock().clone() else {
            return;
        };
        let me = self.me.clone();
        runtime.spawn(async move {
            let Some(store) = me.upgrade() else { return };
            let due = {
                let store = store.clone();
                irori_core::task::spawn_blocking(move || store.launchbox.is_due())
                    .await
                    .unwrap_or(false)
            };
            if !due {
                return;
            }
            match store.launchbox.refresh(false).await {
                Ok(launchbox::Refreshed::Updated { games }) => {
                    tracing::info!("LaunchBox's games database: {games} games with box art");
                    store.update_covers().await;
                }
                Ok(_) => store.update_covers().await,
                Err(e) => tracing::warn!("downloading LaunchBox's games database: {e:#}"),
            }
        });
    }

    /// Whether LaunchBox's box art can be looked up.
    pub fn launchbox_status(&self) -> LaunchBoxStatus {
        self.launchbox.status()
    }

    /// Download LaunchBox's games database now (the user asked), then look
    /// the library's games up in it.
    pub async fn download_launchbox(&self) -> Result<()> {
        self.launchbox.refresh(true).await?;
        self.update_covers().await;
        Ok(())
    }

    /// The bytes LaunchBox's stored game list takes, if there is one.
    pub async fn launchbox_stored(&self) -> Option<u64> {
        let me = self.me.upgrade()?;
        irori_core::task::spawn_blocking(move || me.launchbox.stored())
            .await
            .ok()
            .flatten()
    }

    /// Delete LaunchBox's stored game list; covers go back to libretro's
    /// thumbnails.
    pub async fn remove_launchbox(&self) -> Result<()> {
        let app = (self.settings)();
        self.launchbox.remove(&app).await?;
        self.update_covers().await;
        Ok(())
    }

    /// The LaunchBox game `app_name` was matched to, its boxes in the order
    /// the game's region wants them.
    pub fn launchbox_game(&self, app_name: &str) -> Option<launchbox::LaunchBoxGame> {
        let entry = self.entry(app_name)?;
        let game = self.launchbox.game(&entry)?;
        Some(ranked(&game, &entry.tags))
    }

    /// LaunchBox's games of `app_name`'s system whose names hold `query`,
    /// each with its boxes in the order the game's region wants them.
    pub async fn search_launchbox(
        &self,
        app_name: &str,
        query: &str,
    ) -> Result<Vec<launchbox::LaunchBoxGame>> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        let me = self.me.upgrade().context("the store is shutting down")?;
        let query = query.to_string();
        let system = entry.system.clone();
        let found = irori_core::task::spawn_blocking(move || {
            me.launchbox.search(&system, &query, LAUNCHBOX_RESULTS)
        })
        .await
        .context("searching LaunchBox's games stopped")?;
        Ok(found.iter().map(|g| ranked(g, &entry.tags)).collect())
    }
}
