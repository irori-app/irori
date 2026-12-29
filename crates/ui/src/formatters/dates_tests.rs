use chrono::TimeZone as _;

use super::*;

#[test]
fn dates_in_store_formats() {
    let date = chrono::NaiveDate::from_ymd_opt(2009, 11, 16);
    for text in [
        "2009-11-16",
        "2009-11-16T00:00:00.000Z",
        "2009-11-16T08:12:00Z",
        "16 Nov, 2009",
        "Nov 16, 2009",
        "16 November, 2009",
    ] {
        assert_eq!(parse_date(text), date, "{text}");
    }
    assert_eq!(parse_date("Coming soon"), None);
}

#[test]
fn dates_in_the_interface_language() {
    crate::i18n::register(crate::i18n::CATALOGS);
    assert_eq!(localized_date("2024-10-11T09:00:00Z"), "Oct 11, 2024");
    assert_eq!(localized_date(" soon "), "soon");
    let date = chrono::NaiveDate::from_ymd_opt(2024, 10, 11).unwrap();
    assert_eq!(calendar_date(date, false), "Oct 11");
    // Noon UTC is the same day in every time zone but the farthest.
    let noon = chrono::Utc
        .with_ymd_and_hms(2024, 10, 11, 12, 0, 0)
        .unwrap()
        .to_rfc3339();
    let local = chrono::DateTime::parse_from_rfc3339(&noon)
        .unwrap()
        .with_timezone(&chrono::Local)
        .date_naive();
    assert_eq!(localized_day(&noon), calendar_date(local, true));
    assert_eq!(localized_day("2024-10-11"), "Oct 11, 2024");
}

#[test]
fn relative_times_in_english() {
    crate::i18n::register(crate::i18n::CATALOGS);
    let now = 1_000_000;
    assert_eq!(relative_time(now, now), "just now");
    assert_eq!(relative_time(now + 30, now), "just now");
    assert_eq!(relative_time(now - 125, now), "2 min ago");
    assert_eq!(relative_time(now - 7_200, now), "2 h ago");
    assert_eq!(relative_time(now - 90_000, now), "yesterday");
    assert_eq!(relative_time(now - 5 * 86_400, now), "5 days ago");
}
