use super::*;

#[test]
fn row_ids_are_unique_and_hiding_keeps_unknown_ids() {
    let mut ids: Vec<&str> = DetailRow::ALL.iter().map(|r| r.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), DetailRow::ALL.len());

    let hidden = vec!["from_a_later_irori".to_string()];
    let hidden = toggled_detail_rows(&hidden, DetailRow::Publisher, false);
    assert!(!DetailRow::Publisher.shown_in(&hidden));
    assert!(!DetailRow::LastPlayed.shown_in(&hidden));
    let hidden = toggled_detail_rows(&hidden, DetailRow::LastPlayed, true);
    assert!(DetailRow::LastPlayed.shown_in(&hidden));
    let hidden = toggled_detail_rows(&hidden, DetailRow::LastPlayed, false);
    assert!(!DetailRow::LastPlayed.shown_in(&hidden));
    assert!(DetailRow::Developer.shown_in(&hidden));
    // Hiding twice keeps one entry; showing again removes it.
    let again = toggled_detail_rows(&hidden, DetailRow::Publisher, false);
    assert_eq!(again, hidden);
    let shown = toggled_detail_rows(&hidden, DetailRow::Publisher, true);
    assert_eq!(shown, ["from_a_later_irori"]);
}
