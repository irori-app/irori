use super::*;

#[test]
fn direction_keys_round_trip() {
    for d in DIRECTIONS {
        assert_eq!(direction_from_key(direction_key(d)), Some(d));
    }
    assert_eq!(direction_from_key("sideways"), None);
    assert_eq!(DIRECTIONS[0], SyncDirection::Download);
}

#[test]
fn unavailable_reasons_in_priority_order() {
    assert_eq!(sync_unavailable_reason(true, true, true, true), None);
    assert_eq!(
        sync_unavailable_reason(true, false, true, true),
        Some("settings.saves.unavailable.store")
    );
    assert_eq!(
        sync_unavailable_reason(false, true, false, true),
        Some("settings.saves.unavailable.game")
    );
    assert_eq!(
        sync_unavailable_reason(false, true, true, true),
        Some("settings.saves.unavailable.not_installed")
    );
    assert_eq!(
        sync_unavailable_reason(true, true, true, false),
        Some("settings.saves.unavailable.offline")
    );
}

#[test]
fn output_summary_is_the_last_line() {
    assert_eq!(
        summarize_output("a\nSync complete\n\n").as_deref(),
        Some("Sync complete")
    );
    assert_eq!(summarize_output("  \n"), None);
    let long = "x".repeat(300);
    assert_eq!(summarize_output(&long).unwrap().chars().count(), 201);
}
