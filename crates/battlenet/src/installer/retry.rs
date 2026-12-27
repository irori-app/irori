// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared async HTTP retry helper with `Retry-After` parsing, exponential
//! backoff + jitter, HTTP 206 Range enforcement, and responsive cancellation.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::header::{COOKIE, RANGE, RETRY_AFTER};
use tokio::task::JoinSet;

use crate::error::{Error, Result};
use crate::http::read_bounded;

/// Default total attempts for transient HTTP errors (initial try + 3 retries).
pub(crate) const DEFAULT_MAX_ATTEMPTS: u32 = 4;

/// Upper bound on honored `Retry-After` delays.
pub(crate) const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

const BASE_BACKOFF_MS: u64 = 300;
const MAX_BACKOFF_MS: u64 = 15_000;
const CANCEL_POLL_MS: u64 = 50;

static JITTER_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Parameters for a single retryable HTTP GET request.
pub(crate) struct GetRequest<'a> {
    pub url: &'a str,
    pub context: &'static str,
    pub range: Option<&'a str>,
    pub cookie: Option<&'a str>,
    /// When `Some(code)`, only that exact HTTP status is accepted (e.g. `206` for Range).
    pub expected_status: Option<u16>,
    pub limit: u64,
    pub max_attempts: u32,
}

/// Returns `true` for HTTP statuses that warrant retry with backoff.
pub(crate) const fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500 | 502 | 503 | 504)
}

/// Returns `true` for transient `reqwest` transport/body errors.
pub(crate) fn is_retryable_reqwest(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_body() || err.is_request()
}

/// Parse an HTTP `Retry-After` header value (delta-seconds or IMF-fixdate)
/// clamped to `0..=MAX_RETRY_AFTER`.
pub(crate) fn parse_retry_after(value: &str) -> Option<Duration> {
    parse_retry_after_at(value, SystemTime::now())
}

fn parse_retry_after_at(value: &str, now: SystemTime) -> Option<Duration> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs).min(MAX_RETRY_AFTER));
    }
    let target = parse_http_date(trimmed)?;
    let delta = target.duration_since(now).unwrap_or(Duration::ZERO);
    Some(delta.min(MAX_RETRY_AFTER))
}

/// Parse an RFC 9110 IMF-fixdate (`"Wed, 21 Oct 2015 07:28:00 GMT"`) to `SystemTime`.
fn parse_http_date(raw: &str) -> Option<SystemTime> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() != 6 || parts[5] != "GMT" {
        return None;
    }
    let day: u32 = parts[1].parse().ok()?;
    let month: u32 = match parts[2] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let mut hms = parts[4].split(':');
    let hour: u64 = hms.next()?.parse().ok()?;
    let min: u64 = hms.next()?.parse().ok()?;
    let sec: u64 = hms.next()?.parse().ok()?;
    if hms.next().is_some()
        || !(1970..=9999).contains(&year)
        || !(1..=31).contains(&day)
        || hour > 23
        || min > 59
        || sec > 60
    {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    let unix_secs = u64::try_from(days)
        .ok()?
        .checked_mul(86_400)?
        .checked_add(hour * 3_600 + min * 60 + sec)?;
    UNIX_EPOCH.checked_add(Duration::from_secs(unix_secs))
}

/// Howard Hinnant's civil-from-days inverse: days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = u64::try_from(y.rem_euclid(400)).ok()?;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let total = era
        .checked_mul(146_097)?
        .checked_add(i64::try_from(doe).ok()?)?;
    total.checked_sub(719_468)
}

/// Compute delay for retry `attempt` (0-indexed), honoring `retry_after` if present.
pub(crate) fn backoff_delay(attempt: u32, retry_after: Option<Duration>) -> Duration {
    if let Some(delay) = retry_after {
        return delay.min(MAX_RETRY_AFTER);
    }
    let exp = BASE_BACKOFF_MS
        .saturating_mul(1u64 << attempt.min(6))
        .min(MAX_BACKOFF_MS);
    let jitter_window = (exp / 4).max(1);
    let seed = JITTER_COUNTER
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_mul(6_364_136_223_846_793_005)
        ^ u64::from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos(),
        );
    let jitter = seed % jitter_window;
    Duration::from_millis(exp.saturating_add(jitter).min(MAX_BACKOFF_MS))
}

/// Sleep for `delay` while aborting promptly if `cancel` is set.
pub(crate) async fn sleep_cancelable(delay: Duration, cancel: Option<&AtomicBool>) -> Result<()> {
    if is_cancelled(cancel) {
        return Err(Error::Cancelled);
    }
    if delay.is_zero() {
        return Ok(());
    }
    let Some(flag) = cancel else {
        tokio::time::sleep(delay).await;
        return Ok(());
    };
    let deadline = Instant::now() + delay;
    loop {
        if flag.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Ok(());
        };
        if remaining.is_zero() {
            return Ok(());
        }
        tokio::time::sleep(remaining.min(Duration::from_millis(CANCEL_POLL_MS))).await;
    }
}

/// Await the next task in `active` while polling `cancel` concurrently so
/// cancellation interrupts in-flight tasks instead of stalling until one finishes.
pub(crate) async fn wait_next_or_cancel<T: 'static>(
    active: &mut JoinSet<T>,
    cancel: Option<&AtomicBool>,
    task_cancel: &AtomicBool,
) -> Result<Option<std::result::Result<T, tokio::task::JoinError>>> {
    if is_cancelled(cancel) {
        task_cancel.store(true, Ordering::Relaxed);
        active.abort_all();
        return Err(Error::Cancelled);
    }
    let Some(flag) = cancel else {
        return Ok(active.join_next().await);
    };
    let mut tick = tokio::time::interval(Duration::from_millis(CANCEL_POLL_MS));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    loop {
        tokio::select! {
            joined = active.join_next() => {
                if flag.load(Ordering::Relaxed) {
                    task_cancel.store(true, Ordering::Relaxed);
                    active.abort_all();
                    return Err(Error::Cancelled);
                }
                return Ok(joined);
            }
            _ = tick.tick() => {
                if flag.load(Ordering::Relaxed) {
                    task_cancel.store(true, Ordering::Relaxed);
                    active.abort_all();
                    return Err(Error::Cancelled);
                }
            }
        }
    }
}

/// Perform an HTTP GET with bounded body read, `Retry-After` honoring,
/// exponential backoff + jitter on retryable failures, and fast failure on non-retryable 4xx.
pub(crate) async fn get_with_retry(
    client: &reqwest::Client,
    req: &GetRequest<'_>,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>> {
    let max_attempts = req.max_attempts.max(1);
    for attempt in 0..max_attempts {
        if is_cancelled(cancel) {
            return Err(Error::Cancelled);
        }
        let mut builder = client.get(req.url);
        if let Some(range_header) = req.range {
            builder = builder.header(RANGE, range_header);
        }
        if let Some(cookie_header) = req.cookie {
            builder = builder.header(COOKIE, cookie_header);
        }
        let resp = match builder.send().await {
            Ok(resp) => resp,
            Err(err) => {
                let retryable = is_retryable_reqwest(&err);
                let mapped = Error::from_reqwest(req.context, err);
                if retryable && attempt + 1 < max_attempts {
                    sleep_cancelable(backoff_delay(attempt, None), cancel).await?;
                    continue;
                }
                return Err(mapped);
            }
        };

        let status = resp.status();
        let code = status.as_u16();
        let retry_after = resp
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_retry_after);

        let status_ok = match req.expected_status {
            Some(expected) => code == expected,
            None => status.is_success(),
        };
        if !status_ok {
            let err = Error::Http {
                context: req.context,
                status: Some(code),
                message: match req.expected_status {
                    Some(expected) => format!("HTTP status {code} (expected {expected})"),
                    None => format!("HTTP status {code}"),
                },
            };
            if is_retryable_status(code) && attempt + 1 < max_attempts {
                sleep_cancelable(backoff_delay(attempt, retry_after), cancel).await?;
                continue;
            }
            return Err(err);
        }

        match read_bounded(resp, req.limit, req.context, cancel).await {
            Ok(bytes) => return Ok(bytes),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(err @ Error::ResponseTooLarge { .. }) => return Err(err),
            Err(err) => {
                if attempt + 1 < max_attempts {
                    sleep_cancelable(backoff_delay(attempt, None), cancel).await?;
                    continue;
                }
                return Err(err);
            }
        }
    }
    Err(Error::format(req.context, "HTTP retry loop exhausted"))
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_retry_after_delta_and_http_date() {
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        assert_eq!(parse_retry_after_at("5", now), Some(Duration::from_secs(5)));
        assert_eq!(parse_retry_after_at(" 999 ", now), Some(MAX_RETRY_AFTER));
        assert_eq!(parse_retry_after_at("", now), None);
        assert_eq!(parse_retry_after_at("not-a-date", now), None);

        // 1_700_000_000 = Tue, 14 Nov 2023 22:13:20 GMT -> +20s = 22:13:40 GMT
        assert_eq!(
            parse_retry_after_at("Tue, 14 Nov 2023 22:13:40 GMT", now),
            Some(Duration::from_secs(20))
        );
        // Past date clamps to zero.
        assert_eq!(
            parse_retry_after_at("Wed, 21 Oct 2015 07:28:00 GMT", now),
            Some(Duration::ZERO)
        );
        // Far future clamps to MAX_RETRY_AFTER.
        assert_eq!(
            parse_retry_after_at("Tue, 14 Nov 2023 23:00:00 GMT", now),
            Some(MAX_RETRY_AFTER)
        );
    }

    #[test]
    fn classifies_retryable_statuses_accurately() {
        for retryable in [408, 429, 500, 502, 503, 504] {
            assert!(is_retryable_status(retryable), "{retryable}");
        }
        for fatal in [200, 206, 400, 401, 403, 404, 410, 416] {
            assert!(!is_retryable_status(fatal), "{fatal}");
        }
    }

    #[tokio::test]
    async fn sleep_cancelable_exits_promptly_on_cancel() {
        let cancel = AtomicBool::new(true);
        let err = sleep_cancelable(Duration::from_secs(30), Some(&cancel))
            .await
            .expect_err("must cancel");
        assert!(matches!(err, Error::Cancelled));
    }
}
