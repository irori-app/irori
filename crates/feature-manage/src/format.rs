//! Text formatting shared by the management screens.

use gpui_kit::SharedString;
use irori_ui::i18n::t_args;

pub(crate) fn format_last_played(rfc3339: &str, now_ts: u64) -> String {
    let trimmed = rfc3339.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        let ts = u64::try_from(dt.timestamp()).unwrap_or(0);
        if ts > 0 && now_ts.saturating_sub(ts) <= 30 * 86_400 {
            return irori_ui::dates::relative_time(ts, now_ts).to_string();
        }
    }
    irori_ui::dates::localized_day(trimmed)
}

pub(crate) fn format_about_playtime(minutes: u64) -> SharedString {
    let (h, m) = (minutes / 60, minutes % 60);
    if h == 0 {
        t_args(
            "manage.news.about.minutes",
            &[("minutes", &minutes.to_string())],
        )
    } else if m == 0 {
        t_args("manage.news.about.hours", &[("hours", &h.to_string())])
    } else {
        t_args(
            "manage.news.about.hours_minutes",
            &[("hours", &h.to_string()), ("minutes", &m.to_string())],
        )
    }
}
