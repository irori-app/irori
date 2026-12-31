//! RomM self-hosted ROM manager HTTP protocol client.
//!
//! This Layer-2 protocol crate talks to a user-configured RomM server over its
//! REST API using a Client API Token (`Authorization: Bearer rmm_...`) and has
//! zero dependency on `irori-core`, paths, settings, events, or UI crates.
//! Callers can inject a custom `reqwest::dns::Resolve` (such as an offline-aware
//! resolver) or prebuilt `reqwest::Client` through [`ClientConfig`].
//!
//! # Endpoints covered
//!
//! * `GET /api/users/me` ([`Client::verify_connection`])
//! * `GET /api/platforms` ([`Client::platforms`])
//! * `GET /api/roms?platform_id={id}&platform_ids={id}&limit=200&offset={n}&with_provider_metadata=false`
//!   (RomM 4.x filters on `platform_ids`, older servers on `platform_id`)
//!   ([`Client::platform_roms`], bounded against infinite pagination)
//! * `GET /api/roms/{id}` ([`Client::rom_detail`])
//! * Streaming ROM downloads with optional `Range` resume and cancellation
//!   ([`Client::download_file`])
//! * Cover fetching with a 10 MiB ceiling ([`Client::fetch_cover`])
//! * Device Sync Protocol: device registration (`POST /api/devices`),
//!   sync negotiation (`POST /api/sync/negotiate`),
//!   save upload/download/confirmation (`POST /api/saves`,
//!   `GET /api/saves/{id}/content`, `POST /api/saves/{id}/downloaded`),
//!   session completion (`POST /api/sync/sessions/{id}/complete`), and
//!   save-state sync (`GET/POST /api/states`, `GET /api/states/{id}/content`)
//!
//! # Security invariants
//!
//! * URL policy ([`validate_server_url`]): `https://` is accepted for any host.
//!   Plain `http://` is accepted automatically only for loopback (`localhost`,
//!   `*.localhost`, `127.0.0.0/8`, `::1`) and private LAN addresses (RFC 1918,
//!   IPv4 link-local, IPv6 ULA/link-local, `.local`, `.lan`, `.home.arpa`).
//!   Plain `http://` to public remote hosts is rejected with
//!   [`RommError::InsecureRemoteUrl`] unless `allow_insecure_remote` is true.
//! * TLS policy ([`TlsMode`]): uses the operating system trust store via
//!   `rustls-platform-verifier` with the `ring` crypto provider by default.
//!   Optional TOFU pinning ([`TlsMode::Pinned`]) rejects untrusted or changed
//!   certificates during the TLS handshake, before any HTTP request or Bearer
//!   token is transmitted, surfacing [`RommError::UntrustedCertificate`] or
//!   [`RommError::CertificateChanged`] with canonical SHA-256 fingerprints.
//! * Credential hygiene: `api_token` is redacted in `Debug` output on both
//!   [`ClientConfig`] and [`Client`], marked sensitive on HTTP headers, never
//!   attached to third-party cover origins, and every `reqwest::Error` is
//!   stripped via `.without_url()` before formatting.

#![forbid(unsafe_code)]

mod client;
mod error;
mod multipart;
mod sync;
mod sync_types;
mod tls;
mod transfer;
mod types;
mod url;

#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;

pub use client::{Client, ClientConfig, DEFAULT_PAGE_LIMIT, DEFAULT_USER_AGENT, MAX_PAGES};
pub use error::RommError;
pub use sync_types::{
    ClientSaveState, DeviceCreateRequest, DeviceResponse, DownloadedAsset, MAX_SAVE_BYTES,
    MAX_ZIP_HASH_BYTES, MAX_ZIP_HASH_ENTRIES, SaveDownloadParams, SaveDownloadedRequest,
    SaveRecord, SaveUploadParams, StateRecord, StateUploadParams, SyncAction, SyncCompleteRequest,
    SyncCompleteResponse, SyncNegotiateRequest, SyncNegotiateResponse, SyncOperation,
    SyncSessionSummary, md5_file, md5_hex, zip_content_md5_hex,
};
pub use tls::{TlsMode, cert_fingerprint, normalize_fingerprint};
pub use transfer::{DownloadOutcome, DownloadProgress, FetchedCover, MAX_COVER_BYTES};
pub use types::{PageResponse, Platform, Rom, RomFile, RomMetadata, User};
pub use url::{NormalizedUrl, UrlScope, validate_server_url};
