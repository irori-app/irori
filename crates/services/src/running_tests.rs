use super::*;

#[test]
fn a_reused_pid_is_not_the_game() {
    assert!(still_ours(Some(100), Some(100), true));
    assert!(still_ours(Some(100), Some(102), true), "clocks drift");
    assert!(!still_ours(Some(100), Some(400), true), "another process");
    assert!(
        still_ours(Some(100), None, true),
        "the launcher handed over and left"
    );
    assert!(still_ours(None, Some(400), true), "nothing to compare");
    assert!(!still_ours(Some(100), Some(100), false), "nothing runs");
}

#[test]
fn records_read_without_their_optional_fields() {
    let records: Vec<Record> =
        serde_json::from_str(r#"[{"game":"gog:1","pid":7,"startedAt":"2026-01-01T00:00:00Z"}]"#)
            .unwrap();
    assert_eq!(records[0].pid, 7);
    assert_eq!(records[0].folder, None);
    assert!(!records[0].mods);
}
