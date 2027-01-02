//! Extended HTTP broker (rate limiter, per-call budgets, hop-by-hop redirects,
//! host-sealed cookies) and `host.http.local` (connect-time IP gate, port blocklist,
//! cross-origin redirect rejection, `PinFirstUseVerifier`).

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use irori_addon_options::{NetworkPermissions, TlsPolicy};
use irori_core::paths::sanitize;
use irori_core_io::{http::TlsMode, json_store};
use parking_lot::Mutex;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as TlsError, SignatureScheme};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use url::{Host, Url};

use super::http::{
    MediatedHttpResponse, parse_method, read_bounded_response, sanitize_error_message,
    sanitize_request_headers, sanitize_reqwest_error, shared_mediated_http_client,
    validate_mediated_url,
};
use super::{ExtensionStorageLayout, SecretsStore};
use crate::ext_host::WorkerKey;

pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_CALL_BYTES: usize = 6 * 1024 * 1024;
pub const DEFAULT_MAX_REQUESTS_PER_CALL: usize = 32;
pub const MAX_REDIRECTS: usize = 5;
pub const MAX_REQUEST_BODY_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_RATE_WAIT: Duration = Duration::from_secs(15);
pub const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(20);

pub const BLOCKED_LOCAL_PORTS: &[u16] = &[
    0, 21, 22, 23, 25, 53, 110, 111, 135, 137, 138, 139, 143, 389, 445, 465, 587, 636, 993, 995,
    1433, 1521, 2049, 2375, 2376, 3306, 3389, 5432, 5900, 5985, 5986, 6379, 9222, 9229, 11211,
    27017,
];

pub(crate) fn is_allowed_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback() || v4.is_private() || (o[0] == 100 && (64..=127).contains(&o[1]))
        }
        IpAddr::V6(v6) => v6 == Ipv6Addr::LOCALHOST || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

pub(crate) struct LocalIpResolver;
impl Resolve for LocalIpResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let deny = || -> Box<dyn std::error::Error + Send + Sync> {
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "non-local IP",
                ))
            };
            if let Ok(ip) = host.parse::<IpAddr>() {
                return if is_allowed_local_ip(ip) {
                    Ok(Box::new(std::iter::once(SocketAddr::new(ip, 0))) as Addrs)
                } else {
                    Err(deny())
                };
            }
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|_| deny())?
                .collect();
            if addrs.is_empty() || !addrs.iter().all(|a| is_allowed_local_ip(a.ip())) {
                return Err(deny());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

#[derive(Debug)]
struct PinFirstUseVerifier {
    origin: String,
    pins_path: PathBuf,
    platform: Arc<rustls_platform_verifier::Verifier>,
}

impl ServerCertVerifier for PinFirstUseVerifier {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        inter: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        if let Ok(ok) = self
            .platform
            .verify_server_cert(cert, inter, name, ocsp, now)
        {
            return Ok(ok);
        }
        let fp = hex::encode(Sha256::digest(cert.as_ref()));
        let pins: BTreeMap<String, String> = json_store::read(&self.pins_path)
            .ok()
            .flatten()
            .unwrap_or_default();
        if pins
            .get(&self.origin)
            .is_some_and(|p| p.eq_ignore_ascii_case(&fp))
        {
            return Ok(ServerCertVerified::assertion());
        }
        Err(TlsError::General(format!(
            "TLS_PIN_REQUIRED:{}:{fp}",
            self.origin
        )))
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.platform.verify_tls12_signature(m, c, d)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.platform.verify_tls13_signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.platform.supported_verify_schemes()
    }
}

pub fn canonical_origin(u: &Url) -> String {
    format!(
        "{}://{}:{}",
        u.scheme(),
        u.host_str().unwrap_or("").to_ascii_lowercase(),
        u.port_or_known_default().unwrap_or(0)
    )
}

pub fn validate_local_url(allowed_origins: &[String], raw_url: &str) -> Result<Url> {
    let url = Url::parse(raw_url).map_err(|_| anyhow::anyhow!("malformed local URL"))?;
    let port = url.port_or_known_default().unwrap_or(0);
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && !BLOCKED_LOCAL_PORTS.contains(&port),
        "invalid or blocked local URL"
    );
    match url.host() {
        Some(Host::Ipv4(v4)) => ensure!(is_allowed_local_ip(IpAddr::V4(v4)), "non-local IPv4"),
        Some(Host::Ipv6(v6)) => ensure!(is_allowed_local_ip(IpAddr::V6(v6)), "non-local IPv6"),
        Some(Host::Domain(d)) => ensure!(!d.is_empty(), "empty host"),
        None => bail!("missing host"),
    }
    let req_origin = canonical_origin(&url);
    let ok = allowed_origins.iter().any(|o| {
        Url::parse(o.trim()).ok().is_some_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.username().is_empty()
                && u.password().is_none()
                && canonical_origin(&u) == req_origin
        })
    });
    ensure!(
        ok,
        "local origin not in user-configured local_origin settings"
    );
    Ok(url)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ExtendedHttpRequest {
    pub url: String,
    pub method: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
    pub timeout_ms: Option<u64>,
    pub redirect: Option<String>,
    pub _invocation_id: Option<String>,
}

#[derive(Default)]
struct CallBudget {
    requests: usize,
    bytes: usize,
}

pub struct HttpBroker {
    layout: Arc<ExtensionStorageLayout>,
    secrets: Arc<SecretsStore>,
    rates: Mutex<BTreeMap<String, VecDeque<Instant>>>,
    call_budgets: Mutex<BTreeMap<String, CallBudget>>,
}

impl HttpBroker {
    pub fn new(layout: Arc<ExtensionStorageLayout>, secrets: Arc<SecretsStore>) -> Self {
        Self {
            layout,
            secrets,
            rates: Mutex::default(),
            call_budgets: Mutex::default(),
        }
    }
    pub fn clear_invocation(&self, inv_id: &str) {
        self.call_budgets.lock().remove(inv_id);
    }
    pub fn tls_pins_path(&self, ext_id: &str) -> PathBuf {
        self.layout
            .extensions_config_dir()
            .join(sanitize(ext_id))
            .join("tls_pins.json")
    }
    pub fn verify_or_pin_tls(&self, ext_id: &str, origin: &str, sha256_hex: &str) -> Result<bool> {
        let p = self.tls_pins_path(ext_id);
        let mut pins: BTreeMap<String, String> = json_store::read(&p)?.unwrap_or_default();
        if let Some(ex) = pins.get(origin) {
            ensure!(ex.eq_ignore_ascii_case(sha256_hex), "TLS pin mismatch");
            return Ok(false);
        }
        pins.insert(origin.to_owned(), sha256_hex.to_ascii_lowercase());
        json_store::write(&p, &pins)?;
        Ok(true)
    }
    pub(crate) fn seal_cookies(
        &self,
        wk: &WorkerKey,
        host: &str,
        incoming: BTreeMap<String, String>,
    ) -> Result<usize> {
        let key = format!("cookies:{}", host.to_ascii_lowercase());
        let mut pairs: BTreeMap<String, String> = self
            .secrets
            .get(wk, &key)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut added = 0;
        for (k, v) in incoming {
            let (k, v) = (k.trim(), v.trim());
            if !k.is_empty() && !k.contains([';', '=']) && pairs.len() < 64 {
                pairs.insert(k.to_owned(), v.to_owned());
                added += 1;
            }
        }
        if added > 0 {
            self.secrets
                .set(wk, &key, &serde_json::to_string(&pairs)?)?;
        }
        Ok(added)
    }
    async fn await_rate_slot(&self, ext_id: &str, rate_per_sec: u32) -> Result<()> {
        let (cap, start) = (rate_per_sec.clamp(1, 10) as usize, Instant::now());
        loop {
            let wait = {
                let (now, mut map) = (Instant::now(), self.rates.lock());
                let w = map.entry(ext_id.to_owned()).or_default();
                while w
                    .front()
                    .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(1))
                {
                    w.pop_front();
                }
                if w.len() < cap {
                    w.push_back(now);
                    None
                } else {
                    Some(w.front().map_or(Duration::from_millis(50), |t| {
                        Duration::from_secs(1).saturating_sub(now.saturating_duration_since(*t))
                    }))
                }
            };
            let Some(dur) = wait else { return Ok(()) };
            ensure!(
                start.elapsed() + dur <= MAX_RATE_WAIT,
                "HTTP rate wait > 15s"
            );
            tokio::time::sleep(dur.max(Duration::from_millis(10))).await;
        }
    }
    fn charge_budget(&self, inv_id: Option<&str>, add_req: bool, add_bytes: usize) -> Result<()> {
        let Some(id) = inv_id else { return Ok(()) };
        let mut map = self.call_budgets.lock();
        if map.len() > 256 {
            map.clear();
        }
        let b = map.entry(id.to_owned()).or_default();
        if add_req {
            ensure!(
                b.requests < DEFAULT_MAX_REQUESTS_PER_CALL,
                "HTTP request cap exceeded"
            );
            b.requests += 1;
        }
        b.bytes = b.bytes.saturating_add(add_bytes);
        ensure!(b.bytes <= MAX_CALL_BYTES, "HTTP byte budget exceeded");
        Ok(())
    }
    pub(crate) fn cookie_header(&self, wk: &WorkerKey, host: &str) -> Option<String> {
        let raw = self
            .secrets
            .get(wk, &format!("cookies:{}", host.to_ascii_lowercase()))
            .ok()??;
        let pairs: BTreeMap<String, String> = serde_json::from_str(&raw).ok()?;
        (!pairs.is_empty()).then(|| {
            pairs
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; ")
        })
    }
    fn save_cookies(&self, wk: &WorkerKey, host: &str, resp: &reqwest::Response) {
        let incoming: BTreeMap<_, _> = resp
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|hv| hv.to_str().ok()?.split(';').next()?.split_once('='))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .collect();
        if !incoming.is_empty()
            && let Err(e) = self.seal_cookies(wk, host, incoming)
        {
            tracing::warn!(ext_id = wk.ext_id, "persist cookies failed: {e:#}");
        }
    }

    async fn send_mediated(
        &self,
        wk: &WorkerKey,
        allowed: &[String],
        net: &NetworkPermissions,
        offline: bool,
        local: bool,
        req: &ExtendedHttpRequest,
    ) -> Result<MediatedHttpResponse> {
        self.charge_budget(req._invocation_id.as_deref(), true, 0)?;
        self.await_rate_slot(
            &wk.ext_id,
            net.rate_per_sec.unwrap_or(if local { 5 } else { 1 }),
        )
        .await?;
        let mut cur = if local {
            validate_local_url(allowed, &req.url)?
        } else {
            validate_mediated_url(allowed, offline, &req.url)?
        };
        let (start_origin, method, base_hdrs) = (
            canonical_origin(&cur),
            parse_method(req.method.as_deref())?,
            sanitize_request_headers(&req.headers)?,
        );
        ensure!(
            req.body.as_deref().map_or(0, str::len) <= MAX_REQUEST_BODY_BYTES,
            "body > 2 MiB"
        );
        let follow = req.redirect.as_deref().unwrap_or("manual") == "follow";
        let timeout = req
            .timeout_ms
            .map(|ms| Duration::from_millis(ms.clamp(100, 30_000)))
            .unwrap_or(DEFAULT_HTTP_TIMEOUT);
        let pins = self.tls_pins_path(&wk.ext_id);
        let client = if local {
            build_local_http_client(timeout, net.tls_policy, Some((&pins, &start_origin)))?
        } else {
            shared_mediated_http_client()?.clone()
        };
        for hop in 0..=MAX_REDIRECTS {
            let mut hdrs = base_hdrs.clone();
            if !local
                && net.cookies
                && let Some(h) = cur.host_str()
                && let Some(ck) = self.cookie_header(wk, h)
                && let Ok(hv) = reqwest::header::HeaderValue::from_str(&ck)
            {
                hdrs.insert(reqwest::header::COOKIE, hv);
            }
            let m = if hop == 0 {
                method.clone()
            } else {
                reqwest::Method::GET
            };
            let mut bld = client
                .request(m, cur.clone())
                .timeout(timeout)
                .headers(hdrs);
            if hop == 0
                && let Some(b) = &req.body
            {
                bld = bld.body(b.clone());
            }
            let resp = bld.send().await.map_err(|e| {
                let mut cur_e: Option<&dyn std::error::Error> = Some(&e);
                while let Some(er) = cur_e {
                    let s = er.to_string();
                    if let Some(pos) = s.find("TLS_PIN_REQUIRED:") {
                        let m = s
                            .get(pos..)
                            .unwrap_or("")
                            .split(|c: char| c.is_whitespace() || c == ')' || c == '"')
                            .next()
                            .unwrap_or("TLS_PIN_REQUIRED");
                        return anyhow::anyhow!("{m}");
                    }
                    cur_e = er.source();
                }
                anyhow::anyhow!(
                    "HTTP failed: {}",
                    sanitize_error_message(&sanitize_reqwest_error(&e.without_url()))
                )
            })?;
            if !local
                && net.cookies
                && let Some(h) = cur.host_str()
            {
                self.save_cookies(wk, h, &resp);
            }
            if resp.status().is_redirection()
                && let Some(loc) = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
            {
                let next = cur
                    .join(loc)
                    .map_err(|_| anyhow::anyhow!("invalid redirect"))?;
                if local {
                    ensure!(
                        canonical_origin(&next) == start_origin,
                        "http.local forbids cross-origin redirects"
                    );
                }
                if follow {
                    ensure!(hop < MAX_REDIRECTS, "too many redirects");
                    cur = if local {
                        validate_local_url(allowed, next.as_str())?
                    } else {
                        validate_mediated_url(allowed, offline, next.as_str())?
                    };
                    continue;
                }
            }
            let out = read_bounded_response(resp, MAX_RESPONSE_BYTES).await?;
            self.charge_budget(req._invocation_id.as_deref(), false, out.body.len())?;
            return Ok(out);
        }
        bail!("too many redirects")
    }

    pub async fn dispatch_fetch(
        &self,
        ctx: &crate::ext_host::ReverseRpcContext,
        settings: Option<BTreeMap<String, Value>>,
        offline: bool,
        local: bool,
        params: Value,
    ) -> Result<Value> {
        let req: ExtendedHttpRequest =
            serde_json::from_value(params).context("invalid HTTP params")?;
        let net = &ctx.manifest.permissions.network;
        let origins = local.then(|| resolve_local_origins(net, &settings.unwrap_or_default()));
        let allowed = origins
            .as_deref()
            .unwrap_or(&ctx.manifest.permissions.hosts);
        serde_json::to_value(
            self.send_mediated(&ctx.key, allowed, net, offline, local, &req)
                .await?,
        )
        .context("serialize HTTP response")
    }
}

pub fn build_local_http_client(
    timeout: Duration,
    tls_policy: TlsPolicy,
    pin_ctx: Option<(&Path, &str)>,
) -> Result<reqwest::Client> {
    let mut b = irori_core_io::http::builder()
        .dns_resolver(Arc::new(LocalIpResolver))
        .redirect(Policy::none())
        .cookie_store(false)
        .timeout(Some(timeout))
        .pool_max_idle_per_host(2);
    if tls_policy == TlsPolicy::PinFirstUse
        && let Some((pins_path, origin)) = pin_ctx
    {
        let prov = irori_core_io::http::default_tls_crypto_provider();
        let platform = Arc::new(
            rustls_platform_verifier::Verifier::new(Arc::clone(&prov))
                .map_err(|e| anyhow::anyhow!("init verifier: {e}"))?,
        );
        let cfg = rustls::ClientConfig::builder_with_provider(prov)
            .with_safe_default_protocol_versions()
            .map_err(|e| anyhow::anyhow!("rustls versions: {e}"))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinFirstUseVerifier {
                origin: origin.to_owned(),
                pins_path: pins_path.to_path_buf(),
                platform,
            }))
            .with_no_client_auth();
        b = b.tls(TlsMode::Preconfigured(Box::new(cfg)));
    }
    b.build()
        .map_err(|e| anyhow::anyhow!("local HTTP client: {}", sanitize_reqwest_error(&e)))
}

pub(crate) fn resolve_local_origins(
    net: &NetworkPermissions,
    settings: &BTreeMap<String, Value>,
) -> Vec<String> {
    net.local_origins_from
        .iter()
        .filter_map(|k| {
            settings
                .get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .collect()
}
