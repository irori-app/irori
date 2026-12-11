//! The session history as the stats page reads it: each session reduced to
//! its local calendar day, game and length, with the facts every period
//! needs (first session per game, days played). Built once per change of
//! the history; the overview and backlog are derived from it per period.
//! Pure functions over plain data so they can be unit-tested.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Timelike as _};
use irori_core::game::PlaytimeRecord;
use irori_core::{GameId, Runner};
use irori_services::Session;

/// A day counts as played (and towards a streak) once games ran this long
/// on it.
pub const PLAYED_DAY_SECONDS: u64 = 60;
/// Maximum duration a single session is spread across calendar days when it
/// crosses midnight (matching `year.rs` so runaway timers stay bounded).
const MAX_SPREAD_SECONDS: u64 = 3 * 24 * 3600;

/// One finished session (or one calendar-day slice when a session crosses
/// midnight).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Played {
    /// Local calendar day this slice fell on.
    pub day: NaiveDate,
    /// Local hour (0..=23) this slice started in.
    pub hour: u8,
    pub game: GameId,
    /// Seconds played within `day`.
    pub seconds: u64,
    /// Total length of the originating session when `is_start` is true (`0` on
    /// midnight-continuation slices).
    pub session_seconds: u64,
    /// True only on the slice where the session started, so session counts and
    /// longest-session records never double-count midnight-crossing sessions.
    pub is_start: bool,
}

/// The recorded sessions, oldest first, without crashes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    pub sessions: Vec<Played>,
    /// Day of each game's first recorded session.
    pub first_session: HashMap<GameId, NaiveDate>,
    /// Day of each game's latest recorded session.
    pub last_session: HashMap<GameId, NaiveDate>,
    /// Days with at least [`PLAYED_DAY_SECONDS`] of play.
    pub played_days: BTreeSet<NaiveDate>,
}

impl History {
    /// Build from raw sessions; `start_of` turns a start time into a local
    /// time (sessions whose time does not parse are left out).
    pub fn new(
        sessions: Vec<Session>,
        start_of: impl Fn(&Session) -> Option<NaiveDateTime>,
    ) -> Self {
        let mut list: Vec<Played> = Vec::with_capacity(sessions.len());
        for s in sessions {
            if s.crashed {
                continue;
            }
            let Some(start) = start_of(&s) else {
                continue;
            };
            let Some(game) = game_id(&s.game) else {
                continue;
            };
            split_session(start, game, s.seconds, &mut list);
        }
        irori_core::util::sort_by_key(&mut list, |p| (p.day, p.hour, !p.is_start));
        let mut first_session = HashMap::new();
        let mut last_session = HashMap::new();
        let mut day_seconds: BTreeMap<NaiveDate, u64> = BTreeMap::new();
        for p in &list {
            first_session.entry(p.game.clone()).or_insert(p.day);
            last_session.insert(p.game.clone(), p.day);
            *day_seconds.entry(p.day).or_default() += p.seconds;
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

    /// Day of the first recorded session.
    pub fn first_day(&self) -> Option<NaiveDate> {
        self.sessions.first().map(|p| p.day)
    }

    /// Sessions from `start` up to (not including) `end`.
    pub fn between(&self, start: NaiveDate, end: NaiveDate) -> &[Played] {
        let from = self.sessions.partition_point(|p| p.day < start);
        let to = self.sessions.partition_point(|p| p.day < end);
        &self.sessions[from..to.max(from)]
    }

    /// The day a game was first played: its first recorded session, or the
    /// earlier first play its playtime record knows (imports from Heroic and
    /// time before the history began).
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
}

/// Split a session across local midnight boundaries up to [`MAX_SPREAD_SECONDS`]
/// so overnight play credits both calendar days without inflating session counts.
fn split_session(start: NaiveDateTime, game: GameId, total_seconds: u64, out: &mut Vec<Played>) {
    if total_seconds == 0 {
        out.push(Played {
            day: start.date(),
            hour: start.hour() as u8,
            game,
            seconds: 0,
            session_seconds: 0,
            is_start: true,
        });
        return;
    }
    let mut day = start.date();
    let mut hour = start.hour() as u8;
    let mut secs_into_day =
        u64::from(start.hour()) * 3600 + u64::from(start.minute()) * 60 + u64::from(start.second());
    let mut remaining = total_seconds.min(MAX_SPREAD_SECONDS);
    let overflow = total_seconds.saturating_sub(MAX_SPREAD_SECONDS);
    let mut first = true;
    while remaining > 0 {
        let left_in_day = (24 * 3600u64).saturating_sub(secs_into_day).max(1);
        let take = remaining.min(left_in_day);
        remaining -= take;
        let slice_seconds = if remaining == 0 {
            take + overflow
        } else {
            take
        };
        out.push(Played {
            day,
            hour,
            game: game.clone(),
            seconds: slice_seconds,
            session_seconds: if first { total_seconds } else { 0 },
            is_start: first,
        });
        first = false;
        secs_into_day = 0;
        hour = 0;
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

/// A session's start in local time.
pub fn local_start(session: &Session) -> Option<NaiveDateTime> {
    DateTime::parse_from_rfc3339(&session.started)
        .ok()
        .map(|t| t.with_timezone(&Local).naive_local())
}

/// An RFC 3339 time as a local calendar day.
pub fn rfc3339_day(time: &str) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|t| t.with_timezone(&Local).date_naive())
}

/// The game a `GameId::key()` names.
pub fn game_id(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

/// The run of consecutive played days ending today, or yesterday while
/// today has no play yet (the day is not over).
pub fn current_streak(played: &BTreeSet<NaiveDate>, today: NaiveDate) -> u32 {
    let mut day = if played.contains(&today) {
        today
    } else {
        today.pred_opt().unwrap_or(today)
    };
    let mut run = 0;
    while played.contains(&day) {
        run += 1;
        match day.pred_opt() {
            Some(d) => day = d,
            None => break,
        }
    }
    run
}

/// The longest run of consecutive played days from `start` up to (not
/// including) `end`.
pub fn longest_streak(played: &BTreeSet<NaiveDate>, start: NaiveDate, end: NaiveDate) -> u32 {
    let mut longest = 0;
    let mut run = 0;
    let mut previous: Option<NaiveDate> = None;
    for day in played.range(start..end) {
        run = match previous {
            Some(p) if p.succ_opt() == Some(*day) => run + 1,
            _ => 1,
        };
        longest = longest.max(run);
        previous = Some(*day);
    }
    longest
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
            crashed: false,
            exit_code: None,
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
}
