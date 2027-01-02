//! Shared HTTP client. One connection pool for the whole process.
//!
//! Both clients follow the user's network policy ([`crate::net`]): they
//! resolve names through [`crate::net::OfflineAwareResolver`], so nothing
//! leaves this computer while Irori works offline, and take their timeouts
//! from `iroriNetworkTimeout`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs as _};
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

/// Shared `rustls` crypto provider (`ring`) for workspace TLS configurations.
pub fn default_tls_crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    // Keep ring until an intentional migration to aws-lc-rs is planned.
    #[allow(
        deprecated,
        reason = "upstream API retained until next major dependency bump"
    )]
    Arc::new(rustls::crypto::ring::default_provider())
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
            let provider = default_tls_crypto_provider();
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

struct DynResolver(Arc<dyn reqwest::dns::Resolve>);

impl reqwest::dns::Resolve for DynResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        self.0.resolve(name)
    }
}

/// Whether `ip` is a globally routable unicast address (rejects loopback,
/// RFC1918 private, link-local, CGNAT, multicast, unspecified, broadcast,
/// documentation/benchmark ranges, ULA, and IPv4-mapped non-global IPv6).
pub fn is_global_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_global_ipv4(v4),
        IpAddr::V6(v6) => is_global_ipv6(v6),
    }
}

fn is_global_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0 // 0.0.0.0/8 "this network"
        || ip.is_private() // 10/8, 172.16/12, 192.168/16
        || (a == 100 && (b & 0b1100_0000) == 64) // 100.64.0.0/10 CGNAT
        || ip.is_loopback() // 127.0.0.0/8
        || ip.is_link_local() // 169.254.0.0/16
        || (a == 192 && b == 0 && c == 0) // 192.0.0.0/24 IETF protocol assignments
        || ip.is_documentation() // 192.0.2/24, 198.51.100/24, 203.0.113/24
        || (a == 198 && (b == 18 || b == 19)) // 198.18.0.0/15 benchmarking
        || ip.is_multicast() // 224.0.0.0/4
        || a >= 240 // 240.0.0.0/4 reserved + 255.255.255.255 broadcast
        || ip.is_broadcast())
}

fn is_global_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_global_ipv4(v4);
    }
    let segs = ip.segments();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (segs[0] & 0xfe00) == 0xfc00 // fc00::/7 ULA
        || (segs[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        || (segs[0] & 0xffc0) == 0xfec0 // fec0::/10 deprecated site-local
        || (segs[0] == 0x2001 && segs[1] == 0x0db8) // 2001:db8::/32 documentation
        || (segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0 && segs[3] == 0)) // NAT64
}

/// DNS resolver that enforces Irori's offline mode and rejects any host
/// resolving to loopback, link-local, private (RFC1918/ULA), or otherwise
/// non-globally-routable IP addresses (SSRF defense for extension clients).
#[derive(Debug, Default, Clone, Copy)]
pub struct GlobalIpResolver;

impl reqwest::dns::Resolve for GlobalIpResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            if net::working_offline() {
                return Err(
                    Box::new(net::WorkingOffline) as Box<dyn std::error::Error + Send + Sync>
                );
            }
            let addrs: Vec<_> =
                irori_core::task::spawn_blocking(move || (host.as_str(), 0).to_socket_addrs())
                    .await
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)??
                    .collect();
            if addrs.is_empty() || addrs.iter().any(|a| !is_global_ip(a.ip())) {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "resolved address is not a globally routable IP",
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Shared [`GlobalIpResolver`] instance for [`HttpClientBuilder::dns_resolver`].
pub fn global_ip_resolver() -> Arc<dyn reqwest::dns::Resolve> {
    Arc::new(GlobalIpResolver)
}

/// Shared `reqwest::Client` builder enforcing Irori's offline-aware DNS policy,
/// platform TLS verifier, timeouts, and connection-pool defaults.
pub struct HttpClientBuilder {
    user_agent: Option<String>,
    tls: TlsMode,
    offline_aware: bool,
    dns_resolver: Option<Arc<dyn reqwest::dns::Resolve>>,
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

    /// Override the DNS resolver used by this client (for example
    /// [`global_ip_resolver`] to block SSRF to loopback/RFC1918 targets).
    /// Takes precedence over [`Self::offline_aware`].
    pub fn dns_resolver(mut self, resolver: Arc<dyn reqwest::dns::Resolve>) -> Self {
        self.dns_resolver = Some(resolver);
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
        if let Some(resolver) = self.dns_resolver {
            b = b.dns_resolver(Arc::new(DynResolver(resolver)));
        } else if self.offline_aware {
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
        dns_resolver: None,
        redirect: reqwest::redirect::Policy::default(),
        connect_timeout: Some(net::connect_timeout()),
        timeout: Some(net::request_timeout()),
        read_timeout: None,
        raw_body: false,
        cookie_store: false,
        cookie_provider: None,
        default_headers: None,
        pool_idle_timeout: Some(Duration::from_secs(30)),
        pool_max_idle_per_host: Some(16),
    }
}

/// Builder initialized with Irori's large-transfer defaults: raw undecoded body,
/// no overall timeout, connect timeout >= 15 s, and per-read idle timeout.
pub fn download_builder() -> HttpClientBuilder {
    HttpClientBuilder {
        user_agent: Some(USER_AGENT.to_string()),
        tls: TlsMode::Platform,
        offline_aware: true,
        dns_resolver: None,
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
                reason = "last-resort fallback inside irori_core_io::http when ClientBuilder fails"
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
#[path = "http_tests.rs"]
mod tests;
