//! Year in review data computed off-thread from local session history.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Datelike as _, Duration, NaiveDate, NaiveDateTime, Timelike as _};
use irori_core::{GameId, Runner};
use irori_services::{PlayStatus, Session, SessionPrecision, UserData};

use super::model::{PLAYED_DAY_SECONDS, change_percent, game_id, parse_calendar_date, rfc3339_day};

pub const COMEBACK_DAYS: i64 = 60;
const MAX_COMEBACKS: usize = 3;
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

#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub longest_session: Option<Timed>,
    pub longest_streak: Option<Run>,
    pub busiest_day: Option<(NaiveDate, u64)>,
    pub comebacks: Vec<Comeback>,
    pub new_games: Vec<GameId>,
    pub beaten: Vec<(GameId, NaiveDate)>,
    pub stores: Vec<(Runner, u64)>,
    pub systems: Vec<(String, u64)>,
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
            totals[ix] += s;
        }
        totals
            .into_iter()
            .enumerate()
            .filter(|(_, s)| *s > 0)
            .max_by_key(|(_, s)| *s)
            .map(|(i, _)| ORDER[i])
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

fn spread(mut at: NaiveDateTime, seconds: u64, hours: &mut [u64; 24], weekdays: &mut [u64; 7]) {
    let mut left = seconds.min(MAX_SPREAD_SECONDS);
    while left > 0 {
        let chunk = left.min(3600 - u64::from(at.minute() * 60 + at.second()));
        hours[at.hour() as usize] += chunk;
        weekdays[at.weekday().num_days_from_monday() as usize] += chunk;
        left -= chunk;
        at += Duration::seconds(chunk as i64);
    }
    let rest = seconds.saturating_sub(MAX_SPREAD_SECONDS);
    if rest > 0 {
        hours[at.hour() as usize] += rest;
        weekdays[at.weekday().num_days_from_monday() as usize] += rest;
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
    let mut by_day: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    let mut tracked_by_day: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    let mut by_game: HashMap<GameId, (u64, u32, BTreeSet<NaiveDate>)> = HashMap::new();
    let mut stores_map: HashMap<Runner, u64> = HashMap::new();
    let mut systems_map: HashMap<String, u64> = HashMap::new();
    let mut tracked_seconds = 0u64;
    let mut tracked_sessions = 0u32;
    let mut longest_session: Option<&Timed> = None;
    for s in &in_year {
        let day = s.start.date();
        months[s.start.month0() as usize] += s.seconds;
        if s.has_exact_time() {
            spread(s.start, s.seconds, &mut hours, &mut weekdays);
            if s.seconds > 0 && longest_session.is_none_or(|l| s.seconds > l.seconds) {
                longest_session = Some(s);
            }
        }
        if s.has_day() {
            *by_day.entry(day).or_default() += s.seconds;
        }
        if !s.manual {
            tracked_seconds += s.seconds;
            tracked_sessions += 1;
            *tracked_by_day.entry(day).or_default() += s.seconds;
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
    let busiest_day = by_day
        .iter()
        .filter(|(_, s)| **s > 0)
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(&d, &s)| (d, s));

    let (mut last_day, mut first_session): (
        HashMap<&GameId, NaiveDate>,
        HashMap<&GameId, NaiveDate>,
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

    YearReview {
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
        longest_session: longest_session.cloned(),
        longest_streak: longest_run(&played_days),
        busiest_day,
        comebacks,
        new_games,
        beaten,
        stores,
        systems,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Story {
    Intro,
    Numbers,
    TopGame,
    TopGames,
    Months,
    Records,
    Rhythm,
    Comebacks,
    NewAndBeaten,
    Stores,
    Summary,
}

pub fn stories(r: &YearReview) -> Vec<Story> {
    if r.is_empty() {
        return Vec::new();
    }
    [
        (Story::Intro, true),
        (Story::Numbers, true),
        (Story::TopGame, !r.games.is_empty()),
        (Story::TopGames, r.games.len() > 1),
        (
            Story::Months,
            r.months.iter().filter(|m| **m > 0).count() > 1,
        ),
        (
            Story::Records,
            r.longest_session.is_some()
                || r.longest_streak.is_some_and(|run| run.days > 1)
                || r.busiest_day.is_some(),
        ),
        (Story::Rhythm, r.daypart().is_some()),
        (Story::Comebacks, !r.comebacks.is_empty()),
        (
            Story::NewAndBeaten,
            !r.new_games.is_empty() || !r.beaten.is_empty(),
        ),
        (Story::Stores, r.stores.len() > 1 || !r.systems.is_empty()),
        (Story::Summary, true),
    ]
    .into_iter()
    .filter_map(|(s, shown)| shown.then_some(s))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::game::PlaytimeRecord;
    use irori_services::PlayStatusRecord;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn play(game: &str, start: &str, minutes: u64) -> Timed {
        Timed {
            game: game_id(game).unwrap(),
            start: at(start),
            seconds: minutes * 60,
            manual: false,
            precision: SessionPrecision::Exact,
        }
    }

    fn gog(app: &str) -> GameId {
        GameId::new(Runner::Gog, app)
    }

    fn history() -> Vec<Timed> {
        let mut list = vec![
            // 2025: one long evening of Hollow Hill.
            play("gog:hill", "2025-03-01 20:00", 120),
            // 2026.
            play("gog:hill", "2026-01-10 21:30", 90),
            play("gog:hill", "2026-01-11 21:00", 60),
            play("gog:hill", "2026-01-12 22:00", 60),
            play("legendary:Fowl", "2026-02-07 09:00", 30),
            play("legendary:Fowl", "2026-06-20 23:30", 240),
            play("emulation:abc", "2026-06-21 14:00", 45),
            play("gog:hill", "2026-11-02 20:00", 30),
        ];
        list.sort_by_key(|t| t.start);
        list
    }

    fn system(id: &GameId) -> Option<String> {
        (id.runner == Runner::Emulation).then(|| "snes".to_string())
    }

    #[test]
    fn reads_sessions_in_local_time_without_crashes() {
        let sessions = vec![
            Session {
                game: "gog:1".into(),
                started: "2026-01-02T10:00:00Z".into(),
                seconds: 60,
                ..Default::default()
            },
            Session {
                game: "gog:2".into(),
                started: "2025-12-31T23:00:00Z".into(),
                seconds: 5,
                crashed: true,
                exit_code: Some(1),
                ..Default::default()
            },
            Session {
                game: "nonsense".into(),
                started: "2026-01-01T10:00:00Z".into(),
                seconds: 60,
                ..Default::default()
            },
        ];
        // Times read as if the user lived at UTC+2.
        let list = timed(sessions, |s| {
            chrono::DateTime::parse_from_rfc3339(s)
                .ok()
                .map(|t| t.naive_utc() + Duration::hours(2))
        });
        assert_eq!(list, [play("gog:1", "2026-01-02 12:00", 1)]);
    }

    #[test]
    fn totals_games_and_shares() {
        let r = compute(&history(), 2026, &UserData::default(), system);
        assert_eq!(r.seconds, (90 + 60 + 60 + 30 + 240 + 45 + 30) * 60);
        assert_eq!(r.sessions, 7);
        assert_eq!(r.days_played, 7);
        assert_eq!(r.previous_seconds, Some(120 * 60));
        assert_eq!(r.change_percent(), Some(363));
        let order: Vec<String> = r.games.iter().map(|g| g.id.key()).collect();
        assert_eq!(order, ["legendary:Fowl", "gog:hill", "emulation:abc"]);
        assert_eq!(r.games[1].sessions, 4);
        assert_eq!(r.games[1].days, 4);
        assert!((r.share(&r.games[1]) - 240. / 555.).abs() < 1e-6);
        assert_eq!(r.months[0], 210 * 60);
        assert_eq!(r.busiest_month(), Some(5));
        assert_eq!(
            r.top_of_month(&history(), 5),
            Some(&game_id("legendary:Fowl").unwrap())
        );
    }

    #[test]
    fn longest_session_streak_and_day() {
        let r = compute(&history(), 2026, &UserData::default(), system);
        assert_eq!(
            r.longest_session,
            Some(play("legendary:Fowl", "2026-06-20 23:30", 240))
        );
        assert_eq!(
            r.longest_streak,
            Some(Run {
                start: day("2026-01-10"),
                days: 3
            })
        );
        // The session crossing midnight counts on the day it started.
        assert_eq!(r.busiest_day, Some((day("2026-06-20"), 240 * 60)));
    }

    #[test]
    fn hours_and_weekdays_follow_the_time_sessions_ran() {
        let r = compute(&history(), 2026, &UserData::default(), system);
        // 23:30 for four hours: half an hour at 23, then 0, 1, 2 and half of 3.
        assert_eq!(r.hours[23], 30 * 60);
        assert_eq!(r.hours[0], 3600);
        assert_eq!(r.hours[3], 30 * 60);
        assert_eq!(r.hours.iter().sum::<u64>(), r.seconds);
        assert_eq!(r.weekdays.iter().sum::<u64>(), r.seconds);
        // Saturday 20 June 23:30 runs into Sunday.
        assert_eq!(r.weekdays[5], (90 + 30 + 30) * 60);
        assert_eq!(r.busiest_weekday(), Some(6));
        assert_eq!(r.daypart(), Some(Daypart::Night));
    }

    #[test]
    fn runaway_sessions_do_not_spread_forever() {
        let mut hours = [0; 24];
        let mut weekdays = [0; 7];
        spread(
            at("2026-01-01 00:00"),
            u64::MAX / 2,
            &mut hours,
            &mut weekdays,
        );
        assert_eq!(hours.iter().sum::<u64>(), u64::MAX / 2);
    }

    #[test]
    fn comebacks_new_games_and_beaten() {
        let mut user = UserData::default();
        user.play_status.insert(
            "legendary:Fowl".into(),
            PlayStatusRecord {
                status: PlayStatus::Beaten,
                since: "2026-06-21T12:00:00Z".into(),
            },
        );
        user.play_status.insert(
            "gog:old".into(),
            PlayStatusRecord {
                status: PlayStatus::Beaten,
                since: "2025-06-21T12:00:00Z".into(),
            },
        );
        // Played before the history began, per its imported record.
        user.playtime.insert(
            "emulation:abc".into(),
            PlaytimeRecord {
                first_played: Some("2024-05-01T12:00:00Z".into()),
                ..Default::default()
            },
        );
        let r = compute(&history(), 2026, &user, system);
        assert_eq!(
            r.comebacks,
            [
                Comeback {
                    id: gog("hill"),
                    rested: (day("2026-01-10") - day("2025-03-01")).num_days() - 1,
                    back: day("2026-01-10"),
                },
                Comeback {
                    id: game_id("legendary:Fowl").unwrap(),
                    rested: (day("2026-06-20") - day("2026-02-07")).num_days() - 1,
                    back: day("2026-06-20"),
                },
            ]
        );
        assert_eq!(r.new_games, [game_id("legendary:Fowl").unwrap()]);
        assert_eq!(
            r.beaten,
            [(game_id("legendary:Fowl").unwrap(), day("2026-06-21"))]
        );
    }

    #[test]
    fn stores_and_systems() {
        let r = compute(&history(), 2026, &UserData::default(), system);
        assert_eq!(
            r.stores,
            [
                (Runner::Legendary, 270 * 60),
                (Runner::Gog, 240 * 60),
                (Runner::Emulation, 45 * 60),
            ]
        );
        assert_eq!(r.systems, [("snes".to_string(), 45 * 60)]);
    }

    #[test]
    fn an_empty_year_has_nothing_to_tell() {
        let r = compute(&history(), 2024, &UserData::default(), system);
        assert!(r.is_empty());
        assert!(r.games.is_empty() && r.longest_session.is_none());
        assert_eq!(r.daypart(), None);
        assert_eq!(r.busiest_month(), None);
    }

    #[test]
    fn stories_skip_what_the_year_has_nothing_for() {
        let r = compute(&history(), 2026, &UserData::default(), system);
        assert_eq!(
            stories(&r),
            [
                Story::Intro,
                Story::Numbers,
                Story::TopGame,
                Story::TopGames,
                Story::Months,
                Story::Records,
                Story::Rhythm,
                Story::Comebacks,
                Story::NewAndBeaten,
                Story::Stores,
                Story::Summary,
            ]
        );
        // One evening of a new game: no ranking, months, comebacks or stores.
        let r = compute(&history(), 2025, &UserData::default(), system);
        assert_eq!(
            stories(&r),
            [
                Story::Intro,
                Story::Numbers,
                Story::TopGame,
                Story::Records,
                Story::Rhythm,
                Story::NewAndBeaten,
                Story::Summary,
            ]
        );
        assert!(stories(&compute(&history(), 2024, &UserData::default(), system)).is_empty());
    }

    #[test]
    fn which_year_opens_and_when_it_is_offered() {
        let years = years(&history());
        assert_eq!(years, [2026, 2025]);
        assert_eq!(default_year(day("2026-12-03"), &years), Some(2026));
        assert_eq!(default_year(day("2026-11-03"), &years), Some(2025));
        assert_eq!(default_year(day("2027-01-03"), &years), Some(2026));
        assert_eq!(default_year(day("2026-05-01"), &[2026]), Some(2026));
        assert_eq!(default_year(day("2026-05-01"), &[]), None);
        assert_eq!(offered_year(day("2026-12-01"), &years), Some(2026));
        assert_eq!(offered_year(day("2027-01-31"), &years), Some(2026));
        assert_eq!(offered_year(day("2026-11-30"), &years), None);
        assert_eq!(offered_year(day("2025-12-24"), &[2026]), None);
    }
}
