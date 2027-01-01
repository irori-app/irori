use irori_engines::RecommendationReason;

use super::recommendation_reason_text;

#[test]
fn recommendation_reason_text_covers_all_variants() {
    crate::i18n::register();
    for reason in [
        RecommendationReason::Default,
        RecommendationReason::Accuracy,
        RecommendationReason::Compatibility,
        RecommendationReason::Performance,
        RecommendationReason::Features,
    ] {
        let text = recommendation_reason_text(reason, "Sega Saturn");
        assert!(
            text.contains("Sega Saturn"),
            "missing system name in {text:?} for {reason:?}"
        );
        assert!(
            !text.contains("{system}"),
            "unexpanded placeholder in {text:?} for {reason:?}"
        );
    }
}
