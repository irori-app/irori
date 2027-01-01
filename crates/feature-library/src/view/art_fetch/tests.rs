use super::*;

#[test]
fn summary_messages_cover_all_outcomes() {
    crate::i18n::register();
    let added = ArtworkFillSummary {
        filled_games: 12,
        no_match: 3,
        attempted: 15,
        ..Default::default()
    };
    let msg = artwork_summary_message(&added);
    assert!(msg.contains("12") && msg.contains('3'), "got: {msg}");

    let stopped = ArtworkFillSummary {
        filled_games: 4,
        attempted: 12,
        cancelled: true,
        ..Default::default()
    };
    let msg = artwork_summary_message(&stopped);
    assert!(msg.contains('4') && msg.contains("12"), "got: {msg}");

    let complete = ArtworkFillSummary::default();
    assert!(!artwork_summary_message(&complete).is_empty());
}
