//! Mapping Game Jolt trophies to Irori's [`Achievement`] model with a
//! short-lived in-memory cache.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use irori_core::Achievement;
use irori_gamejolt_api::TrophiesResponse;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// How long a trophy listing stays cached between calls unless invalidated by
/// [`irori_core::Store<irori_settings_schema::GameSettings>::forget_achievements`].
const CACHE_TTL: Duration = Duration::from_secs(60);
const MAX_CACHE_ENTRIES: usize = 64;

#[derive(Default)]
pub(crate) struct TrophyCache {
    entries: HashMap<String, (Instant, Vec<Achievement>)>,
}

impl TrophyCache {
    pub(crate) fn get(&self, app: &str) -> Option<Vec<Achievement>> {
        let (at, list) = self.entries.get(app)?;
        (at.elapsed() < CACHE_TTL).then(|| list.clone())
    }

    pub(crate) fn insert(&mut self, app: String, list: Vec<Achievement>) {
        self.entries.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        if self.entries.len() >= MAX_CACHE_ENTRIES
            && !self.entries.contains_key(&app)
            && let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest);
        }
        self.entries.insert(app, (Instant::now(), list));
    }

    pub(crate) fn forget(&mut self, app: &str) {
        self.entries.remove(app);
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Convert a Game Jolt millisecond (or second) Unix timestamp to RFC 3339.
pub(crate) fn timestamp_to_rfc3339(ts: u64) -> Option<String> {
    if ts == 0 {
        return None;
    }
    let secs = if ts > 10_000_000_000 {
        (ts / 1000) as i64
    } else {
        ts as i64
    };
    OffsetDateTime::from_unix_timestamp(secs)
        .ok()?
        .format(&Rfc3339)
        .ok()
}

pub(crate) fn map_trophies(resp: &TrophiesResponse) -> Vec<Achievement> {
    let unlocked_by_id: HashMap<u64, Option<String>> = resp
        .achieved
        .iter()
        .map(|u| (u.game_trophy_id, u.logged_on.and_then(timestamp_to_rfc3339)))
        .collect();

    let mut trophies = resp.trophies.clone();
    trophies.sort_by_key(|t| (t.sort, t.difficulty, t.id));

    trophies
        .into_iter()
        .map(|t| {
            let unlocked_entry = unlocked_by_id.get(&t.id);
            let unlocked = unlocked_entry.is_some();
            // If unlocked but Game Jolt omitted logged_on, record an empty-safe
            // timestamp fallback via epoch or let `is_unlocked` remain true.
            let unlocked_at = match unlocked_entry {
                Some(Some(ts)) => Some(ts.clone()),
                Some(None) => Some("1970-01-01T00:00:00Z".to_string()),
                None => None,
            };
            let id = t.id.to_string();
            Achievement {
                partial_catalogue: false,
                id: id.clone(),
                key: id,
                visible: !t.secret || unlocked,
                name: t.title.clone(),
                description: t.description.clone(),
                image_unlocked: t.img_thumbnail.clone(),
                image_locked: t.img_thumbnail.clone(),
                rarity: 0.0,
                rarity_label: t.difficulty_label().to_string(),
                unlocked_at,
                points: u32::try_from(t.experience).unwrap_or(u32::MAX),
                true_points: 0,
                hardcore_unlocked_at: None,
                kind: None,
                source: None,
                progress: None,
                group: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use irori_gamejolt_api::{GameTrophy, UserGameTrophy};

    use super::*;

    #[test]
    fn maps_secret_difficulty_points_and_unlock_timestamps() {
        let resp = TrophiesResponse {
            trophies: vec![
                GameTrophy {
                    id: 1,
                    difficulty: 1,
                    title: "Bronze One".into(),
                    description: "Start".into(),
                    experience: 5,
                    img_thumbnail: "https://m.gjcdn.net/1.jpg".into(),
                    secret: false,
                    visible: true,
                    sort: 1,
                    ..Default::default()
                },
                GameTrophy {
                    id: 2,
                    difficulty: 4,
                    title: "Secret Plat".into(),
                    description: "Hidden".into(),
                    experience: 100,
                    img_thumbnail: "https://m.gjcdn.net/2.jpg".into(),
                    secret: true,
                    visible: true,
                    sort: 2,
                    ..Default::default()
                },
            ],
            achieved: vec![UserGameTrophy {
                id: 10,
                game_id: 99,
                game_trophy_id: 1,
                logged_on: Some(1_700_000_000_000),
            }],
        };

        let list = map_trophies(&resp);
        assert_eq!(list.len(), 2);
        assert!(list[0].is_unlocked());
        assert_eq!(list[0].rarity_label, "Bronze");
        assert_eq!(list[0].points, 5);
        assert_eq!(list[0].unlocked_at.as_deref(), Some("2023-11-14T22:13:20Z"));

        assert!(!list[1].is_unlocked());
        assert!(!list[1].visible);
        assert_eq!(list[1].rarity_label, "Platinum");
        assert_eq!(list[1].points, 100);
    }

    #[test]
    fn trophy_cache_evicts_oldest_and_prunes_expired_entries() {
        let mut cache = TrophyCache::default();
        if let Some(expired_at) = Instant::now().checked_sub(CACHE_TTL + Duration::from_secs(1)) {
            cache
                .entries
                .insert("expired".into(), (expired_at, Vec::new()));
        }
        for i in 0..(MAX_CACHE_ENTRIES + 5) {
            cache.insert(format!("game-{i}"), Vec::new());
        }
        assert!(cache.get("expired").is_none());
        assert_eq!(cache.entries.len(), MAX_CACHE_ENTRIES);
        assert!(
            cache
                .get(&format!("game-{}", MAX_CACHE_ENTRIES + 4))
                .is_some()
        );
    }
}
