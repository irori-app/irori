//! Mediated `host.http.fetch` capability for extension workers (HTTPS-only,
//! global-IP SSRF guard, offline mode, zero ambient cookies, 4 MiB body cap, sanitized errors).

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Result, bail, ensure};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, redirect::Policy};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::ext_host::{MAX_MEDIATED_BODY_BYTES, MediatedFetchError};

const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_FETCH_TIMEOUT_MS: u64 = 30_000;
const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
const MAX_REQUEST_HEADERS: usize = 32;
pub const MAX_DOWNLOAD_REDIRECT_HOPS: usize = 5;
const FORBIDDEN_HEADERS: &str = "cookie host connection content-length transfer-encoding proxy-authorization proxy-connection upgrade";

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediatedHttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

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
    let bad_ip = match host_parsed {
        Host::Ipv4(v4) => !irori_core_io::http::is_global_ip(IpAddr::V4(v4)),
        Host::Ipv6(v6) => !irori_core_io::http::is_global_ip(IpAddr::V6(v6)),
        Host::Domain(_) => false,
    };
    if bad_ip {
        return Err(MediatedFetchError::InvalidUrl(
            "non-global IP address is not permitted".into(),
        ));
    }
    let Some(req_host) = parsed.host_str() else {
        return Err(MediatedFetchError::InvalidUrl("missing host".into()));
    };
    let req_port = parsed.port_or_known_default();
    if !allowed_hosts
        .iter()
        .any(|e| host_entry_matches(e, req_host, req_port))
    {
        return Err(MediatedFetchError::HostNotAllowed(req_host.to_string()));
    }
    Ok(parsed)
}

pub(crate) fn host_entry_matches(entry: &str, req_host: &str, req_port: Option<u16>) -> bool {
    let trimmed = entry.trim();
    if let Some(rest) = trimmed
        .strip_prefix("https://*.")
        .or_else(|| trimmed.strip_prefix("*."))
    {
        let (base, port) = rest
            .split_once(':')
            .map_or((rest, Some(443)), |(h, p)| (h, p.parse::<u16>().ok()));
        if base.is_empty() || base.contains('*') || !base.contains('.') || port != req_port {
            return false;
        }
        return req_host
            .to_ascii_lowercase()
            .strip_suffix(&format!(".{}", base.to_ascii_lowercase()))
            .is_some_and(|p| !p.is_empty());
    }
    Url::parse(trimmed).ok().is_some_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case(req_host))
            && u.port_or_known_default() == req_port
    })
}

pub(crate) fn shared_mediated_http_client() -> Result<&'static reqwest::Client> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    static INIT: Mutex<()> = Mutex::new(());
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let _g = INIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let c = build_mediated_http_client(DEFAULT_FETCH_TIMEOUT)?;
    Ok(CLIENT.get_or_init(|| c))
}

pub fn sanitize_extra_filename(raw: &str) -> Result<String> {
    let leaf = raw
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_start_matches('.');
    let safe = irori_core::paths::sanitize(leaf);
    ensure!(
        !safe.is_empty() && safe != "." && safe != ".." && !safe.contains(['/', '\\', '\0']),
        "extension extra filename is invalid"
    );
    Ok(safe)
}

pub fn validate_allowlisted_download_url(allowed_hosts: &[String], raw_url: &str) -> Result<Url> {
    validate_declared_origin(allowed_hosts, raw_url).map_err(anyhow::Error::from)
}

pub fn build_allowlisted_download_client(allowed_hosts: &[String]) -> Result<reqwest::Client> {
    let hosts = allowed_hosts.to_vec();
    let policy = Policy::custom(move |attempt| {
        if attempt.previous().len() > MAX_DOWNLOAD_REDIRECT_HOPS {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "extension download exceeded maximum redirect hops",
            ));
        }
        if let Err(err) = validate_declared_origin(&hosts, attempt.url().as_str()) {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                err.to_string(),
            ));
        }
        attempt.follow()
    });
    irori_core_io::http::download_builder()
        .cookie_store(false)
        .redirect(policy)
        .dns_resolver(irori_core_io::http::global_ip_resolver())
        .build()
        .map_err(|e| {
            anyhow::anyhow!(
                "failed to construct allowlisted download client: {}",
                sanitize_reqwest_error(&e.without_url())
            )
        })
}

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

pub fn sanitize_error_message(raw: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(raw.len()), raw);
    while let Some(pos) = find_scheme_start(rest) {
        if let Some(before) = rest.get(..pos) {
            out.push_str(before);
        }
        out.push_str("<redacted-url>");
        let after = rest.get(pos..).unwrap_or("");
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '}' | '"' | '\'' | ','))
            .unwrap_or(after.len());
        rest = after.get(end..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

fn find_scheme_start(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    ["https://", "http://", "file://", "ftp://"]
        .iter()
        .filter_map(|scheme| {
            let mut off = 0usize;
            while let Some(rel) = lower.get(off..)?.find(scheme) {
                let pos = off + rel;
                let after = pos + scheme.len();
                if lower
                    .get(after..)?
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_whitespace())
                {
                    return Some(pos);
                }
                off = after;
            }
            None
        })
        .min()
}

pub(crate) fn sanitize_reqwest_error(err: &reqwest::Error) -> String {
    sanitize_error_message(&err.to_string())
}

pub(crate) fn parse_method(raw: Option<&str>) -> Result<Method> {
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

pub(crate) fn sanitize_request_headers(raw: &BTreeMap<String, String>) -> Result<HeaderMap> {
    ensure!(
        raw.len() <= MAX_REQUEST_HEADERS,
        "too many request headers (max {MAX_REQUEST_HEADERS})"
    );
    let mut map = HeaderMap::new();
    for (k, v) in raw {
        let lower = k.trim().to_ascii_lowercase();
        ensure!(
            !FORBIDDEN_HEADERS.split(' ').any(|f| f == lower),
            "request header `{lower}` is not permitted"
        );
        let name = HeaderName::from_bytes(lower.as_bytes())
            .map_err(|_| anyhow::anyhow!("invalid HTTP header name"))?;
        let val = HeaderValue::from_str(v)
            .map_err(|_| anyhow::anyhow!("invalid HTTP header value for `{lower}`"))?;
        map.insert(name, val);
    }
    Ok(map)
}

pub(crate) fn append_bounded_body(buf: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    ensure!(
        buf.len().saturating_add(chunk.len()) <= limit,
        "mediated HTTP response exceeded {limit} byte limit"
    );
    buf.extend_from_slice(chunk);
    Ok(())
}

pub(crate) async fn read_bounded_response(
    mut resp: reqwest::Response,
    limit: usize,
) -> Result<MediatedHttpResponse> {
    let status = resp.status().as_u16();
    ensure!(
        resp.content_length().is_none_or(|len| len <= limit as u64),
        "mediated HTTP response exceeded {limit} byte limit"
    );
    let headers: BTreeMap<String, String> = resp
        .headers()
        .iter()
        .filter_map(|(n, v)| {
            let k = n.as_str().to_ascii_lowercase();
            (k != "set-cookie")
                .then(|| Some((k, v.to_str().ok()?.to_owned())))
                .flatten()
        })
        .collect();
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        anyhow::anyhow!(
            "mediated HTTP body read failed: {}",
            sanitize_reqwest_error(&e.without_url())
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

pub async fn mediated_fetch(
    allowed_hosts: &[String],
    offline_mode: bool,
    req: &MediatedHttpRequest,
) -> Result<MediatedHttpResponse> {
    let (url, method, headers) = (
        validate_mediated_url(allowed_hosts, offline_mode, &req.url)?,
        parse_method(req.method.as_deref())?,
        sanitize_request_headers(&req.headers)?,
    );
    ensure!(
        req.body.as_deref().map_or(0, str::len) <= MAX_REQUEST_BODY_BYTES,
        "mediated HTTP request body exceeded {MAX_REQUEST_BODY_BYTES} byte limit"
    );
    let timeout = req
        .timeout_ms
        .map(|ms| Duration::from_millis(ms.clamp(100, MAX_FETCH_TIMEOUT_MS)))
        .unwrap_or(DEFAULT_FETCH_TIMEOUT);
    let mut b = shared_mediated_http_client()?
        .request(method, url)
        .timeout(timeout)
        .headers(headers);
    if let Some(body) = &req.body {
        b = b.body(body.clone());
    }
    let resp = b.send().await.map_err(|e| {
        anyhow::anyhow!(
            "mediated extension HTTP request failed: {}",
            sanitize_reqwest_error(&e.without_url())
        )
    })?;
    read_bounded_response(resp, MAX_MEDIATED_BODY_BYTES).await
}
