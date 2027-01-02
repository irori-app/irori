//! Disk-only LaunchBox reader for PC and DOS games (`iroriLaunchBox`).
//!
//! Reads the local `<cache>/emulation/launchbox` index and Layer 2 SQLite
//! database (`details.sqlite`) ONLY when the user has already enabled and
//! downloaded the LaunchBox database. Never triggers a download or network
//! request on its own.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use irori_core::{ExtraInfo, GameId, Paths, Runner};
use irori_extras::launchbox::{self, Index, LaunchBoxDetails, LaunchBoxGame};

use crate::MetadataService;

/// System IDs under `<cache>/emulation/launchbox/systems/` that hold Windows
/// and DOS PC games (`"Windows"` maps to `"doom"` in `store-emulation`).
const PC_SYSTEMS: [&str; 4] = ["doom", "dos", "win9x", "win3x"];

pub const LAUNCHBOX_NONE: &str = "none";

fn launchbox_dir() -> PathBuf {
    Paths::get()
        .store_cache_dir(&Runner::Emulation)
        .join("launchbox")
}

fn disk_index() -> Index {
    Index::with_url(launchbox_dir(), String::new())
}

impl MetadataService {
    /// Whether the LaunchBox database is enabled and already downloaded on disk.
    /// Lock-free atomic read safe on the GPUI UI thread (refreshed off-thread).
    pub fn launchbox_pc_ready(&self) -> bool {
        if !self.settings.app().launchbox {
            return false;
        }
        self.launchbox_ready.load(Ordering::Acquire)
    }

    /// Re-check whether the LaunchBox index exists on disk off the UI thread.
    pub fn refresh_launchbox_ready_async(&self) {
        if self.isolated {
            return;
        }
        let b = self.clone();
        self.spawn_blocking_erased(Box::new(move || {
            let ready = disk_index().state().has_index();
            b.launchbox_ready.store(ready, Ordering::Release);
        }));
    }

    /// Pin a LaunchBox `DatabaseID` (`iroriLaunchBoxId`) for `id`, `"none"` to
    /// skip, or `None` to match by title again.
    pub fn set_launchbox_match(&self, id: &GameId, launchbox_id: Option<String>) {
        self.settings.set_game_value(
            id,
            "iroriLaunchBoxId",
            launchbox_id.map(serde_json::Value::String),
        );
    }

    /// Search local LaunchBox PC/DOS indices for `query` (disk-only).
    pub async fn search_launchbox_pc(&self, query: &str, limit: usize) -> Vec<LaunchBoxGame> {
        if !self.settings.app().launchbox || query.trim().is_empty() || limit == 0 {
            return Vec::new();
        }
        let query = query.to_owned();
        irori_core::task::spawn_blocking(move || {
            let index = disk_index();
            if !index.state().has_index() {
                return Vec::new();
            }
            let mut hits: Vec<LaunchBoxGame> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for sys in PC_SYSTEMS {
                if let Some(table) = index.load(sys) {
                    for hit in table.search(&query, limit) {
                        if seen.insert(hit.id) {
                            hits.push(hit.clone());
                        }
                    }
                }
            }
            hits.truncate(limit);
            hits
        })
        .await
        .unwrap_or_default()
    }

    /// Read Layer 2 LaunchBox details (`details.sqlite`) for `id` (disk-only).
    pub async fn launchbox_details(&self, id: u32) -> Option<LaunchBoxDetails> {
        if !self.settings.app().launchbox || id == 0 {
            return None;
        }
        irori_core::task::spawn_blocking(move || disk_index().details(id))
            .await
            .ok()
            .flatten()
    }

    /// Fill `info`'s gaps for a PC game from the local LaunchBox database
    /// (disk-only, zero network calls). When `pinned_only` is true, runs only
    /// if the game has an explicit `iroriLaunchBoxId` pin; when false, skips
    /// already-pinned games.
    pub(crate) async fn fill_from_launchbox_pc_mode(
        &self,
        id: &GameId,
        info: &mut ExtraInfo,
        pinned_only: bool,
    ) {
        if id.runner == Runner::Emulation || !self.settings.app().launchbox {
            return;
        }
        let library = self.library();
        let Some(game) = library.get(id).cloned() else {
            return;
        };
        let chosen = self.settings.game(id).launchbox_id;
        let chosen = chosen.trim().to_owned();
        if chosen == LAUNCHBOX_NONE {
            return;
        }
        let explicitly_pinned = !chosen.is_empty();
        if explicitly_pinned != pinned_only {
            return;
        }
        if !explicitly_pinned
            && id.runner == Runner::Psn
            && !matches!(self.steam_link(&game), crate::SteamLink::Chosen(_))
        {
            return;
        }
        if !explicitly_pinned
            && !crate::store_facts::needs_fallback_metadata(
                &game,
                info,
                library.release_date(&game),
            )
        {
            return;
        }
        let title = game.title.clone();
        let found = irori_core::task::spawn_blocking(move || {
            let index = disk_index();
            if !index.state().has_index() {
                return None;
            }
            if !chosen.is_empty() {
                let db_id = chosen.parse::<u32>().ok()?;
                let details = index.details(db_id);
                let l1 = PC_SYSTEMS.iter().find_map(|sys| index.by_id(sys, db_id));
                return Some((l1, details));
            }
            for sys in PC_SYSTEMS {
                if let Some(table) = index.load(sys)
                    && let Some(hit) = table.find(&title)
                {
                    let details = index.details(hit.id);
                    return Some((Some(hit.clone()), details));
                }
            }
            None
        })
        .await
        .ok()
        .flatten();

        let Some((l1, details)) = found else {
            return;
        };
        if let Some(ref d) = details {
            launchbox::fill_extra(info, d);
        }
        if let Some(ref g) = l1 {
            let mut filled = false;
            if info.art_cover.is_none()
                && let Some(url) =
                    launchbox::best(&g.boxes, &[]).map(irori_extras::launchbox::BoxArt::url)
            {
                info.art_cover = Some(url);
                filled = true;
            }
            if info.art_logo.is_none()
                && let Some(url) = g.logo_url()
            {
                info.art_logo = Some(url);
                filled = true;
            }
            if info.art_background.is_none()
                && let Some(url) = g.fanart_url()
            {
                info.art_background = Some(url);
                filled = true;
            }
            if filled && details.is_none() {
                info.note_source(launchbox::SOURCE_NAME);
            }
        }
    }
}
