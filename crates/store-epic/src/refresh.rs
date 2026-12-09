//! Library refresh and installed-build change detection for [`EpicStore`].

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{Event, Runner};
use irori_epic_api::library::GameRecord;

use super::{EpicStore, state};

impl EpicStore {
    /// Load all persisted [`GameRecord`] entries from `library.json` on demand.
    pub(crate) async fn load_records(&self) -> Vec<GameRecord> {
        if self.user.read().is_none() {
            return Vec::new();
        }
        let layout = self.layout.clone();
        Self::blocking(move || state::read_library(&layout))
            .await
            .unwrap_or_default()
    }

    pub(crate) async fn record(&self, app: &str) -> Option<Arc<GameRecord>> {
        if self.user.read().is_none() {
            return None;
        }
        let layout = self.layout.clone();
        let target = app.to_string();
        Self::blocking(move || {
            state::read_library(&layout)
                .into_iter()
                .find(|r| r.app_name == target)
                .map(Arc::new)
        })
        .await
        .ok()
        .flatten()
    }

    pub(crate) async fn require_record(&self, app: &str) -> Result<Arc<GameRecord>> {
        self.record(app)
            .await
            .with_context(|| format!("{app} is not in your Epic Games library"))
    }

    /// Records of the DLCs of `game`, loaded from `library.json` on demand.
    pub(crate) async fn dlc_records(&self, game: &GameRecord) -> Vec<Arc<GameRecord>> {
        let id = game.catalog_item_id().to_string();
        if id.is_empty() || self.user.read().is_none() {
            return Vec::new();
        }
        let layout = self.layout.clone();
        Self::blocking(move || {
            state::read_library(&layout)
                .into_iter()
                .filter(|r| r.main_game_id() == Some(id.as_str()))
                .map(Arc::new)
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Check whether any installed, unpinned Epic game has a different build
    /// version on Epic's servers than the one currently cached in `state.records`.
    pub(super) async fn installed_builds_changed(
        &self,
        platforms: &BTreeSet<String>,
    ) -> Result<bool> {
        let session = self.session().await?;
        let client = self.client().await?;
        let known: HashMap<String, HashMap<String, Option<String>>> = {
            let state = self.state.read();
            let mut by_platform: HashMap<String, HashMap<String, Option<String>>> = HashMap::new();
            for g in state
                .installed
                .values()
                .filter(|g| !g.third_party && !g.pinned_version)
            {
                let plat = g.platform_arg().to_string();
                let ver = state.version(&g.app_name, &plat).map(str::to_string);
                by_platform
                    .entry(plat)
                    .or_default()
                    .insert(g.app_name.clone(), ver);
            }
            by_platform
        };
        for platform in platforms {
            let Some(by_app) = known.get(platform) else {
                continue;
            };
            for asset in client.assets(&session, platform).await? {
                if let Some(known_ver) = by_app.get(&asset.app_name)
                    && known_ver.as_deref() != Some(asset.build_version.as_str())
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Refresh the Epic library, EGL state, and offline playtime.
    pub(super) async fn refresh_library(&self, full: bool) -> Result<()> {
        if self.user.read().is_none() {
            return Ok(());
        }
        if full {
            self.install_info.clear().await;
            self.extra_info.clear().await;
        }
        if self.epic_service_offline().await {
            tracing::warn!("Epic is offline right now, cannot refresh game list");
            return Ok(());
        }
        let changed = {
            let _guard = self.list_lock.lock().await;
            let session = self.session().await?;
            let client = self.client().await?;
            let known: HashMap<String, Arc<GameRecord>> = self
                .load_records()
                .await
                .into_iter()
                .map(|r| (r.app_name.clone(), Arc::new(r)))
                .collect();
            let mut platforms: BTreeSet<String> = {
                let state = self.state.read();
                state
                    .installed
                    .values()
                    .filter(|g| !g.third_party)
                    .map(|g| g.platform_arg().to_string())
                    .collect()
            };
            platforms.insert("Windows".into());
            if cfg!(target_os = "macos") {
                platforms.insert("Mac".into());
            }
            let list = irori_epic_api::library::sync(&client, &session, &platforms, &known, full)
                .await
                .context("Refreshing the Epic library failed")?;
            tracing::info!("Epic library: {} apps", list.len());
            let unchanged = list.len() == known.len()
                && list.iter().all(|r| {
                    known
                        .get(&r.app_name)
                        .is_some_and(|old| Arc::ptr_eq(old, r) || old.as_ref() == r.as_ref())
                });
            let needs_write = !unchanged
                || !tokio::fs::try_exists(self.layout.library_json())
                    .await
                    .unwrap_or(false);
            if needs_write {
                let layout = self.layout.clone();
                let saved = list.clone();
                Self::blocking(move || state::write_library(&layout, &saved)).await??;
            }
            if !unchanged {
                let mut state = self.state.write();
                state.recompose_from(list.iter().map(Arc::as_ref));
            }
            !unchanged
        };
        if let Some(prefix) = self.egl_prefix()
            && let Err(e) = self.egl_sync_with(&prefix).await
        {
            tracing::warn!("Epic Games Launcher sync: {e:#}");
        }
        if let Err(e) = self.adopt_egl_updates().await {
            tracing::warn!("reading builds the Epic Games Launcher installed: {e:#}");
        }
        // Sessions played offline go up once Epic is reachable again.
        self.flush_playtime().await;
        if changed {
            self.bus.emit(Event::LibraryChanged(Runner::Legendary));
        }
        Ok(())
    }
}
