use super::*;

#[test]
fn summary_uses_no_changes_when_all_counts_are_zero() {
    crate::i18n::register();
    assert_eq!(
        summary(&SunshineReport::default()),
        t("settings.sunshine.no_changes")
    );
    assert_eq!(
        summary(&SunshineReport {
            added: 1,
            updated: 2,
            removed: 0,
            ..Default::default()
        }),
        t_args(
            "settings.sunshine.changes",
            &[("added", "1"), ("updated", "2"), ("removed", "0")],
        )
    );
}
