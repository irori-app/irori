use super::*;

#[test]
fn appends_and_reads_back_skipping_torn_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state").join("sessions.jsonl");
    let first = Session {
        game: "gog:1".into(),
        started: "2026-10-23T10:00:00Z".into(),
        seconds: 3600,
        ..Default::default()
    };
    let second = Session {
        game: "legendary:Fowl".into(),
        started: "2026-10-23T12:00:00Z".into(),
        seconds: 3,
        crashed: true,
        ..Default::default()
    };
    append_to(&path, &first).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"{\"game\":\"gog:2\",\"sta")
        .unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"\n")
        .unwrap();
    append_to(&path, &second).unwrap();
    assert_eq!(read_from(&path), vec![first, second]);
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("\"crashed\":false")
    );
}

#[test]
fn counts_plays_without_failed_starts() {
    let session = |game: &str, seconds: u64, crashed: bool| Session {
        game: game.into(),
        started: "2026-10-23T10:00:00Z".into(),
        seconds,
        crashed,
        ..Default::default()
    };
    let stats = SessionStats::from_sessions(&[
        session("gog:1", 3600, false),
        session("gog:1", 1800, false),
        session("gog:1", 2, true),
        session("gog:2", 600, false),
    ]);
    let one = stats.get("gog:1").unwrap();
    assert_eq!((one.count, one.seconds), (2, 5400));
    assert!(one.last_crashed);
    assert_eq!(one.average_minutes(), Some(45));
    let two = stats.get("gog:2").unwrap();
    assert_eq!(two.count, 1);
    assert!(!two.last_crashed);
    assert_eq!(stats.get("gog:3"), Some(Plays::default()));
    assert_eq!(Plays::default().average_minutes(), None);
    // Before the history is read nothing is known.
    assert_eq!(SessionStats::default().get("gog:1"), None);
}

#[test]
fn missing_history_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read_from(&dir.path().join("none.jsonl")).is_empty());
}

#[test]
fn manual_sessions_round_trip_and_preserve_legacy_deserialization() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state").join("sessions.jsonl");
    let legacy = r#"{"game":"gog:1","started":"2026-10-23T10:00:00Z","seconds":1800}"#;
    let parsed: Session = serde_json::from_str(legacy).unwrap();
    assert!(!parsed.manual);
    assert_eq!(parsed.precision, SessionPrecision::Exact);
    assert_eq!(parsed.manual_id, None);

    let day = Session {
        game: "gog:1".into(),
        started: "2026-03-15T12:00:00Z".into(),
        seconds: 5400,
        manual: true,
        precision: SessionPrecision::Day,
        manual_id: Some("m-day-1".into()),
        ..Default::default()
    };
    let month = Session {
        game: "gog:1".into(),
        started: "2026-04-01T12:00:00Z".into(),
        seconds: 72_000,
        manual: true,
        precision: SessionPrecision::Month,
        manual_id: Some("m-month-1".into()),
        ..Default::default()
    };
    append_to(&path, &parsed).unwrap();
    append_to(&path, &day).unwrap();
    append_to(&path, &month).unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    let first_line = raw.lines().next().unwrap();
    assert!(!first_line.contains("manual"));
    assert!(!first_line.contains("precision"));
    assert_eq!(
        read_from(&path),
        vec![parsed.clone(), day.clone(), month.clone()]
    );
    // Manual entries must not inflate SessionStats plays count or average session length.
    let stats = SessionStats::from_sessions(&[parsed, day, month]);
    let plays = stats.get("gog:1").unwrap();
    assert_eq!((plays.count, plays.seconds), (1, 1800));
}
