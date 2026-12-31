//! RomM HTTP client configuration, authentication, and catalog endpoints.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use reqwest::header::{ACCEPT_ENCODING, AUTHORIZATION, CONTENT_TYPE, HeaderValue, RANGE};
use reqwest::{Response, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;

use crate::error::RommError;
use crate::tls::{RommCertVerifier, TlsMode, extract_cert_rejection, system_tls_config};
use crate::types::{PageResponse, Platform, Rom, User};
use crate::url::NormalizedUrl;

/// Default User-Agent header sent when no custom value is configured.
pub const DEFAULT_USER_AGENT: &str = concat!("Irori/", env!("CARGO_PKG_VERSION"));

/// Default page size requested from `GET /api/roms`.
pub const DEFAULT_PAGE_LIMIT: usize = 200;

/// Upper bound on pages fetched for a single platform to prevent infinite loops
/// against misbehaving servers.
pub const MAX_PAGES: usize = 500;

/// Maximum JSON API response payload (32 MiB).
const MAX_JSON_BYTES: usize = 32 * 1024 * 1024;

/// Maximum bytes read from an HTTP error body for diagnostics (4 KiB).
const MAX_ERROR_BODY_BYTES: usize = 4 * 1024;

/// Configuration for building a [`Client`].
///
/// `Debug` output always redacts `api_token`.
#[derive(Clone)]
pub struct ClientConfig {
    pub server_url: NormalizedUrl,
    pub api_token: String,
    pub tls_mode: TlsMode,
    pub user_agent: String,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub download_read_timeout: Duration,
    /// Optional custom DNS resolver (for example an offline-aware resolver
    /// injected by `irori-core` callers without coupling this crate to
    /// `irori-core`).
    pub dns_resolver: Option<Arc<dyn reqwest::dns::Resolve>>,
    /// Optional prebuilt HTTP client for API JSON and cover requests.
    pub http_client: Option<reqwest::Client>,
    /// Optional prebuilt HTTP client for streaming ROM downloads.
    pub download_client: Option<reqwest::Client>,
}

impl ClientConfig {
    pub fn new(server_url: NormalizedUrl, api_token: impl Into<String>) -> Self {
        Self {
            server_url,
            api_token: api_token.into(),
            tls_mode: TlsMode::System,
            user_agent: DEFAULT_USER_AGENT.to_string(),
            connect_timeout: Duration::from_secs(15),
            request_timeout: Duration::from_secs(30),
            download_read_timeout: Duration::from_secs(60),
            dns_resolver: None,
            http_client: None,
            download_client: None,
        }
    }

    pub fn with_tls_mode(mut self, tls_mode: TlsMode) -> Self {
        self.tls_mode = tls_mode;
        self
    }

    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    pub fn with_download_read_timeout(mut self, timeout: Duration) -> Self {
        self.download_read_timeout = timeout;
        self
    }

    pub fn with_dns_resolver(mut self, resolver: Arc<dyn reqwest::dns::Resolve>) -> Self {
        self.dns_resolver = Some(resolver);
        self
    }

    pub fn with_http_client(mut self, client: reqwest::Client) -> Self {
        self.http_client = Some(client);
        self
    }

    pub fn with_download_client(mut self, client: reqwest::Client) -> Self {
        self.download_client = Some(client);
        self
    }
}

impl fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientConfig")
            .field("server_url", &self.server_url)
            .field("api_token", &"<redacted>")
            .field("tls_mode", &self.tls_mode)
            .field("user_agent", &self.user_agent)
            .field("connect_timeout", &self.connect_timeout)
            .field("request_timeout", &self.request_timeout)
            .field("download_read_timeout", &self.download_read_timeout)
            .field(
                "dns_resolver",
                &self.dns_resolver.as_ref().map(|_| "<custom>"),
            )
            .field(
                "http_client",
                &self.http_client.as_ref().map(|_| "<custom>"),
            )
            .field(
                "download_client",
                &self.download_client.as_ref().map(|_| "<custom>"),
            )
            .finish()
    }
}

/// Sized wrapper adapting `Arc<dyn reqwest::dns::Resolve>` to
/// `reqwest::ClientBuilder::dns_resolver`.
struct DynResolver(Arc<dyn reqwest::dns::Resolve>);

impl reqwest::dns::Resolve for DynResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        self.0.resolve(name)
    }
}

/// Asynchronous client for a single RomM server.
#[derive(Clone)]
pub struct Client {
    server_url: NormalizedUrl,
    auth_header: Option<HeaderValue>,
    http: reqwest::Client,
    /// System-TLS client (no RomM TOFU verifier) used for non-same-origin cover
    /// requests so external HTTPS hosts are verified against the OS trust store
    /// and never pollute `self.verifier`.
    external_http: reqwest::Client,
    download_http: reqwest::Client,
    verifier: Option<Arc<RommCertVerifier>>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("server_url", &self.server_url)
            .field(
                "api_token",
                &if self.auth_header.is_some() {
                    "<redacted>"
                } else {
                    "<empty>"
                },
            )
            .finish()
    }
}

impl Client {
    /// Build a RomM client from `config`.
    pub fn new(config: ClientConfig) -> Result<Self, RommError> {
        let token = config.api_token.trim();
        let auth_header = if token.is_empty() {
            None
        } else {
            let mut value = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| {
                RommError::InvalidConfig("API token contains invalid HTTP header characters".into())
            })?;
            value.set_sensitive(true);
            Some(value)
        };

        let needs_internal_client =
            config.http_client.is_none() || config.download_client.is_none();
        let verifier = if needs_internal_client {
            Some(RommCertVerifier::new(&config.tls_mode)?)
        } else {
            None
        };

        let (http, external_http) = match config.http_client {
            Some(client) => (client.clone(), client),
            None => {
                let mut builder = reqwest::Client::builder()
                    .user_agent(&config.user_agent)
                    .connect_timeout(config.connect_timeout)
                    .timeout(config.request_timeout)
                    .pool_idle_timeout(Duration::from_secs(30));
                if let Some(resolver) = config.dns_resolver.clone() {
                    builder = builder.dns_resolver(Arc::new(DynResolver(resolver)));
                }
                if let Some(v) = &verifier {
                    builder = builder.use_preconfigured_tls(v.tls_config()?);
                }
                let http = builder.build().map_err(|err| {
                    RommError::Network(format!(
                        "failed to build HTTP client: {}",
                        err.without_url()
                    ))
                })?;

                let mut ext_builder = reqwest::Client::builder()
                    .user_agent(&config.user_agent)
                    .connect_timeout(config.connect_timeout)
                    .timeout(config.request_timeout)
                    .pool_idle_timeout(Duration::from_secs(30));
                if let Some(resolver) = config.dns_resolver.clone() {
                    ext_builder = ext_builder.dns_resolver(Arc::new(DynResolver(resolver)));
                }
                if let Some(tls) = system_tls_config() {
                    ext_builder = ext_builder.use_preconfigured_tls(tls);
                }
                let external_http = ext_builder.build().map_err(|err| {
                    RommError::Network(format!(
                        "failed to build external HTTP client: {}",
                        err.without_url()
                    ))
                })?;

                (http, external_http)
            }
        };

        let download_http = match config.download_client {
            Some(client) => client,
            None => {
                let mut builder = reqwest::Client::builder()
                    .user_agent(&config.user_agent)
                    .no_gzip()
                    .no_brotli()
                    .no_deflate()
                    .no_zstd()
                    .connect_timeout(config.connect_timeout)
                    .read_timeout(config.download_read_timeout)
                    .pool_idle_timeout(Duration::from_secs(30));
                if let Some(resolver) = config.dns_resolver {
                    builder = builder.dns_resolver(Arc::new(DynResolver(resolver)));
                }
                if let Some(v) = &verifier {
                    builder = builder.use_preconfigured_tls(v.tls_config()?);
                }
                builder.build().map_err(|err| {
                    RommError::Network(format!(
                        "failed to build download HTTP client: {}",
                        err.without_url()
                    ))
                })?
            }
        };

        Ok(Self {
            server_url: config.server_url,
            auth_header,
            http,
            external_http,
            download_http,
            verifier,
        })
    }

    /// Configured, normalized RomM server URL.
    pub fn server_url(&self) -> &NormalizedUrl {
        &self.server_url
    }

    /// Last observed server TLS leaf certificate SHA-256 fingerprint, if an
    /// internal TLS client completed or attempted a handshake.
    pub fn observed_cert_sha256(&self) -> Option<String> {
        self.verifier.as_ref().and_then(|v| v.observed_sha256())
    }

    /// Validate credentials and server connectivity via `GET /api/users/me`.
    pub async fn verify_connection(&self) -> Result<User, RommError> {
        self.get_json("/api/users/me").await
    }

    /// List platforms configured on the RomM server via `GET /api/platforms`.
    pub async fn platforms(&self) -> Result<Vec<Platform>, RommError> {
        let page: PageResponse<Platform> = self.get_json("/api/platforms").await?;
        Ok(page.items)
    }

    /// Fetch all ROMs for `platform_id` by paginating
    /// `GET /api/roms?platform_id={id}&platform_ids={id}&limit=200&offset={offset}&with_provider_metadata=false`.
    ///
    /// RomM 4.x only filters on `platform_ids` and older servers only on
    /// `platform_id`; each ignores the key it does not know, so both are sent.
    /// ROMs reporting another platform are dropped in case a server ignores
    /// both and returns its whole library.
    ///
    /// Calls `on_page(fetched_so_far, total_if_known)` after every page.
    pub async fn platform_roms(
        &self,
        platform_id: u64,
        on_page: impl Fn(usize, Option<usize>),
    ) -> Result<Vec<Rom>, RommError> {
        self.platform_roms_bounded(platform_id, MAX_PAGES, on_page)
            .await
    }

    pub(crate) async fn platform_roms_bounded(
        &self,
        platform_id: u64,
        max_pages: usize,
        on_page: impl Fn(usize, Option<usize>),
    ) -> Result<Vec<Rom>, RommError> {
        let mut collected = Vec::new();
        let mut offset = 0usize;
        let mut pages = 0usize;

        loop {
            if pages >= max_pages {
                return Err(RommError::PaginationLimitExceeded { max_pages });
            }
            let path = format!(
                "/api/roms?platform_id={platform_id}&platform_ids={platform_id}&limit={DEFAULT_PAGE_LIMIT}&offset={offset}&with_provider_metadata=false"
            );
            let page: PageResponse<Rom> = self.get_json(&path).await?;
            pages += 1;

            if page.is_bare_array {
                collected.extend(page.items);
                on_page(collected.len(), page.total);
                break;
            }

            let page_count = page.items.len();
            if page_count == 0 {
                on_page(collected.len(), page.total);
                break;
            }

            collected.extend(page.items);
            on_page(collected.len(), page.total);

            if page.total.is_some_and(|total| collected.len() >= total) {
                break;
            }

            let effective_limit = page.limit.filter(|&l| l > 0).unwrap_or(DEFAULT_PAGE_LIMIT);
            if page_count < effective_limit {
                break;
            }

            offset = offset.saturating_add(page_count);
        }

        // `0` means the server omitted `platform_id`; keep those rather than
        // guess, since the request itself was already scoped to the platform.
        collected.retain(|rom| rom.platform_id == platform_id || rom.platform_id == 0);
        Ok(collected)
    }

    /// Fetch full metadata (including individual `files`) for one ROM via
    /// `GET /api/roms/{rom_id}`.
    pub async fn rom_detail(&self, rom_id: u64) -> Result<Rom, RommError> {
        self.get_json(&format!("/api/roms/{rom_id}")).await
    }

    pub(crate) fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    pub(crate) fn external_http_client(&self) -> &reqwest::Client {
        &self.external_http
    }

    #[cfg(test)]
    pub(crate) fn verifier(&self) -> Option<&Arc<RommCertVerifier>> {
        self.verifier.as_ref()
    }

    pub(crate) fn download_http_client(&self) -> &reqwest::Client {
        &self.download_http
    }

    pub(crate) fn auth_header(&self) -> Option<&HeaderValue> {
        self.auth_header.as_ref()
    }

    async fn send_authed(&self, mut req: reqwest::RequestBuilder) -> Result<Response, RommError> {
        if let Some(auth) = &self.auth_header {
            req = req.header(AUTHORIZATION, auth.clone());
        }
        let response = req
            .send()
            .await
            .map_err(|err| self.map_reqwest_error(err))?;
        self.check_status(response).await
    }

    async fn decode_json_response<T: DeserializeOwned>(
        &self,
        response: Response,
    ) -> Result<T, RommError> {
        let bytes = self
            .read_bounded_bytes(response, MAX_JSON_BYTES, true, |limit| {
                RommError::ResponseTooLarge { limit }
            })
            .await?;
        serde_json::from_slice(&bytes).map_err(|err| RommError::Decode(err.to_string()))
    }

    pub(crate) async fn get_json<T: DeserializeOwned>(
        &self,
        api_path: &str,
    ) -> Result<T, RommError> {
        let url = self.server_url.api_url(api_path)?;
        let response = self.send_authed(self.http.get(url)).await?;
        self.decode_json_response(response).await
    }

    pub(crate) async fn post_json<B: Serialize, T: DeserializeOwned>(
        &self,
        api_path: &str,
        body: &B,
    ) -> Result<T, RommError> {
        let url = self.server_url.api_url(api_path)?;
        let response = self.send_authed(self.http.post(url).json(body)).await?;
        self.decode_json_response(response).await
    }

    pub(crate) async fn post_json_empty<B: Serialize>(
        &self,
        api_path: &str,
        body: &B,
    ) -> Result<(), RommError> {
        let url = self.server_url.api_url(api_path)?;
        self.send_authed(self.http.post(url).json(body))
            .await
            .map(|_| ())
    }

    pub(crate) async fn post_multipart<T: DeserializeOwned>(
        &self,
        api_path: &str,
        content_type: String,
        body: Vec<u8>,
    ) -> Result<T, RommError> {
        let url = self.server_url.api_url(api_path)?;
        let req = self
            .download_http
            .post(url)
            .header(CONTENT_TYPE, content_type)
            .body(body);
        let response = self.send_authed(req).await?;
        self.decode_json_response(response).await
    }

    pub(crate) async fn send_download_request(
        &self,
        url: Url,
        resume_offset: u64,
    ) -> Result<Response, RommError> {
        let mut req = self
            .download_http
            .get(url)
            .header(ACCEPT_ENCODING, "identity");
        if let Some(auth) = &self.auth_header {
            req = req.header(AUTHORIZATION, auth.clone());
        }
        if resume_offset > 0 {
            req = req.header(RANGE, format!("bytes={resume_offset}-"));
        }
        req.send().await.map_err(|err| self.map_reqwest_error(err))
    }

    pub(crate) async fn check_status(&self, response: Response) -> Result<Response, RommError> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        match status {
            StatusCode::UNAUTHORIZED => Err(RommError::Unauthorized),
            StatusCode::FORBIDDEN => Err(RommError::Forbidden),
            StatusCode::NOT_FOUND => Err(RommError::NotFound),
            StatusCode::CONFLICT => {
                let (message, body) = self.read_error_body(response, status).await;
                Err(RommError::Conflict { message, body })
            }
            StatusCode::PAYLOAD_TOO_LARGE => Err(RommError::PayloadTooLarge),
            _ => {
                let (message, _) = self.read_error_body(response, status).await;
                Err(RommError::Http {
                    status: status.as_u16(),
                    message,
                })
            }
        }
    }

    async fn read_error_body(
        &self,
        response: Response,
        status: StatusCode,
    ) -> (String, Option<String>) {
        let mut buf = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(Ok(chunk)) = stream.next().await {
            let remaining = MAX_ERROR_BODY_BYTES.saturating_sub(buf.len());
            if remaining == 0 {
                break;
            }
            let take = chunk.len().min(remaining);
            if let Some(slice) = chunk.get(..take) {
                buf.extend_from_slice(slice);
            }
            if buf.len() >= MAX_ERROR_BODY_BYTES {
                break;
            }
        }
        let raw_body = {
            let text = String::from_utf8_lossy(&buf);
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        };
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&buf) {
            for key in ["detail", "message", "error"] {
                if let Some(text) = value.get(key).and_then(serde_json::Value::as_str) {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        return (trimmed.to_string(), raw_body);
                    }
                }
            }
        }
        let msg = raw_body
            .as_deref()
            .map(|s| s.chars().take(200).collect::<String>())
            .unwrap_or_else(|| {
                status
                    .canonical_reason()
                    .unwrap_or("HTTP error")
                    .to_string()
            });
        (msg, raw_body)
    }

    pub(crate) async fn read_bounded_bytes(
        &self,
        response: Response,
        max_bytes: usize,
        use_verifier: bool,
        too_large: fn(usize) -> RommError,
    ) -> Result<Vec<u8>, RommError> {
        if let Some(content_len) = response.content_length()
            && content_len > max_bytes as u64
        {
            return Err(too_large(max_bytes));
        }

        let initial_cap = response
            .content_length()
            .and_then(|len| usize::try_from(len).ok())
            .map(|len| len.min(max_bytes).min(64 * 1024))
            .unwrap_or(0);
        let mut buf = Vec::with_capacity(initial_cap);
        let mut stream = response.bytes_stream();
        while let Some(next_chunk) = stream.next().await {
            let chunk = next_chunk.map_err(|err| {
                if use_verifier {
                    self.map_reqwest_error(err)
                } else {
                    Self::map_external_reqwest_error(err)
                }
            })?;
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err(too_large(max_bytes));
            }
            buf.extend_from_slice(&chunk);
        }
        Ok(buf)
    }

    pub(crate) fn map_external_reqwest_error(err: reqwest::Error) -> RommError {
        RommError::Network(err.without_url().to_string())
    }

    pub(crate) fn map_reqwest_error(&self, err: reqwest::Error) -> RommError {
        if let Some(rejection) = extract_cert_rejection(&err) {
            if let Some(v) = &self.verifier {
                v.clear_last_rejection();
            }
            return rejection.into_romm_error();
        }
        if (err.is_connect() || err.is_request())
            && let Some(rejection) = self.verifier.as_ref().and_then(|v| v.take_last_rejection())
        {
            return rejection.into_romm_error();
        }
        RommError::Network(err.without_url().to_string())
    }
}
