use super::*;

#[test]
fn hides_row_when_off_and_nothing_stored() {
    assert!(!should_show_row(false, None));
    assert!(!should_show_row(false, Some(None)));
    assert!(should_show_row(false, Some(Some(112_000_000))));
    assert!(should_show_row(true, None));
    assert!(should_show_row(true, Some(None)));
    assert!(should_show_row(true, Some(Some(112_000_000))));
}
