use super::*;

#[test]
fn the_journal_shows_for_a_game_never_played() {
    assert!(list_shown(TimelineMode::Journal, false));
    assert!(!list_shown(TimelineMode::Days, false));
    assert!(!list_shown(TimelineMode::Sessions, false));
    assert!(list_shown(TimelineMode::Days, true));
}

fn at(m: u32, d: u32, h: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, m, d)
        .unwrap()
        .and_hms_opt(h, 0, 0)
        .unwrap()
}

fn span(m: u32, d: u32, h: u32, seconds: u64, crashed: bool) -> Span {
    Span {
        start: at(m, d, h),
        seconds,
        crashed,
    }
}

fn shape(t: &Timeline) -> Vec<String> {
    t.rows
        .iter()
        .map(|r| match r {
            TimelineRow::Day(d) => format!(
                "{} {}s {}x{}{}",
                d.day.format("%m-%d"),
                d.seconds,
                d.sessions,
                if d.crashes > 0 { " crash" } else { "" },
                if d.longest { " longest" } else { "" }
            ),
            TimelineRow::Rest(n) => format!("rest {n}"),
            TimelineRow::Start(d) => format!("start {}", d.format("%m-%d")),
        })
        .collect()
}

#[test]
fn groups_days_newest_first_with_rests_the_longest_day_and_the_start() {
    let t = build(
        &[
            span(10, 3, 18, 3600, false),
            span(10, 11, 20, 1200, false),
            span(10, 3, 21, 5400, false),
            span(10, 7, 23, 1440, false),
            span(10, 11, 22, 5400, false),
            span(10, 11, 19, 4, true),
            span(10, 4, 0, 840, false),
        ],
        None,
    );
    assert_eq!(
        shape(&t),
        [
            "10-11 6604s 2x crash",
            "rest 3",
            "10-07 1440s 1x",
            "10-04 840s 1x",
            "10-03 9000s 2x longest",
            "start 10-03",
        ]
    );
    assert_eq!(t.played, 6);
    assert_eq!(t.since, NaiveDate::from_ymd_opt(2026, 10, 3));
    // Sessions newest first; a day's spans earliest first.
    assert_eq!(t.sessions.first().map(|s| s.start), Some(at(10, 11, 22)));
    let TimelineRow::Day(d) = &t.rows[0] else {
        panic!("a day comes first")
    };
    let hours: Vec<u32> = d.spans.iter().map(|s| s.start.hour()).collect();
    assert_eq!(hours, [19, 20, 22]);
}

#[test]
fn unlocks_join_their_days_or_make_their_own() {
    let spans = [span(10, 3, 18, 600, false), span(10, 5, 18, 600, false)];
    let unlocks = [
        (at(10, 5, 20), "Later".to_string()),
        (at(10, 5, 19), "Earlier".to_string()),
        (at(10, 4, 12), "Played elsewhere".to_string()),
        (at(9, 1, 12), "Before Irori".to_string()),
    ];
    let t = build_with(&spans, None, &unlocks);
    let days: Vec<(String, Vec<String>, u32)> = t
        .rows
        .iter()
        .filter_map(|r| match r {
            TimelineRow::Day(d) => Some((
                d.day.format("%m-%d").to_string(),
                d.unlocks.clone(),
                d.sessions,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        days,
        [
            ("10-05".into(), vec!["Earlier".into(), "Later".into()], 1),
            ("10-04".into(), vec!["Played elsewhere".into()], 0),
            ("10-03".into(), vec![], 1),
            ("09-01".into(), vec!["Before Irori".into()], 0),
        ]
    );
    assert_eq!(t.played, 2, "unlocks aren't sessions");
    assert_eq!(t.since, NaiveDate::from_ymd_opt(2026, 10, 3));
    assert_eq!(shape(&t).last().unwrap(), "start 09-01");
}

#[test]
fn the_start_is_the_earlier_of_the_history_and_the_record() {
    let spans = [span(10, 3, 18, 60, false)];
    let earlier = NaiveDate::from_ymd_opt(2025, 1, 2);
    assert_eq!(
        build(&spans, earlier).rows.last(),
        earlier.map(TimelineRow::Start).as_ref()
    );
    let later = NaiveDate::from_ymd_opt(2026, 12, 1);
    assert_eq!(shape(&build(&spans, later)).last().unwrap(), "start 10-03");
    assert_eq!(build(&[], earlier), Timeline::default());
}

#[test]
fn a_single_day_is_not_the_longest() {
    let t = build(&[span(1, 2, 10, 60, false)], None);
    assert!(matches!(&t.rows[0], TimelineRow::Day(d) if !d.longest));
}

#[test]
fn arrows_step_over_rests_and_the_start() {
    let t = build(
        &[span(10, 11, 20, 60, false), span(10, 1, 20, 60, false)],
        None,
    );
    // Day, rest, day, start.
    assert_eq!(t.rows.len(), 4);
    assert_eq!(next_day(&t.rows, None, 1), Some(0));
    assert_eq!(next_day(&t.rows, Some(0), 1), Some(2));
    assert_eq!(next_day(&t.rows, Some(2), 1), Some(2));
    assert_eq!(next_day(&t.rows, Some(2), -1), Some(0));
    assert_eq!(next_day(&t.rows, None, -1), Some(2));
}

#[test]
fn clock_follows_the_language() {
    crate::i18n::register();
    assert_eq!(
        clock(NaiveTime::from_hms_opt(23, 51, 0).unwrap()),
        "11:51 PM"
    );
    assert_eq!(clock(NaiveTime::from_hms_opt(0, 3, 0).unwrap()), "12:03 AM");
}
