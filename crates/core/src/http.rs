//! Shared HTTP client. One connection pool for the whole process.
//!
//! Both clients follow the user's network policy ([`crate::net`]): they
//! resolve names through [`crate::net::OfflineAwareResolver`], so nothing
//! leaves this computer while Irori works offline, and take their timeouts
//! from `iroriNetworkTimeout`.

use std::sync::Arc;
use std::time::Duration;

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use rustls_platform_verifier::BuilderVerifierExt as _;

use crate::net;

pub const USER_AGENT: &str = concat!("Irori/", env!("CARGO_PKG_VERSION"));

/// A browser-like user agent for store web APIs that reject unknown clients.
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

/// What a client is built from: its timeouts, read from the policy, and
/// whether Irori works offline: switching gives a client of its own, so no
/// connection pooled while online carries a request made offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Timeouts {
    connect: Duration,
    total: Duration,
    offline: bool,
}

/// Most recently built client for a given [`Timeouts`] policy. Returning a
/// cloned `reqwest::Client` (`Arc`-backed) avoids `Box::leak` and drops old
/// connection pools cleanly whenever the network policy changes.
type Built = Mutex<Option<(Timeouts, reqwest::Client)>>;

static CLIENTS: Lazy<Built> = Lazy::new(Default::default);
static NO_REDIRECT_CLIENTS: Lazy<Built> = Lazy::new(Default::default);
static DOWNLOAD_CLIENTS: Lazy<Built> = Lazy::new(Default::default);

fn built(
    cache: &Built,
    timeouts: Timeouts,
    make: impl FnOnce(Timeouts) -> reqwest::Client,
) -> reqwest::Client {
    let mut cache = cache.lock();
    if let Some((cached, client)) = cache.as_ref()
        && *cached == timeouts
    {
        return client.clone();
    }
    let client = make(timeouts);
    *cache = Some((timeouts, client.clone()));
    client
}

/// Build a `rustls` client configuration backed by the operating system's
/// native certificate verifier (Windows CryptoAPI, macOS Security.framework,
/// Linux native roots + webpki) using the `ring` crypto provider.
///
/// Using the platform verifier lets Windows and macOS resolve cross-signed
/// intermediates via AIA (such as Let's Encrypt Generation Y `YR1 -> Root YR`)
/// and honors system-installed root CAs. Falls back to `reqwest`'s bundled
/// `webpki-roots` if platform initialization fails.
fn platform_tls_config() -> Option<rustls::ClientConfig> {
    static CONFIG: std::sync::OnceLock<Option<rustls::ClientConfig>> = std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            // Keep ring until an intentional migration to aws-lc-rs is planned.
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            match rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .and_then(|b| b.with_platform_verifier())
            {
                Ok(cfg) => Some(cfg.with_no_client_auth()),
                Err(err) => {
                    tracing::warn!(
                        "Platform TLS verifier unavailable ({err}); falling back to bundled roots"
                    );
                    None
                }
            }
        })
        .clone()
}

fn base_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .dns_resolver(net::resolver());
    match platform_tls_config() {
        Some(tls) => builder.use_preconfigured_tls(tls),
        None => builder,
    }
}

/// The process-wide client (must be used from within the Tokio runtime).
pub fn client() -> reqwest::Client {
    let timeouts = Timeouts {
        connect: net::connect_timeout(),
        total: net::request_timeout(),
        offline: net::working_offline(),
    };
    built(&CLIENTS, timeouts, |t| {
        base_builder()
            .connect_timeout(t.connect)
            .timeout(t.total)
            .pool_idle_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(12)
            .build()
            .expect("http client")
    })
}

/// Shared client that does not follow HTTP redirects, for inspecting
/// `Location` headers without contacting third-party redirect targets.
pub fn no_redirect_client() -> reqwest::Client {
    let timeouts = Timeouts {
        connect: net::connect_timeout(),
        total: net::request_timeout(),
        offline: net::working_offline(),
    };
    built(&NO_REDIRECT_CLIENTS, timeouts, |t| {
        base_builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(t.connect)
            .timeout(t.total)
            .pool_idle_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(2)
            .build()
            .expect("no-redirect http client")
    })
}

/// GET a URL and decode JSON, failing on non-2xx statuses.
pub async fn get_json<T: serde::de::DeserializeOwned>(url: &str) -> anyhow::Result<T> {
    Ok(client()
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Client for large transfers: no total timeout, only connect and per-read
/// idle timeouts, so multi-gigabyte downloads are not cut off.
///
/// Transparent response decoding is off: downloads budget, hash, and store
/// raw bytes, so a `Content-Encoding` on the object must not inflate them.
pub fn download_client() -> reqwest::Client {
    let timeouts = Timeouts {
        connect: net::connect_timeout().max(Duration::from_secs(15)),
        // The idle time allowed between reads.
        total: net::timeout_or(Duration::from_secs(60)),
        offline: net::working_offline(),
    };
    built(&DOWNLOAD_CLIENTS, timeouts, |t| {
        base_builder()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(t.connect)
            .read_timeout(t.total)
            .pool_idle_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(32)
            .build()
            .expect("download client")
    })
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn platform_tls_config_initializes() {
        assert!(
            platform_tls_config().is_some(),
            "platform TLS verifier should initialize on desktop hosts"
        );
    }

    #[tokio::test]
    async fn no_redirect_client_returns_location_without_following() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let resp = "HTTP/1.1 301 Moved Permanently\r\nLocation: https://example.invalid/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let resp = no_redirect_client()
            .head(format!("http://{addr}/open/demo"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::MOVED_PERMANENTLY);
        assert_eq!(
            resp.headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("https://example.invalid/target")
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn download_client_passes_through_encoded_bodies_untouched() {
        // gzip("A" * 1000): 29 bytes on the wire, 1000 once decoded.
        // A misconfigured host may label game files Content-Encoding: gzip
        // even when `Accept-Encoding: identity` was asked for; the depot
        // budgets raw bytes, so decoding here would corrupt every plan.
        const GZIPPED: &[u8] = &[
            31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 115, 116, 28, 5, 163, 96, 20, 12, 119, 0, 0, 1, 46,
            160, 81, 232, 3, 0, 0,
        ];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let mut resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                GZIPPED.len()
            )
            .into_bytes();
            resp.extend_from_slice(GZIPPED);
            sock.write_all(&resp).await.unwrap();
        });

        let body = download_client()
            .get(format!("http://{addr}/votv-a09n.zip"))
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(
            body.as_ref(),
            GZIPPED,
            "downloaded bytes must stay exactly as served"
        );
        server.await.unwrap();
    }
}
