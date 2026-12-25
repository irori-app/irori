//! Scored period findings, reached/next milestones, and "A year ago" memories.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike as _, Days, Months, NaiveDate, Weekday};
use irori_core::GameId;
use irori_services::{PlayStatus, UserData};

use super::model::{
    History, estimate_date, game_id, longest_streak, record_seconds, status_days, status_keys,
};
use super::overview::Overview;

const PACE_DAYS: u64 = 90;
const COMEBACK_DAYS: u32 = 60;
const MEMORY_DAYS: u64 = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    Comeback {
        game: GameId,
        days_away: u32,
        day: NaiveDate,
    },
    Marathon {
        game: GameId,
        seconds: u64,
        day: NaiveDate,
    },
    Streak {
        days: u32,
    },
    NewFavourite {
        game: GameId,
        seconds: u64,
    },
    BusiestDay {
        day: NaiveDate,
        seconds: u64,
    },
    NightOwl {
        share: f32,
    },
    EarlyBird {
        share: f32,
    },
    Weekends {
        share: f32,
    },
    Devotion {
        game: GameId,
        share: f32,
    },
    Variety {
        games: usize,
    },
    Beaten {
        count: usize,
    },
}

impl Finding {
    pub fn kind(&self) -> &'static str {
        match self {
            Finding::Comeback { .. } => "comeback",
            Finding::Marathon { .. } => "marathon",
            Finding::Streak { .. } => "streak",
            Finding::NewFavourite { .. } => "new_favourite",
            Finding::BusiestDay { .. } => "busiest_day",
            Finding::NightOwl { .. } => "night_owl",
            Finding::EarlyBird { .. } => "early_bird",
            Finding::Weekends { .. } => "weekends",
            Finding::Devotion { .. } => "devotion",
            Finding::Variety { .. } => "variety",
            Finding::Beaten { .. } => "beaten",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    pub finding: Finding,
    pub score: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Metric {
    Hours,
    Games,
    Beaten,
    Days,
}

impl Metric {
    pub const ALL: [Metric; 4] = [Metric::Hours, Metric::Games, Metric::Beaten, Metric::Days];

    fn steps(self) -> &'static [u64] {
        match self {
            Metric::Hours => &[10, 25, 50, 100, 250, 500, 1000, 2500, 5000, 10000],
            Metric::Games => &[5, 10, 25, 50, 100, 250, 500, 1000],
            Metric::Beaten => &[1, 5, 10, 25, 50, 100, 250],
            Metric::Days => &[7, 30, 100, 365, 500, 1000, 2000],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Milestone {
    pub metric: Metric,
    pub value: u64,
    pub day: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NextMilestone {
    pub metric: Metric,
    pub value: u64,
    pub now: u64,
    pub estimate: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Memories {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub games: Vec<(GameId, u64)>,
    pub notes: Vec<(GameId, NaiveDate, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Discoveries {
    pub findings: Vec<Scored>,
    pub reached: Vec<Milestone>,
    pub next: Vec<NextMilestone>,
    pub memories: Option<Memories>,
}

pub fn compute(
    history: &History,
    overview: &Overview,
    user: &UserData,
    is_game: impl Fn(&GameId) -> bool,
    today: NaiveDate,
) -> Discoveries {
    let mut findings = findings(history, overview, user, &is_game, today);
    irori_core::util::sort_by(&mut findings, |a, b| b.score.total_cmp(&a.score));
    let (reached, next) = milestones(history, user, &is_game, today);
    Discoveries {
        findings,
        reached,
        next,
        memories: memories(history, user, &is_game, today),
    }
}

fn findings(
    history: &History,
    o: &Overview,
    user: &UserData,
    is_game: &impl Fn(&GameId) -> bool,
    today: NaiveDate,
) -> Vec<Scored> {
    let (period, end) = (o.period, o.period.end(today));
    let sessions: Vec<_> = history
        .between(period.start, end)
        .iter()
        .filter(|p| is_game(&p.game))
        .collect();
    let mut out = Vec::new();
    let mut push = |finding, score: f32| {
        if score >= 1. {
            out.push(Scored { finding, score });
        }
    };
    if let Some(c) = &o.comeback
        && c.after_days >= COMEBACK_DAYS
    {
        push(
            Finding::Comeback {
                game: c.id.clone(),
                days_away: c.after_days,
                day: c.day,
            },
            1. + c.after_days as f32 / 120.,
        );
    }
    if let Some(longest) = sessions
        .iter()
        .filter(|p| p.is_start && !p.manual)
        .max_by_key(|p| p.session_seconds)
        && longest.session_seconds >= 2 * 3600
    {
        let mut all: Vec<u64> = history
            .sessions
            .iter()
            .filter(|p| p.is_start && !p.manual)
            .map(|p| p.session_seconds)
            .collect();
        all.sort_unstable();
        let median = all.get(all.len() / 2).copied().unwrap_or(0).max(600);
        push(
            Finding::Marathon {
                game: longest.game.clone(),
                seconds: longest.session_seconds,
                day: longest.day,
            },
            longest.session_seconds as f32 / median as f32 / 2.,
        );
    }
    let streak = longest_streak(&history.played_days, period.start, end);
    if streak >= 3 {
        push(Finding::Streak { days: streak }, streak as f32 / 4.);
    }
    if let Some(g) = o.games.iter().find(|g| g.new) {
        push(
            Finding::NewFavourite {
                game: g.id.clone(),
                seconds: g.seconds,
            },
            1. + g.seconds as f32 / o.seconds.max(1) as f32,
        );
    }
    let mut by_day: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    for p in sessions.iter().filter(|p| p.has_day()) {
        *by_day.entry(p.day).or_default() += p.seconds;
    }
    let day_total: u64 = by_day.values().sum();
    if by_day.len() >= 3
        && let Some((&day, &seconds)) = by_day
            .iter()
            .max_by_key(|(d, s)| (**s, std::cmp::Reverse(**d)))
    {
        let average = day_total as f32 / by_day.len() as f32;
        push(
            Finding::BusiestDay { day, seconds },
            seconds as f32 / average.max(1.) / 1.5,
        );
    }
    let exact_total: u64 = sessions
        .iter()
        .filter(|p| p.has_exact_time())
        .map(|p| p.seconds)
        .sum();
    if exact_total >= 3 * 3600 {
        let exact_share = |keep: fn(&super::model::Played) -> bool| {
            sessions
                .iter()
                .filter(|p| p.has_exact_time() && keep(p))
                .map(|p| p.seconds)
                .sum::<u64>() as f32
                / exact_total as f32
        };
        let night = exact_share(|p| p.hour >= 22 || p.hour < 5);
        push(Finding::NightOwl { share: night }, night * 3.);
        let early = exact_share(|p| (5..9).contains(&p.hour));
        push(Finding::EarlyBird { share: early }, early * 4.);
    }
    if day_total >= 3 * 3600 {
        let weekend = sessions
            .iter()
            .filter(|p| p.has_day() && matches!(p.day.weekday(), Weekday::Sat | Weekday::Sun))
            .map(|p| p.seconds)
            .sum::<u64>() as f32
            / day_total as f32;
        push(
            Finding::Weekends { share: weekend },
            (weekend - 2. / 7.).abs() * 3.5,
        );
    }
    if o.seconds >= 3 * 3600
        && o.games.len() >= 2
        && let Some(top) = o.games.first()
    {
        let s = top.seconds as f32 / o.seconds as f32;
        push(
            Finding::Devotion {
                game: top.id.clone(),
                share: s,
            },
            s * 1.6,
        );
    }
    push(
        Finding::Variety {
            games: o.games.len(),
        },
        o.games.len() as f32 / 6.,
    );
    let beaten = status_keys(user)
        .into_iter()
        .filter(|key| status_days(user, key, PlayStatus::Beaten).any(|d| period.contains(d, today)))
        .count();
    if beaten > 0 {
        push(Finding::Beaten { count: beaten }, 1. + beaten as f32 / 2.);
    }
    out
}

fn growth(
    history: &History,
    user: &UserData,
    is_game: &impl Fn(&GameId) -> bool,
    metric: Metric,
) -> (u64, Vec<(NaiveDate, u64)>) {
    match metric {
        Metric::Hours => {
            let (mut by_game, mut by_day): (BTreeMap<String, u64>, BTreeMap<NaiveDate, u64>) =
                Default::default();
            for p in &history.sessions {
                *by_game.entry(p.game.key()).or_default() += p.seconds;
                *by_day.entry(p.day).or_default() += p.seconds;
            }
            let before = user
                .playtime
                .iter()
                .filter(|(k, _)| game_id(k).is_some_and(|id| is_game(&id)))
                .map(|(k, r)| {
                    record_seconds(r).saturating_sub(by_game.get(k).copied().unwrap_or(0))
                })
                .sum();
            (before, by_day.into_iter().collect())
        }
        Metric::Games => {
            let mut keys: BTreeSet<String> = user.playtime.keys().cloned().collect();
            keys.extend(history.first_session.keys().map(GameId::key));
            let (mut before, mut by_day): (u64, BTreeMap<NaiveDate, u64>) = (0, BTreeMap::new());
            for id in keys
                .iter()
                .filter_map(|k| game_id(k))
                .filter(|id| is_game(id))
            {
                let played = user
                    .playtime
                    .get(&id.key())
                    .is_some_and(|r| r.total_minutes > 0 || r.last_played.is_some())
                    || history.first_session.contains_key(&id);
                if played {
                    match history.first_played(&id, &user.playtime) {
                        Some(day) => *by_day.entry(day).or_default() += 1,
                        None => before += 1,
                    }
                }
            }
            (before, by_day.into_iter().collect())
        }
        Metric::Beaten => {
            let mut by_day: BTreeMap<NaiveDate, u64> = BTreeMap::new();
            for key in status_keys(user) {
                if let Some(day) = status_days(user, key, PlayStatus::Beaten).min() {
                    *by_day.entry(day).or_default() += 1;
                }
            }
            (0, by_day.into_iter().collect())
        }
        Metric::Days => (0, history.played_days.iter().map(|&d| (d, 1)).collect()),
    }
}

pub fn milestones(
    history: &History,
    user: &UserData,
    is_game: &impl Fn(&GameId) -> bool,
    today: NaiveDate,
) -> (Vec<Milestone>, Vec<NextMilestone>) {
    let (mut reached, mut next) = (Vec::new(), Vec::new());
    let since = today - Days::new(PACE_DAYS);
    for metric in Metric::ALL {
        let (mut total, days) = growth(history, user, is_game, metric);
        let scale = if metric == Metric::Hours { 3600 } else { 1 };
        let mut recent = 0;
        let mut steps = metric.steps().iter().peekable();
        while let Some(&value) = steps.next_if(|s| total >= **s * scale) {
            reached.push(Milestone {
                metric,
                value,
                day: None,
            });
        }
        for (day, amount) in days {
            total += amount;
            if day > since && day <= today {
                recent += amount;
            }
            while let Some(&value) = steps.next_if(|s| total >= **s * scale) {
                reached.push(Milestone {
                    metric,
                    value,
                    day: Some(day),
                });
            }
        }
        if let Some(&value) = steps.next() {
            let left = (value * scale).saturating_sub(total);
            let estimate = (recent > 0)
                .then(|| {
                    estimate_date(
                        today,
                        (left as f64 * PACE_DAYS as f64 / recent as f64).ceil(),
                    )
                })
                .flatten();
            next.push(NextMilestone {
                metric,
                value,
                now: total / scale,
                estimate,
            });
        }
    }
    irori_core::util::sort_by_key(&mut reached, |m| std::cmp::Reverse(m.day));
    (reached, next)
}

pub fn memories(
    history: &History,
    user: &UserData,
    is_game: &impl Fn(&GameId) -> bool,
    today: NaiveDate,
) -> Option<Memories> {
    let then = today.checked_sub_months(Months::new(12))?;
    let (from, to) = (then - Days::new(MEMORY_DAYS), then + Days::new(MEMORY_DAYS));
    let mut games_map: BTreeMap<GameId, u64> = BTreeMap::new();
    for p in history
        .between(from, to + Days::new(1))
        .iter()
        .filter(|p| is_game(&p.game) && p.has_day())
    {
        *games_map.entry(p.game.clone()).or_default() += p.seconds;
    }
    let mut games: Vec<(GameId, u64)> = games_map.into_iter().collect();
    irori_core::util::sort_by(&mut games, |a, b| {
        b.1.cmp(&a.1).then_with(|| a.0.key().cmp(&b.0.key()))
    });
    let notes: Vec<(GameId, NaiveDate, String)> = irori_services::journal::all(&user.journal)
        .into_iter()
        .filter(|(_, day, _)| (from..=to).contains(day))
        .filter_map(|(key, day, note)| {
            let id = game_id(key).filter(|id| is_game(id))?;
            let words = if note.title.is_empty() {
                note.text.lines().next().unwrap_or_default()
            } else {
                note.title.as_str()
            }
            .trim();
            (!words.is_empty()).then(|| (id, day, words.to_string()))
        })
        .collect();
    (!games.is_empty() || !notes.is_empty()).then_some(Memories {
        from,
        to,
        games,
        notes,
    })
}

#[cfg(test)]
pub fn arranged<'a>(
    findings: &'a [Scored],
    pinned: &[String],
    hidden: &[String],
) -> Vec<&'a Scored> {
    let rank = |f: &Scored| pinned.iter().position(|p| p == f.finding.kind());
    let mut list: Vec<&Scored> = findings
        .iter()
        .filter(|f| !hidden.iter().any(|h| h == f.finding.kind()))
        .collect();
    irori_core::util::sort_by(&mut list, |a, b| match (rank(a), rank(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b.score.total_cmp(&a.score),
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::model::tests::{
        day, history, manual_day_session, manual_month_session, session, session_at,
    };
    use crate::stats::overview;
    use crate::stats::period::{Period, Span};
    use irori_core::Runner;
    use irori_core::game::PlaytimeRecord;
    use irori_services::{PlayStatusRecord, StatusChange};

    fn id(app: &str) -> GameId {
        GameId::new(Runner::Gog, app)
    }

    fn kinds(d: &Discoveries) -> Vec<&'static str> {
        d.findings.iter().map(|f| f.finding.kind()).collect()
    }

    #[test]
    fn a_long_break_ended_leads_the_findings() {
        let today = day("2026-10-25");
        let h = history(vec![
            session_at("gog:1", "2025-06-01", 20, 60),
            session_at("gog:1", "2026-10-10", 23, 300),
            session_at("gog:2", "2026-10-11", 23, 60),
            session_at("gog:2", "2026-10-12", 23, 60),
            session_at("gog:2", "2026-10-13", 23, 60),
        ]);
        let mut user = UserData::default();
        user.status_history.insert(
            "gog:2".into(),
            vec![StatusChange {
                at: "2026-10-13T20:00:00Z".into(),
                status: Some(PlayStatus::Beaten),
            }],
        );
        let period = Period::containing(Span::Month, today, None);
        let o = overview::compute(&h, period, &user.playtime, |_| true, today);
        let d = compute(&h, &o, &user, |_| true, today);
        assert_eq!(kinds(&d)[0], "comeback");
        assert!(matches!(
            d.findings[0].finding,
            Finding::Comeback { days_away, .. } if days_away > 400
        ));
        assert!(kinds(&d).contains(&"streak"));
        assert!(kinds(&d).contains(&"marathon"));
        assert!(kinds(&d).contains(&"night_owl"));
        assert!(kinds(&d).contains(&"beaten"));
        // Pinned kinds lead, hidden ones go.
        let arranged = arranged(&d.findings, &["streak".into()], &["comeback".into()]);
        assert_eq!(arranged[0].finding.kind(), "streak");
        assert!(arranged.iter().all(|f| f.finding.kind() != "comeback"));
    }

    #[test]
    fn milestones_have_days_and_the_next_ones_an_estimate() {
        let today = day("2026-10-25");
        let mut sessions = Vec::new();
        for d in 1..=8 {
            sessions.push(session(
                &format!("gog:{d}"),
                &format!("2026-10-{d:02}"),
                120,
            ));
        }
        let h = history(sessions);
        let mut user = UserData::default();
        // Five hours from before the history.
        user.playtime.insert(
            "gog:1".into(),
            PlaytimeRecord {
                total_minutes: 120 + 300,
                ..Default::default()
            },
        );
        user.play_status.insert(
            "gog:1".into(),
            PlayStatusRecord {
                status: PlayStatus::Beaten,
                since: "2026-10-02T12:00:00Z".into(),
            },
        );
        let (reached, next) = milestones(&h, &user, &|_| true, today);
        let find = |m: Metric, v: u64| reached.iter().find(|r| r.metric == m && r.value == v);
        // 5 h before, then 2 h a day: 10 h on the 3rd.
        assert_eq!(
            find(Metric::Hours, 10).unwrap().day,
            Some(day("2026-10-03"))
        );
        assert_eq!(find(Metric::Games, 5).unwrap().day, Some(day("2026-10-05")));
        assert_eq!(
            find(Metric::Beaten, 1).unwrap().day,
            Some(day("2026-10-02"))
        );
        assert_eq!(find(Metric::Days, 7).unwrap().day, Some(day("2026-10-07")));
        // Newest first.
        assert_eq!(reached[0].day, Some(day("2026-10-07")));
        let hours = next.iter().find(|n| n.metric == Metric::Hours).unwrap();
        assert_eq!((hours.value, hours.now), (25, 21));
        // 16 h in 90 days: 4 h more take 23 days.
        assert_eq!(hours.estimate, Some(day("2026-11-17")));
    }

    #[test]
    fn milestone_estimate_is_omitted_when_pace_is_tiny() {
        let today = day("2026-10-25");
        let mut user = UserData::default();
        // ~8,639 h imported, so the next milestone is 10,000 h (~1,361 h left).
        user.playtime.insert(
            "gog:1".into(),
            PlaytimeRecord {
                total_minutes: 31_099_500 / 60,
                ..Default::default()
            },
        );
        // 3 s of recent play would exceed NaiveDate::MAX; 60 s would land ~20,000 years out.
        for recent_seconds in [3, 60] {
            let h = history(vec![irori_services::Session {
                seconds: recent_seconds,
                ..session("gog:1", "2026-10-20", 0)
            }]);
            let (_, next) = milestones(&h, &user, &|_| true, today);
            let hours = next.iter().find(|n| n.metric == Metric::Hours).unwrap();
            assert_eq!(hours.value, 10_000);
            assert_eq!(hours.estimate, None);
        }
    }

    #[test]
    fn memories_are_the_week_around_a_year_ago() {
        let today = day("2026-10-25");
        let h = history(vec![
            session("gog:1", "2025-10-23", 60),
            session("gog:2", "2025-10-27", 90),
            session("gog:3", "2025-10-30", 60),
        ]);
        let mut user = UserData::default();
        user.journal.entry("gog:1".into()).or_default().insert(
            day("2025-10-24"),
            vec![irori_services::JournalEntry {
                text: "First boss\nand more".into(),
                ..Default::default()
            }],
        );
        let m = memories(&h, &user, &|_| true, today).unwrap();
        assert_eq!(m.games, [(id("2"), 5400), (id("1"), 3600)]);
        assert_eq!(
            m.notes,
            [(id("1"), day("2025-10-24"), "First boss".to_string())]
        );
        assert!(memories(&h, &user, &|_| true, day("2026-06-01")).is_none());
    }

    #[test]
    fn manual_sessions_count_for_hour_milestones_without_creating_fake_findings() {
        let today = day("2026-03-20");
        let h = history(vec![
            manual_month_session("gog:1", "2026-03", 50 * 60),
            manual_day_session("gog:2", "2026-03-10", 8 * 60),
        ]);
        let user = UserData::default();
        let period = Period::containing(Span::Month, today, None);
        let o = overview::compute(&h, period, &user.playtime, |_| true, today);
        let d = compute(&h, &o, &user, |_| true, today);
        let found = kinds(&d);
        assert!(!found.contains(&"marathon"));
        assert!(!found.contains(&"night_owl"));
        assert!(!found.contains(&"early_bird"));
        assert!(!found.contains(&"busiest_day"));
        assert!(!found.contains(&"streak"));
        assert!(
            d.reached
                .iter()
                .any(|m| m.metric == Metric::Hours && m.value == 50)
        );
        // Month-only entry from a year ago does not trigger day-based Memories.
        let h_prev = history(vec![manual_month_session("gog:1", "2025-03", 10 * 60)]);
        assert!(memories(&h_prev, &user, &|_| true, day("2026-03-01")).is_none());
    }
}
