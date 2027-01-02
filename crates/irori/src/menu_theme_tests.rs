use super::*;

#[test]
fn asks_for_the_themes_mode_on_builds_that_take_it() {
    assert_eq!(app_mode(true, Some(19045)), Some(AppMode::ForceDark));
    assert_eq!(app_mode(false, Some(22631)), Some(AppMode::ForceLight));
    assert_eq!(app_mode(true, Some(FIRST_BUILD)), Some(AppMode::ForceDark));
}

#[test]
fn leaves_older_and_unknown_builds_alone() {
    // 1809's ordinal 135 takes a bool, not a mode.
    assert_eq!(app_mode(true, Some(17763)), None);
    assert_eq!(app_mode(false, None), None);
}
