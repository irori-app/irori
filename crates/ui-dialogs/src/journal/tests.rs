use super::*;

#[test]
fn offers_the_days_screenshots_then_linked_ones_not_found() {
    // Found newest first, as the index lists them.
    let found = vec!["/b.png".to_string(), "/a.png".to_string()];
    let linked = vec!["/a.png".to_string(), "/gone.png".to_string()];
    assert_eq!(
        candidates(found, &linked),
        ["/a.png", "/b.png", "/gone.png"]
    );
    assert!(candidates(Vec::new(), &[]).is_empty());
}

#[test]
fn times_are_read_as_typed_and_new_notes_of_today_get_now() {
    let at = |h, m| NaiveTime::from_hms_opt(h, m, 0);
    assert_eq!(parse_time(""), Ok(None));
    assert_eq!(parse_time(" 21:40 "), Ok(at(21, 40)));
    assert_eq!(parse_time("9:05"), Ok(at(9, 5)));
    assert_eq!(parse_time("21.40"), Ok(at(21, 40)));
    assert_eq!(parse_time("late"), Err(()));
    assert_eq!(parse_time("25:00"), Err(()));

    let now = NaiveDate::from_ymd_opt(2026, 11, 2)
        .unwrap()
        .and_hms_opt(21, 40, 31)
        .unwrap();
    assert_eq!(new_note_time(now.date(), now), at(21, 40));
    let yesterday = now.date().pred_opt().unwrap();
    assert_eq!(new_note_time(yesterday, now), None);
    assert_eq!(time_label(at(9, 5)).as_deref(), Some("09:05"));
}
