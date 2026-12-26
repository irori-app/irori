use super::*;
use crate::stats::year::{Story, stories};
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

fn manual_day(game: &str, d: &str, minutes: u64) -> Timed {
    Timed {
        game: game_id(game).unwrap(),
        start: at(&format!("{d} 12:00")),
        seconds: minutes * 60,
        manual: true,
        precision: SessionPrecision::Day,
    }
}

fn manual_month(game: &str, ym: &str, minutes: u64) -> Timed {
    Timed {
        game: game_id(game).unwrap(),
        start: at(&format!("{ym}-01 12:00")),
        seconds: minutes * 60,
        manual: true,
        precision: SessionPrecision::Month,
    }
}

fn gog(app: &str) -> GameId {
    GameId::new(Runner::Gog, app)
}

fn history() -> Vec<Timed> {
    let mut list = vec![
        play("gog:hill", "2025-03-01 20:00", 120),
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
    let list = timed(sessions, |s| {
        chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|t| t.naive_utc() + Duration::hours(2))
    });
    assert_eq!(list, [play("gog:1", "2026-01-02 12:00", 1)]);
}

#[test]
fn totals_games_heatmap_sessions_and_longest_break() {
    let r = compute(&history(), 2026, &UserData::default(), system);
    assert_eq!(r.seconds, (90 + 60 + 60 + 30 + 240 + 45 + 30) * 60);
    assert_eq!(r.sessions, 7);
    assert_eq!(r.days_played, 7);
    assert_eq!(r.previous_seconds, Some(120 * 60));
    assert_eq!(r.change_percent(), Some(363));
    assert_eq!(r.heatmap.iter().flatten().sum::<u64>(), r.seconds);
    // Sunday 00:00..03:00 from the Saturday 23:30 4-hour session.
    assert_eq!(r.heatmap[5][23], 30 * 60);
    assert_eq!(r.heatmap[6][0], 3600);
    assert_eq!(r.heatmap[6][3], 30 * 60);
    assert!(r.peak_slot().is_some());
    assert_eq!(r.longest_sessions.len(), 5);
    assert_eq!(
        r.longest_sessions[0],
        play("legendary:Fowl", "2026-06-20 23:30", 240)
    );
    assert_eq!(
        r.longest_sessions[1],
        play("gog:hill", "2026-01-10 21:30", 90)
    );
    // Longest break inside 2026: June 21 -> Nov 02 (133 full days away, returned with gog:hill).
    assert_eq!(
        r.longest_break,
        Some(BreakSpan {
            days: 133,
            from: day("2026-06-21"),
            to: day("2026-11-02"),
            returned_with: gog("hill"),
        })
    );
}

#[test]
fn runaway_sessions_do_not_spread_forever() {
    let mut hours = [0; 24];
    let mut weekdays = [0; 7];
    let mut heatmap = [[0; 24]; 7];
    spread(
        at("2026-01-01 00:00"),
        u64::MAX / 2,
        &mut hours,
        &mut weekdays,
        &mut heatmap,
    );
    assert_eq!(hours.iter().sum::<u64>(), u64::MAX / 2);
    assert_eq!(heatmap.iter().flatten().sum::<u64>(), u64::MAX / 2);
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
    user.playtime.insert(
        "emulation:abc".into(),
        PlaytimeRecord {
            first_played: Some("2024-05-01T12:00:00Z".into()),
            ..Default::default()
        },
    );
    let r = compute(&history(), 2026, &user, system);
    assert_eq!(r.comebacks.len(), 2);
    assert_eq!(r.new_games, [game_id("legendary:Fowl").unwrap()]);
    assert_eq!(
        r.beaten,
        [(game_id("legendary:Fowl").unwrap(), day("2026-06-21"))]
    );
}

#[test]
fn stories_skip_what_the_year_has_nothing_for() {
    let r = compute(&history(), 2026, &UserData::default(), system);
    let list = stories(&r);
    assert!(list.contains(&Story::Intro));
    assert!(list.contains(&Story::Comparisons));
    assert!(list.contains(&Story::Heatmap));
    assert!(list.contains(&Story::LongestSessions));
    assert!(list.contains(&Story::LongestBreak));
    assert!(list.contains(&Story::Badges));
    assert!(list.contains(&Story::Summary));
    // Only 3 games played -> no GuessTop3 (needs >= 4).
    assert!(!list.contains(&Story::GuessTop3));

    // Single session year skips Heatmap, LongestSessions, LongestBreak.
    let r25 = compute(&history(), 2025, &UserData::default(), system);
    let list25 = stories(&r25);
    assert!(!list25.contains(&Story::Heatmap));
    assert!(!list25.contains(&Story::LongestSessions));
    assert!(!list25.contains(&Story::LongestBreak));
    assert!(stories(&compute(&history(), 2024, &UserData::default(), system)).is_empty());
}

#[test]
fn which_year_opens_and_when_it_is_offered() {
    let y = years(&history());
    assert_eq!(y, [2026, 2025]);
    assert_eq!(default_year(day("2026-12-03"), &y), Some(2026));
    assert_eq!(default_year(day("2026-11-03"), &y), Some(2025));
    assert_eq!(default_year(day("2027-01-03"), &y), Some(2026));
    assert_eq!(offered_year(day("2026-12-01"), &y), Some(2026));
    assert_eq!(offered_year(day("2027-01-31"), &y), Some(2026));
    assert_eq!(offered_year(day("2026-11-30"), &y), None);
}

#[test]
fn manual_month_and_day_entries_count_in_year_totals_without_inflating_records() {
    let mut list = vec![
        play("gog:tracked", "2026-03-10 20:00", 60),
        manual_day("gog:tracked", "2026-03-11", 120),
        manual_day("gog:tracked", "2026-03-12", 120),
        manual_month("gog:backfill", "2026-04", 50 * 60),
    ];
    list.sort_by_key(|t| t.start);
    let r = compute(&list, 2026, &UserData::default(), system);

    // Totals, monthly bars, games, and stores include all manual entries.
    assert_eq!(r.seconds, (60 + 120 + 120 + 50 * 60) * 60);
    assert_eq!(r.tracked_seconds, 60 * 60);
    assert_eq!(r.months[2], (60 + 120 + 120) * 60);
    assert_eq!(r.months[3], 50 * 3600);
    assert_eq!(r.games[0].id, gog("backfill"));
    assert_eq!(r.games[0].seconds, 50 * 3600);
    assert_eq!(r.stores, vec![(Runner::Gog, r.seconds)]);

    // Streaks, days_played, sessions, heatmap, and longest_session are NOT inflated.
    assert_eq!(r.sessions, 1);
    assert_eq!(r.days_played, 1);
    assert_eq!(
        r.longest_streak,
        Some(Run {
            start: day("2026-03-10"),
            days: 1,
        })
    );
    assert_eq!(r.longest_sessions.len(), 1);
    assert_eq!(
        r.longest_session,
        Some(play("gog:tracked", "2026-03-10 20:00", 60))
    );
    assert_eq!(r.heatmap.iter().flatten().sum::<u64>(), 60 * 60);
    // Busiest day excludes the 50h April month-only entry (picks the 2h March 11 day entry).
    assert_eq!(r.busiest_day, Some((day("2026-03-11"), 120 * 60)));

    // A year containing only month-precision manual entries skips heatmap/rhythm/records.
    let month_only = compute(
        &[
            manual_month("gog:backfill", "2026-01", 20 * 60),
            manual_month("gog:backfill", "2026-02", 30 * 60),
        ],
        2026,
        &UserData::default(),
        system,
    );
    assert_eq!(month_only.seconds, 50 * 3600);
    assert_eq!(month_only.busiest_day, None);
    assert_eq!(month_only.longest_session, None);
    assert_eq!(month_only.longest_streak, None);
    let story_list = stories(&month_only);
    assert!(story_list.contains(&Story::Months));
    assert!(!story_list.contains(&Story::Rhythm));
    assert!(!story_list.contains(&Story::Heatmap));
    assert!(!story_list.contains(&Story::Records));
    assert!(!story_list.contains(&Story::LongestSessions));
}
