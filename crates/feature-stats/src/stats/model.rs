//! Session history reduced to local calendar days, plus shared period/status helpers.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Datelike as _, Days, Local, NaiveDate, NaiveDateTime, Timelike as _};
use irori_core::game::PlaytimeRecord;
use irori_core::{GameId, Runner};
use irori_services::{PlayStatus, Session, SessionPrecision, UserData};

pub const PLAYED_DAY_SECONDS: u64 = 60;
const MAX_SPREAD_SECONDS: u64 = 3 * 24 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Played {
    pub day: NaiveDate,
    pub hour: u8,
    pub game: GameId,
    pub seconds: u64,
    pub session_seconds: u64,
    pub is_start: bool,
    pub manual: bool,
    pub precision: SessionPrecision,
}

impl Played {
    /// True when this entry came from a tracked launch with an exact clock timestamp.
    pub fn has_exact_time(&self) -> bool {
        !self.manual && self.precision == SessionPrecision::Exact
    }

    /// True when this entry maps to a specific calendar day (excludes month-only manual logs).
    pub fn has_day(&self) -> bool {
        self.precision != SessionPrecision::Month
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    pub sessions: Vec<Played>,
    pub first_session: HashMap<GameId, NaiveDate>,
    pub last_session: HashMap<GameId, NaiveDate>,
    pub played_days: BTreeSet<NaiveDate>,
}

impl History {
    pub fn new(
        sessions: Vec<Session>,
        start_of: impl Fn(&Session) -> Option<NaiveDateTime>,
    ) -> Self {
        let mut list = Vec::with_capacity(sessions.len());
        for s in sessions {
            if s.crashed {
                continue;
            }
            let Some(game) = game_id(&s.game) else {
                continue;
            };
            if s.manual || s.precision != SessionPrecision::Exact {
                let Some(raw_day) =
                    parse_calendar_date(&s.started).or_else(|| start_of(&s).map(|dt| dt.date()))
                else {
                    continue;
                };
                let day = if s.precision == SessionPrecision::Month {
                    raw_day.with_day(1).unwrap_or(raw_day)
                } else {
                    raw_day
                };
                list.push(Played {
                    day,
                    hour: 0,
                    game,
                    seconds: s.seconds,
                    session_seconds: 0,
                    is_start: false,
                    manual: s.manual,
                    precision: s.precision,
                });
            } else if let Some(start) = start_of(&s) {
                split_session(start, game, s.seconds, &mut list);
            }
        }
        irori_core::util::sort_by_key(&mut list, |p| (p.day, p.hour, !p.is_start));
        let (mut first_session, mut last_session, mut day_seconds): (
            HashMap<GameId, NaiveDate>,
            HashMap<GameId, NaiveDate>,
            BTreeMap<NaiveDate, u64>,
        ) = Default::default();
        for p in &list {
            first_session.entry(p.game.clone()).or_insert(p.day);
            last_session.insert(p.game.clone(), p.day);
            if !p.manual {
                *day_seconds.entry(p.day).or_default() += p.seconds;
            }
        }
        let played_days = day_seconds
            .into_iter()
            .filter(|(_, s)| *s >= PLAYED_DAY_SECONDS)
            .map(|(d, _)| d)
            .collect();
        Self {
            sessions: list,
            first_session,
            last_session,
            played_days,
        }
    }

    pub fn first_day(&self) -> Option<NaiveDate> {
        self.sessions.first().map(|p| p.day)
    }

    pub fn between(&self, start: NaiveDate, end: NaiveDate) -> &[Played] {
        let from = self.sessions.partition_point(|p| p.day < start);
        let to = self.sessions.partition_point(|p| p.day < end);
        &self.sessions[from..to.max(from)]
    }

    pub fn first_played(
        &self,
        id: &GameId,
        playtime: &BTreeMap<String, PlaytimeRecord>,
    ) -> Option<NaiveDate> {
        let recorded = playtime
            .get(&id.key())
            .and_then(|r| r.first_played.as_deref())
            .and_then(rfc3339_day);
        match (self.first_session.get(id).copied(), recorded) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn last_played(
        &self,
        id: &GameId,
        playtime: &BTreeMap<String, PlaytimeRecord>,
    ) -> Option<NaiveDate> {
        let recorded = playtime
            .get(&id.key())
            .and_then(|r| r.last_played.as_deref())
            .and_then(rfc3339_day);
        self.last_session.get(id).copied().max(recorded)
    }
}

fn split_session(start: NaiveDateTime, game: GameId, total_seconds: u64, out: &mut Vec<Played>) {
    if total_seconds == 0 {
        out.push(Played {
            day: start.date(),
            hour: start.hour() as u8,
            game,
            seconds: 0,
            session_seconds: 0,
            is_start: true,
            manual: false,
            precision: SessionPrecision::Exact,
        });
        return;
    }
    let (mut day, mut hour) = (start.date(), start.hour() as u8);
    let mut secs_into_day =
        u64::from(start.hour()) * 3600 + u64::from(start.minute()) * 60 + u64::from(start.second());
    let mut remaining = total_seconds.min(MAX_SPREAD_SECONDS);
    let overflow = total_seconds.saturating_sub(MAX_SPREAD_SECONDS);
    let mut first = true;
    while remaining > 0 {
        let take = remaining.min((24 * 3600u64).saturating_sub(secs_into_day).max(1));
        remaining -= take;
        out.push(Played {
            day,
            hour,
            game: game.clone(),
            seconds: if remaining == 0 {
                take + overflow
            } else {
                take
            },
            session_seconds: if first { total_seconds } else { 0 },
            is_start: first,
            manual: false,
            precision: SessionPrecision::Exact,
        });
        (first, secs_into_day, hour) = (false, 0, 0);
        match day.succ_opt() {
            Some(next) => day = next,
            None => {
                if remaining > 0
                    && let Some(last) = out.last_mut()
                {
                    last.seconds += remaining + overflow;
                }
                break;
            }
        }
    }
}

pub fn parse_calendar_date(started: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(started.get(..10)?, "%Y-%m-%d").ok()
}

pub fn local_start(session: &Session) -> Option<NaiveDateTime> {
    DateTime::parse_from_rfc3339(&session.started)
        .ok()
        .map(|t| t.with_timezone(&Local).naive_local())
}

pub fn rfc3339_day(time: &str) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|t| t.with_timezone(&Local).date_naive())
}

pub fn game_id(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

pub fn current_streak(played: &BTreeSet<NaiveDate>, today: NaiveDate) -> u32 {
    let mut day = if played.contains(&today) {
        today
    } else {
        today.pred_opt().unwrap_or(today)
    };
    let mut run = 0;
    while played.contains(&day) {
        run += 1;
        let Some(d) = day.pred_opt() else { break };
        day = d;
    }
    run
}

pub fn longest_streak(played: &BTreeSet<NaiveDate>, start: NaiveDate, end: NaiveDate) -> u32 {
    let (mut longest, mut run, mut prev): (u32, u32, Option<NaiveDate>) = (0, 0, None);
    for &day in played.range(start..end) {
        run = if prev.is_some_and(|p| p.succ_opt() == Some(day)) {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
        prev = Some(day);
    }
    longest
}

pub fn record_seconds(r: &PlaytimeRecord) -> u64 {
    r.total_minutes * 60 + r.extra_seconds
}

pub fn change_percent(now: u64, previous: Option<u64>) -> Option<i64> {
    let prev = previous.filter(|s| *s > 0)?;
    Some(((now as f64 - prev as f64) / prev as f64 * 100.0).round() as i64)
}

pub fn days_in_year(year: i32) -> u32 {
    if NaiveDate::from_ymd_opt(year, 2, 29).is_some() {
        366
    } else {
        365
    }
}

pub fn estimate_date(today: NaiveDate, days: f64) -> Option<NaiveDate> {
    const MAX_ESTIMATE_DAYS: f64 = (365 * 10) as f64;
    if !days.is_finite() || days > MAX_ESTIMATE_DAYS {
        return None;
    }
    today.checked_add_days(Days::new((days as u64).max(1)))
}

pub fn status_keys(user: &UserData) -> BTreeSet<&String> {
    user.play_status
        .keys()
        .chain(user.status_history.keys())
        .collect()
}

pub fn status_days<'a>(
    user: &'a UserData,
    key: &str,
    status: PlayStatus,
) -> impl Iterator<Item = NaiveDate> + use<'a> {
    let changes = user.status_history.get(key).map_or(&[][..], Vec::as_slice);
    irori_services::play_status::times_set(changes, user.play_status.get(key), status)
        .into_iter()
        .filter_map(rfc3339_day)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    pub(crate) fn session(game: &str, d: &str, minutes: u64) -> Session {
        Session {
            game: game.into(),
            started: format!("{d}T12:00:00Z"),
            seconds: minutes * 60,
            ..Default::default()
        }
    }

    pub(crate) fn manual_day_session(game: &str, d: &str, minutes: u64) -> Session {
        Session {
            game: game.into(),
            started: format!("{d}T12:00:00Z"),
            seconds: minutes * 60,
            manual: true,
            precision: SessionPrecision::Day,
            manual_id: Some(format!("m-day-{game}-{d}-{minutes}")),
            ..Default::default()
        }
    }

    pub(crate) fn manual_month_session(game: &str, ym: &str, minutes: u64) -> Session {
        Session {
            game: game.into(),
            started: format!("{ym}-01T12:00:00Z"),
            seconds: minutes * 60,
            manual: true,
            precision: SessionPrecision::Month,
            manual_id: Some(format!("m-month-{game}-{ym}-{minutes}")),
            ..Default::default()
        }
    }

    /// A session of `minutes` starting at `hour` on `d`.
    pub(crate) fn session_at(game: &str, d: &str, hour: u32, minutes: u64) -> Session {
        Session {
            started: format!("{d}T{hour:02}:00:00Z"),
            ..session(game, d, minutes)
        }
    }

    /// A history whose times are the ones written in the sessions.
    pub(crate) fn history(sessions: Vec<Session>) -> History {
        History::new(sessions, |s| {
            NaiveDateTime::parse_from_str(s.started.get(..19)?, "%Y-%m-%dT%H:%M:%S").ok()
        })
    }

    #[test]
    fn leaves_out_crashes_and_unknown_games_and_sorts_by_day() {
        let mut crash = session("gog:2", "2026-10-02", 1);
        crash.crashed = true;
        let h = history(vec![
            session("gog:1", "2026-10-05", 30),
            session("nonsense", "2026-10-01", 30),
            crash,
            session("legendary:Fowl", "2026-10-03", 10),
            // Too short to count as a played day.
            Session {
                seconds: 20,
                ..session("gog:1", "2026-10-04", 0)
            },
        ]);
        let days: Vec<_> = h.sessions.iter().map(|p| p.day).collect();
        assert_eq!(
            days,
            [day("2026-10-03"), day("2026-10-04"), day("2026-10-05")]
        );
        assert_eq!(h.first_day(), Some(day("2026-10-03")));
        assert_eq!(
            h.first_session[&GameId::new(Runner::Gog, "1")],
            day("2026-10-04")
        );
        assert!(!h.played_days.contains(&day("2026-10-04")));
        assert_eq!(h.between(day("2026-10-04"), day("2026-10-05")).len(), 1);
        assert!(h.between(day("2026-11-01"), day("2026-12-01")).is_empty());
    }

    #[test]
    fn first_play_takes_the_earlier_of_history_and_record() {
        let h = history(vec![session("gog:1", "2026-10-05", 30)]);
        let id = GameId::new(Runner::Gog, "1");
        let mut playtime = BTreeMap::new();
        assert_eq!(h.first_played(&id, &playtime), Some(day("2026-10-05")));
        playtime.insert(
            "gog:1".to_string(),
            PlaytimeRecord {
                first_played: Some("2024-01-02T12:00:00Z".into()),
                ..Default::default()
            },
        );
        // The record's time is read as a local day, like session starts.
        assert_eq!(
            h.first_played(&id, &playtime),
            rfc3339_day("2024-01-02T12:00:00Z")
        );
    }

    #[test]
    fn streaks_count_consecutive_days() {
        let played: BTreeSet<NaiveDate> = [
            "2026-10-01",
            "2026-10-02",
            "2026-10-03",
            "2026-10-04",
            "2026-10-21",
            "2026-10-22",
        ]
        .into_iter()
        .map(day)
        .collect();
        // Today has no play yet, so yesterday's run is still current.
        assert_eq!(current_streak(&played, day("2026-10-23")), 2);
        assert_eq!(current_streak(&played, day("2026-10-25")), 0);
        assert_eq!(
            longest_streak(&played, day("2026-10-01"), day("2026-11-01")),
            4
        );
        assert_eq!(
            longest_streak(&played, day("2026-10-03"), day("2026-10-22")),
            2
        );
    }

    #[test]
    fn midnight_crossing_session_splits_across_days_and_keeps_streak() {
        let s = Session {
            started: "2026-10-03T23:30:00Z".into(),
            seconds: 4 * 3600,
            ..session("gog:1", "2026-10-03", 0)
        };
        let h = history(vec![s]);
        let id = GameId::new(Runner::Gog, "1");
        assert_eq!(h.sessions.len(), 2);
        assert_eq!(h.sessions[0].day, day("2026-10-03"));
        assert_eq!(h.sessions[0].seconds, 30 * 60);
        assert!(h.sessions[0].is_start);
        assert_eq!(h.sessions[0].session_seconds, 4 * 3600);
        assert_eq!(h.sessions[1].day, day("2026-10-04"));
        assert_eq!(h.sessions[1].hour, 0);
        assert_eq!(h.sessions[1].seconds, 210 * 60);
        assert!(!h.sessions[1].is_start);
        assert_eq!(h.sessions[1].session_seconds, 0);
        assert!(h.played_days.contains(&day("2026-10-03")));
        assert!(h.played_days.contains(&day("2026-10-04")));
        assert_eq!(h.last_session.get(&id), Some(&day("2026-10-04")));
        assert_eq!(
            longest_streak(&h.played_days, day("2026-10-01"), day("2026-11-01")),
            2
        );
    }

    #[test]
    fn manual_day_and_month_sessions_do_not_split_or_inflate_streaks() {
        let h = history(vec![
            session("gog:1", "2026-03-10", 60),
            manual_day_session("gog:1", "2026-03-11", 30 * 60),
            manual_day_session("gog:1", "2026-03-12", 120),
            manual_month_session("gog:2", "2026-03", 50 * 60),
        ]);
        // 30h manual day entry stays on 2026-03-11 as a single entry, never spilling across days.
        assert_eq!(h.sessions.len(), 4);
        assert!(h.played_days.contains(&day("2026-03-10")));
        assert!(!h.played_days.contains(&day("2026-03-11")));
        assert!(!h.played_days.contains(&day("2026-03-12")));
        assert!(!h.played_days.contains(&day("2026-03-01")));
        assert_eq!(
            longest_streak(&h.played_days, day("2026-03-01"), day("2026-04-01")),
            1
        );
    }
}
