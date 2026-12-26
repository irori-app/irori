use super::*;

fn register_manage() {
    crate::i18n::register(crate::i18n::WORKSPACE_CATALOGS.scoped("manage."));
}

#[test]
fn clocks_per_language() {
    assert_eq!(clock(21, 9, "en"), "9:09 PM");
    assert_eq!(clock(0, 5, "en"), "12:05 AM");
    assert_eq!(clock(12, 0, "ko"), "오후 12:00");
    assert_eq!(clock(9, 30, "zh_Hant"), "上午9:30");
    assert_eq!(clock(9, 30, "es"), "9:30");
    assert_eq!(clock(9, 30, "de"), "09:30");
    assert_eq!(clock(21, 30, "fr"), "21:30");
}

#[test]
fn finish_today_tomorrow_or_later() {
    register_manage();
    let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 3)
        .unwrap()
        .and_hms_opt(20, 0, 0)
        .unwrap();
    assert_eq!(finish_when(now, 95 * 60, "en"), "around 9:35 PM");
    assert_eq!(finish_when(now, 5 * 3600, "en"), "tomorrow around 1:00 AM");
    assert_eq!(finish_when(now, 3 * 86_400, "en"), "in about 3 days");
}

#[test]
fn relative_times() {
    register_manage();
    let now = 1_000_000;
    assert_eq!(relative_time(now, now), "just now");
    assert_eq!(relative_time(now + 30, now), "just now");
    assert_eq!(relative_time(now - 125, now), "2 min ago");
    assert_eq!(relative_time(now - 7_200, now), "2 h ago");
    assert_eq!(relative_time(now - 90_000, now), "yesterday");
    assert_eq!(relative_time(now - 5 * 86_400, now), "5 days ago");
}

#[test]
fn rates_and_sizes() {
    assert_eq!(rate(None), "—");
    assert_eq!(rate(Some(0)), "—");
    assert_eq!(rate(Some(1536)), "1.5 KiB/s");
    assert_eq!(eta(Some(95)), "1m 35s");
    assert_eq!(size(0), None);
    assert_eq!(size(2048).as_deref(), Some("2.0 KiB"));
}
