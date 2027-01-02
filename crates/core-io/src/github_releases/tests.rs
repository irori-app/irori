use super::*;
use reqwest::header::HeaderValue;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(*k, HeaderValue::from_str(v).unwrap());
    }
    h
}

pub(super) struct TestResp {
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: String,
}

pub(super) async fn spawn_server(
    handler: impl Fn(String, String) -> TestResp + Send + Sync + 'static,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let resp = handler(path, req);
                let reason = match resp.status {
                    200 => "OK",
                    304 => "Not Modified",
                    401 => "Unauthorized",
                    403 => "Forbidden",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    _ => "Error",
                };
                let mut out = format!("HTTP/1.1 {} {reason}\r\n", resp.status);
                for (k, v) in &resp.headers {
                    out.push_str(&format!("{k}: {v}\r\n"));
                }
                out.push_str(&format!(
                    "Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.body.len(),
                    resp.body
                ));
                let _ = stream.write_all(out.as_bytes()).await;
            });
        }
    });
    (format!("http://{addr}"), handle)
}

const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <id>tag:github.com,2008:https://github.com/o/r/releases</id>
  <updated>2026-11-13T15:14:59Z</updated>
  <entry>
    <id>tag:github.com,2008:Repository/1/v2.6</id>
    <updated>2026-11-13T15:14:59Z</updated>
    <title>v2.6</title>
  </entry>
</feed>"#;

#[test]
fn feeds_of_release_endpoints() {
    assert_eq!(
        feed_url("https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases")
            .as_deref(),
        Some("https://github.com/GloriousEggroll/proton-ge-custom/releases.atom")
    );
    assert_eq!(
        feed_url("https://api.github.com/repos/doitsujin/dxvk/releases/latest").as_deref(),
        Some("https://github.com/doitsujin/dxvk/releases.atom")
    );
    assert_eq!(
        feed_url("https://api.github.com/repos/clshortfuse/renodx/releases/tags/snapshot")
            .as_deref(),
        Some("https://github.com/clshortfuse/renodx/releases.atom")
    );
    assert_eq!(
        feed_url("https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases?limit=50")
            .as_deref(),
        Some("https://dawn.wine/dawn-winery/dwproton/releases.atom")
    );
    assert_eq!(feed_url("https://example.com/releases.json"), None);
    assert!(is_github("https://api.github.com/repos/a/b/releases"));
    assert!(!is_github("https://dawn.wine/api/v1/repos/a/b/releases"));
}

#[test]
fn a_new_or_edited_release_changes_the_fingerprint() {
    let base = feed_fingerprint(FEED).unwrap();
    assert!(base.starts_with("tag:github.com,2008:Repository/1/v2.6@2026-11-13"));
    let touched = FEED.replacen(
        "<updated>2026-11-13T15:14:59Z</updated>\n  <entry>",
        "<updated>2026-11-18T00:00:00Z</updated>\n  <entry>",
        1,
    );
    assert_eq!(feed_fingerprint(&touched).as_deref(), Some(base.as_str()));
    let newer = FEED.replacen(
        "<entry>",
        "<entry><id>x/v2.7</id><updated>2026-11-18T00:00:00Z</updated></entry>\n  <entry>",
        1,
    );
    assert_ne!(feed_fingerprint(&newer).unwrap(), base);
    assert_eq!(feed_fingerprint("<html>rate limited</html>"), None);
    assert_eq!(feed_fingerprint("<feed></feed>"), None);
}

#[test]
fn automatic_checks_keep_a_reserve() {
    let now = 1_000;
    let budget = |remaining| {
        Some(Budget {
            limit: 60,
            remaining,
            reset: now + 600,
        })
    };
    assert!(may_call_api(None, now, CheckKind::Automatic).is_ok());
    assert!(may_call_api(budget(RESERVE), now, CheckKind::Automatic).is_ok());
    assert_eq!(
        may_call_api(budget(RESERVE - 1), now, CheckKind::Automatic),
        Err(RateLimited { reset: now + 600 })
    );
    assert!(may_call_api(budget(1), now, CheckKind::Manual).is_ok());
    assert!(may_call_api(budget(0), now, CheckKind::Manual).is_err());
}

#[test]
fn refusal_recognises_primary_and_secondary_limits() {
    let now = 1_000;
    let primary = headers(&[
        ("x-ratelimit-limit", "60"),
        ("x-ratelimit-remaining", "0"),
        ("x-ratelimit-reset", "4600"),
    ]);
    assert_eq!(
        refusal(403, &primary, now),
        Some(RateLimited { reset: 4_600 })
    );
    let secondary = headers(&[("retry-after", "120")]);
    assert_eq!(
        refusal(429, &secondary, now),
        Some(RateLimited { reset: 1_120 })
    );
    assert_eq!(refusal(404, &primary, now), None);
}

#[tokio::test]
async fn unchanged_atom_feed_consumes_zero_api_calls() {
    let api_hits = Arc::new(AtomicUsize::new(0));
    let feed_hits = Arc::new(AtomicUsize::new(0));
    let api_hits_c = api_hits.clone();
    let feed_hits_c = feed_hits.clone();
    let reset = util::unix_now() + 1800;

    let (base, server) = spawn_server(move |path, _req| {
        if path == "/releases.atom" {
            feed_hits_c.fetch_add(1, Ordering::SeqCst);
            TestResp {
                status: 200,
                headers: vec![],
                body: FEED.to_string(),
            }
        } else {
            api_hits_c.fetch_add(1, Ordering::SeqCst);
            TestResp {
                status: 200,
                headers: vec![
                    ("ETag".into(), "\"v2.6\"".into()),
                    ("x-ratelimit-limit".into(), "60".into()),
                    ("x-ratelimit-remaining".into(), "59".into()),
                    ("x-ratelimit-reset".into(), reset.to_string()),
                ],
                body: r#"{"tag_name":"v2.6"}"#.into(),
            }
        }
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    let api_url = format!("{base}/releases/latest");
    let feed = format!("{base}/releases.atom");

    // First call (no cache): fetches API and stores feed fingerprint + budget.
    let first = fetch_guarded_json_with(
        &api_url,
        Some(&feed),
        "dxvk",
        false,
        CheckKind::Automatic,
        &state,
        None,
        true,
    )
    .await
    .unwrap();
    assert_eq!(
        first,
        GuardedFetch::Updated(r#"{"tag_name":"v2.6"}"#.into())
    );
    assert_eq!(api_hits.load(Ordering::SeqCst), 1);

    // Second call (with cache, unchanged feed): 0 API calls!
    let second = fetch_guarded_json_with(
        &api_url,
        Some(&feed),
        "dxvk",
        true,
        CheckKind::Automatic,
        &state,
        None,
        true,
    )
    .await
    .unwrap();
    assert_eq!(second, GuardedFetch::Unchanged);
    assert_eq!(api_hits.load(Ordering::SeqCst), 1);
    assert_eq!(feed_hits.load(Ordering::SeqCst), 2);
    server.abort();
}

#[tokio::test]
async fn etag_304_and_rate_limit_refusal_are_handled_cleanly() {
    let reset = util::unix_now() + 900;
    let (base, server) = spawn_server(move |path, req| {
        if path == "/etag" {
            if req.to_ascii_lowercase().contains("if-none-match: \"abc\"") {
                TestResp {
                    status: 304,
                    headers: vec![("ETag".into(), "\"abc\"".into())],
                    body: String::new(),
                }
            } else {
                TestResp {
                    status: 200,
                    headers: vec![
                        ("ETag".into(), "\"abc\"".into()),
                        ("x-ratelimit-limit".into(), "60".into()),
                        ("x-ratelimit-remaining".into(), "20".into()),
                        ("x-ratelimit-reset".into(), reset.to_string()),
                    ],
                    body: r#"{"ok":true}"#.into(),
                }
            }
        } else {
            TestResp {
                status: 403,
                headers: vec![
                    ("x-ratelimit-limit".into(), "60".into()),
                    ("x-ratelimit-remaining".into(), "0".into()),
                    ("x-ratelimit-reset".into(), reset.to_string()),
                ],
                body: r#"{"message":"API rate limit exceeded"}"#.into(),
            }
        }
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");

    let first = fetch_guarded_json_with(
        &format!("{base}/etag"),
        None,
        "test-etag",
        false,
        CheckKind::Manual,
        &state,
        None,
        true,
    )
    .await
    .unwrap();
    assert_eq!(first, GuardedFetch::Updated(r#"{"ok":true}"#.into()));

    let second = fetch_guarded_json_with(
        &format!("{base}/etag"),
        None,
        "test-etag",
        true,
        CheckKind::Manual,
        &state,
        None,
        true,
    )
    .await
    .unwrap();
    assert_eq!(second, GuardedFetch::Unchanged);

    // Now hit a 403 rate limit endpoint: returns RateLimited and persists remaining=0.
    let err = fetch_guarded_json_with(
        &format!("{base}/limited"),
        None,
        "test-limited",
        false,
        CheckKind::Manual,
        &state,
        None,
        true,
    )
    .await
    .unwrap_err();
    let rl = rate_limited(&err).expect("should carry RateLimited");
    assert_eq!(rl.reset, reset);

    // Subsequent automatic check is rejected immediately without hitting the server.
    let err2 = fetch_guarded_json_with(
        &format!("{base}/etag"),
        None,
        "test-etag",
        false,
        CheckKind::Automatic,
        &state,
        None,
        true,
    )
    .await
    .unwrap_err();
    assert!(rate_limited(&err2).is_some());
    server.abort();
}

#[tokio::test]
async fn concurrent_burst_respects_in_flight_budget_and_releases_slots() {
    let api_hits = Arc::new(AtomicUsize::new(0));
    let api_hits_c = api_hits.clone();
    let reset = util::unix_now() + 1800;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let api_hits_c = api_hits_c.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                api_hits_c.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                let body = r#"{"ok":true}"#;
                let out = format!(
                    "HTTP/1.1 200 OK\r\n\
                     x-ratelimit-limit: 60\r\n\
                     x-ratelimit-remaining: {}\r\n\
                     x-ratelimit-reset: {reset}\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    RESERVE - 1,
                    body.len()
                );
                let _ = stream.write_all(out.as_bytes()).await;
            });
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("burst-state.json");
    // RESERVE + 1 remaining allows at most 2 concurrent Automatic calls
    // (active=0 -> 11>=10, active=1 -> 10>=10, active=2 -> 9<10 refused).
    write_state_at(
        &state,
        &CheckState {
            github: Some(Budget {
                limit: 60,
                remaining: RESERVE + 1,
                reset,
            }),
            ..Default::default()
        },
    );

    let url = format!("http://{addr}/repos/a/b/releases/latest");
    let (r1, r2, r3, r4) = tokio::join!(
        fetch_guarded_json_with(
            &url,
            None,
            "burst-1",
            false,
            CheckKind::Automatic,
            &state,
            None,
            true
        ),
        fetch_guarded_json_with(
            &url,
            None,
            "burst-2",
            false,
            CheckKind::Automatic,
            &state,
            None,
            true
        ),
        fetch_guarded_json_with(
            &url,
            None,
            "burst-3",
            false,
            CheckKind::Automatic,
            &state,
            None,
            true
        ),
        fetch_guarded_json_with(
            &url,
            None,
            "burst-4",
            false,
            CheckKind::Automatic,
            &state,
            None,
            true
        ),
    );
    let results = [r1, r2, r3, r4];
    let ok_count = results.iter().filter(|r| r.is_ok()).count();
    let limited_count = results
        .iter()
        .filter(|r| r.as_ref().err().and_then(rate_limited).is_some())
        .count();
    assert_eq!(ok_count, 2, "only 2 slots fit above RESERVE");
    assert_eq!(limited_count, 2, "excess concurrent calls must fail fast");
    assert_eq!(api_hits.load(Ordering::SeqCst), 2);
    assert!(
        !IN_FLIGHT.lock().contains_key(&state),
        "in-flight counter must be empty after calls finish"
    );
    server.abort();
}
