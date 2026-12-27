use super::*;

#[test]
fn pending_steam_count_includes_proton_override() {
    assert_eq!(pending_steam_count(true, 4, false), 4);
    assert_eq!(pending_steam_count(true, 4, true), 5);
    assert_eq!(pending_steam_count(false, 4, true), 1);
    assert_eq!(pending_steam_count(false, 4, false), 0);
}

#[test]
fn steam_sync_status_label_counts_proton_with_launch_options() {
    assert_eq!(
        steam_sync_status_label(true, 4, true, false, false),
        t_args(
            "settings.steam_bar.sidebar_unsaved_count",
            &[("count", "4")]
        )
    );
    assert_eq!(
        steam_sync_status_label(true, 4, true, true, false),
        t_args(
            "settings.steam_bar.sidebar_unsaved_count",
            &[("count", "5")]
        )
    );
    assert_eq!(
        steam_sync_status_label(false, 0, false, true, false),
        t_args(
            "settings.steam_bar.sidebar_unsaved_count",
            &[("count", "1")]
        )
    );
    assert_eq!(
        steam_sync_status_label(false, 4, true, false, true),
        t("settings.steam_bar.sidebar_synced")
    );
}
