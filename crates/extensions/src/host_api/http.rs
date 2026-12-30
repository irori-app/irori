//! Mediated `host.http.fetch` capability for extension workers.
//!
//! Enforces:
//! - `https://` scheme only (no credentials, no non-HTTPS schemes).
//! - Exact host/port allowlist from the extension's granted manifest.
//! - Global-IP-only DNS resolution via `irori_core_io::http::global_ip_resolver()`
//!   plus upfront rejection of non-global literal IPs (blocks SSRF to loopback,
//!   RFC1918, link-local, CGNAT, and ULA).
//! - Irori offline-mode check before touching the network.
//! - Zero ambient cookies (`cookie_store(false)`, strips `cookie`/`host`/proxy
//!   request headers) and no automatic redirects (`Policy::none()`).
//! - Hard response body cap of 4 MiB ([`MAX_MEDIATED_BODY_BYTES`]).
//! - Sanitized error messages that never leak raw URLs or query strings.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Result, bail};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, redirect::Policy};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::ext_host::{MAX_MEDIATED_BODY_BYTES, MediatedFetchError};

const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_FETCH_TIMEOUT_MS: u64 = 30_000;
const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
const MAX_REQUEST_HEADERS: usize = 32;

const FORBIDDEN_REQUEST_HEADERS: &[&str] = &[
    "cookie",
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "proxy-authorization",
    "proxy-connection",
    "upgrade",
];

/// Parameters accepted by `host.http.fetch` reverse-RPC calls.
#[derive(Debug, Clone, Deserialize)]
pub struct MediatedHttpRequest {
    pub url: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// Structured response returned to the worker by `host.http.fetch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediatedHttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

/// Validate an extension outbound URL against offline mode, `https://`,
/// global-IP-only literal host check, and the granted `allowed_hosts` list.
///
/// Errors are deliberately sanitized and never echo the raw input URL.
pub fn validate_mediated_url(
    allowed_hosts: &[String],
    offline_mode: bool,
    raw_url: &str,
) -> std::result::Result<Url, MediatedFetchError> {
    if offline_mode || irori_core_io::net::working_offline() {
        return Err(MediatedFetchError::OfflineMode);
    }
    validate_declared_origin(allowed_hosts, raw_url)
}

/// Static validation for manifests and offline fixtures. Does not authorize
/// transport. All network code must use validate_mediated_url.
pub(crate) fn validate_declared_origin(
    allowed_hosts: &[String],
    raw_url: &str,
) -> std::result::Result<Url, MediatedFetchError> {
    let parsed = Url::parse(raw_url)
        .map_err(|_| MediatedFetchError::InvalidUrl("malformed request URL".into()))?;
    if parsed.scheme() != "https" {
        return Err(MediatedFetchError::NonHttpsScheme);
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(MediatedFetchError::InvalidUrl(
            "credentials in URL are not permitted".into(),
        ));
    }
    let Some(host_parsed) = parsed.host() else {
        return Err(MediatedFetchError::InvalidUrl("missing host".into()));
    };
    match host_parsed {
        Host::Ipv4(v4) if !irori_core_io::http::is_global_ip(IpAddr::V4(v4)) => {
            return Err(MediatedFetchError::InvalidUrl(
                "non-global IP address is not permitted".into(),
            ));
        }
        Host::Ipv6(v6) if !irori_core_io::http::is_global_ip(IpAddr::V6(v6)) => {
            return Err(MediatedFetchError::InvalidUrl(
                "non-global IP address is not permitted".into(),
            ));
        }
        _ => {}
    }
    let Some(req_host) = parsed.host_str() else {
        return Err(MediatedFetchError::InvalidUrl("missing host".into()));
    };
    let req_port = parsed.port_or_known_default();
    let allowed = allowed_hosts.iter().any(|entry| {
        Url::parse(entry).ok().is_some_and(|u| {
            u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
                && u.host_str()
                    .is_some_and(|h| h.eq_ignore_ascii_case(req_host))
                && u.port_or_known_default() == req_port
        })
    });
    if !allowed {
        return Err(MediatedFetchError::HostNotAllowed(req_host.to_string()));
    }
    Ok(parsed)
}

/// Return the shared lazy `reqwest::Client` for extension `host.http.fetch`
/// calls: global-IP DNS resolver, no redirects, no ambient cookie store,
/// bounded idle pool. Per-request timeouts are applied on each `RequestBuilder`.
pub(crate) fn shared_mediated_http_client() -> Result<&'static reqwest::Client> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    static INIT: Mutex<()> = Mutex::new(());
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let _guard = INIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let client = build_mediated_http_client(DEFAULT_FETCH_TIMEOUT)?;
    Ok(CLIENT.get_or_init(|| client))
}

/// Build an isolated `reqwest::Client` for extension `host.http.fetch` calls:
/// global-IP DNS resolver (blocks loopback/RFC1918/link-local SSRF and honors
/// offline mode), no redirects, no ambient cookie store, bounded timeout.
pub fn build_mediated_http_client(timeout: Duration) -> Result<reqwest::Client> {
    irori_core_io::http::builder()
        .dns_resolver(irori_core_io::http::global_ip_resolver())
        .redirect(Policy::none())
        .cookie_store(false)
        .timeout(Some(timeout))
        .pool_max_idle_per_host(2)
        .build()
        .map_err(|e| {
            anyhow::anyhow!(
                "failed to construct mediated HTTP client: {}",
                sanitize_reqwest_error(&e)
            )
        })
}

/// Strip URLs, query parameters, and credentials from any error message before
/// returning it to an extension or log sink.
pub fn sanitize_error_message(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = find_scheme_start(rest) {
        if let Some(before) = rest.get(..pos) {
            out.push_str(before);
        }
        out.push_str("<redacted-url>");
        let after_start = rest.get(pos..).unwrap_or("");
        let end = after_start
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '}' | '"' | '\'' | ','))
            .unwrap_or(after_start.len());
        rest = after_start.get(end..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

fn find_scheme_start(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    ["https://", "http://", "file://", "ftp://"]
        .iter()
        .filter_map(|scheme| {
            let mut offset = 0usize;
            while let Some(rel) = lower.get(offset..)?.find(scheme) {
                let pos = offset + rel;
                let after = pos + scheme.len();
                let next_char = lower.get(after..)?.chars().next();
                // Only redact actual URLs with a host/path following `://`,
                // preserving prose such as "only https:// requests are permitted".
                if next_char.is_some_and(|c| !c.is_whitespace()) {
                    return Some(pos);
                }
                offset = after;
            }
            None
        })
        .min()
}

fn sanitize_reqwest_error(err: &reqwest::Error) -> String {
    // Callers with an owned `reqwest::Error` also call `.without_url()` first;
    // this additionally scrubs any embedded scheme substrings.
    sanitize_error_message(&err.to_string())
}

fn parse_method(raw: Option<&str>) -> Result<Method> {
    match raw.map(|m| m.trim().to_ascii_uppercase()).as_deref() {
        None | Some("") | Some("GET") => Ok(Method::GET),
        Some("POST") => Ok(Method::POST),
        Some("PUT") => Ok(Method::PUT),
        Some("PATCH") => Ok(Method::PATCH),
        Some("DELETE") => Ok(Method::DELETE),
        Some("HEAD") => Ok(Method::HEAD),
        Some(other) => bail!("HTTP method `{other}` is not allowed"),
    }
}

fn sanitize_request_headers(raw: &BTreeMap<String, String>) -> Result<HeaderMap> {
    if raw.len() > MAX_REQUEST_HEADERS {
        bail!("too many request headers (max {MAX_REQUEST_HEADERS})");
    }
    let mut map = HeaderMap::new();
    for (k, v) in raw {
        let lower = k.trim().to_ascii_lowercase();
        if FORBIDDEN_REQUEST_HEADERS.contains(&lower.as_str()) {
            bail!("request header `{lower}` is not permitted");
        }
        let name = HeaderName::from_bytes(lower.as_bytes())
            .map_err(|_| anyhow::anyhow!("invalid HTTP header name"))?;
        let val = HeaderValue::from_str(v)
            .map_err(|_| anyhow::anyhow!("invalid HTTP header value for `{lower}`"))?;
        map.insert(name, val);
    }
    Ok(map)
}

/// Append a streamed chunk into `buf`, enforcing `limit` bytes.
pub(crate) fn append_bounded_body(buf: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    if buf.len().saturating_add(chunk.len()) > limit {
        bail!("mediated HTTP response exceeded {limit} byte limit");
    }
    buf.extend_from_slice(chunk);
    Ok(())
}

/// Read an entire `reqwest::Response` into a [`MediatedHttpResponse`] while
/// enforcing [`MAX_MEDIATED_BODY_BYTES`] (4 MiB) and sanitizing any errors.
pub(crate) async fn read_bounded_response(
    mut resp: reqwest::Response,
    limit: usize,
) -> Result<MediatedHttpResponse> {
    let status = resp.status().as_u16();
    if resp.content_length().is_some_and(|len| len > limit as u64) {
        bail!("mediated HTTP response exceeded {limit} byte limit");
    }
    let mut headers = BTreeMap::new();
    for (name, value) in resp.headers() {
        let key = name.as_str().to_ascii_lowercase();
        if key == "set-cookie" {
            continue;
        }
        if let Ok(text) = value.to_str() {
            headers.insert(key, text.to_owned());
        }
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        let clean = e.without_url();
        anyhow::anyhow!(
            "mediated HTTP body read failed: {}",
            sanitize_reqwest_error(&clean)
        )
    })? {
        append_bounded_body(&mut buf, &chunk, limit)?;
    }
    let body = String::from_utf8(buf)
        .map_err(|_| anyhow::anyhow!("mediated HTTP response is not valid UTF-8"))?;
    Ok(MediatedHttpResponse {
        status,
        headers,
        body,
    })
}

/// Execute a mediated `host.http.fetch` request using an isolated global-IP,
/// no-cookie, no-redirect client.
pub async fn mediated_fetch(
    allowed_hosts: &[String],
    offline_mode: bool,
    req: &MediatedHttpRequest,
) -> Result<MediatedHttpResponse> {
    let url = validate_mediated_url(allowed_hosts, offline_mode, &req.url)?;
    let method = parse_method(req.method.as_deref())?;
    let headers = sanitize_request_headers(&req.headers)?;
    if let Some(body) = &req.body
        && body.len() > MAX_REQUEST_BODY_BYTES
    {
        bail!("mediated HTTP request body exceeded {MAX_REQUEST_BODY_BYTES} byte limit");
    }
    let timeout = req
        .timeout_ms
        .map(|ms| Duration::from_millis(ms.clamp(100, MAX_FETCH_TIMEOUT_MS)))
        .unwrap_or(DEFAULT_FETCH_TIMEOUT);
    let client = shared_mediated_http_client()?;
    let mut builder = client
        .request(method, url)
        .timeout(timeout)
        .headers(headers);
    if let Some(body) = &req.body {
        builder = builder.body(body.clone());
    }
    let resp = builder.send().await.map_err(|e| {
        let clean = e.without_url();
        anyhow::anyhow!(
            "mediated extension HTTP request failed: {}",
            sanitize_reqwest_error(&clean)
        )
    })?;
    read_bounded_response(resp, MAX_MEDIATED_BODY_BYTES).await
}
