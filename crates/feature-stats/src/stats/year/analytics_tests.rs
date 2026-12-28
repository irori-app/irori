//! Unit tests for Year in review analytics.

use std::sync::Arc;

use super::*;
use crate::stats::year::compute::{Timed, compute};
use irori_core::{GameInfo, Runner};
use irori_services::{GameAchievements, PlayStatus, PlayStatusRecord, Screenshot};

fn at(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn snap(items: Vec<(&str, &str, Vec<&str>)>) -> LibrarySnapshot {
    let games: Vec<Arc<GameInfo>> = items
        .into_iter()
        .map(|(app, title, genres)| {
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: app.into(),
                    title: title.into(),
                    genres: genres.into_iter().map(String::from).collect(),
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let grouped = irori_services::copies::Grouped {
        entries: games,
        others: Vec::new(),
        groups: Vec::new(),
    };
    LibrarySnapshot::new(1, grouped, HashMap::new())
}

#[test]
fn fun_comparisons_scale_cleanly_from_short_to_long_years() {
    assert!(compute_comparisons(1200).is_empty());
    let short = compute_comparisons(3600);
    assert_eq!(short.len(), 1);
    assert_eq!(short[0].kind, ComparisonKind::Episodes);

    // 412 hours = 206 movies back to back (matches issue #860 example).
    let rich = compute_comparisons(412 * 3600);
    assert_eq!(
        rich[0],
        Comparison {
            kind: ComparisonKind::Movies,
            count: 206
        }
    );
    assert_eq!(rich.len(), 4);
}

#[test]
fn guess_candidates_are_deterministic_and_shuffled() {
    let games: Vec<GameYear> = (1..=6)
        .map(|i| GameYear {
            id: GameId::new(Runner::Gog, i.to_string()),
            seconds: (10 - i as u64) * 3600,
            sessions: 2,
            days: 2,
        })
        .collect();
    let a = guess_candidates(2026, &games);
    let b = guess_candidates(2026, &games);
    assert_eq!(a, b);
    assert_eq!(a.len(), 6);
    let same_top3 = a
        .iter()
        .take(3)
        .zip(games.iter().take(3))
        .all(|(x, y)| *x == y.id);
    assert!(
        !same_top3,
        "candidates must not trivially preserve top-3 order"
    );
    assert!(guess_candidates(2026, &games[..3]).is_empty());
}

#[test]
fn genres_deduplicate_per_game_and_derive_player_profile() {
    let snapshot = snap(vec![
        ("1", "Baldur's Gate", vec!["RPG", "rpg", "Strategy"]),
        ("2", "Witcher", vec!["Action RPG", "Adventure"]),
    ]);
    let games = vec![
        GameYear {
            id: GameId::new(Runner::Gog, "1"),
            seconds: 20 * 3600,
            sessions: 5,
            days: 5,
        },
        GameYear {
            id: GameId::new(Runner::Gog, "2"),
            seconds: 10 * 3600,
            sessions: 3,
            days: 3,
        },
    ];
    let (genres, profile) = compute_genres(&games, &snapshot);
    assert_eq!(genres[0].name, "RPG");
    assert_eq!(genres[0].seconds, 20 * 3600);
    assert_eq!(profile, Some(PlayerProfile::Roleplayer));
}

#[test]
fn achievements_and_captures_filter_strictly_to_target_year() {
    let snapshot = snap(vec![("1", "Hades", vec![]), ("2", "Celeste", vec![])]);
    let mut idx = AchievementIndex::default();
    idx.games.insert(
        "gog:1".into(),
        GameAchievements {
            total: 2,
            unlocked: 2,
            history: vec![
                Unlock {
                    id: "a".into(),
                    name: "Rare Win".into(),
                    at: "2026-04-02T12:00:00Z".into(),
                    rarity: 1.5,
                    points: 50,
                    ..Default::default()
                },
                Unlock {
                    id: "b".into(),
                    name: "Old Win".into(),
                    at: "2025-12-31T23:00:00Z".into(),
                    rarity: 0.5,
                    points: 20,
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
    );
    let parse_utc = |s: &str| {
        chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|t| t.naive_utc())
    };
    let ach = compute_achievements(&idx, 2026, &snapshot, parse_utc).unwrap();
    assert_eq!(ach.unlocked, 1);
    assert_eq!(ach.points, 50);
    assert_eq!(ach.perfect_games, 1);
    idx.games.get_mut("gog:1").unwrap().partial = true;
    let partial = compute_achievements(&idx, 2026, &snapshot, parse_utc).unwrap();
    assert_eq!((partial.unlocked, partial.perfect_games), (1, 0));
    assert_eq!(ach.rarest.as_ref().unwrap().name, "Rare Win");

    let shots = ScreenshotIndex {
        shots: vec![
            Screenshot {
                path: "/s/2026-a.png".into(),
                taken: 100,
                game: "gog:1".into(),
                video: false,
            },
            Screenshot {
                path: "/s/2026-b.mp4".into(),
                taken: 200,
                game: "gog:2".into(),
                video: true,
            },
            Screenshot {
                path: "/s/2025-c.png".into(),
                taken: -500,
                game: "gog:1".into(),
                video: false,
            },
        ],
        folders: Vec::new(),
    };
    let day_of = |unix: i64| {
        if unix > 0 {
            Some(day("2026-06-15"))
        } else {
            Some(day("2025-06-15"))
        }
    };
    let cap = compute_captures(&shots, 2026, &snapshot, day("2026-12-01"), day_of).unwrap();
    assert_eq!(cap.total, 2);
    assert_eq!(cap.clips, 1);
    assert_eq!(cap.games, 2);
    assert_eq!(cap.highlights.len(), 2);
}

#[test]
fn goal_and_badges_reflect_play_style() {
    let sessions = vec![
        Timed {
            game: GameId::new(Runner::Gog, "1"),
            start: at("2026-01-10 23:00"),
            seconds: 4 * 3600,
            manual: false,
            precision: irori_services::SessionPrecision::Exact,
        },
        Timed {
            game: GameId::new(Runner::Gog, "2"),
            start: at("2026-01-11 23:00"),
            seconds: 3600,
            manual: false,
            precision: irori_services::SessionPrecision::Exact,
        },
    ];
    let mut user = UserData::default();
    user.backlog_goals.insert(2026, 2);
    user.play_status.insert(
        "gog:1".into(),
        PlayStatusRecord {
            status: PlayStatus::Beaten,
            since: "2026-03-01T12:00:00Z".into(),
        },
    );
    user.play_status.insert(
        "gog:2".into(),
        PlayStatusRecord {
            status: PlayStatus::Beaten,
            since: "2026-05-01T12:00:00Z".into(),
        },
    );
    let review = compute(&sessions, 2026, &user, |_| None);
    let kinds: Vec<BadgeKind> = review.extras.badges.iter().map(|b| b.kind).collect();
    assert!(kinds.contains(&BadgeKind::NightOwl));
    assert!(kinds.contains(&BadgeKind::Marathoner));
    assert!(kinds.contains(&BadgeKind::Finisher));
    assert!(kinds.contains(&BadgeKind::Loyal));

    let goal = compute_goal(
        2026,
        &user,
        &History::default(),
        &["gog:1".into(), "gog:2".into()],
        day("2026-08-01"),
    )
    .unwrap();
    assert_eq!(goal.beaten, 2);
    assert_eq!(goal.verdict, Some(Verdict::Reached));
}
