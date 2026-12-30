//! Batch RetroAchievements completion sync via `API_GetUserCompletionProgress`.
//!
//! Fetches the signed-in user's completion summary across all played games in
//! paginated batches of 500 rather than issuing one `API_GetGameInfoAndUserProgress`
//! request per ROM during library scans.

use std::collections::HashMap;

use anyhow::Result;
use irori_core::AchievementSummary;
use irori_retroachievements_api::model::CompletionProgressEntry;
use irori_retroachievements_api::{console_for, hash};

use super::{Account, GameIndex, Retro, manual_ra_game_id};
use crate::{EmulationStore, RomEntry};

const COMPLETION_PAGE_SIZE: u32 = 500;
const MAX_COMPLETION_PAGES: u32 = 40;

fn summary_from_completion(entry: &CompletionProgressEntry) -> AchievementSummary {
    let total = usize::try_from(entry.max_possible).unwrap_or(usize::MAX);
    let unlocked = usize::try_from(entry.num_awarded).unwrap_or(usize::MAX);
    let hardcore = usize::try_from(entry.num_awarded_hardcore).unwrap_or(usize::MAX);
    let award = entry.highest_award_kind.as_deref();
    let mastered = award.is_some_and(|k| k.eq_ignore_ascii_case("mastered"))
        || (total > 0 && hardcore >= total);
    let beaten = mastered
        || award.is_some_and(|k| {
            k.eq_ignore_ascii_case("completed")
                || k.eq_ignore_ascii_case("beaten-hardcore")
                || k.eq_ignore_ascii_case("beaten-softcore")
        });
    AchievementSummary {
        total,
        unlocked,
        hardcore,
        beaten,
        mastered,
    }
}

/// Entrypoint for `EmulationStore`'s [`irori_core::Store<irori_settings_schema::GameSettings>::achievements`].
pub(crate) async fn achievements_for_app(
    store: &EmulationStore,
    app_name: &str,
) -> Result<Vec<irori_core::Achievement>> {
    let Some(entry) = store.entry(app_name) else {
        return Ok(Vec::new());
    };
    let manual = manual_ra_game_id(app_name).await;
    store.retro.achievements_for(&entry, manual).await
}

/// Entrypoint for `EmulationStore`'s [`irori_core::Store<irori_settings_schema::GameSettings>::achievement_summaries`].
pub(crate) async fn summaries_for_apps(
    store: &EmulationStore,
    app_names: &[String],
) -> Result<HashMap<String, AchievementSummary>> {
    if store.retro.user().is_none() || app_names.is_empty() {
        return Ok(HashMap::new());
    }
    let mut entries: Vec<(RomEntry, Option<u64>)> = Vec::with_capacity(app_names.len());
    for app in app_names {
        let Some(entry) = store.entry(app) else {
            continue;
        };
        let manual = manual_ra_game_id(app).await;
        entries.push((entry, manual));
    }
    let refs: Vec<(&RomEntry, Option<u64>)> = entries.iter().map(|(e, m)| (e, *m)).collect();
    store.retro.achievement_summaries_for(&refs).await
}

impl Retro {
    /// Paginate `API_GetUserCompletionProgress.php` for `account` into a map
    /// keyed by RetroAchievements game id.
    async fn completion_progress_map(
        &self,
        account: &Account,
    ) -> Result<HashMap<u64, CompletionProgressEntry>> {
        let client = self.client()?;
        let creds = account.credentials();
        let mut by_game: HashMap<u64, CompletionProgressEntry> = HashMap::new();
        let mut offset: u32 = 0;

        for _ in 0..MAX_COMPLETION_PAGES {
            let page = client
                .user_completion_progress(&creds, offset, COMPLETION_PAGE_SIZE)
                .await?;
            let page_len = page.results.len();
            for entry in page.results {
                if entry.game_id > 0 {
                    by_game.insert(entry.game_id, entry);
                }
            }
            if page_len == 0 {
                break;
            }
            let next_offset = offset.saturating_add(u32::try_from(page_len).unwrap_or(u32::MAX));
            if u64::from(next_offset) >= page.total || page_len < COMPLETION_PAGE_SIZE as usize {
                break;
            }
            offset = next_offset;
        }
        Ok(by_game)
    }

    async fn load_console_index<'a>(
        &self,
        account: &Account,
        console_id: u32,
        console_cache: &'a mut HashMap<u32, GameIndex>,
    ) -> Option<&'a GameIndex> {
        use std::collections::hash_map::Entry;
        match console_cache.entry(console_id) {
            Entry::Occupied(entry) => Some(&*entry.into_mut()),
            Entry::Vacant(slot) => {
                let loaded = self.game_index(account, console_id).await.ok()?;
                Some(&*slot.insert(loaded))
            }
        }
    }

    async fn resolve_batch_game_id(
        &self,
        account: &Account,
        entry: &RomEntry,
        manual_ra_id: Option<u64>,
        console_cache: &mut HashMap<u32, GameIndex>,
    ) -> Option<(u64, Option<u64>)> {
        let explicit = manual_ra_id.filter(|&id| id > 0).or_else(|| {
            entry
                .romm
                .as_ref()
                .and_then(|r| r.ra_id)
                .filter(|&id| id > 0)
        });
        if let Some(ra_id) = explicit {
            let known_total = if let Some(console) = console_for(&entry.system) {
                self.load_console_index(account, console.id, console_cache)
                    .await
                    .and_then(|idx| idx.counts.get(&ra_id).copied())
            } else {
                None
            };
            return Some((ra_id, known_total));
        }

        let console = console_for(&entry.system)?;
        let romm_uninstalled = entry.romm.as_ref().is_some_and(|r| !r.installed);
        let rom_hash = if romm_uninstalled {
            if console.method != hash::Method::Whole {
                return None;
            }
            entry
                .romm
                .as_ref()
                .and_then(|r| r.md5_hash.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)?
        } else {
            let file = entry.discs.first().unwrap_or(&entry.path);
            if file.is_dir() {
                return None;
            }
            self.hash_of(&entry.system, file).await.ok().flatten()?
        };

        let index = self
            .load_console_index(account, console.id, console_cache)
            .await?;
        let gid = index.games.get(&rom_hash).copied()?;
        let known_total = index.counts.get(&gid).copied();
        Some((gid, known_total))
    }

    /// Resolve batch achievement summaries for `entries` using a single
    /// paginated `API_GetUserCompletionProgress` sync rather than N individual
    /// `API_GetGameInfoAndUserProgress` calls.
    ///
    /// Installed PS3/PS4/Xbox 360 games are intentionally omitted so local
    /// RPCS3/shadPS4/Xenia discovery still runs for them during scans.
    pub async fn achievement_summaries_for(
        &self,
        entries: &[(&RomEntry, Option<u64>)],
    ) -> Result<HashMap<String, AchievementSummary>> {
        let Some(account) = self.account.read().clone() else {
            return Ok(HashMap::new());
        };
        if entries.is_empty() {
            return Ok(HashMap::new());
        }

        let completion = self.completion_progress_map(&account).await?;
        let mut console_cache: HashMap<u32, GameIndex> = HashMap::new();
        let mut summaries = HashMap::with_capacity(entries.len());

        for &(entry, manual_ra_id) in entries {
            let romm_uninstalled = entry.romm.as_ref().is_some_and(|r| !r.installed);
            if !romm_uninstalled && super::local::is_local_achievement_system(&entry.system) {
                continue;
            }
            let summary = match self
                .resolve_batch_game_id(&account, entry, manual_ra_id, &mut console_cache)
                .await
            {
                Some((gid, known_total)) => match completion.get(&gid) {
                    Some(progress) => summary_from_completion(progress),
                    None => AchievementSummary {
                        total: usize::try_from(known_total.unwrap_or(0)).unwrap_or(usize::MAX),
                        ..Default::default()
                    },
                },
                None => AchievementSummary::default(),
            };
            summaries.insert(entry.app_name.clone(), summary);
        }

        Ok(summaries)
    }
}
