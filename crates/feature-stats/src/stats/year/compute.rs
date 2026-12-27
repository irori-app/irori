//! Core Year in review calculations computed off-thread from local session history.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Datelike as _, Duration, NaiveDate, NaiveDateTime, Timelike as _};
use irori_core::{GameId, Runner};
use irori_services::{PlayStatus, Session, SessionPrecision, UserData};

use super::analytics::{YearExtras, compute_session_extras};
use crate::stats::model::{
    PLAYED_DAY_SECONDS, change_percent, game_id, parse_calendar_date, rfc3339_day,
};

pub const COMEBACK_DAYS: i64 = 60;
pub const MIN_BREAK_DAYS: u32 = 3;
const MAX_COMEBACKS: usize = 3;
const MAX_LONGEST_SESSIONS: usize = 5;
const MAX_SPREAD_SECONDS: u64 = 3 * 24 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timed {
    pub game: GameId,
    pub start: NaiveDateTime,
    pub seconds: u64,
    pub manual: bool,
    pub precision: SessionPrecision,
}

impl Timed {
    pub fn has_exact_time(&self) -> bool {
        !self.manual && self.precision == SessionPrecision::Exact
    }

    pub fn has_day(&self) -> bool {
        self.precision != SessionPrecision::Month
    }
}

pub fn timed(sessions: Vec<Session>, local: impl Fn(&str) -> Option<NaiveDateTime>) -> Vec<Timed> {
    let mut list: Vec<Timed> = sessions
        .into_iter()
        .filter(|s| !s.crashed)
        .filter_map(|s| {
            let game = game_id(&s.game)?;
            let start = if s.manual || s.precision != SessionPrecision::Exact {
                let raw = parse_calendar_date(&s.started)
                    .or_else(|| local(&s.started).map(|t| t.date()))?;
                let day = if s.precision == SessionPrecision::Month {
                    raw.with_day(1).unwrap_or(raw)
                } else {
                    raw
                };
                day.and_hms_opt(12, 0, 0)?
            } else {
                local(&s.started)?
            };
            Some(Timed {
                game,
                start,
                seconds: s.seconds,
                manual: s.manual,
                precision: s.precision,
            })
        })
        .collect();
    irori_core::util::sort_by_key(&mut list, |t| t.start);
    list
}

pub fn years(sessions: &[Timed]) -> Vec<i32> {
    let set: BTreeSet<i32> = sessions
        .iter()
        .filter(|s| s.seconds > 0)
        .map(|s| s.start.year())
        .collect();
    set.into_iter().rev().collect()
}

pub fn default_year(today: NaiveDate, years: &[i32]) -> Option<i32> {
    let now = today.year();
    if today.month() == 12 && years.contains(&now) {
        return Some(now);
    }
    years
        .iter()
        .copied()
        .find(|y| *y < now)
        .or_else(|| years.first().copied())
}

pub fn offered_year(today: NaiveDate, years: &[i32]) -> Option<i32> {
    let year = match today.month() {
        12 => today.year(),
        1 => today.year() - 1,
        _ => return None,
    };
    years.contains(&year).then_some(year)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameYear {
    pub id: GameId,
    pub seconds: u64,
    pub sessions: u32,
    pub days: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub start: NaiveDate,
    pub days: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakSpan {
    pub days: u32,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub returned_with: GameId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comeback {
    pub id: GameId,
    pub rested: i64,
    pub back: NaiveDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Daypart {
    Morning,
    Afternoon,
    Evening,
    Night,
}

#[derive(Debug, Clone, PartialEq)]
pub struct YearReview {
    pub year: i32,
    pub seconds: u64,
    /// Seconds from tracked (non-manual) sessions, used for average session duration.
    pub tracked_seconds: u64,
    pub sessions: u32,
    pub days_played: u32,
    pub previous_seconds: Option<u64>,
    pub games: Vec<GameYear>,
    pub months: [u64; 12],
    pub hours: [u64; 24],
    pub weekdays: [u64; 7],
    /// Playtime seconds indexed by `[weekday (0=Mon..6=Sun)][hour (0..23)]`.
    pub heatmap: [[u64; 24]; 7],
    pub longest_session: Option<Timed>,
    /// Up to 5 longest sessions in `year`, longest first.
    pub longest_sessions: Vec<Timed>,
    pub longest_streak: Option<Run>,
    /// Longest gap of unplayed days between two played days inside `year`.
    pub longest_break: Option<BreakSpan>,
    pub busiest_day: Option<(NaiveDate, u64)>,
    pub comebacks: Vec<Comeback>,
    pub new_games: Vec<GameId>,
    pub beaten: Vec<(GameId, NaiveDate)>,
    pub stores: Vec<(Runner, u64)>,
    pub systems: Vec<(String, u64)>,
    pub extras: YearExtras,
}

impl YearReview {
    pub fn is_empty(&self) -> bool {
        self.seconds == 0
    }

    pub fn change_percent(&self) -> Option<i64> {
        change_percent(self.seconds, self.previous_seconds)
    }

    pub fn share(&self, game: &GameYear) -> f32 {
        if self.seconds == 0 {
            0.
        } else {
            game.seconds as f32 / self.seconds as f32
        }
    }

    pub fn busiest_month(&self) -> Option<usize> {
        busiest(&self.months)
    }

    pub fn busiest_weekday(&self) -> Option<usize> {
        busiest(&self.weekdays)
    }

    /// Peak `(weekday, hour, seconds)` slot in the 7x24 heatmap.
    pub fn peak_slot(&self) -> Option<(usize, usize, u64)> {
        let mut best: Option<(usize, usize, u64)> = None;
        for (day, row) in self.heatmap.iter().enumerate() {
            for (hour, &secs) in row.iter().enumerate() {
                if secs > 0 && best.is_none_or(|(_, _, b)| secs > b) {
                    best = Some((day, hour, secs));
                }
            }
        }
        best
    }

    pub fn daypart(&self) -> Option<Daypart> {
        const ORDER: [Daypart; 4] = [
            Daypart::Night,
            Daypart::Morning,
            Daypart::Afternoon,
            Daypart::Evening,
        ];
        let mut totals = [0u64; 4];
        for (h, &s) in self.hours.iter().enumerate() {
            let ix = match h {
                5..=11 => 1,
                12..=16 => 2,
                17..=21 => 3,
                _ => 0,
            };
            if let Some(slot) = totals.get_mut(ix) {
                *slot += s;
            }
        }
        totals
            .into_iter()
            .enumerate()
            .filter(|(_, s)| *s > 0)
            .max_by_key(|(_, s)| *s)
            .and_then(|(i, _)| ORDER.get(i).copied())
    }

    pub fn top_of_month<'a>(&self, sessions: &'a [Timed], month: usize) -> Option<&'a GameId> {
        let mut by_game: HashMap<&GameId, u64> = HashMap::new();
        for s in sessions
            .iter()
            .filter(|s| s.start.year() == self.year && s.start.month0() as usize == month)
        {
            *by_game.entry(&s.game).or_default() += s.seconds;
        }
        by_game
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.key().cmp(&a.0.key())))
            .map(|(id, _)| id)
    }
}

fn busiest(values: &[u64]) -> Option<usize> {
    let max = values.iter().copied().max().filter(|m| *m > 0)?;
    values.iter().position(|v| *v == max)
}

fn add_slot(
    at: NaiveDateTime,
    amount: u64,
    hours: &mut [u64; 24],
    weekdays: &mut [u64; 7],
    heatmap: &mut [[u64; 24]; 7],
) {
    let h = at.hour() as usize;
    let d = at.weekday().num_days_from_monday() as usize;
    if let Some(slot) = hours.get_mut(h) {
        *slot += amount;
    }
    if let Some(slot) = weekdays.get_mut(d) {
        *slot += amount;
    }
    if let Some(slot) = heatmap.get_mut(d).and_then(|row| row.get_mut(h)) {
        *slot += amount;
    }
}

fn spread(
    mut at: NaiveDateTime,
    seconds: u64,
    hours: &mut [u64; 24],
    weekdays: &mut [u64; 7],
    heatmap: &mut [[u64; 24]; 7],
) {
    let mut left = seconds.min(MAX_SPREAD_SECONDS);
    while left > 0 {
        let chunk = left.min(3600 - u64::from(at.minute() * 60 + at.second()));
        add_slot(at, chunk, hours, weekdays, heatmap);
        left -= chunk;
        at += Duration::seconds(chunk as i64);
    }
    let rest = seconds.saturating_sub(MAX_SPREAD_SECONDS);
    if rest > 0 {
        add_slot(at, rest, hours, weekdays, heatmap);
    }
}

fn longest_run(days: &BTreeSet<NaiveDate>) -> Option<Run> {
    let (mut best, mut cur, mut prev): (Option<Run>, Option<Run>, Option<NaiveDate>) =
        (None, None, None);
    for &day in days {
        cur = match (cur, prev) {
            (Some(r), Some(p)) if p.succ_opt() == Some(day) => Some(Run {
                days: r.days + 1,
                ..r
            }),
            _ => Some(Run {
                start: day,
                days: 1,
            }),
        };
        if cur.is_some_and(|c| best.is_none_or(|b| c.days > b.days)) {
            best = cur;
        }
        prev = Some(day);
    }
    best
}

fn longest_break(
    days: &BTreeSet<NaiveDate>,
    day_top_game: &HashMap<NaiveDate, (GameId, u64)>,
) -> Option<BreakSpan> {
    let mut best: Option<BreakSpan> = None;
    let mut prev: Option<NaiveDate> = None;
    for &day in days {
        if let Some(earlier) = prev {
            let gap = ((day - earlier).num_days() - 1).max(0) as u32;
            if gap >= MIN_BREAK_DAYS
                && best.as_ref().is_none_or(|b| gap > b.days)
                && let Some((returned_with, _)) = day_top_game.get(&day)
            {
                best = Some(BreakSpan {
                    days: gap,
                    from: earlier,
                    to: day,
                    returned_with: returned_with.clone(),
                });
            }
        }
        prev = Some(day);
    }
    best
}

fn top_sessions(in_year: &[&Timed]) -> Vec<Timed> {
    let mut sorted: Vec<Timed> = in_year
        .iter()
        .filter(|s| s.has_exact_time() && s.seconds > 0)
        .map(|s| (*s).clone())
        .collect();
    irori_core::util::sort_by(&mut sorted, |a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| a.start.cmp(&b.start))
            .then_with(|| a.game.key().cmp(&b.game.key()))
    });
    sorted.truncate(MAX_LONGEST_SESSIONS);
    sorted
}

fn compute_comebacks<'a>(
    sessions: &'a [Timed],
    year: i32,
) -> (Vec<Comeback>, HashMap<&'a GameId, NaiveDate>) {
    let (mut last_day, mut first_session): (
        HashMap<&'a GameId, NaiveDate>,
        HashMap<&'a GameId, NaiveDate>,
    ) = (HashMap::new(), HashMap::new());
    let mut comebacks: Vec<Comeback> = Vec::new();
    for s in sessions {
        let day = s.start.date();
        first_session.entry(&s.game).or_insert(day);
        if !s.has_day() {
            continue;
        }
        if let Some(prev) = last_day.insert(&s.game, day) {
            let rested = (day - prev).num_days() - 1;
            if day.year() == year && rested >= COMEBACK_DAYS {
                match comebacks.iter_mut().find(|c| c.id == s.game) {
                    Some(c) if c.rested >= rested => {}
                    Some(c) => {
                        c.rested = rested;
                        c.back = day;
                    }
                    None => comebacks.push(Comeback {
                        id: s.game.clone(),
                        rested,
                        back: day,
                    }),
                }
            }
        }
    }
    irori_core::util::sort_by(&mut comebacks, |a, b| {
        b.rested.cmp(&a.rested).then(a.back.cmp(&b.back))
    });
    comebacks.truncate(MAX_COMEBACKS);
    (comebacks, first_session)
}

pub fn compute(
    sessions: &[Timed],
    year: i32,
    user: &UserData,
    system_of: impl Fn(&GameId) -> Option<String>,
) -> YearReview {
    let in_year: Vec<&Timed> = sessions.iter().filter(|s| s.start.year() == year).collect();
    let previous_seconds = Some(
        sessions
            .iter()
            .filter(|s| s.start.year() == year - 1)
            .map(|s| s.seconds)
            .sum::<u64>(),
    )
    .filter(|s| *s > 0);
    let (mut months, mut hours, mut weekdays) = ([0u64; 12], [0u64; 24], [0u64; 7]);
    let mut heatmap = [[0u64; 24]; 7];
    let mut by_day: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    let mut tracked_by_day: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    let mut day_top_game: HashMap<NaiveDate, (GameId, u64)> = HashMap::new();
    let mut by_game: HashMap<GameId, (u64, u32, BTreeSet<NaiveDate>)> = HashMap::new();
    let mut stores_map: HashMap<Runner, u64> = HashMap::new();
    let mut systems_map: HashMap<String, u64> = HashMap::new();
    let mut tracked_seconds = 0u64;
    let mut tracked_sessions = 0u32;

    for s in &in_year {
        let day = s.start.date();
        if let Some(m) = months.get_mut(s.start.month0() as usize) {
            *m += s.seconds;
        }
        if s.has_exact_time() {
            spread(s.start, s.seconds, &mut hours, &mut weekdays, &mut heatmap);
        }
        if s.has_day() {
            *by_day.entry(day).or_default() += s.seconds;
        }
        if !s.manual {
            tracked_seconds += s.seconds;
            tracked_sessions += 1;
            *tracked_by_day.entry(day).or_default() += s.seconds;
            day_top_game
                .entry(day)
                .and_modify(|(best_id, best_secs)| {
                    if s.seconds > *best_secs {
                        *best_id = s.game.clone();
                        *best_secs = s.seconds;
                    }
                })
                .or_insert_with(|| (s.game.clone(), s.seconds));
        }
        let g = by_game.entry(s.game.clone()).or_default();
        g.0 += s.seconds;
        if !s.manual {
            g.1 += 1;
            g.2.insert(day);
        }
        *stores_map.entry(s.game.runner.clone()).or_default() += s.seconds;
    }
    for (id, (seconds, _, _)) in &by_game {
        if let Some(sys) = system_of(id) {
            *systems_map.entry(sys).or_default() += seconds;
        }
    }
    let mut games: Vec<GameYear> = by_game
        .into_iter()
        .map(|(id, (seconds, sessions, days))| GameYear {
            id,
            seconds,
            sessions,
            days: days.len() as u32,
        })
        .collect();
    irori_core::util::sort_by(&mut games, |a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| a.id.key().cmp(&b.id.key()))
    });

    let played_days: BTreeSet<NaiveDate> = tracked_by_day
        .iter()
        .filter(|(_, s)| **s >= PLAYED_DAY_SECONDS)
        .map(|(&d, _)| d)
        .collect();
    let any_days: BTreeSet<NaiveDate> = tracked_by_day
        .iter()
        .filter(|(_, s)| **s > 0)
        .map(|(&d, _)| d)
        .collect();
    let break_days = if played_days.len() >= 2 {
        &played_days
    } else {
        &any_days
    };
    let busiest_day = by_day
        .iter()
        .filter(|(_, s)| **s > 0)
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(&d, &s)| (d, s));
    let longest_sessions = top_sessions(&in_year);
    let longest_session = longest_sessions.first().cloned();
    let (comebacks, first_session) = compute_comebacks(sessions, year);

    let new_games: Vec<GameId> = games
        .iter()
        .filter(|g| first_session.get(&g.id).is_some_and(|d| d.year() == year))
        .filter(|g| {
            user.playtime
                .get(&g.id.key())
                .and_then(|r| r.first_played.as_deref())
                .and_then(rfc3339_day)
                .is_none_or(|d| d.year() >= year)
        })
        .map(|g| g.id.clone())
        .collect();
    let mut beaten: Vec<(GameId, NaiveDate)> = user
        .play_status
        .iter()
        .filter(|(_, r)| r.status == PlayStatus::Beaten)
        .filter_map(|(key, r)| Some((game_id(key)?, rfc3339_day(&r.since)?)))
        .filter(|(_, d)| d.year() == year)
        .collect();
    irori_core::util::sort_by(&mut beaten, |a, b| {
        a.1.cmp(&b.1).then_with(|| a.0.key().cmp(&b.0.key()))
    });
    let mut stores: Vec<(Runner, u64)> = stores_map.into_iter().collect();
    irori_core::util::sort_by(&mut stores, |a, b| {
        b.1.cmp(&a.1).then_with(|| a.0.id().cmp(b.0.id()))
    });
    let mut systems: Vec<(String, u64)> = systems_map.into_iter().collect();
    irori_core::util::sort_by(&mut systems, |a, b| {
        b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0))
    });

    let mut review = YearReview {
        year,
        seconds: in_year.iter().map(|s| s.seconds).sum(),
        tracked_seconds,
        sessions: tracked_sessions,
        days_played: played_days.len() as u32,
        previous_seconds,
        games,
        months,
        hours,
        weekdays,
        heatmap,
        longest_session,
        longest_sessions,
        longest_streak: longest_run(&played_days),
        longest_break: longest_break(break_days, &day_top_game),
        busiest_day,
        comebacks,
        new_games,
        beaten,
        stores,
        systems,
        extras: YearExtras::default(),
    };
    review.extras = compute_session_extras(&review);
    review
}

#[cfg(test)]
#[path = "compute_tests.rs"]
mod tests;
