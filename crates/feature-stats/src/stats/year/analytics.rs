//! Pure local analytics for Year in review: fun comparisons, guess-your-top-3
//! candidates, local badges, genres/player profile, yearly goal, achievements,
//! and screenshots/clips.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike as _, NaiveDate, NaiveDateTime};
use irori_core::GameId;
use irori_services::{AchievementIndex, LibrarySnapshot, ScreenshotIndex, Unlock, UserData};

use super::compute::{Daypart, GameYear, YearReview};
use crate::stats::album::{self, Shot};
use crate::stats::backlog::{self, Pace, Verdict};
use crate::stats::model::{History, game_id};
use crate::stats::period::{Period, Span};

const MAX_GENRES: usize = 6;
const MAX_BADGES: usize = 6;
const MAX_HIGHLIGHT_UNLOCKS: usize = 4;
const MAX_CAPTURES: usize = 6;
const GUESS_CANDIDATES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparisonKind {
    Movies,
    Marathons,
    Books,
    Flights,
    Seasons,
    WorkWeeks,
    Episodes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Comparison {
    pub kind: ComparisonKind,
    pub count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeKind {
    NightOwl,
    EarlyBird,
    Marathoner,
    Streaker,
    Explorer,
    Finisher,
    Loyal,
    WeekendWarrior,
    Multiverse,
    TrophyHunter,
    Shutterbug,
    Dedicated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Badge {
    pub kind: BadgeKind,
    /// Primary metric backing the badge (percent, hours, days, or count).
    pub metric: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenreStat {
    pub name: String,
    pub seconds: u64,
    pub games: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerProfile {
    Roleplayer,
    Strategist,
    ActionHero,
    Explorer,
    Architect,
    Challenger,
    Competitor,
    AllRounder,
}

#[derive(Debug, Clone, PartialEq)]
pub struct YearGoal {
    pub goal: u32,
    pub beaten: u32,
    pub verdict: Option<Verdict>,
    pub pace: Option<Pace>,
    pub games: Vec<GameId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct YearUnlock {
    pub game: GameId,
    pub name: String,
    pub icon: String,
    pub rarity: f32,
    pub points: u32,
    pub hardcore: bool,
    pub day: NaiveDate,
}

#[derive(Debug, Clone, PartialEq)]
pub struct YearAchievements {
    pub unlocked: usize,
    pub games: usize,
    pub points: u64,
    pub perfect_games: usize,
    pub rarest: Option<YearUnlock>,
    pub highlights: Vec<YearUnlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearCaptures {
    pub total: usize,
    pub clips: usize,
    pub games: usize,
    pub top_game: Option<(GameId, usize)>,
    pub highlights: Vec<Shot>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct YearExtras {
    pub comparisons: Vec<Comparison>,
    pub guess_candidates: Vec<GameId>,
    pub badges: Vec<Badge>,
    pub genres: Vec<GenreStat>,
    pub profile: Option<PlayerProfile>,
    pub goal: Option<YearGoal>,
    pub achievements: Option<YearAchievements>,
    pub captures: Option<YearCaptures>,
}

/// Fun comparisons scaled to the player's total playtime seconds.
pub fn compute_comparisons(seconds: u64) -> Vec<Comparison> {
    if seconds < 2700 {
        return Vec::new();
    }
    const UNIT_SPECS: [(ComparisonKind, u64, u64); 6] = [
        (ComparisonKind::Movies, 2 * 3600, 2),
        (ComparisonKind::Marathons, 4 * 3600, 2),
        (ComparisonKind::Books, 6 * 3600, 2),
        (ComparisonKind::Flights, 7 * 3600, 2),
        (ComparisonKind::Seasons, 10 * 3600, 2),
        (ComparisonKind::WorkWeeks, 40 * 3600, 2),
    ];
    let mut list: Vec<Comparison> = UNIT_SPECS
        .into_iter()
        .filter_map(|(kind, unit, min_count)| {
            let count = (seconds + unit / 2) / unit;
            (count >= min_count).then_some(Comparison { kind, count })
        })
        .collect();
    if list.is_empty() {
        let episodes = (seconds / 2700).max(1);
        list.push(Comparison {
            kind: ComparisonKind::Episodes,
            count: episodes,
        });
    }
    // Always lead with Movies when available, then pick up to 3 diverse units.
    if list.len() > 4 {
        let mid_ix = list.len() / 2;
        list = [
            list.first().copied(),
            list.get(1).copied(),
            list.get(mid_ix).copied(),
            list.last().copied(),
        ]
        .into_iter()
        .flatten()
        .collect();
    }
    list
}

/// Deterministic shuffled candidate list for interactive "Guess your top 3".
pub fn guess_candidates(year: i32, games: &[GameYear]) -> Vec<GameId> {
    if games.len() < 4 {
        return Vec::new();
    }
    let mut picked: Vec<GameId> = games
        .iter()
        .take(GUESS_CANDIDATES)
        .map(|g| g.id.clone())
        .collect();
    irori_core::util::sort_by_key(&mut picked, |id| stable_mix(year, &id.key()));
    // Guarantee the shuffled order does not accidentally mirror the real top 3.
    let same_prefix = picked
        .iter()
        .take(3)
        .zip(games.iter().take(3))
        .all(|(a, b)| *a == b.id);
    if same_prefix && picked.len() >= 4 {
        picked.swap(0, 3);
    }
    picked
}

fn stable_mix(year: i32, key: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (year as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for b in key.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h ^ (h >> 33)
}

/// Compute local session-derived extras (comparisons, guess candidates, session badges).
pub fn compute_session_extras(r: &YearReview) -> YearExtras {
    let mut extras = YearExtras {
        comparisons: compute_comparisons(r.seconds),
        guess_candidates: guess_candidates(r.year, &r.games),
        ..Default::default()
    };
    extras.badges = compute_badges(r, None, None);
    extras
}

/// Pre-loaded local library data sources passed into [`compute_library_extras`].
pub struct LibrarySources<'a> {
    pub snapshot: &'a LibrarySnapshot,
    pub user: &'a UserData,
    pub history: &'a History,
    pub dedup_keys: &'a [String],
    pub achievements: Option<&'a AchievementIndex>,
    pub screenshots: Option<&'a ScreenshotIndex>,
    pub today: NaiveDate,
}

/// Enrich a [`YearReview`] off-thread with library genres, yearly goal,
/// achievements, captures, and full local badges.
pub fn compute_library_extras(
    review: &YearReview,
    sources: &LibrarySources<'_>,
    local_time: impl Fn(&str) -> Option<NaiveDateTime> + Copy,
    local_day: impl Fn(i64) -> Option<NaiveDate> + Copy,
) -> YearExtras {
    let (genres, profile) = compute_genres(&review.games, sources.snapshot);
    let goal = compute_goal(
        review.year,
        sources.user,
        sources.history,
        sources.dedup_keys,
        sources.today,
    );
    let achievements = sources
        .achievements
        .and_then(|idx| compute_achievements(idx, review.year, sources.snapshot, local_time));
    let captures = sources.screenshots.and_then(|idx| {
        compute_captures(idx, review.year, sources.snapshot, sources.today, local_day)
    });
    let badges = compute_badges(review, achievements.as_ref(), captures.as_ref());
    YearExtras {
        comparisons: compute_comparisons(review.seconds),
        guess_candidates: guess_candidates(review.year, &review.games),
        badges,
        genres,
        profile,
        goal,
        achievements,
        captures,
    }
}

pub fn compute_badges(
    r: &YearReview,
    achievements: Option<&YearAchievements>,
    captures: Option<&YearCaptures>,
) -> Vec<Badge> {
    if r.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let timed_total: u64 = r.hours.iter().sum();
    let night_secs: u64 = r
        .hours
        .iter()
        .enumerate()
        .filter(|(h, _)| *h >= 22 || *h <= 4)
        .map(|(_, &s)| s)
        .sum();
    let morning_secs: u64 = r
        .hours
        .iter()
        .enumerate()
        .filter(|(h, _)| (5..=11).contains(h))
        .map(|(_, &s)| s)
        .sum();
    if let Some(night_pct) = (night_secs * 100).checked_div(timed_total)
        && let Some(morning_pct) = (morning_secs * 100).checked_div(timed_total)
    {
        if r.daypart() == Some(Daypart::Night) || night_pct >= 28 {
            out.push(Badge {
                kind: BadgeKind::NightOwl,
                metric: night_pct.max(1),
            });
        } else if r.daypart() == Some(Daypart::Morning) || morning_pct >= 25 {
            out.push(Badge {
                kind: BadgeKind::EarlyBird,
                metric: morning_pct.max(1),
            });
        }
    }

    if let Some(long) = &r.longest_session
        && long.seconds >= 3 * 3600
    {
        out.push(Badge {
            kind: BadgeKind::Marathoner,
            metric: long.seconds,
        });
    }
    if let Some(run) = r.longest_streak
        && run.days >= 5
    {
        out.push(Badge {
            kind: BadgeKind::Streaker,
            metric: u64::from(run.days),
        });
    }
    if r.games.len() >= 8 || r.new_games.len() >= 5 {
        out.push(Badge {
            kind: BadgeKind::Explorer,
            metric: r.games.len() as u64,
        });
    }
    if r.beaten.len() >= 2 {
        out.push(Badge {
            kind: BadgeKind::Finisher,
            metric: r.beaten.len() as u64,
        });
    }
    if r.games.len() >= 2
        && let Some(top) = r.games.first()
    {
        let pct = (r.share(top) * 100.).round() as u64;
        if pct >= 40 {
            out.push(Badge {
                kind: BadgeKind::Loyal,
                metric: pct,
            });
        }
    }
    let weekend = r.weekdays.get(5).copied().unwrap_or(0) + r.weekdays.get(6).copied().unwrap_or(0);
    if let Some(weekend_pct) = (weekend * 100).checked_div(timed_total)
        && weekend_pct >= 45
    {
        out.push(Badge {
            kind: BadgeKind::WeekendWarrior,
            metric: weekend_pct,
        });
    }
    let platforms = r.stores.len() + r.systems.len();
    if platforms >= 3 {
        out.push(Badge {
            kind: BadgeKind::Multiverse,
            metric: platforms as u64,
        });
    }
    if let Some(a) = achievements
        && a.unlocked >= 15
    {
        out.push(Badge {
            kind: BadgeKind::TrophyHunter,
            metric: a.unlocked as u64,
        });
    }
    if let Some(c) = captures
        && c.total >= 5
    {
        out.push(Badge {
            kind: BadgeKind::Shutterbug,
            metric: c.total as u64,
        });
    }
    if r.days_played >= 90 {
        out.push(Badge {
            kind: BadgeKind::Dedicated,
            metric: u64::from(r.days_played),
        });
    }
    out.truncate(MAX_BADGES);
    out
}

pub fn compute_genres(
    games: &[GameYear],
    snapshot: &LibrarySnapshot,
) -> (Vec<GenreStat>, Option<PlayerProfile>) {
    let mut map: HashMap<String, (String, u64, u32)> = HashMap::new();
    for g in games {
        let Some(info) = snapshot.get(&g.id) else {
            continue;
        };
        let mut seen: HashSet<String> = HashSet::new();
        for raw in &info.genres {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let norm = trimmed.to_lowercase();
            if !seen.insert(norm.clone()) {
                continue;
            }
            map.entry(norm)
                .and_modify(|(_, secs, count)| {
                    *secs += g.seconds;
                    *count += 1;
                })
                .or_insert_with(|| (trimmed.to_string(), g.seconds, 1));
        }
    }
    let mut stats: Vec<GenreStat> = map
        .into_values()
        .map(|(name, seconds, games)| GenreStat {
            name,
            seconds,
            games,
        })
        .collect();
    irori_core::util::sort_by(&mut stats, |a, b| {
        b.seconds.cmp(&a.seconds).then_with(|| a.name.cmp(&b.name))
    });
    let profile = derive_profile(&stats);
    stats.truncate(MAX_GENRES);
    (stats, profile)
}

fn bucket_for_genre(name: &str) -> Option<PlayerProfile> {
    let low = name.to_lowercase();
    if low.contains("rpg") || low.contains("role") || low.contains("jrpg") || low.contains("crpg") {
        Some(PlayerProfile::Roleplayer)
    } else if low.contains("strategy")
        || low.contains("tactic")
        || low.contains("turn-based")
        || low.contains("puzzle")
        || low.contains("card")
        || low.contains("board")
    {
        Some(PlayerProfile::Strategist)
    } else if low.contains("action")
        || low.contains("shooter")
        || low.contains("fps")
        || low.contains("fighting")
        || low.contains("hack")
        || low.contains("beat")
    {
        Some(PlayerProfile::ActionHero)
    } else if low.contains("sim")
        || low.contains("build")
        || low.contains("manage")
        || low.contains("sandbox")
        || low.contains("tycoon")
    {
        Some(PlayerProfile::Architect)
    } else if low.contains("rogue")
        || low.contains("souls")
        || low.contains("survival")
        || low.contains("horror")
    {
        Some(PlayerProfile::Challenger)
    } else if low.contains("racing")
        || low.contains("sport")
        || low.contains("arcade")
        || low.contains("rhythm")
    {
        Some(PlayerProfile::Competitor)
    } else if low.contains("adventure")
        || low.contains("platform")
        || low.contains("metroidvania")
        || low.contains("open world")
        || low.contains("visual novel")
    {
        Some(PlayerProfile::Explorer)
    } else {
        None
    }
}

fn derive_profile(stats: &[GenreStat]) -> Option<PlayerProfile> {
    if stats.is_empty() {
        return None;
    }
    let mut buckets: BTreeMap<u8, (PlayerProfile, u64)> = BTreeMap::new();
    let mut total = 0u64;
    for g in stats {
        if let Some(p) = bucket_for_genre(&g.name) {
            total += g.seconds;
            buckets
                .entry(p as u8)
                .and_modify(|(_, s)| *s += g.seconds)
                .or_insert((p, g.seconds));
        }
    }
    if buckets.is_empty() || total == 0 {
        return Some(PlayerProfile::AllRounder);
    }
    let (best_profile, best_secs) = buckets
        .into_iter()
        .max_by(|(ka, (_, sa)), (kb, (_, sb))| sa.cmp(sb).then_with(|| kb.cmp(ka)))
        .map_or((PlayerProfile::AllRounder, 0), |(_, v)| v);
    if total > 0 && best_secs * 100 / total < 32 {
        // Count distinct genre buckets via non-zero stats.
        let distinct: HashSet<u8> = stats
            .iter()
            .filter_map(|g| bucket_for_genre(&g.name).map(|p| p as u8))
            .collect();
        if distinct.len() >= 4 {
            return Some(PlayerProfile::AllRounder);
        }
    }
    Some(best_profile)
}

pub fn compute_goal(
    year: i32,
    user: &UserData,
    history: &History,
    dedup_keys: &[String],
    today: NaiveDate,
) -> Option<YearGoal> {
    let b = backlog::compute(
        history,
        user,
        dedup_keys.iter().map(String::as_str),
        year,
        today,
    );
    let goal = b.goal?;
    Some(YearGoal {
        goal,
        beaten: b.beaten.len() as u32,
        verdict: b.verdict,
        pace: b.pace,
        games: b.beaten.into_iter().map(|m| m.id).collect(),
    })
}

pub fn compute_achievements(
    index: &AchievementIndex,
    year: i32,
    snapshot: &LibrarySnapshot,
    local_time: impl Fn(&str) -> Option<NaiveDateTime>,
) -> Option<YearAchievements> {
    let mut unlocks: Vec<YearUnlock> = Vec::new();
    let mut games_with_unlocks: HashSet<GameId> = HashSet::new();
    let mut points = 0u64;
    let mut perfect_games = 0usize;

    for (key, ga) in &index.games {
        let Some(id) = game_id(key).filter(|id| snapshot.get(id).is_some()) else {
            continue;
        };
        let list: &[Unlock] = if ga.history.is_empty() {
            &ga.recent
        } else {
            &ga.history
        };
        let mut hit_year = false;
        for u in list {
            let Some(dt) = local_time(&u.at).filter(|t| t.year() == year) else {
                continue;
            };
            hit_year = true;
            points += u64::from(u.points);
            unlocks.push(YearUnlock {
                game: id.clone(),
                name: u.name.clone(),
                icon: u.icon.clone(),
                rarity: u.rarity,
                points: u.points,
                hardcore: u.hardcore,
                day: dt.date(),
            });
        }
        if hit_year {
            games_with_unlocks.insert(id);
            if !ga.partial && ga.total > 0 && ga.unlocked >= ga.total {
                perfect_games += 1;
            }
        }
    }
    if unlocks.is_empty() {
        return None;
    }
    let rarest = unlocks
        .iter()
        .filter(|u| u.rarity > 0.0)
        .min_by(|a, b| {
            a.rarity
                .total_cmp(&b.rarity)
                .then_with(|| b.day.cmp(&a.day))
        })
        .cloned();
    // Pick up to 4 highlights: rarest ones first (excluding duplicate of rarest if already shown),
    // then newest unlocks.
    let mut highlights = unlocks.clone();
    irori_core::util::sort_by(&mut highlights, |a, b| {
        let ar = if a.rarity > 0.0 { a.rarity } else { 101.0 };
        let br = if b.rarity > 0.0 { b.rarity } else { 101.0 };
        ar.total_cmp(&br)
            .then_with(|| b.day.cmp(&a.day))
            .then_with(|| a.name.cmp(&b.name))
    });
    highlights.truncate(MAX_HIGHLIGHT_UNLOCKS);

    Some(YearAchievements {
        unlocked: unlocks.len(),
        games: games_with_unlocks.len(),
        points,
        perfect_games,
        rarest,
        highlights,
    })
}

pub fn compute_captures(
    index: &ScreenshotIndex,
    year: i32,
    snapshot: &LibrarySnapshot,
    today: NaiveDate,
    local_day: impl Fn(i64) -> Option<NaiveDate>,
) -> Option<YearCaptures> {
    let start = NaiveDate::from_ymd_opt(year, 1, 1)?;
    let period = Period::containing(Span::Year, start, None);
    let album = album::compute(
        index,
        period,
        |id| snapshot.get(id).is_some(),
        local_day,
        today,
    );
    if album.shots.is_empty() {
        return None;
    }
    // Diversify highlights: pick the latest shot from each game first, then fill with latest overall.
    let mut highlights: Vec<Shot> = Vec::with_capacity(MAX_CAPTURES);
    let mut seen_games: HashSet<GameId> = HashSet::new();
    let mut used_paths: HashSet<String> = HashSet::new();
    for s in &album.shots {
        if highlights.len() >= MAX_CAPTURES {
            break;
        }
        if seen_games.insert(s.id.clone()) {
            used_paths.insert(s.url.to_string());
            highlights.push(s.clone());
        }
    }
    for s in &album.shots {
        if highlights.len() >= MAX_CAPTURES {
            break;
        }
        if used_paths.insert(s.url.to_string()) {
            highlights.push(s.clone());
        }
    }
    Some(YearCaptures {
        total: album.shots.len(),
        clips: album.clips(),
        games: album.games.len(),
        top_game: album.games.first().cloned(),
        highlights,
    })
}

#[cfg(test)]
#[path = "analytics_tests.rs"]
mod tests;
