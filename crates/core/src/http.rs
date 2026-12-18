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
            #[allow(
                deprecated,
                reason = "upstream API retained until next major dependency bump"
            )]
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

/// TLS verification mode for clients built via [`builder`] or [`download_builder`].
#[derive(Debug, Clone, Default)]
pub enum TlsMode {
    /// Operating system native certificate verifier via `rustls-platform-verifier`
    /// with fallback to `reqwest`'s bundled roots.
    #[default]
    Platform,
    /// Caller-provided `rustls::ClientConfig` (for example Sunshine TOFU pinning).
    Preconfigured(Box<rustls::ClientConfig>),
    /// Accept self-signed or invalid certificates (only for loopback services
    /// such as a local Sunshine web UI).
    DangerAcceptInvalidCerts,
}

struct DynCookieStore(Arc<dyn reqwest::cookie::CookieStore>);

impl reqwest::cookie::CookieStore for DynCookieStore {
    fn set_cookies(
        &self,
        cookie_headers: &mut dyn Iterator<Item = &reqwest::header::HeaderValue>,
        url: &reqwest::Url,
    ) {
        self.0.set_cookies(cookie_headers, url);
    }

    fn cookies(&self, url: &reqwest::Url) -> Option<reqwest::header::HeaderValue> {
        self.0.cookies(url)
    }
}

/// Shared `reqwest::Client` builder enforcing Irori's offline-aware DNS policy,
/// platform TLS verifier, timeouts, and connection-pool defaults.
pub struct HttpClientBuilder {
    user_agent: Option<String>,
    tls: TlsMode,
    offline_aware: bool,
    redirect: reqwest::redirect::Policy,
    connect_timeout: Option<Duration>,
    timeout: Option<Duration>,
    read_timeout: Option<Duration>,
    raw_body: bool,
    cookie_store: bool,
    cookie_provider: Option<Arc<dyn reqwest::cookie::CookieStore>>,
    default_headers: Option<reqwest::header::HeaderMap>,
    pool_idle_timeout: Option<Duration>,
    pool_max_idle_per_host: Option<usize>,
}

impl HttpClientBuilder {
    pub fn user_agent(mut self, ua: Option<impl Into<String>>) -> Self {
        self.user_agent = ua.map(Into::into);
        self
    }

    pub fn tls(mut self, tls: TlsMode) -> Self {
        self.tls = tls;
        self
    }

    pub fn offline_aware(mut self, enabled: bool) -> Self {
        self.offline_aware = enabled;
        self
    }

    pub fn redirect(mut self, policy: reqwest::redirect::Policy) -> Self {
        self.redirect = policy;
        self
    }

    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = Some(timeout);
        self
    }

    pub fn timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn read_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.read_timeout = timeout;
        self
    }

    pub fn raw_body(mut self, enabled: bool) -> Self {
        self.raw_body = enabled;
        self
    }

    pub fn cookie_store(mut self, enabled: bool) -> Self {
        self.cookie_store = enabled;
        self
    }

    pub fn cookie_provider(mut self, store: Arc<dyn reqwest::cookie::CookieStore>) -> Self {
        self.cookie_provider = Some(store);
        self
    }

    pub fn default_headers(mut self, headers: reqwest::header::HeaderMap) -> Self {
        self.default_headers = Some(headers);
        self
    }

    pub fn pool_idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.pool_idle_timeout = timeout;
        self
    }

    pub fn pool_max_idle_per_host(mut self, max: usize) -> Self {
        self.pool_max_idle_per_host = Some(max);
        self
    }

    pub fn build(self) -> reqwest::Result<reqwest::Client> {
        let mut b = reqwest::Client::builder().redirect(self.redirect);
        if let Some(ua) = self.user_agent {
            b = b.user_agent(ua);
        }
        if self.offline_aware {
            b = b.dns_resolver(net::resolver());
        }
        match self.tls {
            TlsMode::Platform => {
                if let Some(tls) = platform_tls_config() {
                    b = b.use_preconfigured_tls(tls);
                }
            }
            TlsMode::Preconfigured(tls) => {
                b = b.use_preconfigured_tls(*tls);
            }
            TlsMode::DangerAcceptInvalidCerts => {
                b = b.danger_accept_invalid_certs(true);
            }
        }
        if self.raw_body {
            b = b.no_gzip().no_brotli().no_deflate().no_zstd();
        }
        if let Some(t) = self.connect_timeout {
            b = b.connect_timeout(t);
        }
        if let Some(t) = self.timeout {
            b = b.timeout(t);
        }
        if let Some(t) = self.read_timeout {
            b = b.read_timeout(t);
        }
        if self.cookie_store {
            b = b.cookie_store(true);
        }
        if let Some(provider) = self.cookie_provider {
            b = b.cookie_provider(Arc::new(DynCookieStore(provider)));
        }
        if let Some(headers) = self.default_headers {
            b = b.default_headers(headers);
        }
        if let Some(idle) = self.pool_idle_timeout {
            b = b.pool_idle_timeout(idle);
        }
        if let Some(max_idle) = self.pool_max_idle_per_host {
            b = b.pool_max_idle_per_host(max_idle);
        }
        b.build()
    }
}

/// Builder initialized with Irori's standard API client defaults.
pub fn builder() -> HttpClientBuilder {
    HttpClientBuilder {
        user_agent: Some(USER_AGENT.to_string()),
        tls: TlsMode::Platform,
        offline_aware: true,
        redirect: reqwest::redirect::Policy::default(),
        connect_timeout: Some(net::connect_timeout()),
        timeout: Some(net::request_timeout()),
        read_timeout: None,
        raw_body: false,
        cookie_store: false,
        cookie_provider: None,
        default_headers: None,
        pool_idle_timeout: Some(Duration::from_secs(30)),
        pool_max_idle_per_host: Some(12),
    }
}

/// Builder initialized with Irori's large-transfer defaults: raw undecoded body,
/// no overall timeout, connect timeout >= 15 s, and per-read idle timeout.
pub fn download_builder() -> HttpClientBuilder {
    HttpClientBuilder {
        user_agent: Some(USER_AGENT.to_string()),
        tls: TlsMode::Platform,
        offline_aware: true,
        redirect: reqwest::redirect::Policy::default(),
        connect_timeout: Some(net::connect_timeout().max(Duration::from_secs(15))),
        timeout: None,
        read_timeout: Some(net::timeout_or(Duration::from_secs(60))),
        raw_body: true,
        cookie_store: false,
        cookie_provider: None,
        default_headers: None,
        pool_idle_timeout: Some(Duration::from_secs(30)),
        pool_max_idle_per_host: Some(32),
    }
}

fn build_or_fallback(label: &str, built: reqwest::Result<reqwest::Client>) -> reqwest::Client {
    match built {
        Ok(client) => client,
        Err(err) => {
            tracing::warn!("building {label} failed ({err}); falling back to default client");
            #[expect(
                clippy::disallowed_methods,
                reason = "last-resort fallback inside irori_core::http when ClientBuilder fails"
            )]
            reqwest::Client::new()
        }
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
        build_or_fallback(
            "http client",
            builder()
                .connect_timeout(t.connect)
                .timeout(Some(t.total))
                .build(),
        )
    })
}

/// Cached API client whose default total timeout is `default_timeout` when
/// `iroriNetworkTimeout` is unset, invalidating automatically whenever network
/// policy changes.
pub fn client_with_timeout(default_timeout: Duration) -> reqwest::Client {
    type CustomCache = Mutex<Vec<(Duration, Timeouts, reqwest::Client)>>;
    static CUSTOM_CLIENTS: Lazy<CustomCache> = Lazy::new(Default::default);
    let timeouts = Timeouts {
        connect: net::connect_timeout(),
        total: net::timeout_or(default_timeout),
        offline: net::working_offline(),
    };
    let mut cache = CUSTOM_CLIENTS.lock();
    if let Some((_, _, client)) = cache
        .iter()
        .find(|(d, t, _)| *d == default_timeout && *t == timeouts)
    {
        return client.clone();
    }
    let client = build_or_fallback(
        "custom-timeout http client",
        builder()
            .connect_timeout(timeouts.connect)
            .timeout(Some(timeouts.total))
            .build(),
    );
    if cache.len() >= 8 {
        cache.clear();
    }
    cache.push((default_timeout, timeouts, client.clone()));
    client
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
        build_or_fallback(
            "no-redirect http client",
            builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(t.connect)
                .timeout(Some(t.total))
                .pool_max_idle_per_host(2)
                .build(),
        )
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
        build_or_fallback(
            "download client",
            download_builder()
                .connect_timeout(t.connect)
                .read_timeout(Some(t.total))
                .build(),
        )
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

    #[test]
    fn custom_builder_supports_tls_modes_headers_cookies_and_timeouts() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::REFERER,
            reqwest::header::HeaderValue::from_static("https://example.invalid/"),
        );
        let client = builder()
            .user_agent(Some("CustomAgent/1.0"))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Some(Duration::from_secs(15)))
            .cookie_store(true)
            .default_headers(headers)
            .offline_aware(false)
            .tls(TlsMode::DangerAcceptInvalidCerts)
            .build();
        assert!(client.is_ok());

        let dl = download_builder()
            .read_timeout(Some(Duration::from_secs(30)))
            .build();
        assert!(dl.is_ok());

        let _ = client_with_timeout(Duration::from_secs(90));
    }
}
