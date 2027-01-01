//! Bounded HTTPS for catalog snapshots, rotation, metrics and artifacts.
//! Apply the same destination checks on each redirect before sending it.
use anyhow::{Context as _, Result, bail, ensure};
pub use irori_core_io::net::working_offline;
use irori_core_io::{http, net};
use std::time::Duration;
use url::Url;

fn public_destination(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && match url.host() {
            Some(url::Host::Domain(name)) => {
                !name.trim_end_matches('.').eq_ignore_ascii_case("localhost")
            }
            Some(url::Host::Ipv4(ip)) => http::is_global_ip(ip.into()),
            Some(url::Host::Ipv6(ip)) => http::is_global_ip(ip.into()),
            None => false,
        }
}

/// The review sheet must not display userinfo, paths or query parameters as
/// the publisher's origin. Apply the same destination policy as a download.
pub fn display_origin(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    public_destination(&url).then(|| url.origin().ascii_serialization())
}

pub async fn fetch_bounded_bytes(url: &str, max_bytes: usize, artifact: bool) -> Result<Vec<u8>> {
    ensure!(!net::working_offline(), "catalog unavailable offline");
    let dest = Url::parse(url).context("invalid catalog URL")?;
    ensure!(
        public_destination(&dest),
        "catalog requires a public HTTPS destination"
    );
    let mut builder = http::builder()
        .dns_resolver(http::global_ip_resolver())
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 6 || !public_destination(attempt.url()) {
                attempt.error("catalog redirect refused")
            } else {
                attempt.follow()
            }
        }));
    if artifact {
        builder = builder
            .raw_body(true)
            .timeout(Some(net::timeout_or(Duration::from_secs(120))));
    }
    let mut resp = builder
        .build()?
        .get(dest)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(reqwest::Error::without_url)
        .context("fetch catalog resource")?;
    ensure!(resp.status().is_success(), "unexpected catalog response");
    if resp.content_length().is_some_and(|n| n > max_bytes as u64) {
        bail!("response exceeded {max_bytes} byte limit");
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)
        .context("read catalog response")?
    {
        append_chunk(&mut body, &chunk, max_bytes)?;
    }
    Ok(body)
}

#[test]
fn only_allow_public_https_for_catalog_and_redirects() {
    assert!(public_destination(
        &Url::parse("https://example.org/artifact").unwrap()
    ));
    for url in [
        "https://127.0.0.1/a",
        "https://[::1]/",
        "http://example.org/",
        "https://localhost./",
        "https://user@example.org/",
        "https://192.168.1.1/",
    ] {
        assert!(!public_destination(&Url::parse(url).unwrap()), "{url}");
    }
}

fn append_chunk(body: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    if chunk.len() > limit.saturating_sub(body.len()) {
        bail!("response exceeded {limit} byte limit");
    }
    body.extend_from_slice(chunk);
    Ok(())
}

#[cfg(test)]
#[test]
fn chunked_response_stops_before_exceeding_the_budget() {
    let mut body = vec![];
    append_chunk(&mut body, b"ab", 3).unwrap();
    append_chunk(&mut body, b"c", 3).unwrap();
    assert!(append_chunk(&mut body, b"more", 3).is_err());
    assert_eq!(body, b"abc");
}

#[test]
fn review_origin_is_canonical_and_never_includes_url_secrets() {
    assert_eq!(
        display_origin("https://Example.org:443/test.zip?ignored").as_deref(),
        Some("https://example.org")
    );
    assert_eq!(
        display_origin("https://example.org@another.example/hidden"),
        None
    );
    assert_eq!(display_origin("https://127.0.0.1/test.zip"), None);
}
