//! LaunchBox cover matching, refresh, and search methods for [`EmulationStore`].

use anyhow::{Context as _, Result};

use irori_core::{Event, ExtraInfo, Runner};
use irori_engines::systems;
use irori_extras::libretro_thumbs::probe;

use crate::cover::ranked;
use crate::{EmulationStore, LAUNCHBOX_RESULTS, LaunchBoxStatus, RomEntry, launchbox};

impl EmulationStore {
    /// Look the games up in LaunchBox's index (only those not looked up
    /// yet), hydrate any cached Libretro probed media off-lock, and publish
    /// the covers that changed.
    pub(crate) async fn update_covers(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let entries = self.shown_entries();
        let (changed, cached_probed) = irori_core::task::spawn_blocking(move || {
            let lb_changed = me.launchbox.match_entries(&entries);
            let mut probed = Vec::new();
            for e in &entries {
                if let Some(sys) = systems::get(&e.system).filter(|s| !s.libretro.is_empty())
                    && let Some(m) =
                        probe::cached_media(&me.libretro_cache, &sys.libretro, e.stem.trim())
                    && m.has_any()
                {
                    probed.push((e.app_name.clone(), m));
                }
            }
            (lb_changed, probed)
        })
        .await
        .unwrap_or((false, Vec::new()));
        let mut probed_changed = false;
        if !cached_probed.is_empty() {
            let mut map = self.probed_media.write();
            for (app, m) in cached_probed {
                if let std::collections::hash_map::Entry::Vacant(e) = map.entry(app) {
                    e.insert(m);
                    probed_changed = true;
                }
            }
        }
        if changed || probed_changed {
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
        // Always notify subscribers so Settings and open ROM pages update even
        // when no ROM cover URLs changed on this pass.
        self.bus.emit(Event::LibraryChanged(Runner::Emulation));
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

    /// Whether the stored LaunchBox game list includes cartridge and disc entries.
    pub async fn launchbox_has_physical_media(&self) -> bool {
        let Some(me) = self.me.upgrade() else {
            return false;
        };
        irori_core::task::spawn_blocking(move || me.launchbox.has_physical_media())
            .await
            .unwrap_or(false)
    }

    /// Delete LaunchBox's stored game list; covers go back to libretro's
    /// thumbnails.
    pub async fn remove_launchbox(&self) -> Result<()> {
        let app = (self.settings)();
        self.launchbox.remove(&app).await?;
        self.update_covers().await;
        self.bus.emit(Event::LibraryChanged(Runner::Emulation));
        Ok(())
    }

    /// Forget cached Libretro probed media for one ROM so Refresh details can
    /// re-probe `thumbnails.libretro.com`.
    pub async fn forget_rom_media(&self, app_name: &str) {
        self.probed_media.write().remove(app_name);
        if let Some(entry) = self.entry(app_name)
            && let Some(sys) = systems::get(&entry.system).filter(|s| !s.libretro.is_empty())
        {
            probe::forget(
                &self.libretro_cache,
                &sys.libretro,
                entry.stem.trim(),
                &entry.title,
            )
            .await;
        }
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

    /// Read Layer 2 LaunchBox details (`details.sqlite`) for `id` off the UI thread.
    pub async fn launchbox_details(&self, id: u32) -> Option<launchbox::LaunchBoxDetails> {
        let me = self.me.upgrade()?;
        irori_core::task::spawn_blocking(move || me.launchbox.details(id))
            .await
            .ok()
            .flatten()
    }

    /// Resolve on-demand `ExtraInfo` for a local ROM from LaunchBox Layer 2
    /// (`details.sqlite`) and hybrid Libretro probing (`thumbnails.libretro.com`
    /// with GitHub tree fuzzy fallback).
    pub(crate) async fn rom_extra_info(&self, entry: &RomEntry) -> ExtraInfo {
        let mut info = ExtraInfo::default();
        let lb_game = if let Some(me) = self.me.upgrade() {
            let entry_cloned = entry.clone();
            irori_core::task::spawn_blocking(move || me.launchbox.resolve_entry(&entry_cloned))
                .await
                .ok()
                .flatten()
        } else {
            self.launchbox.game(entry)
        };
        if let Some(lb_game) = lb_game {
            if let Some(cover) = irori_extras::launchbox::best(&lb_game.boxes, &entry.tags) {
                info.art_cover = Some(cover.url());
            }
            if let Some(logo) = lb_game.logo_url() {
                info.art_logo = Some(logo);
            }
            if let Some(fanart) = lb_game.fanart_url() {
                info.art_background = Some(fanart);
            }
            if let Some(det) = self.launchbox_details(lb_game.id).await {
                irori_extras::launchbox::fill_extra(&mut info, &det);
            }
        }

        let needs_libretro =
            info.screenshots.is_empty() || info.art_logo.is_none() || info.art_cover.is_none();
        let ep = self.libretro_endpoints.lock().clone();
        if needs_libretro
            && let Some(ep) = ep
            && let Some(sys) = systems::get(&entry.system).filter(|s| !s.libretro.is_empty())
        {
            let had_mem = self.probed_media.read().contains_key(&entry.app_name);
            if let Ok(probed) = probe::resolve_media(
                &self.libretro_cache,
                &ep,
                &sys.libretro,
                entry.stem.trim(),
                &entry.title,
            )
            .await
            {
                let filled = probe::fill_extra(&mut info, &probed);
                if probed.has_any() {
                    self.probed_media
                        .write()
                        .insert(entry.app_name.clone(), probed);
                    if filled && !had_mem {
                        self.republish();
                    }
                }
            }
        }
        info
    }
}
