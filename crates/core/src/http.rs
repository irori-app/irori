//! Shared HTTP client. One connection pool for the whole process.
//!
//! Both clients follow the user's network policy ([`crate::net`]): they
//! resolve names through [`crate::net::OfflineAwareResolver`], so nothing
//! leaves this computer while Irori works offline, and take their timeouts
//! from `iroriNetworkTimeout`.

use std::collections::HashMap;
use std::time::Duration;

use once_cell::sync::Lazy;
use parking_lot::Mutex;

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

/// Clients already built, by their timeouts. Callers hold `&'static`
/// references, so a client is never dropped; a new one is built only for
/// policies not seen before, which only a settings change brings, so this
/// stays a handful of entries.
type Built = Mutex<HashMap<Timeouts, &'static reqwest::Client>>;

static CLIENTS: Lazy<Built> = Lazy::new(Default::default);
static NO_REDIRECT_CLIENTS: Lazy<Built> = Lazy::new(Default::default);
static DOWNLOAD_CLIENTS: Lazy<Built> = Lazy::new(Default::default);

fn built(
    cache: &Built,
    timeouts: Timeouts,
    make: impl FnOnce(Timeouts) -> reqwest::Client,
) -> &'static reqwest::Client {
    let mut cache = cache.lock();
    let client: &&'static reqwest::Client = cache
        .entry(timeouts)
        .or_insert_with(|| Box::leak(Box::new(make(timeouts))));
    client
}

/// The process-wide client (must be used from within the Tokio runtime).
pub fn client() -> &'static reqwest::Client {
    let timeouts = Timeouts {
        connect: net::connect_timeout(),
        total: net::request_timeout(),
        offline: net::working_offline(),
    };
    built(&CLIENTS, timeouts, |t| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .dns_resolver(net::resolver())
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
pub fn no_redirect_client() -> &'static reqwest::Client {
    let timeouts = Timeouts {
        connect: net::connect_timeout(),
        total: net::request_timeout(),
        offline: net::working_offline(),
    };
    built(&NO_REDIRECT_CLIENTS, timeouts, |t| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .dns_resolver(net::resolver())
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
pub fn download_client() -> &'static reqwest::Client {
    let timeouts = Timeouts {
        connect: net::connect_timeout().max(Duration::from_secs(15)),
        // The idle time allowed between reads.
        total: net::timeout_or(Duration::from_secs(60)),
        offline: net::working_offline(),
    };
    built(&DOWNLOAD_CLIENTS, timeouts, |t| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .dns_resolver(net::resolver())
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
