//! Shared localized formatting helpers for UI and feature crates.

/// Format a playtime duration in minutes (`"45 min"`, `"2 h"`, `"2 h 5 min"`, `"1,234 h"`).
pub fn playtime(minutes: u64) -> String {
    crate::i18n::format_playtime_keys(
        minutes,
        "library.playtime.minutes",
        "library.playtime.hours",
        "library.playtime.hours_minutes",
    )
    .to_string()
}
