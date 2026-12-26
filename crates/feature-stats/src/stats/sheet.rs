//! Per-game breakdown sheet data over a chosen period.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike as _, Days, Months, NaiveDate, Weekday};
use irori_core::GameId;
use irori_core::game::PlaytimeRecord;
use irori_services::{PlayStatus, StatusChange};

use super::model::{History, record_seconds, rfc3339_day};
use super::period::{Period, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetUnit {
    Day,
    Week,
    Month,
}

impl SheetUnit {
    pub fn of(span: Span) -> Self {
        match span {
            Span::Week | Span::Month => Self::Day,
            Span::Year => Self::Week,
            Span::All => Self::Month,
        }
    }

    pub fn start_of(self, day: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => day,
            Self::Week => day - Days::new(u64::from(day.weekday().num_days_from_monday())),
            Self::Month => day.with_day(1).unwrap_or(day),
        }
    }

    fn next(self, start: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => start + Days::new(1),
            Self::Week => start + Days::new(7),
            Self::Month => start + Months::new(1),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameSheet {
    pub id: GameId,
    pub period: Period,
    pub unit: SheetUnit,
    pub seconds: u64,
    pub total_seconds: u64,
    pub bars: Vec<(NaiveDate, u64)>,
    pub sessions: usize,
    pub average_seconds: u64,
    pub longest_seconds: u64,
    pub days: usize,
    pub usual_hour: Option<u8>,
    pub weekend_share: Option<f32>,
    pub first_played: Option<NaiveDate>,
    pub last_played: Option<NaiveDate>,
    pub changes: Vec<(NaiveDate, Option<PlayStatus>)>,
}

pub fn compute(
    history: &History,
    id: &GameId,
    period: Period,
    playtime: &BTreeMap<String, PlaytimeRecord>,
    changes: &[StatusChange],
    today: NaiveDate,
) -> GameSheet {
    let (end, unit) = (period.end(today), SheetUnit::of(period.span));
    let (mut bars, mut at) = (Vec::new(), unit.start_of(period.start));
    while at < end {
        bars.push((at, 0u64));
        at = unit.next(at);
    }
    let (mut seconds, mut tracked_seconds, mut sessions, mut longest) = (0u64, 0u64, 0usize, 0u64);
    let (mut exact_seconds, mut day_seconds, mut weekend) = (0u64, 0u64, 0u64);
    let (mut by_hour, mut days) = ([0u64; 24], BTreeSet::new());
    let allow_month_only = period.span != Span::Week;
    for p in history
        .between(period.start, end)
        .iter()
        .filter(|p| p.game == *id && (allow_month_only || p.has_day()))
    {
        seconds += p.seconds;
        if !p.manual {
            tracked_seconds += p.seconds;
        }
        if p.is_start && !p.manual {
            sessions += 1;
            longest = longest.max(p.session_seconds);
        }
        if p.has_exact_time() {
            exact_seconds += p.seconds;
            by_hour[usize::from(p.hour.min(23))] += p.seconds;
        }
        if p.has_day() {
            day_seconds += p.seconds;
            if matches!(p.day.weekday(), Weekday::Sat | Weekday::Sun) {
                weekend += p.seconds;
            }
            days.insert(p.day);
        }
        if unit == SheetUnit::Month || p.has_day() {
            let start = unit.start_of(p.day);
            if let Some(bar) = bars.iter_mut().find(|(s, _)| *s == start) {
                bar.1 += p.seconds;
            }
        }
    }
    let session_total: u64 = history
        .sessions
        .iter()
        .filter(|p| p.game == *id)
        .map(|p| p.seconds)
        .sum();
    let record_total = playtime.get(&id.key()).map_or(0, record_seconds);
    let usual_hour = (exact_seconds > 0).then(|| {
        by_hour
            .iter()
            .enumerate()
            .max_by_key(|(h, s)| (**s, std::cmp::Reverse(*h)))
            .map_or(0, |(h, _)| h as u8)
    });
    GameSheet {
        id: id.clone(),
        period,
        unit,
        seconds,
        total_seconds: session_total.max(record_total),
        bars,
        sessions,
        average_seconds: if sessions > 0 {
            tracked_seconds / sessions as u64
        } else {
            0
        },
        longest_seconds: longest,
        days: days.len(),
        usual_hour,
        weekend_share: (day_seconds > 0).then(|| weekend as f32 / day_seconds as f32),
        first_played: history.first_played(id, playtime),
        last_played: history.last_played(id, playtime),
        changes: changes
            .iter()
            .filter_map(|c| Some((rfc3339_day(&c.at)?, c.status)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::model::tests::{day, history, session, session_at};
    use irori_core::Runner;

    #[test]
    fn a_games_month_in_bars_with_its_habits() {
        let h = history(vec![
            // Saturday and Sunday evenings, a Wednesday lunch.
            session_at("gog:1", "2026-10-03", 21, 120),
            session_at("gog:1", "2026-10-04", 21, 60),
            session_at("gog:1", "2026-10-07", 12, 60),
            session_at("gog:1", "2026-09-30", 10, 600),
            session("gog:2", "2026-10-07", 30),
        ]);
        let id = GameId::new(Runner::Gog, "1");
        let period = Period::containing(Span::Month, day("2026-10-15"), None);
        let changes = vec![StatusChange {
            at: "2026-10-07T13:00:00Z".into(),
            status: Some(PlayStatus::Beaten),
        }];
        let s = compute(
            &h,
            &id,
            period,
            &BTreeMap::new(),
            &changes,
            day("2026-10-15"),
        );
        assert_eq!(s.unit, SheetUnit::Day);
        assert_eq!(s.bars.len(), 31);
        assert_eq!(s.bars[2], (day("2026-10-03"), 120 * 60));
        assert_eq!(s.seconds, 240 * 60);
        assert_eq!(s.total_seconds, 840 * 60);
        assert_eq!((s.sessions, s.days), (3, 3));
        assert_eq!(s.average_seconds, 80 * 60);
        assert_eq!(s.longest_seconds, 120 * 60);
        assert_eq!(s.usual_hour, Some(21));
        assert_eq!(s.weekend_share, Some(0.75));
        assert_eq!(s.first_played, Some(day("2026-09-30")));
        assert_eq!(s.last_played, Some(day("2026-10-07")));
        assert_eq!(s.changes.len(), 1);
        assert_eq!(s.changes[0].1, Some(PlayStatus::Beaten));
    }

    #[test]
    fn a_year_is_drawn_by_week_and_an_unplayed_period_has_no_habits() {
        let h = history(vec![session("gog:1", "2026-01-07", 60)]);
        let id = GameId::new(Runner::Gog, "1");
        let year = Period::containing(Span::Year, day("2026-06-01"), None);
        let s = compute(&h, &id, year, &BTreeMap::new(), &[], day("2026-06-01"));
        assert_eq!(s.unit, SheetUnit::Week);
        // The first week starts on the Monday before 1 January.
        assert_eq!(s.bars[0].0, day("2025-12-29"));
        assert_eq!(s.bars[1], (day("2026-01-05"), 3600));
        let week = Period::containing(Span::Week, day("2026-06-01"), None);
        let none = compute(&h, &id, week, &BTreeMap::new(), &[], day("2026-06-01"));
        assert_eq!(
            (none.seconds, none.usual_hour, none.weekend_share),
            (0, None, None)
        );
        assert_eq!(none.bars.len(), 7);
        assert_eq!(none.total_seconds, 3600);
    }
}
