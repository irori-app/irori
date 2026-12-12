//! Server URL normalization, locality classification, and transport policy.

use std::fmt;

use url::{Host, Url};

use crate::error::RommError;

/// Network locality classification for a RomM server URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlScope {
    /// Loopback host (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`).
    Loopback,
    /// Private LAN host (RFC 1918, IPv4 link-local, IPv6 ULA/link-local,
    /// `.local`, `.lan`, `.home.arpa`).
    PrivateLan,
    /// Any other public or routable remote host.
    Remote,
}

/// Validated, trailing-slash-normalized RomM server base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedUrl {
    url: Url,
    normalized: String,
    scope: UrlScope,
}

impl NormalizedUrl {
    /// Normalized base URL string with no trailing `/`.
    pub fn as_str(&self) -> &str {
        &self.normalized
    }

    /// Underlying parsed [`Url`].
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Locality classification of the target host.
    pub fn scope(&self) -> UrlScope {
        self.scope
    }

    /// Whether the server uses HTTPS.
    pub fn is_https(&self) -> bool {
        self.url.scheme() == "https"
    }

    /// Whether the server resides on loopback or a private LAN.
    pub fn is_local_or_lan(&self) -> bool {
        matches!(self.scope, UrlScope::Loopback | UrlScope::PrivateLan)
    }

    /// Exact RFC 6454 origin equality (`scheme`, `host`, and effective `port`).
    pub fn same_origin(&self, other: &Url) -> bool {
        self.url.scheme() == other.scheme()
            && self.url.host() == other.host()
            && self.url.port_or_known_default() == other.port_or_known_default()
    }

    /// Resolve a relative RomM API path (e.g. `/api/users/me`) against this
    /// normalized base URL, preserving any reverse-proxy subpath prefix.
    pub(crate) fn api_url(&self, api_path: &str) -> Result<Url, RommError> {
        let trimmed = api_path.trim();
        if trimmed.is_empty() {
            return Err(RommError::InvalidUrl("API path cannot be empty".into()));
        }
        if trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("//")
        {
            let parsed = Url::parse(trimmed)
                .map_err(|err| RommError::InvalidUrl(format!("invalid API URL: {err}")))?;
            if !self.same_origin(&parsed) {
                return Err(RommError::InvalidUrl(
                    "API request target must match the configured RomM server origin".into(),
                ));
            }
            return Ok(parsed);
        }
        let joined = if trimmed.starts_with('/') {
            format!("{}{}", self.normalized, trimmed)
        } else {
            format!("{}/{}", self.normalized, trimmed)
        };
        Url::parse(&joined)
            .map_err(|err| RommError::InvalidUrl(format!("failed to construct API URL: {err}")))
    }

    /// Resolve a cover reference (relative path or absolute URL) against this
    /// server URL.
    ///
    /// Single-leading-slash paths (such as `/assets/romm/...`) preserve any
    /// reverse-proxy subpath configured on `self` without double-prefixing if
    /// the path already includes it, while protocol-relative (`//host/...`) and
    /// backslash-relative (`/\host/...`) paths resolve as external hosts.
    pub(crate) fn resolve_cover_url(&self, cover: &str) -> Result<Url, RommError> {
        let trimmed = cover.trim();
        if trimmed.is_empty() {
            return Err(RommError::InvalidUrl("cover URL is empty".into()));
        }
        let resolved = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            Url::parse(trimmed)
                .map_err(|err| RommError::InvalidUrl(format!("invalid cover URL: {err}")))?
        } else if trimmed.starts_with("//") || trimmed.starts_with("/\\") {
            let base_with_slash = format!("{}/", self.normalized);
            let base = Url::parse(&base_with_slash)
                .map_err(|err| RommError::InvalidUrl(format!("invalid base URL: {err}")))?;
            base.join(trimmed)
                .map_err(|err| RommError::InvalidUrl(format!("invalid cover path: {err}")))?
        } else if trimmed.starts_with('/') {
            let base_path = self.url.path();
            let already_prefixed = base_path.len() > 1
                && (trimmed == base_path
                    || trimmed
                        .strip_prefix(base_path)
                        .is_some_and(|rest| rest.starts_with('/')));
            if already_prefixed {
                self.url
                    .join(trimmed)
                    .map_err(|err| RommError::InvalidUrl(format!("invalid cover path: {err}")))?
            } else {
                Url::parse(&format!("{}{}", self.normalized, trimmed))
                    .map_err(|err| RommError::InvalidUrl(format!("invalid cover path: {err}")))?
            }
        } else {
            let base_with_slash = format!("{}/", self.normalized);
            let base = Url::parse(&base_with_slash)
                .map_err(|err| RommError::InvalidUrl(format!("invalid base URL: {err}")))?;
            base.join(trimmed)
                .map_err(|err| RommError::InvalidUrl(format!("invalid cover path: {err}")))?
        };
        if !matches!(resolved.scheme(), "http" | "https") {
            return Err(RommError::InvalidUrl(format!(
                "unsupported cover URL scheme '{}'",
                resolved.scheme()
            )));
        }
        Ok(resolved)
    }
}

impl fmt::Display for NormalizedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.normalized)
    }
}

impl AsRef<str> for NormalizedUrl {
    fn as_ref(&self) -> &str {
        &self.normalized
    }
}

fn classify_ipv4(v4: std::net::Ipv4Addr) -> UrlScope {
    if v4.is_loopback() {
        UrlScope::Loopback
    } else if v4.is_private() || v4.is_link_local() {
        UrlScope::PrivateLan
    } else {
        UrlScope::Remote
    }
}

fn classify_host(host: &Host<&str>) -> UrlScope {
    match host {
        Host::Ipv4(v4) => classify_ipv4(*v4),
        Host::Ipv6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return classify_ipv4(v4);
            }
            if v6.is_loopback() {
                UrlScope::Loopback
            } else if v6.is_unique_local() || v6.is_unicast_link_local() {
                UrlScope::PrivateLan
            } else {
                UrlScope::Remote
            }
        }
        Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower == "localhost" || lower.ends_with(".localhost") {
                UrlScope::Loopback
            } else if lower.ends_with(".local")
                || lower.ends_with(".lan")
                || lower.ends_with(".home.arpa")
            {
                UrlScope::PrivateLan
            } else {
                UrlScope::Remote
            }
        }
    }
}

/// Validate and normalize a RomM server URL.
///
/// * Trims surrounding whitespace and trailing `/`.
/// * Enforces `http` or `https` and rejects embedded credentials, queries, or
///   fragments.
/// * Classifies loopback (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`) and
///   private LAN hosts (RFC 1918, IPv4 link-local, IPv6 ULA/link-local,
///   `.local`, `.lan`, `.home.arpa`).
/// * Rejects plain `http://` for remote (non-LAN) hosts with
///   [`RommError::InsecureRemoteUrl`] unless `allow_insecure_remote` is true.
pub fn validate_server_url(
    raw: &str,
    allow_insecure_remote: bool,
) -> Result<NormalizedUrl, RommError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RommError::InvalidUrl("server URL cannot be empty".into()));
    }

    let mut url = Url::parse(trimmed)
        .map_err(|err| RommError::InvalidUrl(format!("malformed URL: {err}")))?;

    match url.scheme() {
        "http" | "https" => {}
        other => {
            return Err(RommError::InvalidUrl(format!(
                "scheme '{other}' is not supported (use http:// or https://)"
            )));
        }
    }

    if !url.username().is_empty() || url.password().is_some() {
        return Err(RommError::InvalidUrl(
            "server URL must not contain embedded credentials".into(),
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(RommError::InvalidUrl(
            "server URL must not contain query parameters or fragments".into(),
        ));
    }

    let host = url
        .host()
        .ok_or_else(|| RommError::InvalidUrl("server URL must include a host".into()))?;
    let scope = classify_host(&host);

    if url.scheme() == "http" && scope == UrlScope::Remote && !allow_insecure_remote {
        return Err(RommError::InsecureRemoteUrl);
    }

    let clean_path = url.path().trim_end_matches('/').to_string();
    url.set_path(&clean_path);
    let normalized = url.as_str().trim_end_matches('/').to_string();

    Ok(NormalizedUrl {
        url,
        normalized,
        scope,
    })
}
