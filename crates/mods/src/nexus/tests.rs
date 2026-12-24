use super::*;
use reqwest::header::HeaderValue;

#[test]
fn rate_limit_triggers_on_429_or_zero_quota_and_respects_retry_after() {
    let mut h = HeaderMap::new();
    assert_eq!(parse_rate_limit_delay(StatusCode::OK, &h), None);

    h.insert("x-rl-hourly-remaining", HeaderValue::from_static("100"));
    assert_eq!(parse_rate_limit_delay(StatusCode::OK, &h), None);

    h.insert("x-rl-hourly-remaining", HeaderValue::from_static("0"));
    assert_eq!(
        parse_rate_limit_delay(StatusCode::OK, &h),
        Some(DEFAULT_COOLDOWN_SECS)
    );

    let mut h2 = HeaderMap::new();
    h2.insert("retry-after", HeaderValue::from_static("120"));
    assert_eq!(
        parse_rate_limit_delay(StatusCode::TOO_MANY_REQUESTS, &h2),
        Some(120)
    );

    let mut h3 = HeaderMap::new();
    h3.insert("x-rl-daily-remaining", HeaderValue::from_static("0"));
    h3.insert("retry-after", HeaderValue::from_static("99999"));
    assert_eq!(
        parse_rate_limit_delay(StatusCode::OK, &h3),
        Some(MAX_COOLDOWN_SECS)
    );
}

#[test]
fn parses_nexus_game_domain_and_avoids_sequel_mismatch() {
    let v = serde_json::json!({
        "data": {
            "games": {
                "nodes": [
                    { "name": "Final Fantasy VII Remake", "domainName": "finalfantasy7remake" },
                    { "name": "Dead Island", "domainName": "deadisland" }
                ]
            }
        }
    });
    assert_eq!(
        parse_game_domain(&v, "Final Fantasy VII Remake").as_deref(),
        Some("finalfantasy7remake")
    );
    assert_eq!(parse_game_domain(&v, "Dead Island 2"), None);
}

#[test]
fn a_series_prefix_is_dropped_when_looking_up_the_nexus_game() {
    let c = super::domain_candidates("The Elder Scrolls V: Skyrim Special Edition");
    assert!(c.iter().any(|x| x == "Skyrim Special Edition"), "{c:?}");
    assert_eq!(c[0], "The Elder Scrolls V: Skyrim Special Edition");
    let c = super::domain_candidates("Starfield");
    assert_eq!(c, ["Starfield"]);
}
