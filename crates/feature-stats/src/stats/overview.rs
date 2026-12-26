//! Overview tab data for one period: headline totals, streaks, stacked chart,
//! ranked games, parallel-play count, and comebacks.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Days, NaiveDate};
use irori_core::GameId;
use irori_core::game::PlaytimeRecord;

use super::model::{History, change_percent, current_streak, game_id, longest_streak};
use super::period::{Period, Span, Unit};

pub const CHART_GAMES: usize = 5;
const COMEBACK_DAYS: i64 = 60;
const PARALLEL_DAYS: usize = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodGame {
    pub id: GameId,
    pub seconds: u64,
    pub sessions: usize,
    pub new: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub start: NaiveDate,
    pub parts: Vec<u64>,
}

impl Bar {
    pub fn total(&self) -> u64 {
        self.parts.iter().sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chart {
    pub unit: Unit,
    pub series: Vec<Option<GameId>>,
    pub bars: Vec<Bar>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Streak {
    Current(u32),
    Longest(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parallel {
    pub count: usize,
    pub games: Vec<GameId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comeback {
    pub id: GameId,
    pub after_days: u32,
    pub day: NaiveDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    pub period: Period,
    pub seconds: u64,
    pub previous_seconds: Option<u64>,
    pub previous_so_far: bool,
    pub days_played: u32,
    pub days: u32,
    pub streak: Streak,
    pub sessions: usize,
    pub games: Vec<PeriodGame>,
    pub chart: Chart,
    /// Seconds from month-precision manual entries excluded from daily bars.
    pub month_only_seconds: u64,
    pub parallel: Option<Parallel>,
    pub comeback: Option<Comeback>,
}

impl Overview {
    pub fn change_percent(&self) -> Option<i64> {
        change_percent(self.seconds, self.previous_seconds)
    }

    pub fn busiest(&self) -> Option<(NaiveDate, u64)> {
        self.chart
            .bars
            .iter()
            .map(|b| (b.start, b.total()))
            .filter(|(_, s)| *s > 0)
            .max_by_key(|(start, s)| (*s, std::cmp::Reverse(*start)))
    }

    pub fn new_games(&self) -> impl Iterator<Item = &PeriodGame> {
        self.games.iter().filter(|g| g.new)
    }
}

pub fn compute(
    history: &History,
    period: Period,
    playtime: &BTreeMap<String, PlaytimeRecord>,
    is_game: impl Fn(&GameId) -> bool,
    today: NaiveDate,
) -> Overview {
    let end = period.end(today);
    let allow_month_only = period.span != Span::Week;
    let sessions: Vec<_> = history
        .between(period.start, end)
        .iter()
        .filter(|p| is_game(&p.game) && (allow_month_only || p.has_day()))
        .collect();
    let mut per_game: HashMap<&GameId, (u64, usize)> = HashMap::new();
    for p in &sessions {
        let e = per_game.entry(&p.game).or_default();
        e.0 += p.seconds;
        e.1 += usize::from(p.is_start);
    }
    let is_new = |id: &GameId| {
        history
            .first_played(id, playtime)
            .is_some_and(|f| f >= period.start)
            && history.first_session.get(id).is_some_and(|d| *d < end)
    };
    let mut games: Vec<PeriodGame> = if period.span == Span::All {
        playtime
            .iter()
            .filter(|(_, r)| r.total_minutes > 0)
            .filter_map(|(k, r)| {
                let id = game_id(k).filter(|id| is_game(id))?;
                let rec = per_game.get(&id).copied().unwrap_or_default();
                Some(PeriodGame {
                    seconds: (r.total_minutes * 60).max(rec.0),
                    sessions: rec.1,
                    new: false,
                    id,
                })
            })
            .collect()
    } else {
        per_game
            .iter()
            .map(|(&id, &(seconds, sessions))| PeriodGame {
                id: id.clone(),
                seconds,
                sessions,
                new: is_new(id),
            })
            .collect()
    };
    irori_core::util::sort_by(&mut games, |a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| a.id.key().cmp(&b.id.key()))
    });

    let recorded: u64 = sessions.iter().map(|p| p.seconds).sum();
    let seconds = if period.span == Span::All {
        games.iter().map(|g| g.seconds).sum::<u64>().max(recorded)
    } else {
        recorded
    };
    let so_far = period.is_current(today);
    let previous_seconds = period.previous().and_then(|before| {
        let first = history.first_day()?;
        let before_end = if so_far {
            (before.start + Days::new(u64::from(period.days_elapsed(today)))).min(before.end(today))
        } else {
            before.end(today)
        };
        (first < before_end).then(|| {
            history
                .between(before.start, before_end)
                .iter()
                .filter(|p| is_game(&p.game) && (allow_month_only || p.has_day()))
                .map(|p| p.seconds)
                .sum()
        })
    });
    let streak = if so_far {
        Streak::Current(current_streak(&history.played_days, today))
    } else {
        Streak::Longest(longest_streak(&history.played_days, period.start, end))
    };
    let unit = period.unit(today);
    let month_only_seconds = if unit == Unit::Day {
        sessions
            .iter()
            .filter(|p| !p.has_day())
            .map(|p| p.seconds)
            .sum()
    } else {
        0
    };
    Overview {
        period,
        seconds,
        previous_seconds,
        previous_so_far: so_far,
        days_played: history.played_days.range(period.start..end).count() as u32,
        days: period.days_elapsed(today),
        streak,
        sessions: sessions.iter().filter(|p| p.is_start).count(),
        chart: chart(&sessions, period, &games, today),
        month_only_seconds,
        parallel: parallel(&sessions, period, &games, today),
        comeback: comeback(history, period, &is_game, today),
        games,
    }
}

fn chart(
    sessions: &[&super::model::Played],
    period: Period,
    games: &[PeriodGame],
    today: NaiveDate,
) -> Chart {
    let unit = period.unit(today);
    let chart_sessions: Vec<_> = sessions
        .iter()
        .copied()
        .filter(|p| unit != Unit::Day || p.has_day())
        .collect();
    let mut seconds: HashMap<&GameId, u64> = HashMap::new();
    for p in &chart_sessions {
        *seconds.entry(&p.game).or_default() += p.seconds;
    }
    let order: HashMap<&GameId, usize> =
        games.iter().enumerate().map(|(i, g)| (&g.id, i)).collect();
    let mut ranked: Vec<(&GameId, u64)> = seconds.into_iter().collect();
    irori_core::util::sort_by_key(&mut ranked, |(id, s)| {
        (std::cmp::Reverse(*s), order.get(id).copied())
    });
    let mut series: Vec<Option<GameId>> = ranked
        .iter()
        .take(CHART_GAMES)
        .map(|(id, _)| Some((*id).clone()))
        .collect();
    if ranked.len() > CHART_GAMES {
        series.push(None);
    }
    let slot: HashMap<&GameId, usize> = ranked
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i.min(CHART_GAMES)))
        .collect();
    let starts = period.bars(today);
    let mut bars: Vec<Bar> = starts
        .iter()
        .map(|&start| Bar {
            start,
            parts: vec![0; series.len()],
        })
        .collect();
    for p in &chart_sessions {
        let bar = starts.partition_point(|s| *s <= p.day).saturating_sub(1);
        if let (Some(bar), Some(&s)) = (bars.get_mut(bar), slot.get(&p.game)) {
            bar.parts[s] += p.seconds;
        }
    }
    Chart { unit, series, bars }
}

fn parallel(
    sessions: &[&super::model::Played],
    period: Period,
    games: &[PeriodGame],
    today: NaiveDate,
) -> Option<Parallel> {
    let end = period.end(today);
    let mut by_day: BTreeMap<NaiveDate, BTreeSet<&GameId>> = BTreeMap::new();
    for p in sessions.iter().filter(|p| p.has_day()) {
        by_day.entry(p.day).or_default().insert(&p.game);
    }
    let mut best: Option<BTreeSet<&GameId>> = None;
    for &day in by_day.keys() {
        let in_window: BTreeSet<&GameId> = by_day
            .range(day..(day + Days::new(PARALLEL_DAYS as u64)).min(end))
            .flat_map(|(_, g)| g.iter().copied())
            .collect();
        if best.as_ref().is_none_or(|b| in_window.len() > b.len()) {
            best = Some(in_window);
        }
    }
    let best = best.filter(|b| b.len() >= 2)?;
    let order: HashMap<&GameId, usize> =
        games.iter().enumerate().map(|(i, g)| (&g.id, i)).collect();
    let mut list: Vec<GameId> = best.into_iter().cloned().collect();
    irori_core::util::sort_by_key(&mut list, |id| order.get(id).copied().unwrap_or(usize::MAX));
    Some(Parallel {
        count: list.len(),
        games: list,
    })
}

fn comeback(
    history: &History,
    period: Period,
    is_game: &impl Fn(&GameId) -> bool,
    today: NaiveDate,
) -> Option<Comeback> {
    let end = period.end(today);
    let (mut last, mut best): (HashMap<&GameId, NaiveDate>, Option<Comeback>) =
        (HashMap::new(), None);
    for p in &history.sessions {
        if p.day >= end {
            break;
        }
        if !is_game(&p.game) || !p.has_day() {
            continue;
        }
        if let Some(before) = last.insert(&p.game, p.day)
            && p.day >= period.start
        {
            let gap = (p.day - before).num_days();
            if gap >= COMEBACK_DAYS && best.as_ref().is_none_or(|b| gap > i64::from(b.after_days)) {
                best = Some(Comeback {
                    id: p.game.clone(),
                    after_days: gap as u32,
                    day: p.day,
                });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::super::model::tests::{
        day, history, manual_day_session, manual_month_session, session,
    };
    use super::*;
    use irori_core::Runner;

    fn id(app: &str) -> GameId {
        GameId::new(Runner::Gog, app)
    }

    fn month(d: &str) -> Period {
        Period::containing(Span::Month, day(d), None)
    }

    #[test]
    fn totals_change_days_and_streak_of_a_month() {
        let h = history(vec![
            session("gog:1", "2026-09-10", 60),
            session("gog:1", "2026-10-01", 30),
            session("gog:2", "2026-10-01", 30),
            session("gog:1", "2026-10-02", 60),
            session("gog:1", "2026-10-03", 30),
            session("gog:1", "2026-10-20", 30),
        ]);
        let today = day("2026-10-21");
        let o = compute(&h, month("2026-10-05"), &BTreeMap::new(), |_| true, today);
        assert_eq!(o.seconds, 180 * 60);
        // October is still going on: compared with September 1–21.
        assert_eq!(o.previous_seconds, Some(3600));
        assert!(o.previous_so_far);
        assert_eq!(o.change_percent(), Some(200));
        assert_eq!((o.days_played, o.days), (4, 21));
        // Yesterday was played, today not yet.
        assert_eq!(o.streak, Streak::Current(1));
        assert_eq!(o.sessions, 5);
        assert_eq!(o.games[0].id, id("1"));
        assert_eq!(o.games[0].sessions, 4);
        // Game 2 is new this month; game 1 was played in September.
        assert!(o.games[1].new && !o.games[0].new);
        assert_eq!(o.busiest(), Some((day("2026-10-01"), 3600)));

        let september = compute(&h, month("2026-09-01"), &BTreeMap::new(), |_| true, today);
        assert_eq!(september.streak, Streak::Longest(1));
        // The history starts in September: August has nothing to compare.
        assert_eq!(september.previous_seconds, None);
        assert!(!september.previous_so_far);
        assert_eq!(september.change_percent(), None);
    }

    #[test]
    fn chart_stacks_the_top_games_and_groups_the_rest() {
        let mut sessions = Vec::new();
        for (ix, app) in ["a", "b", "c", "d", "e", "f", "g"].iter().enumerate() {
            sessions.push(session(&format!("gog:{app}"), "2026-10-02", 70 - ix as u64));
        }
        let h = history(sessions);
        let today = day("2026-10-31");
        let o = compute(&h, month("2026-10-01"), &BTreeMap::new(), |_| true, today);
        assert_eq!(o.chart.unit, Unit::Day);
        assert_eq!(o.chart.bars.len(), 31);
        assert_eq!(o.chart.series.len(), CHART_GAMES + 1);
        assert_eq!(o.chart.series[0], Some(id("a")));
        assert_eq!(o.chart.series[CHART_GAMES], None);
        let second = &o.chart.bars[1];
        assert_eq!(second.parts[0], 70 * 60);
        // "f" and "g" share the last series.
        assert_eq!(second.parts[CHART_GAMES], (65 + 64) * 60);
        assert_eq!(o.chart.bars[0].total(), 0);
    }

    #[test]
    fn year_and_all_time_chart_by_month_and_all_time_counts_records() {
        let h = history(vec![
            session("gog:1", "2026-02-10", 60),
            session("gog:1", "2026-10-10", 60),
        ]);
        let today = day("2026-11-03");
        let year = Period::containing(Span::Year, today, None);
        let o = compute(&h, year, &BTreeMap::new(), |_| true, today);
        assert_eq!(o.chart.bars.len(), 12);
        assert_eq!(o.chart.bars[1].total(), 3600);
        assert_eq!(o.chart.bars[9].total(), 3600);

        let mut playtime = BTreeMap::new();
        playtime.insert(
            "gog:1".to_string(),
            PlaytimeRecord {
                total_minutes: 600,
                ..Default::default()
            },
        );
        playtime.insert(
            "gog:dlc".to_string(),
            PlaytimeRecord {
                total_minutes: 600,
                ..Default::default()
            },
        );
        let all = Period::containing(Span::All, today, h.first_day());
        let o = compute(&h, all, &playtime, |g| g.app_name.as_ref() == "1", today);
        assert_eq!(o.seconds, 600 * 60);
        assert_eq!(o.games.len(), 1);
        assert_eq!(o.games[0].sessions, 2);
        assert_eq!(o.chart.unit, Unit::Month);
        assert_eq!(o.previous_seconds, None);
    }

    #[test]
    fn finds_games_played_side_by_side_and_comebacks() {
        let h = history(vec![
            session("gog:old", "2026-06-01", 60),
            session("gog:a", "2026-10-01", 60),
            session("gog:b", "2026-10-03", 30),
            session("gog:c", "2026-10-07", 10),
            // A week after the first three: never with "a" in one window.
            session("gog:d", "2026-10-20", 10),
            session("gog:old", "2026-10-21", 90),
        ]);
        let today = day("2026-10-31");
        let o = compute(&h, month("2026-10-01"), &BTreeMap::new(), |_| true, today);
        let parallel = o.parallel.clone().unwrap();
        assert_eq!(parallel.count, 3);
        assert_eq!(parallel.games, [id("a"), id("b"), id("c")]);
        assert_eq!(
            o.comeback,
            Some(Comeback {
                id: id("old"),
                after_days: 142,
                day: day("2026-10-21"),
            })
        );
        let new: Vec<_> = o.new_games().map(|g| g.id.clone()).collect();
        assert_eq!(new, [id("a"), id("b"), id("c"), id("d")]);
    }

    #[test]
    fn a_week_without_play_is_empty() {
        let h = history(vec![session("gog:1", "2026-10-01", 60)]);
        let today = day("2026-11-03");
        let week = Period::containing(Span::Week, today, None);
        let o = compute(&h, week, &BTreeMap::new(), |_| true, today);
        assert_eq!((o.seconds, o.sessions), (0, 0));
        assert_eq!(o.chart.bars.len(), 7);
        assert!(o.parallel.is_none() && o.comeback.is_none() && o.busiest().is_none());
        assert_eq!(o.previous_seconds, Some(0));
        assert_eq!(o.change_percent(), None);
    }

    #[test]
    fn non_library_games_are_excluded_in_month_and_week() {
        let h = history(vec![
            session("gog:1", "2026-09-10", 60),
            session("gog:removed", "2026-09-10", 180),
            session("gog:1", "2026-10-05", 45),
            session("gog:removed", "2026-10-05", 120),
        ]);
        let today = day("2026-10-20");
        let o = compute(
            &h,
            month("2026-10-01"),
            &BTreeMap::new(),
            |g| g.app_name.as_ref() == "1",
            today,
        );
        assert_eq!(o.seconds, 45 * 60);
        assert_eq!(o.sessions, 1);
        assert_eq!(o.previous_seconds, Some(60 * 60));
        assert_eq!(o.games.len(), 1);
        assert_eq!(o.games[0].id, id("1"));
        assert_eq!(o.chart.series, vec![Some(id("1"))]);
    }

    #[test]
    fn manual_day_and_month_entries_count_in_totals_without_inflating_streaks_or_day_bars() {
        let h = history(vec![
            session("gog:1", "2026-03-10", 60),
            manual_day_session("gog:1", "2026-03-11", 120),
            manual_month_session("gog:2", "2026-03", 50 * 60),
        ]);
        let today = day("2026-03-20");

        // Month view: total includes tracked + day manual + month manual,
        // but March 1 bar is not spiked and streak/days_played stay at 1.
        let m = compute(&h, month("2026-03-01"), &BTreeMap::new(), |_| true, today);
        assert_eq!(m.seconds, (60 + 120 + 50 * 60) * 60);
        assert_eq!(m.month_only_seconds, 50 * 3600);
        assert_eq!(m.days_played, 1);
        assert_eq!(m.sessions, 1);
        assert_eq!(m.streak, Streak::Current(0));
        assert_eq!(m.chart.bars[0].total(), 0);
        assert_eq!(m.chart.bars[10].total(), 120 * 60);
        assert_eq!(m.busiest(), Some((day("2026-03-11"), 120 * 60)));

        // Year view: month manual entry lands cleanly in the March bar.
        let y = compute(
            &h,
            Period::containing(Span::Year, today, None),
            &BTreeMap::new(),
            |_| true,
            today,
        );
        assert_eq!(y.seconds, (60 + 120 + 50 * 60) * 60);
        assert_eq!(y.month_only_seconds, 0);
        assert_eq!(y.chart.bars[2].total(), (60 + 120 + 50 * 60) * 60);

        // Week touching March 1 excludes the month-only entry.
        let week_on_first = Period::containing(Span::Week, day("2026-03-01"), None);
        let w = compute(&h, week_on_first, &BTreeMap::new(), |_| true, today);
        assert_eq!(w.seconds, 0);
        assert_eq!(w.month_only_seconds, 0);
    }
}
