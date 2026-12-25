// SPDX-License-Identifier: GPL-3.0-or-later
//! RFC 6265 cookie scoping, `Set-Cookie` parsing, and HTTP-date handling for
//! Battle.net web account sessions.

use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::header::HeaderValue;
use url::Url;

use super::SessionCookie;

/// Allowed cookie domains for real Battle.net account sessions.
const ACCOUNT_COOKIE_DOMAINS: &[&str] = &["battle.net", "blizzard.com"];

/// Whether `domain` belongs to Battle.net / Blizzard.
pub fn is_account_cookie_domain(domain: &str) -> bool {
    let host = domain.trim_start_matches('.').to_ascii_lowercase();
    ACCOUNT_COOKIE_DOMAINS.iter().any(|site| {
        host == *site
            || host
                .strip_suffix(site)
                .is_some_and(|prefix| prefix.ends_with('.') && prefix.len() > 1)
    })
}

pub(crate) fn is_loopback_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Whether `host` domain-matches `domain` (exact match or subdomain suffix).
fn host_domain_matches(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

/// RFC 6265 host matching: leading-dot cookies match the domain and subdomains;
/// host-only cookies (no leading dot) match only the exact host.
pub(crate) fn cookie_matches_host(cookie_domain: &str, host: &str) -> bool {
    if !is_account_cookie_domain(cookie_domain) {
        return false;
    }
    let host_lower = host.to_ascii_lowercase();
    let trimmed = cookie_domain.trim_start_matches('.').to_ascii_lowercase();
    if cookie_domain.starts_with('.') {
        host_domain_matches(&host_lower, &trimmed)
    } else {
        host_lower == trimmed
    }
}

/// RFC 6265 §5.1.4 path boundary matching (`/login` matches `/login` and
/// `/login/en`, never `/login-other`).
pub(crate) fn cookie_path_matches(req_path: &str, cookie_path: &str) -> bool {
    let cpath = if cookie_path.starts_with('/') {
        cookie_path
    } else {
        "/"
    };
    req_path == cpath
        || (req_path.starts_with(cpath)
            && (cpath.ends_with('/') || req_path.as_bytes().get(cpath.len()) == Some(&b'/')))
}

/// RFC 6265 §5.1.4 default-path of a request path: everything before the last
/// `/`, or `"/"` if absent or at index 0.
pub(crate) fn default_path(request_path: &str) -> String {
    if !request_path.starts_with('/') {
        return "/".to_owned();
    }
    match request_path.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(end) => request_path.get(..end).unwrap_or("/").to_owned(),
    }
}

pub(crate) fn build_cookie_header(
    url: &Url,
    cookies: &[SessionCookie],
    now: i64,
) -> Option<HeaderValue> {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let is_loopback = is_loopback_host(&host);
    let is_https = url.scheme() == "https";
    let req_path = url.path();
    let mut pairs = Vec::new();
    for cookie in cookies {
        if cookie.name.is_empty()
            || cookie.value.is_empty()
            || cookie.name.contains([';', '=', '\r', '\n'])
            || cookie.value.contains([';', '\r', '\n'])
        {
            continue;
        }
        if cookie.expires.is_some_and(|exp| exp <= now) {
            continue;
        }
        if !is_loopback && cookie.secure && !is_https {
            continue;
        }
        if !is_loopback && !cookie_matches_host(&cookie.domain, &host) {
            continue;
        }
        if !cookie_path_matches(req_path, &cookie.path) {
            continue;
        }
        pairs.push(format!("{}={}", cookie.name, cookie.value));
    }
    if pairs.is_empty() {
        return None;
    }
    HeaderValue::from_str(&pairs.join("; ")).ok()
}

pub(crate) fn collect_set_cookies<'a>(
    url: &Url,
    headers: impl IntoIterator<Item = &'a HeaderValue>,
    jar: &mut Vec<SessionCookie>,
) {
    let request_host = url
        .host_str()
        .unwrap_or("account.battle.net")
        .to_ascii_lowercase();
    let allow_loopback = is_loopback_host(&request_host);
    let req_default_path = default_path(url.path());
    let now = unix_now();
    for header in headers {
        let Ok(raw) = header.to_str() else { continue };
        let Some((cookie, remove)) = parse_set_cookie(raw, &request_host, &req_default_path, now)
        else {
            continue;
        };
        if !allow_loopback && !is_account_cookie_domain(&cookie.domain) {
            continue;
        }
        jar.retain(|c| {
            !(c.name == cookie.name
                && c.domain.eq_ignore_ascii_case(&cookie.domain)
                && c.path == cookie.path)
        });
        if !remove {
            jar.push(cookie);
        }
    }
}

pub(crate) fn parse_set_cookie(
    raw: &str,
    request_host: &str,
    default_cookie_path: &str,
    now: i64,
) -> Option<(SessionCookie, bool)> {
    let mut parts = raw.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let name = name.trim();
    let value = value.trim();
    if name.is_empty() {
        return None;
    }

    let host_lower = request_host.to_ascii_lowercase();
    let mut explicit_domain: Option<String> = None;
    let mut path = if default_cookie_path.starts_with('/') {
        default_cookie_path.to_owned()
    } else {
        "/".to_owned()
    };
    let mut secure = false;
    let mut http_only = false;
    let mut max_age: Option<i64> = None;
    let mut expires_attr: Option<i64> = None;

    for attr in parts {
        let trimmed = attr.trim();
        if trimmed.eq_ignore_ascii_case("secure") {
            secure = true;
        } else if trimmed.eq_ignore_ascii_case("httponly") {
            http_only = true;
        } else if let Some((k, v)) = trimmed.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("domain") && !v.is_empty() {
                explicit_domain = Some(v.to_owned());
            } else if k.eq_ignore_ascii_case("path") && v.starts_with('/') {
                path = v.to_owned();
            } else if k.eq_ignore_ascii_case("max-age")
                && let Ok(secs) = v.parse::<i64>()
            {
                max_age = Some(secs);
            } else if k.eq_ignore_ascii_case("expires") {
                expires_attr = parse_http_date(v);
            }
        }
    }

    let domain = match explicit_domain {
        Some(raw_dom) => {
            let trimmed = raw_dom.trim_start_matches('.').to_ascii_lowercase();
            if trimmed.is_empty() || !host_domain_matches(&host_lower, &trimmed) {
                return None;
            }
            format!(".{trimmed}")
        }
        None => host_lower,
    };

    // RFC 6265 §5.3: Max-Age takes precedence over Expires.
    let (expires, expired) = match max_age {
        Some(secs) if secs <= 0 => (None, true),
        Some(secs) => (Some(now.saturating_add(secs)), false),
        None => match expires_attr {
            Some(at) if at <= now => (Some(at), true),
            Some(at) => (Some(at), false),
            None => (None, false),
        },
    };

    let remove = expired || value.is_empty();
    Some((
        SessionCookie {
            name: name.to_owned(),
            value: value.to_owned(),
            domain,
            path,
            secure,
            http_only,
            expires,
        },
        remove,
    ))
}

/// Parse RFC 1123 (`Wed, 21 Oct 2015 07:28:00 GMT`) or hyphenated
/// (`Wed, 21-Oct-2015 07:28:00 GMT`) HTTP-date timestamps into Unix seconds.
pub(crate) fn parse_http_date(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let without_weekday = trimmed
        .split_once(',')
        .map_or(trimmed, |(_, rest)| rest)
        .trim();
    let mut fields = without_weekday.split_whitespace();
    let first = fields.next()?;
    let (day_s, month_s, year_s) = if first.contains('-') {
        let mut parts = first.split('-');
        (parts.next()?, parts.next()?, parts.next()?)
    } else {
        (first, fields.next()?, fields.next()?)
    };
    let day: i64 = day_s.parse().ok()?;
    let month = match month_s.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let mut year: i64 = year_s.parse().ok()?;
    if year < 100 {
        year += if year >= 70 { 1900 } else { 2000 };
    }
    let mut clock = fields.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    if !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, domain: &str, path: &str, secure: bool) -> SessionCookie {
        SessionCookie {
            name: name.to_owned(),
            value: "secret-val".to_owned(),
            domain: domain.to_owned(),
            path: path.to_owned(),
            secure,
            http_only: true,
            expires: None,
        }
    }

    #[test]
    fn host_only_cookies_do_not_leak_to_subdomains() {
        assert!(cookie_matches_host(
            "account.battle.net",
            "account.battle.net"
        ));
        assert!(!cookie_matches_host(
            "account.battle.net",
            "us.account.battle.net"
        ));
        assert!(!cookie_matches_host("battle.net", "account.battle.net"));

        assert!(cookie_matches_host(".battle.net", "battle.net"));
        assert!(cookie_matches_host(".battle.net", "account.battle.net"));
        assert!(cookie_matches_host(".battle.net", "us.account.battle.net"));
        assert!(!cookie_matches_host(".battle.net", "evilbattle.net"));
    }

    #[test]
    fn enforces_secure_and_rfc6265_path_boundaries() {
        let cookies = vec![
            cookie("SEC", ".battle.net", "/", true),
            cookie("PLAIN", ".battle.net", "/", false),
            cookie("LOGIN", ".battle.net", "/login", true),
            cookie("HOST", "account.battle.net", "/", true),
        ];

        let http_url = Url::parse("http://account.battle.net/").unwrap();
        let hdr_http = build_cookie_header(&http_url, &cookies, 1_000)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(hdr_http, "PLAIN=secret-val");

        let login_other = Url::parse("https://account.battle.net/login-other").unwrap();
        let hdr_other = build_cookie_header(&login_other, &cookies, 1_000)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert!(hdr_other.contains("SEC="));
        assert!(hdr_other.contains("HOST="));
        assert!(!hdr_other.contains("LOGIN="));

        let login_sub = Url::parse("https://us.account.battle.net/login/en/").unwrap();
        let hdr_sub = build_cookie_header(&login_sub, &cookies, 1_000)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert!(hdr_sub.contains("LOGIN="));
        assert!(hdr_sub.contains("SEC="));
        assert!(!hdr_sub.contains("HOST="));
    }

    #[test]
    fn set_cookie_validates_domain_default_path_and_expires() {
        let now = 1_700_000_000;
        // Cross-domain injection (us.account.battle.net setting Domain=blizzard.com) rejected.
        assert!(
            parse_set_cookie(
                "EVIL=1; Domain=blizzard.com; Path=/",
                "us.account.battle.net",
                "/login",
                now
            )
            .is_none()
        );
        // Sibling subdomain rejected.
        assert!(
            parse_set_cookie(
                "EVIL=1; Domain=eu.account.battle.net",
                "us.account.battle.net",
                "/login",
                now
            )
            .is_none()
        );
        // Valid explicit Domain normalized with leading dot; missing Path uses default_path.
        let (dom, remove) = parse_set_cookie(
            "bnet.pam=abc; Domain=battle.net; Secure; HttpOnly; Expires=Wed, 21 Oct 2026 07:28:00 GMT",
            "us.account.battle.net",
            &default_path("/login/en/"),
            now,
        )
        .expect("valid domain cookie");
        assert!(!remove);
        assert_eq!(dom.domain, ".battle.net");
        assert_eq!(dom.path, "/login/en");
        assert!(dom.expires.is_some_and(|exp| exp > now));

        // Past Expires with non-empty sentinel value deletes cookie.
        let (_, remove_expired) = parse_set_cookie(
            "JSESSIONID=deleted; Expires=Thu, 01-Jan-1970 00:00:00 GMT",
            "account.battle.net",
            "/",
            now,
        )
        .expect("expired cookie");
        assert!(remove_expired);

        // Max-Age wins over past Expires.
        let (override_cookie, remove_override) = parse_set_cookie(
            "SESSION=live; Max-Age=300; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            "account.battle.net",
            "/",
            now,
        )
        .expect("max-age wins");
        assert!(!remove_override);
        assert_eq!(override_cookie.expires, Some(now + 300));
    }

    #[test]
    fn default_path_follows_rfc6265() {
        assert_eq!(default_path(""), "/");
        assert_eq!(default_path("/"), "/");
        assert_eq!(default_path("/api"), "/");
        assert_eq!(default_path("/api/"), "/api");
        assert_eq!(default_path("/login/en/password"), "/login/en");
    }
}
