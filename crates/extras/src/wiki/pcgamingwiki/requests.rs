//! The score queue must distinguish a provider refusing requests from a missing game.
use super::TIMEOUT;
use crate::util;
use anyhow::{Result, ensure};
use std::time::Duration;

/// Delay requested by the wiki or its edge, shared with the library worker.
#[derive(Debug, thiserror::Error)]
#[error("PCGamingWiki temporarily unavailable")]
pub struct Backoff(pub Duration);

fn refusal(status: u16, headers: &reqwest::header::HeaderMap) -> Option<Backoff> {
    let challenge = headers
        .get("cf-mitigated")
        .is_some_and(|v| v == "challenge");
    let wait = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|h| h.to_str().ok())
        .and_then(|text| {
            text.parse::<u64>().ok().or_else(|| {
                let date = time::OffsetDateTime::parse(
                    text,
                    &time::format_description::well_known::Rfc2822,
                )
                .ok()?;
                (date - time::OffsetDateTime::now_utc())
                    .whole_seconds()
                    .try_into()
                    .ok()
            })
        });
    if challenge || matches!(status, 401 | 403 | 429) || (status >= 500 && wait.is_some()) {
        Some(Backoff(Duration::from_secs(
            wait.unwrap_or(900).clamp(1, 86400),
        )))
    } else {
        None
    }
}

pub(super) async fn json(url: &str) -> Result<serde_json::Value> {
    let res = irori_core::http::client()
        .get(url)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    if let Some(pause) = refusal(res.status().as_u16(), res.headers()) {
        return Err(pause.into());
    }
    let res = res
        .error_for_status()
        .map_err(reqwest::Error::without_url)?;
    let bytes = util::read_bounded_bytes(res, 8 * 1024 * 1024, "PCGamingWiki").await?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    ensure!(value.get("error").is_none(), "PCGamingWiki API error");
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn challenge_and_throttle_are_outages_not_missing_scores() {
        let mut headers = reqwest::header::HeaderMap::new();
        assert!(refusal(404, &headers).is_none());
        assert_eq!(refusal(403, &headers).unwrap().0.as_secs(), 900);
        headers.insert("cf-mitigated", "challenge".parse().unwrap());
        assert!(refusal(200, &headers).is_some());
        headers.clear();
        headers.insert("retry-after", "2400".parse().unwrap());
        assert_eq!(refusal(429, &headers).unwrap().0.as_secs(), 2400);
        assert_eq!(refusal(503, &headers).unwrap().0.as_secs(), 2400);
    }
}
