use super::*;
#[test]
fn independent_filters_do_not_require_global_library_selection() {
    let game = |f| accepts(f, false, true, true, false, true);
    for f in [
        Filter::All,
        Filter::Recent,
        Filter::Store,
        Filter::MostPlayed,
        Filter::Favourites,
    ] {
        assert!(game(f));
    }
    for f in [Filter::Unplayed, Filter::Category, Filter::Installed] {
        assert!(!game(f));
    }
}
#[test]
fn ordering_changes_only_with_source_filter_or_seed() {
    let mut p = Part::new(Source::Shelf);
    p.filter = Filter::MostPlayed;
    assert!(distance(&p, None, 99, 0, "one") > distance(&p, None, 22, 0, "two"));
    p.filter = Filter::Recent;
    assert!(
        distance(&p, Some("2026-01-01"), 1, 0, "one")
            > distance(&p, Some("2024-01-01"), 22, 0, "two")
    );
    p.source = Source::Random;
    assert_eq!(
        distance(&p, None, 0, 1, "one"),
        distance(&p, None, 12, 1, "one")
    );
    assert_ne!(
        distance(&p, None, 0, 1, "one"),
        distance(&p, None, 0, 2, "one")
    );
}
#[test]
fn activity_window_ignores_future_and_invalid_records() {
    let now = chrono::Local::now();
    let day = |n| activity_day(&(now - chrono::Duration::days(n)).to_rfc3339());
    assert_eq!(day(0), Some(0));
    assert_eq!(day(50), None);
    assert_eq!(day(-3), None);
    assert_eq!(activity_day("bad"), None);
}
