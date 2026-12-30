use super::*;

#[test]
fn tiers_and_hours() {
    assert_eq!(tier_label("platinum"), "Platinum");
    assert_eq!(tier_label("GOLD"), "Gold");
    assert_eq!(tier_label(""), "");
    crate::i18n::register();
    assert_eq!(hours(Some(12.4)), "12 h 24 min");
    assert_eq!(hours(None), "–");
}
