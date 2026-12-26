//! Journeys tab data: per-game play lanes, daily concurrency, days to beat, and pace.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Datelike as _, Days, NaiveDate};
use gpui_kit::SharedString;
use irori_core::GameId;
use irori_services::{PlayStatus, UserData};

use super::model::{History, status_days};
use super::period::{Period, Span};
use super::text;

#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub id: GameId,
    pub days: Vec<(NaiveDate, u64)>,
    pub seconds: u64,
    pub sessions: usize,
    pub started_here: bool,
    pub beaten: Option<NaiveDate>,
    pub abandoned: Option<NaiveDate>,
    pub days_to_beat: Option<u32>,
    pub hours_per_week: f32,
    pub ongoing: bool,
}

impl Lane {
    pub fn first(&self) -> Option<NaiveDate> {
        self.days.first().map(|(d, _)| *d)
    }

    pub fn last(&self) -> Option<NaiveDate> {
        self.days.last().map(|(d, _)| *d)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaneFilter {
    #[default]
    All,
    Beaten,
    Ongoing,
    Abandoned,
    StartedHere,
}

impl LaneFilter {
    pub const ALL: [LaneFilter; 5] = [
        Self::All,
        Self::Beaten,
        Self::Ongoing,
        Self::Abandoned,
        Self::StartedHere,
    ];

    fn keeps(self, lane: &Lane) -> bool {
        match self {
            Self::All => true,
            Self::Beaten => lane.beaten.is_some(),
            Self::Ongoing => lane.ongoing,
            Self::Abandoned => lane.abandoned.is_some(),
            Self::StartedHere => lane.started_here,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaneSort {
    #[default]
    Started,
    Time,
    Recent,
}

impl LaneSort {
    pub const ALL: [LaneSort; 3] = [Self::Started, Self::Time, Self::Recent];
}

#[derive(Debug, Clone, PartialEq)]
pub struct Journeys {
    pub period: Period,
    pub lanes: Vec<Lane>,
    pub at_once: Vec<(NaiveDate, usize)>,
    pub most_at_once: usize,
}

impl Journeys {
    pub fn shown(&self, filter: LaneFilter, sort: LaneSort) -> Vec<usize> {
        let mut list: Vec<usize> = (0..self.lanes.len())
            .filter(|&i| filter.keeps(&self.lanes[i]))
            .collect();
        let key = |ix: &usize| self.lanes[*ix].id.key();
        match sort {
            LaneSort::Started => list.sort_by_key(|ix| (self.lanes[*ix].first(), key(ix))),
            LaneSort::Time => irori_core::util::sort_by_key(&mut list, |ix| {
                (std::cmp::Reverse(self.lanes[*ix].seconds), key(ix))
            }),
            LaneSort::Recent => irori_core::util::sort_by_key(&mut list, |ix| {
                (std::cmp::Reverse(self.lanes[*ix].last()), key(ix))
            }),
        }
        list
    }
}

pub fn shown_period(period: Period) -> Period {
    match period.span {
        Span::Week => Period::containing(Span::Month, period.start, None),
        _ => period,
    }
}

pub fn compute(
    history: &History,
    period: Period,
    user: &UserData,
    is_game: impl Fn(&GameId) -> bool,
    today: NaiveDate,
) -> Journeys {
    let period = shown_period(period);
    let end = period.end(today);
    let mut by_game: HashMap<GameId, (BTreeMap<NaiveDate, u64>, u64, usize)> = HashMap::new();
    let mut games_by_day: BTreeMap<NaiveDate, BTreeSet<&GameId>> = BTreeMap::new();
    for p in history
        .between(period.start, end)
        .iter()
        .filter(|p| is_game(&p.game))
    {
        let (days, total_secs, count) = by_game.entry(p.game.clone()).or_default();
        *total_secs += p.seconds;
        *count += usize::from(p.is_start);
        if p.has_day() {
            *days.entry(p.day).or_default() += p.seconds;
            games_by_day.entry(p.day).or_default().insert(&p.game);
        }
    }
    let mut lanes: Vec<Lane> = by_game
        .into_iter()
        .map(|(id, (days, seconds, sessions))| {
            let key = id.key();
            let last_set = |st| {
                status_days(user, &key, st)
                    .filter(|d| period.contains(*d, today))
                    .max()
            };
            let (beaten, abandoned) = (
                last_set(PlayStatus::Beaten),
                last_set(PlayStatus::Abandoned),
            );
            let first_ever = history.first_played(&id, &user.playtime);
            let first = days.keys().next().copied().unwrap_or(period.start);
            let last = days.keys().next_back().copied().unwrap_or(first);
            let weeks = (((last - first).num_days() + 1) as f32 / 7.).max(1.);
            Lane {
                started_here: first_ever.is_none_or(|d| d >= period.start),
                days_to_beat: beaten
                    .zip(first_ever)
                    .map(|(b, f)| (b - f).num_days().max(0) as u32),
                hours_per_week: seconds as f32 / 3600. / weeks,
                ongoing: !matches!(
                    user.play_status.get(&key).map(|r| r.status),
                    Some(PlayStatus::Beaten | PlayStatus::Abandoned)
                ),
                beaten,
                abandoned,
                seconds,
                sessions,
                days: days.into_iter().collect(),
                id,
            }
        })
        .collect();
    irori_core::util::sort_by_key(&mut lanes, |l| (l.first(), l.id.key()));
    let at_once: Vec<(NaiveDate, usize)> = games_by_day
        .into_iter()
        .map(|(d, g)| (d, g.len()))
        .collect();
    Journeys {
        period,
        most_at_once: at_once.iter().map(|(_, n)| *n).max().unwrap_or(0),
        at_once,
        lanes,
    }
}

pub fn position(period: &Period, day: NaiveDate, today: NaiveDate) -> f32 {
    let length = (period.end(today) - period.start).num_days().max(1) as f32;
    ((day - period.start).num_days() as f32 / length).clamp(0., 1.)
}

pub fn ticks(period: &Period, today: NaiveDate) -> Vec<NaiveDate> {
    let end = period.end(today);
    let years = end.year() - period.start.year();
    let (mut out, mut at) = (Vec::new(), period.start.with_day(1).unwrap_or(period.start));
    while at < end {
        if at >= period.start && (years <= 2 || at.month() == 1) {
            out.push(at);
        }
        at = at + chrono::Months::new(1);
    }
    out
}

/// Positioned axis tick labels `(0.0..=1.0, label)` for the Journeys header.
pub(super) fn axis_ticks(period: &Period, today: NaiveDate) -> Vec<(f32, SharedString)> {
    let end = period.end(today);
    if (end - period.start).num_days().max(1) <= 45 {
        let last_day = (end - Days::new(1)).max(period.start);
        let span = (last_day - period.start).num_days().max(0);
        let fracs: &[f32] = match span {
            0 => &[0.0],
            1..=3 => &[0.0, 1.0],
            4..=10 => &[0.0, 0.5, 1.0],
            _ => &[0.0, 0.25, 0.5, 0.75, 1.0],
        };
        let (mut out, mut prev_day) = (Vec::with_capacity(fracs.len()), None);
        for &frac in fracs {
            let day = (period.start + Days::new((span as f32 * frac).round().max(0.) as u64))
                .min(last_day);
            if prev_day == Some(day) {
                continue;
            }
            prev_day = Some(day);
            out.push((
                if frac >= 1.0 {
                    1.0
                } else {
                    position(period, day, today)
                },
                text::short_date(day),
            ));
        }
        return out;
    }
    let raw = ticks(period, today);
    let years = end.year() - period.start.year();
    let step = if raw.len() > 12 {
        raw.len().div_ceil(10)
    } else {
        1
    };
    raw.into_iter()
        .enumerate()
        .filter(|(ix, _)| ix % step == 0)
        .map(|(_, d)| {
            let label = if years > 2 {
                d.year().to_string().into()
            } else {
                text::month_short(d)
            };
            (position(period, d, today), label)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::model::tests::{day, history, manual_month_session, session};
    use irori_core::Runner;
    use irori_services::{PlayStatusRecord, StatusChange};

    fn id(app: &str) -> GameId {
        GameId::new(Runner::Gog, app)
    }

    #[test]
    fn lanes_mark_starts_beats_and_games_at_once() {
        let h = history(vec![
            session("gog:old", "2026-09-20", 60),
            session("gog:old", "2026-10-02", 60),
            session("gog:old", "2026-10-03", 30),
            session("gog:new", "2026-10-03", 120),
            session("gog:new", "2026-10-03", 60),
            session("gog:new", "2026-10-20", 60),
            session("gog:gone", "2026-10-03", 60),
        ]);
        let mut user = UserData::default();
        user.status_history.insert(
            "gog:new".into(),
            vec![StatusChange {
                at: "2026-10-21T12:00:00Z".into(),
                status: Some(PlayStatus::Beaten),
            }],
        );
        user.play_status.insert(
            "gog:new".into(),
            PlayStatusRecord {
                status: PlayStatus::Beaten,
                since: "2026-10-21T12:00:00Z".into(),
            },
        );
        // A week shows its month.
        let week = Period::containing(Span::Week, day("2026-10-21"), None);
        let j = compute(
            &h,
            week,
            &user,
            |g| g.app_name.as_ref() != "gone",
            day("2026-10-25"),
        );
        assert_eq!(j.period.span, Span::Month);
        assert_eq!(j.lanes.len(), 2);
        let old = &j.lanes[0];
        assert_eq!(old.id, id("old"));
        assert!(!old.started_here && old.ongoing);
        assert_eq!(
            old.days,
            [(day("2026-10-02"), 3600), (day("2026-10-03"), 1800)]
        );
        let new = &j.lanes[1];
        assert!(new.started_here && !new.ongoing);
        assert_eq!(new.sessions, 3);
        assert_eq!(new.beaten, Some(day("2026-10-21")));
        assert_eq!(new.days_to_beat, Some(18));
        // 4 hours over 18 days: 2.57 weeks.
        assert!((new.hours_per_week - 4. / (18. / 7.)).abs() < 0.01);
        assert_eq!(j.most_at_once, 2);
        assert_eq!(j.at_once[1], (day("2026-10-03"), 2));

        assert_eq!(j.shown(LaneFilter::Beaten, LaneSort::Started), [1]);
        assert_eq!(j.shown(LaneFilter::StartedHere, LaneSort::Started), [1]);
        assert_eq!(j.shown(LaneFilter::Ongoing, LaneSort::Started), [0]);
        assert_eq!(j.shown(LaneFilter::All, LaneSort::Time), [1, 0]);
        assert_eq!(j.shown(LaneFilter::All, LaneSort::Recent), [1, 0]);
        assert!(j.shown(LaneFilter::Abandoned, LaneSort::Time).is_empty());
    }

    #[test]
    fn positions_and_ticks_fit_the_period() {
        let today = day("2026-10-25");
        let year = Period::containing(Span::Year, today, None);
        assert_eq!(position(&year, day("2026-01-01"), today), 0.);
        assert!((position(&year, day("2026-07-02"), today) - 0.5).abs() < 0.01);
        assert_eq!(ticks(&year, today).len(), 12);
        let all = Period::containing(Span::All, today, Some(day("2020-03-04")));
        let marks = ticks(&all, today);
        assert!(marks.iter().all(|d| d.month() == 1));
        assert_eq!(marks.first(), Some(&day("2021-01-01")));
    }

    #[test]
    fn month_manual_entries_keep_lane_hours_without_inflating_daily_concurrency() {
        let h = history(vec![
            manual_month_session("gog:a", "2026-03", 10 * 60),
            manual_month_session("gog:b", "2026-03", 5 * 60),
            session("gog:c", "2026-03-01", 60),
        ]);
        let period = Period::containing(Span::Month, day("2026-03-15"), None);
        let j = compute(
            &h,
            period,
            &UserData::default(),
            |_| true,
            day("2026-03-20"),
        );
        assert_eq!(j.lanes.len(), 3);
        assert_eq!(j.most_at_once, 1);
        assert!(
            j.lanes
                .iter()
                .any(|l| l.id == id("a") && l.seconds == 10 * 3600 && l.days.is_empty())
        );
    }
}
