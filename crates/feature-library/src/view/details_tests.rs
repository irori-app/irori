use super::*;
use irori_services::{DetailsReport, TitleLinkReport};

#[test]
fn reports_say_only_what_happened() {
    crate::i18n::register();
    let report = DetailsReport {
        refreshed: 3,
        ..Default::default()
    };
    assert_eq!(
        refreshed_message(&report),
        "Read the details of 3 games again."
    );
    let report = DetailsReport {
        refreshed: 1,
        failed: 2,
        not_on_igdb: 1,
        error: None,
    };
    let text = refreshed_message(&report);
    assert!(text.contains("1 game again") && text.contains('2') && text.contains("IGDB"));
    let linked = TitleLinkReport {
        linked: 2,
        not_found: 1,
        skipped: 0,
        failed: None,
    };
    let text = linked_message(&linked);
    assert!(text.starts_with("Linked 2 games") && !text.contains("left out"));
}
