use super::*;

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn at(s: &str) -> Option<NaiveTime> {
    Some(NaiveTime::parse_from_str(s, "%H:%M").unwrap())
}

fn note(text: &str, updated: &str) -> JournalEntry {
    JournalEntry {
        text: text.into(),
        updated: updated.into(),
        ..Default::default()
    }
}

fn texts(notes: &[JournalEntry]) -> Vec<&str> {
    notes.iter().map(|n| n.text.as_str()).collect()
}

#[test]
fn writing_trims_dedupes_and_dates_and_empty_notes_are_removed() {
    let mut j = Journal::new();
    let entry = JournalEntry {
        title: "  Boss down ".into(),
        text: "\nFinally beat the knight.  ".into(),
        screenshots: vec![
            "/a.png".into(),
            "/a.png".into(),
            String::new(),
            "/c.png".into(),
        ],
        capture: Some("/c.png".into()),
        ..Default::default()
    };
    let id = put(&mut j, "gog:1", day("2026-11-02"), entry, "now");
    assert!(!id.is_empty());
    let kept = &j["gog:1"][&day("2026-11-02")][0];
    assert_eq!(kept.id, id);
    assert_eq!(kept.title, "Boss down");
    assert_eq!(kept.text, "Finally beat the knight.");
    // The capture is not linked twice.
    assert_eq!(kept.screenshots, ["/a.png"]);
    assert_eq!(kept.updated, "now");

    // Clearing everything removes the note and the game's empty map.
    let cleared = JournalEntry {
        id: id.clone(),
        text: "   ".into(),
        ..Default::default()
    };
    put(&mut j, "gog:1", day("2026-11-02"), cleared, "later");
    assert!(j.is_empty());
    assert!(remove(&mut j, "gog:1", &id).is_none());
}

#[test]
fn a_day_holds_several_notes_in_time_order_and_edits_keep_their_place() {
    let mut j = Journal::new();
    let d = day("2026-11-02");
    let evening = put(
        &mut j,
        "gog:1",
        d,
        JournalEntry {
            time: at("21:10"),
            ..note("evening", "")
        },
        "t1",
    );
    put(&mut j, "gog:1", d, note("whole day", ""), "t2");
    let morning = put(
        &mut j,
        "gog:1",
        d,
        JournalEntry {
            time: at("09:30"),
            ..note("morning", "")
        },
        "t3",
    );
    assert_eq!(texts(&j["gog:1"][&d]), ["whole day", "morning", "evening"]);
    // An edit replaces the note of its id, wherever it was.
    put(
        &mut j,
        "gog:1",
        d,
        JournalEntry {
            id: evening.clone(),
            time: at("21:10"),
            ..note("evening, edited", "")
        },
        "t4",
    );
    assert_eq!(j["gog:1"][&d].len(), 3);
    assert_eq!(j["gog:1"][&d][2].text, "evening, edited");
    let (on, removed) = remove(&mut j, "gog:1", &morning).unwrap();
    assert_eq!((on, removed.text.as_str()), (d, "morning"));
    assert_eq!(texts(&j["gog:1"][&d]), ["whole day", "evening, edited"]);
}

#[test]
fn a_marked_moment_is_kept_without_words_and_waits_for_them() {
    let mut j = Journal::new();
    let moment = JournalEntry {
        time: at("20:00"),
        marked: true,
        ..Default::default()
    };
    assert!(!moment.is_empty() && moment.is_waiting());
    let id = put(&mut j, "gog:1", day("2026-11-02"), moment, "t");
    let kept = &j["gog:1"][&day("2026-11-02")][0];
    assert!(kept.is_waiting());
    let written = JournalEntry {
        text: "The bridge".into(),
        ..kept.clone()
    };
    put(&mut j, "gog:1", day("2026-11-02"), written, "t2");
    let kept = &j["gog:1"][&day("2026-11-02")][0];
    assert_eq!(kept.id, id);
    assert!(kept.marked && !kept.is_waiting());
}

#[test]
fn linked_screenshots_are_capped() {
    let entry = JournalEntry {
        screenshots: (0..40).map(|i| format!("/{i}.png")).collect(),
        ..Default::default()
    }
    .normalized("now");
    assert_eq!(entry.screenshots.len(), MAX_LINKED_SCREENSHOTS);
    assert_eq!(entry.screenshots[0], "/0.png");
}

#[test]
fn one_note_a_day_journals_become_whole_day_notes_once() {
    let legacy: LegacyJournal = serde_json::from_str(
        r#"{"gog:1":{"2026-11-01":{"title":"Start","text":"Found the map","screenshots":["/a.png"],"updated":"2026-11-01T20:00:00Z"},"2026-11-02":{"text":"  "}}}"#,
    )
    .unwrap();
    let mut j = Journal::new();
    migrate(&mut j, legacy.clone());
    let notes = &j["gog:1"][&day("2026-11-01")];
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].id, "day-2026-11-01");
    assert_eq!(notes[0].time, None);
    assert_eq!(notes[0].title, "Start");
    assert_eq!(notes[0].text, "Found the map");
    assert_eq!(notes[0].screenshots, ["/a.png"]);
    assert_eq!(notes[0].updated, "2026-11-01T20:00:00Z");
    // Empty old notes are dropped.
    assert!(!j["gog:1"].contains_key(&day("2026-11-02")));
    // Reading the old notes again (an old backup) adds nothing twice,
    // and keeps the note as edited since.
    j.get_mut("gog:1")
        .unwrap()
        .get_mut(&day("2026-11-01"))
        .unwrap()[0]
        .text = "Edited".into();
    migrate(&mut j, legacy);
    assert_eq!(texts(&j["gog:1"][&day("2026-11-01")]), ["Edited"]);
}

#[test]
fn restore_keeps_the_later_version_of_each_note() {
    let mut j = Journal::new();
    let a = put(
        &mut j,
        "gog:1",
        day("2026-11-01"),
        note("current", ""),
        "2026-11-03T10:00:00Z",
    );
    let b = put(
        &mut j,
        "gog:1",
        day("2026-11-02"),
        note("current", ""),
        "2026-11-03T10:00:00Z",
    );
    let mut backup = Journal::new();
    backup.entry("gog:1".into()).or_default().extend([
        (
            day("2026-11-01"),
            vec![JournalEntry {
                id: a,
                ..note("older", "2026-11-01T10:00:00Z")
            }],
        ),
        (
            day("2026-11-02"),
            vec![JournalEntry {
                id: b,
                ..note("newer", "2026-11-04T10:00:00Z")
            }],
        ),
        (
            day("2026-10-30"),
            vec![JournalEntry {
                id: "x".into(),
                ..note("only here", "2026-10-30T10:00:00Z")
            }],
        ),
    ]);
    backup.entry("gog:2".into()).or_default().insert(
        day("2026-10-30"),
        vec![JournalEntry {
            id: "y".into(),
            ..Default::default()
        }],
    );
    merge(&mut j, &backup);
    let days = &j["gog:1"];
    assert_eq!(texts(&days[&day("2026-11-01")]), ["current"]);
    assert_eq!(texts(&days[&day("2026-11-02")]), ["newer"]);
    assert_eq!(texts(&days[&day("2026-10-30")]), ["only here"]);
    // Empty notes in a backup are not restored.
    assert!(!j.contains_key("gog:2"));
}

#[test]
fn search_ignores_case_and_accents_and_needs_every_word() {
    let mut j = Journal::new();
    put(
        &mut j,
        "gog:1",
        day("2026-11-01"),
        note("Le Château", ""),
        "t",
    );
    put(
        &mut j,
        "gog:1",
        day("2026-11-02"),
        JournalEntry {
            title: "Boss".into(),
            ..note("the bridge troll", "")
        },
        "t",
    );
    let days = &j["gog:1"];
    let found: Vec<_> = search(days, "chateau")
        .iter()
        .map(|(_, n)| n.text.clone())
        .collect();
    assert_eq!(found, ["Le Château"]);
    assert_eq!(search(days, "boss TROLL").len(), 1);
    assert!(search(days, "boss castle").is_empty());
    // Everything, newest day first.
    let all: Vec<_> = search(days, "").iter().map(|(d, _)| *d).collect();
    assert_eq!(all, [day("2026-11-02"), day("2026-11-01")]);
    assert_eq!(latest(days).unwrap().1.text, "the bridge troll");
}

#[test]
fn notes_list_newest_first_and_read_back_with_unknown_fields() {
    let mut j = Journal::new();
    put(&mut j, "gog:2", day("2026-10-01"), note("a", ""), "t");
    put(&mut j, "gog:1", day("2026-11-01"), note("b", ""), "t");
    put(&mut j, "gog:1", day("2026-10-01"), note("c", ""), "t");
    let order: Vec<_> = all(&j)
        .into_iter()
        .map(|(_, _, e)| e.text.as_str())
        .collect();
    assert_eq!(order, ["b", "c", "a"]);

    let text = serde_json::to_string(&j).unwrap();
    let back: Journal = serde_json::from_str(&text).unwrap();
    assert_eq!(back, j);
    // A note written by a later version with fields this one lacks.
    let newer: Journal =
        serde_json::from_str(r#"{"gog:1":{"2026-11-01":[{"text":"x","mood":3}]}}"#).unwrap();
    assert_eq!(newer["gog:1"][&day("2026-11-01")][0].text, "x");
}

#[test]
fn the_days_note_for_a_clip_is_the_whole_day_note() {
    let notes = vec![
        JournalEntry {
            id: "m".into(),
            time: at("10:00"),
            marked: true,
            ..Default::default()
        },
        JournalEntry {
            id: "d".into(),
            ..note("day", "")
        },
    ];
    assert_eq!(day_note(&notes).id, "d");
    assert_eq!(day_note(&notes[..1]), JournalEntry::default());
}

#[test]
fn an_older_irori_reads_every_notes_text_and_the_mirror_reads_back_unchanged() {
    let mut j = Journal::new();
    let d = day("2026-11-02");
    put(
        &mut j,
        "gog:1",
        d,
        note("Whole day", "2026-11-02T22:00:00Z"),
        "t1",
    );
    put(
        &mut j,
        "gog:1",
        d,
        JournalEntry {
            time: at("21:40"),
            title: "Boss".into(),
            capture: Some("/c.png".into()),
            ..note("Beat the knight", "")
        },
        "t2",
    );
    put(
        &mut j,
        "gog:1",
        d,
        JournalEntry {
            time: at("22:10"),
            marked: true,
            ..Default::default()
        },
        "t3",
    );
    put(&mut j, "gog:2", d, note("Alone", ""), "t4");
    let old = mirror(&j);
    let day_of = &old["gog:1"][&d];
    assert_eq!(day_of.text, "Whole day\n\n21:40 Boss\nBeat the knight");
    assert_eq!(day_of.screenshots, ["/c.png"]);
    // A lone whole-day note is written as it is.
    assert_eq!(old["gog:2"][&d].text, "Alone");
    // The older shape is what an older Irori parses.
    let text = serde_json::to_string(&old).unwrap();
    let back: LegacyJournal = serde_json::from_str(&text).unwrap();
    assert_eq!(back, old);
    // Reading both back changes nothing.
    assert_eq!(read(j.clone(), old), j);
}

#[test]
fn a_day_an_older_irori_edited_is_kept_beside_the_notes() {
    let mut j = Journal::new();
    let d = day("2026-11-02");
    put(
        &mut j,
        "gog:1",
        d,
        JournalEntry {
            time: at("21:40"),
            ..note("Beat the knight", "")
        },
        "t1",
    );
    let mut old = mirror(&j);
    old.get_mut("gog:1").unwrap().get_mut(&d).unwrap().text =
        "21:40\nBeat the knight, then the dragon".into();
    // A day only the older Irori wrote.
    old.get_mut("gog:1")
        .unwrap()
        .insert(day("2026-11-03"), note("Written in the old version", "t9"));
    let read_back = read(j.clone(), old.clone());
    let notes = &read_back["gog:1"][&d];
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].text, "21:40\nBeat the knight, then the dragon");
    assert_eq!(notes[0].time, None);
    assert_eq!(notes[1].text, "Beat the knight");
    assert_eq!(
        read_back["gog:1"][&day("2026-11-03")][0].text,
        "Written in the old version"
    );
    // Reading the same file again adds nothing twice, and once the
    // mirror is written again it matches.
    assert_eq!(read(read_back.clone(), old), read_back);
    assert_eq!(read(read_back.clone(), mirror(&read_back)), read_back);
    // A file an older Irori rewrote holds only the older key.
    let only_old = read(Journal::new(), mirror(&j));
    assert_eq!(only_old["gog:1"][&d][0].text, "21:40\nBeat the knight");
}

#[test]
fn where_i_left_off_is_trimmed_and_cut() {
    assert_eq!(LeftOff::new("   ", "t"), None);
    let kept = LeftOff::new("  Before the bridge  ", "t").unwrap();
    assert_eq!(
        (kept.text.as_str(), kept.updated.as_str()),
        ("Before the bridge", "t")
    );
    let long = "é".repeat(400);
    assert_eq!(
        LeftOff::new(&long, "t").unwrap().text.chars().count(),
        MAX_LEFT_OFF
    );
}

#[test]
fn carrying_over_keeps_notes_of_both() {
    let mut j = Journal::new();
    put(
        &mut j,
        "emulation:a",
        day("2026-11-01"),
        note("rom", ""),
        "t",
    );
    put(&mut j, "sideload:b", day("2026-11-01"), note("pc", ""), "t");
    carry_over(&mut j, "emulation:a", "sideload:b");
    assert!(!j.contains_key("emulation:a"));
    assert_eq!(j["sideload:b"][&day("2026-11-01")].len(), 2);
}
