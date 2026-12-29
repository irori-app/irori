use super::*;
use crate::page::timeline::{Span, build};

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, d).unwrap()
}

fn note(id: &str, text: &str) -> JournalEntry {
    JournalEntry {
        id: id.into(),
        text: text.into(),
        ..Default::default()
    }
}

/// Each row as (day, seconds, first, note text or "+").
fn shape(list: &[JournalRow]) -> Vec<(u32, u64, bool, String)> {
    list.iter()
        .map(|r| {
            let text = r.entry.as_ref().map_or("+".into(), |e| e.text.clone());
            (r.day.day(), r.seconds, r.first, text)
        })
        .collect()
}

#[test]
fn days_played_and_days_with_notes_newest_first() {
    let span = |d: u32, seconds: u64| Span {
        start: day(d).and_hms_opt(20, 0, 0).unwrap(),
        seconds,
        crashed: false,
    };
    let timeline = build(&[span(3, 600), span(11, 1200), span(11, 60)], None);
    // Two notes on the 3rd; one restored for a day the history no
    // longer has.
    let notes = BTreeMap::from([
        (
            day(3),
            vec![note("a", "Met the ferryman"), note("b", "Lost")],
        ),
        (day(1), vec![note("c", "Bought it")]),
    ]);
    let list = rows(&timeline, Some(&notes), day(11), &JournalFilter::default());
    assert_eq!(
        shape(&list),
        [
            (11, 1260, true, "+".to_string()),
            (3, 600, true, "Met the ferryman".to_string()),
            (3, 0, false, "Lost".to_string()),
            (3, 0, false, "+".to_string()),
            (1, 0, true, "Bought it".to_string()),
            (1, 0, false, "+".to_string()),
        ]
    );
    assert_eq!(list[0].rem(), EMPTY_ROW_REM);
    assert_eq!(list[1].rem(), NOTE_ROW_REM);
    assert_eq!(list[3].rem(), ADD_ROW_REM);
    let with_capture = JournalRow {
        entry: Some(JournalEntry {
            capture: Some("/a.png".into()),
            ..note("d", "")
        }),
        ..list[1].clone()
    };
    assert_eq!(with_capture.rem(), NOTE_ROW_REM + SHOTS_REM);

    // Only days with notes.
    let only = JournalFilter {
        notes_only: true,
        ..Default::default()
    };
    let days: Vec<u32> = rows(&timeline, Some(&notes), day(11), &only)
        .iter()
        .map(|r| r.day.day())
        .collect();
    assert_eq!(days, [3, 3, 3, 1, 1]);

    // A search shows only the notes it finds, without rows to add.
    let search = JournalFilter {
        query: "FERRY".into(),
        ..Default::default()
    };
    assert_eq!(
        shape(&rows(&timeline, Some(&notes), day(11), &search)),
        [(3, 600, true, "Met the ferryman".to_string())]
    );
}

#[test]
fn a_game_never_played_offers_todays_note() {
    let filter = JournalFilter::default();
    let list = rows(&Timeline::default(), None, day(20), &filter);
    assert_eq!(
        list,
        [JournalRow {
            day: day(20),
            seconds: 0,
            first: true,
            entry: None,
        }]
    );
    let notes = BTreeMap::from([(day(18), vec![note("a", "Bought it")])]);
    let days: Vec<u32> = rows(&Timeline::default(), Some(&notes), day(20), &filter)
        .iter()
        .map(|r| r.day.day())
        .collect();
    assert_eq!(days, [20, 18, 18]);
}
