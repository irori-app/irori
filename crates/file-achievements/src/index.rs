//! Per-game history and totals kept in the local achievements index.
//! All index operations are pure apart from reading the current timestamp.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use irori_core::util::{parse_rfc3339, unix_now};
use irori_core::{Achievement, AchievementKind};
use serde::{Deserialize, Serialize};

use crate::catalogue::Answer;

/// Unlocks kept per game for "recently unlocked" lists.
const RECENT_PER_GAME: usize = 5;

/// One unlocked achievement, as the totals keep it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unlock {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// RFC 3339; empty when the store gave no date.
    pub at: String,
    pub rarity: f32,
    pub points: u32,
    pub hardcore: bool,
}

/// What one game's achievements add up to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameAchievements {
    /// Only some records are known. `total` counts these, not the entire catalogue.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// Local AppID and save profile. None is a store response or a legacy entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    pub total: usize,
    pub unlocked: usize,
    pub hardcore: usize,
    pub points_total: u64,
    pub points_unlocked: u64,
    /// True when the game's progression and win-condition achievements are satisfied.
    #[serde(default)]
    pub beaten: bool,
    /// True when every achievement in the set is unlocked in hardcore mode.
    #[serde(default)]
    pub mastered: bool,
    /// Unix time of the answer.
    pub updated: u64,
    /// Every unlocked id, to tell new unlocks from old ones.
    pub unlocked_ids: BTreeSet<String>,
    /// The latest unlocks, newest first.
    pub recent: Vec<Unlock>,
    /// The rarest unlock.
    pub rarest: Option<Unlock>,
    /// Every unlock ever answered, newest first (undated ones last). Only
    /// grows: see `GameAchievements::keep_history`.
    pub history: Vec<Unlock>,
}

impl GameAchievements {
    pub fn from_list(list: &[Achievement]) -> Self {
        let unlock = |a: &Achievement| Unlock {
            id: a.id.clone(),
            name: a.name.clone(),
            icon: a.image_unlocked.clone(),
            at: a.unlock_time().unwrap_or_default().to_string(),
            rarity: a.rarity,
            points: a.points,
            hardcore: a.hardcore_unlocked_at.is_some(),
        };
        let mut unlocked: Vec<&Achievement> = list.iter().filter(|a| a.is_unlocked()).collect();
        irori_core::util::sort_by_key(&mut unlocked, |a| {
            std::cmp::Reverse(a.unlock_time().and_then(parse_rfc3339))
        });
        let rarest = unlocked
            .iter()
            .filter(|a| a.rarity > 0.0)
            .min_by(|a, b| a.rarity.total_cmp(&b.rarity))
            .map(|a| unlock(a));
        let history: Vec<Unlock> = unlocked.iter().map(|a| unlock(a)).collect();
        let hardcore = list
            .iter()
            .filter(|a| a.hardcore_unlocked_at.is_some())
            .count();
        let has_progression = list
            .iter()
            .any(|a| a.kind == Some(AchievementKind::Progression));
        let has_win = list
            .iter()
            .any(|a| a.kind == Some(AchievementKind::WinCondition));
        let beaten = if has_progression || has_win {
            let all_progression = list
                .iter()
                .filter(|a| a.kind == Some(AchievementKind::Progression))
                .all(Achievement::is_unlocked);
            let any_win = !has_win
                || list
                    .iter()
                    .any(|a| a.kind == Some(AchievementKind::WinCondition) && a.is_unlocked());
            all_progression && any_win
        } else {
            false
        };
        let mastered = !list.is_empty() && hardcore == list.len();
        Self {
            partial: Achievement::partial_list(list),
            identity: None,
            total: list.len(),
            unlocked: unlocked.len(),
            hardcore,
            points_total: list.iter().map(|a| a.points as u64).sum(),
            points_unlocked: unlocked.iter().map(|a| a.points as u64).sum(),
            beaten,
            mastered,
            updated: unix_now(),
            unlocked_ids: unlocked.iter().map(|a| a.id.clone()).collect(),
            recent: history.iter().take(RECENT_PER_GAME).cloned().collect(),
            rarest,
            history,
        }
    }

    pub fn is_perfect(&self) -> bool {
        !self.partial && self.total > 0 && self.unlocked == self.total
    }

    pub fn is_mastered(&self) -> bool {
        !self.partial && (self.mastered || (self.total > 0 && self.hardcore == self.total))
    }

    fn history_key(&self, id: &str) -> String {
        if self.identity.is_some() {
            id.to_ascii_lowercase()
        } else {
            id.to_owned()
        }
    }

    /// Keep what `before` knew that this answer doesn't: unlocks it leaves
    /// out stay in the history (and count as seen), and an unlock keeps the
    /// earliest time either gave it. Names and icons follow this answer.
    pub fn keep_history(&mut self, before: &GameAchievements) {
        // Totals written before the history was kept have only the latest.
        let earlier = if before.history.is_empty() {
            &before.recent
        } else {
            &before.history
        };
        let by_id: HashMap<String, usize> = self
            .history
            .iter()
            .enumerate()
            .map(|(ix, u)| (self.history_key(&u.id), ix))
            .collect();
        for old in earlier {
            match by_id.get(&self.history_key(&old.id)) {
                Some(&ix) => {
                    let now = &mut self.history[ix];
                    let earlier_time = match (parse_rfc3339(&old.at), parse_rfc3339(&now.at)) {
                        (Some(a), Some(b)) => a < b,
                        (Some(_), None) => true,
                        _ => false,
                    };
                    if earlier_time {
                        now.at = old.at.clone();
                    }
                }
                None => self.history.push(old.clone()),
            }
        }
        self.history
            .sort_by_key(|u| std::cmp::Reverse(parse_rfc3339(&u.at).unwrap_or(i64::MIN)));
        self.unlocked_ids
            .extend(before.unlocked_ids.iter().cloned());
        if self.identity.is_some() {
            self.unlocked_ids
                .extend(self.history.iter().map(|u| u.id.to_ascii_lowercase()));
        } else {
            self.unlocked_ids
                .extend(self.history.iter().map(|u| u.id.clone()));
        }
        self.recent = self.history.iter().take(RECENT_PER_GAME).cloned().collect();
    }

    /// The unlocks to count by time: the history, or the latest few in
    /// totals written before it was kept.
    fn dated_unlocks(&self) -> &[Unlock] {
        if self.history.is_empty() {
            &self.recent
        } else {
            &self.history
        }
    }
}

/// Every game's achievements known so far, keyed by [`GameId::key`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AchievementIndex {
    pub games: BTreeMap<String, GameAchievements>,
    /// Inactive histories never contribute to counts or unlock notifications.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub archived: BTreeMap<String, BTreeMap<String, GameAchievements>>,
}

/// Achievements of the whole library.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AchievementTotals {
    /// Games with achievements.
    pub games: usize,
    pub partial_games: usize,
    /// Unlocks from complete sets only, the numerator paired with `total`.
    pub known_unlocked: usize,
    pub total: usize,
    pub unlocked: usize,
    pub hardcore: usize,
    pub perfect: usize,
    pub points: u64,
    /// The latest unlocks across games, newest first, with their game key.
    pub recent: Vec<(String, Unlock)>,
    /// The rarest unlock across games, with its game key.
    pub rarest: Option<(String, Unlock)>,
}

impl AchievementIndex {
    /// Sum up the games `counts` accepts (games still in the library).
    pub fn totals(&self, counts: impl Fn(&str) -> bool, recent: usize) -> AchievementTotals {
        let mut t = AchievementTotals::default();
        let mut all_recent: Vec<(String, Unlock)> = Vec::new();
        for (key, g) in self.games.iter().filter(|(k, g)| g.total > 0 && counts(k)) {
            t.games += 1;
            if g.partial {
                t.partial_games += 1;
            } else {
                t.total += g.total;
                t.known_unlocked += g.unlocked;
            }
            t.unlocked += g.unlocked;
            t.hardcore += g.hardcore;
            t.points += g.points_unlocked;
            t.perfect += g.is_perfect() as usize;
            all_recent.extend(g.recent.iter().map(|u| (key.clone(), u.clone())));
            if let Some(r) = &g.rarest
                && t.rarest.as_ref().is_none_or(|(_, b)| r.rarity < b.rarity)
            {
                t.rarest = Some((key.clone(), r.clone()));
            }
        }
        irori_core::util::sort_by_key(&mut all_recent, |(_, u)| {
            std::cmp::Reverse(parse_rfc3339(&u.at))
        });
        all_recent.truncate(recent);
        t.recent = all_recent;
        t
    }

    /// Unlocks in `[from, until)` (Unix times) across `counts`' games.
    pub fn unlocked_between(&self, counts: impl Fn(&str) -> bool, from: i64, until: i64) -> usize {
        self.games
            .iter()
            .filter(|(k, _)| counts(k))
            .flat_map(|(_, g)| g.dated_unlocks())
            .filter_map(|u| parse_rfc3339(&u.at))
            .filter(|t| (from..until).contains(t))
            .count()
    }
}

/// Achievements of `list` unlocked that `before` didn't have.
pub fn new_unlocks<'a>(before: &GameAchievements, list: &'a [Achievement]) -> Vec<&'a Achievement> {
    list.iter()
        .filter(|a| {
            a.is_unlocked()
                && if before.identity.is_some() {
                    !before.unlocked_ids.contains(&a.id.to_ascii_lowercase())
                } else {
                    !before.unlocked_ids.contains(&a.id)
                }
        })
        .collect()
}

impl AchievementIndex {
    pub fn previous(&self, key: &str, identity: Option<&str>) -> Option<&GameAchievements> {
        self.games
            .get(key)
            .filter(|g| g.identity.as_deref() == identity)
            .or_else(|| self.archived.get(key)?.get(identity.unwrap_or_default()))
    }

    pub fn update(index: &mut Arc<Self>, key: String, mut now: GameAchievements) {
        let active = index.games.get(&key);
        let prior = index.previous(&key, now.identity.as_deref());
        if let Some(old) = prior {
            if now.total == 0 && (old.unlocked > 0 || !old.history.is_empty()) {
                now = old.clone();
            } else {
                now.keep_history(old);
            }
        }
        if let Some(active) = active {
            now.updated = active.updated;
            if &now == active {
                return;
            }
        } else if now.total == 0 {
            return;
        }

        let index = Arc::make_mut(index);
        if let Some(old) = index.games.remove(&key)
            && old.identity != now.identity
        {
            let archived = index.archived.entry(key.clone()).or_default();
            archived.remove(now.identity.as_deref().unwrap_or_default());
            if old.unlocked > 0 || !old.history.is_empty() || !old.unlocked_ids.is_empty() {
                archived.insert(old.identity.clone().unwrap_or_default(), old);
            }
            if archived.is_empty() {
                index.archived.remove(&key);
            }
        }
        if now.total != 0 || !now.history.is_empty() {
            now.updated = unix_now();
            index.games.insert(key, now);
        }
    }
}

impl Answer {
    pub fn entry(&self) -> GameAchievements {
        let mut now = GameAchievements::from_list(&self.list);
        now.partial = self.partial;
        now.identity.clone_from(&self.identity);
        if now.identity.is_some() {
            now.unlocked_ids = now
                .unlocked_ids
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect();
        }
        now
    }
}
