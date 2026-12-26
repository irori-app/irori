//! Pure parsing and formatting helpers for the Edit Playtime & Manual Sessions dialog.

use chrono::{Datelike as _, NaiveDate};
use gpui_kit::SharedString;
use irori_services_backups::ManualSessionDate;

use crate::stats::text;

const MIN_YEAR: i32 = 1970;
const MAX_YEAR: i32 = 2100;

/// Input precision mode in the "Log sessions" tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ManualPrecision {
    #[default]
    Day,
    Month,
}

/// The seconds `hours` and `minutes` stand for; `None` when either is not a
/// whole number or minutes reach an hour.
pub(crate) fn parse_duration(hours: &str, minutes: &str) -> Option<u64> {
    let read = |s: &str| match s.trim() {
        "" => Some(0),
        s => s.parse::<u64>().ok(),
    };
    let (h, m) = (read(hours)?, read(minutes)?);
    (m < 60 && (h < 1_000_000 || (h == 1_000_000 && m == 0))).then(|| h * 3600 + m * 60)
}

/// Strict positive duration (`> 0`) for manual session log entries.
pub(crate) fn parse_positive_duration(hours: &str, minutes: &str) -> Option<u64> {
    parse_duration(hours, minutes).filter(|s| *s > 0)
}

/// Parse a user-typed `YYYY-MM-DD` or `YYYY-MM` date string under `precision`.
pub(crate) fn parse_manual_date(
    precision: ManualPrecision,
    input: &str,
) -> Option<ManualSessionDate> {
    let raw = input.trim();
    match precision {
        ManualPrecision::Day => {
            let date = NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()?;
            (MIN_YEAR..=MAX_YEAR)
                .contains(&date.year())
                .then_some(ManualSessionDate::Day(date))
        }
        ManualPrecision::Month => {
            let (y, m) = raw.split_once('-')?;
            if y.len() != 4 || m.is_empty() || m.len() > 2 {
                return None;
            }
            let year = y.parse::<i32>().ok()?;
            let month = m.parse::<u32>().ok()?;
            ((MIN_YEAR..=MAX_YEAR).contains(&year) && (1..=12).contains(&month))
                .then_some(ManualSessionDate::Month { year, month })
        }
    }
}

/// Format a [`ManualSessionDate`] back into its canonical editable text form.
pub(crate) fn format_date_input(date: ManualSessionDate) -> String {
    match date {
        ManualSessionDate::Day(d) => d.format("%Y-%m-%d").to_string(),
        ManualSessionDate::Month { year, month } => format!("{year:04}-{month:02}"),
    }
}

/// Default input text for `precision` on `today`.
pub(crate) fn default_date_input(precision: ManualPrecision, today: NaiveDate) -> String {
    match precision {
        ManualPrecision::Day => today.format("%Y-%m-%d").to_string(),
        ManualPrecision::Month => format!("{:04}-{:02}", today.year(), today.month()),
    }
}

/// Adapt the current date input string cleanly when toggling between Day and Month modes.
pub(crate) fn convert_date_input(
    current: &str,
    target: ManualPrecision,
    today: NaiveDate,
) -> String {
    let trimmed = current.trim();
    match target {
        ManualPrecision::Month => {
            if let Some(ManualSessionDate::Day(d)) =
                parse_manual_date(ManualPrecision::Day, trimmed)
            {
                return format!("{:04}-{:02}", d.year(), d.month());
            }
            if let Some(m) = parse_manual_date(ManualPrecision::Month, trimmed) {
                return format_date_input(m);
            }
            default_date_input(ManualPrecision::Month, today)
        }
        ManualPrecision::Day => {
            if let Some(d) = parse_manual_date(ManualPrecision::Day, trimmed) {
                return format_date_input(d);
            }
            if let Some(ManualSessionDate::Month { year, month }) =
                parse_manual_date(ManualPrecision::Month, trimmed)
            {
                let day = if year == today.year() && month == today.month() {
                    today.day()
                } else {
                    1
                };
                if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
                    return d.format("%Y-%m-%d").to_string();
                }
            }
            default_date_input(ManualPrecision::Day, today)
        }
    }
}

/// Localized display label for one logged manual session date.
pub(crate) fn format_entry_date(date: ManualSessionDate) -> SharedString {
    match date {
        ManualSessionDate::Day(d) => text::long_date(d),
        ManualSessionDate::Month { year, month } => {
            let d = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_default();
            text::month_year(d)
        }
    }
}

/// Localized duration string (`2h 30m`).
pub(crate) fn format_playtime(seconds: u64) -> SharedString {
    text::duration(seconds)
}
