//! Read-only ReXGlue local achievement discovery, prior-unlock preservation,
//! and live file-watch signals for installed PC recompilations.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use anyhow::Result;
use irori_core::{Achievement, AchievementSignal};
use irori_file_achievements::rexglue;

use crate::RecompStore;
use crate::records::InstalledRecord;

const LOCAL_CACHE_LANG: &str = "local";

impl RecompStore {
    /// Per-port isolated directories checked for ReXGlue achievement files:
    /// `app_data_dir` (`RECOMPLAUNCHER_DATA`), `install_path`, and (if distinct
    /// and strictly inside `install_path`) the executable's parent directory.
    pub(crate) fn port_achievement_roots(
        &self,
        app_name: &str,
        rec: &InstalledRecord,
    ) -> Vec<PathBuf> {
        let mut roots = Vec::with_capacity(3);
        roots.push(self.layout.app_data_dir(app_name));
        let install_raw = rec.install_path.trim();
        if !install_raw.is_empty() {
            let install_dir = PathBuf::from(install_raw);
            roots.push(install_dir.clone());
            if let Some(exe) = rec.executable_path()
                && let Some(parent) = exe.parent()
                && parent != install_dir
                && parent.starts_with(&install_dir)
            {
                roots.push(parent.to_path_buf());
            }
        }
        roots
    }

    /// Read ReXGlue achievements for `app_name`, merging with previously
    /// recorded unlocks so missing, empty, or damaged files never error or
    /// drop prior unlocks.
    pub(crate) async fn read_achievements(&self, app_name: &str) -> Result<Vec<Achievement>> {
        let Some(rec) = self.record(app_name) else {
            return Ok(Vec::new());
        };
        let roots = self.port_achievement_roots(app_name, &rec);
        let cached = self
            .local_achievements
            .get(app_name, LOCAL_CACHE_LANG)
            .await
            .map(|c| c.list)
            .unwrap_or_default();

        let live = match Self::blocking(move || rexglue::discover_in_dirs(&roots)).await {
            Ok(Ok(Some(set))) => set.achievements,
            Ok(Ok(None)) => return Ok(cached),
            Ok(Err(e)) => {
                tracing::debug!("reading ReXGlue achievements for {app_name}: {e:#}");
                return Ok(cached);
            }
            Err(e) => {
                tracing::debug!("reading ReXGlue achievements task for {app_name}: {e:#}");
                return Ok(cached);
            }
        };

        let merged = merge_preserving_unlocks(live, cached);
        if !merged.is_empty() {
            self.local_achievements
                .put(app_name, LOCAL_CACHE_LANG, &merged)
                .await;
        }
        Ok(merged)
    }

    /// Watch targets for live unlock detection during an active session.
    /// Scoped strictly to Xbox 360 ports (or ports with unknown origin /
    /// existing ReXGlue achievement markers) so N64/PS2 ports pay zero watch
    /// overhead.
    pub(crate) async fn recomp_achievement_signal(&self, app_name: &str) -> AchievementSignal {
        let Some(rec) = self.record(app_name) else {
            return AchievementSignal::None;
        };
        let roots = self.port_achievement_roots(app_name, &rec);
        let maybe_x360 = is_x360_or_unknown_origin(rec.origin.as_deref());
        let paths = Self::blocking(move || {
            if !maybe_x360 && !rexglue::has_rexglue_markers(&roots) {
                return Vec::new();
            }
            rexglue::watch_paths(&roots)
        })
        .await
        .unwrap_or_default();

        if paths.is_empty() {
            AchievementSignal::None
        } else {
            AchievementSignal::Files(paths)
        }
    }
}

fn is_x360_or_unknown_origin(origin: Option<&str>) -> bool {
    let Some(raw) = origin.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    matches!(
        raw.to_ascii_lowercase().as_str(),
        "x360" | "xbox360" | "xbox 360" | "xbox-360"
    )
}

/// Merge newly read local achievements with previously recorded ones, keeping
/// every prior unlock and the earliest valid timestamp for each ID.
fn merge_preserving_unlocks(
    mut live: Vec<Achievement>,
    cached: Vec<Achievement>,
) -> Vec<Achievement> {
    if cached.is_empty() {
        return live;
    }
    if live.is_empty() {
        return cached;
    }

    let mut prev_by_id: HashMap<String, Achievement> =
        cached.iter().map(|a| (a.id.clone(), a.clone())).collect();
    let mut live_ids = HashSet::with_capacity(live.len());

    for item in &mut live {
        live_ids.insert(item.id.clone());
        let Some(prev) = prev_by_id.remove(&item.id) else {
            continue;
        };
        if prev.is_unlocked() {
            let merged_time = rexglue::earlier_timestamp(
                prev.unlocked_at.as_deref(),
                item.unlocked_at.as_deref(),
            )
            .unwrap_or_default();
            item.unlocked_at = Some(merged_time);
            item.visible = true;
        }
        if item.name.starts_with("Achievement #")
            && !prev.name.is_empty()
            && !prev.name.starts_with("Achievement #")
        {
            item.name = prev.name;
        }
        if item.description.is_empty() && !prev.description.is_empty() {
            item.description = prev.description;
        }
        if item.points == 0 && prev.points > 0 {
            item.points = prev.points;
        }
        if item.image_unlocked.is_empty() && !prev.image_unlocked.is_empty() {
            item.image_unlocked = prev.image_unlocked;
        }
        if item.image_locked.is_empty() && !prev.image_locked.is_empty() {
            item.image_locked = prev.image_locked;
        }
    }

    // Preserve any previously unlocked achievement that disappeared from disk
    // (for example after a partial/truncated write or save reset).
    for prev in cached {
        if prev.is_unlocked() && !live_ids.contains(&prev.id) {
            live.push(prev);
        }
    }

    live
}
