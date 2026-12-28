//! `artwork.search` extension hook dispatch with strict `https://` + host
//! allowlist validation.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use irori_core::process::CancellationToken;
use serde::Deserialize;
use serde_json::Value;
use url::Host;

use crate::ext_host::{CallCancelledError, ExtHostManager, WorkerKey};
use crate::host_api::http::validate_mediated_url;

use super::metadata::join_all_borrowed;
use super::{ArtworkSearchRequest, ExtensionArtworkHit};

/// Per-extension deadline for `artwork.search` hook invocations.
pub const ARTWORK_SEARCH_TIMEOUT: Duration = Duration::from_secs(5);
const ARTWORK_SEARCH_TIMEOUT_MS: u64 = 5_000;

/// Hard cap on validated artwork hits accepted from a single extension.
pub const MAX_ARTWORK_HITS_PER_EXTENSION: usize = 24;
const MAX_RAW_HITS_INSPECTED: usize = 128;
const MAX_ARTWORK_URL_CHARS: usize = 2_048;
const MAX_ARTWORK_DIMENSION: u32 = 16_384;

#[derive(Debug, Deserialize)]
struct RawArtworkHit {
    #[serde(default)]
    slot: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawArtworkPayload {
    List(Vec<RawArtworkHit>),
    WrappedHits { hits: Vec<RawArtworkHit> },
    WrappedItems { items: Vec<RawArtworkHit> },
}

/// Normalize a canonical artwork slot (`cover`, `wide`, `background`, `logo`,
/// `icon`, `square`), rejecting any unrecognized value.
pub fn normalize_artwork_slot(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cover" => Some("cover"),
        "wide" => Some("wide"),
        "background" => Some("background"),
        "logo" => Some("logo"),
        "icon" => Some("icon"),
        "square" => Some("square"),
        _ => None,
    }
}

impl ExtHostManager {
    /// Query enabled extensions implementing `artwork.search` for `req`.
    ///
    /// Returns immediately with zero worker spawns when extensions are
    /// suppressed, offline mode is active, `cancel` is triggered, or no
    /// enabled extension declares granted `permissions.hosts`.
    pub async fn search_artwork(
        &self,
        req: &ArtworkSearchRequest,
        offline_mode: bool,
        cancel: CancellationToken,
    ) -> Vec<ExtensionArtworkHit> {
        self.search_artwork_with_timeout(req, offline_mode, ARTWORK_SEARCH_TIMEOUT, cancel)
            .await
    }

    /// Convenience wrapper constructing [`ArtworkSearchRequest`] from primitive
    /// fields for callers without a direct `irori-extensions` import.
    pub async fn search_artwork_for(
        &self,
        runner: &str,
        app_name: &str,
        title: &str,
        slot: Option<&str>,
        offline_mode: bool,
        cancel: CancellationToken,
    ) -> Vec<ExtensionArtworkHit> {
        let req = ArtworkSearchRequest {
            runner: runner.to_owned(),
            app_name: app_name.to_owned(),
            title: title.to_owned(),
            slot: slot.map(str::to_owned),
        };
        self.search_artwork(&req, offline_mode, cancel).await
    }

    pub(crate) async fn search_artwork_with_timeout(
        &self,
        req: &ArtworkSearchRequest,
        offline_mode: bool,
        timeout: Duration,
        cancel: CancellationToken,
    ) -> Vec<ExtensionArtworkHit> {
        if self.is_suppressed()
            || offline_mode
            || irori_core::net::working_offline()
            || cancel.is_cancelled()
        {
            return Vec::new();
        }
        let requested_slot = match req.slot.as_deref() {
            Some(raw) => match normalize_artwork_slot(raw) {
                Some(norm) => Some(norm),
                None => return Vec::new(),
            },
            None => None,
        };
        let eligible: Vec<(String, Vec<String>)> = self
            .enabled_manifests()
            .into_iter()
            .filter(|m| !m.permissions.hosts.is_empty())
            .map(|m| (m.id, m.permissions.hosts))
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }
        let normalized_req = ArtworkSearchRequest {
            runner: req.runner.clone(),
            app_name: req.app_name.clone(),
            title: req.title.clone(),
            slot: requested_slot.map(str::to_owned),
        };
        let payload = match serde_json::to_value(&normalized_req) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("failed to serialize artwork.search request: {e}");
                return Vec::new();
            }
        };
        let timeout_ms = u64::try_from(timeout.as_millis())
            .unwrap_or(ARTWORK_SEARCH_TIMEOUT_MS)
            .clamp(1, ARTWORK_SEARCH_TIMEOUT_MS);

        let futs: Vec<Pin<Box<dyn Future<Output = Vec<ExtensionArtworkHit>> + Send + '_>>> =
            eligible
                .into_iter()
                .map(|(ext_id, allowed_hosts)| {
                    let payload = payload.clone();
                    let cancel = cancel.clone();
                    Box::pin(async move {
                        let key = WorkerKey::default_slot(&ext_id);
                        let call = self.invoke_hook_for_slot(
                            &key,
                            "artwork.search",
                            payload,
                            None,
                            Some(timeout_ms),
                            cancel,
                        );
                        match tokio::time::timeout(timeout, call).await {
                            Ok(Ok(val)) => sanitize_artwork_hits(
                                &ext_id,
                                &allowed_hosts,
                                offline_mode,
                                requested_slot,
                                val,
                            ),
                            Ok(Err(err)) if CallCancelledError::is_in(&err) => {
                                tracing::debug!(ext_id, "artwork.search cancelled");
                                Vec::new()
                            }
                            Ok(Err(err)) => {
                                tracing::warn!(
                                    ext_id,
                                    "artwork.search hook failed (fail-open): {err:#}"
                                );
                                Vec::new()
                            }
                            Err(_) => {
                                tracing::warn!(
                                    ext_id,
                                    timeout_ms,
                                    "artwork.search hook timed out (fail-open)"
                                );
                                Vec::new()
                            }
                        }
                    })
                        as Pin<Box<dyn Future<Output = Vec<ExtensionArtworkHit>> + Send + '_>>
                })
                .collect();

        join_all_borrowed(futs)
            .await
            .into_iter()
            .flatten()
            .collect()
    }
}

/// Strictly validate and bound every artwork hit returned by an extension.
pub(crate) fn sanitize_artwork_hits(
    ext_id: &str,
    allowed_hosts: &[String],
    offline_mode: bool,
    requested_slot: Option<&str>,
    value: Value,
) -> Vec<ExtensionArtworkHit> {
    if value.is_null() {
        return Vec::new();
    }
    let raw_hits = match serde_json::from_value::<RawArtworkPayload>(value) {
        Ok(RawArtworkPayload::List(hits))
        | Ok(RawArtworkPayload::WrappedHits { hits })
        | Ok(RawArtworkPayload::WrappedItems { items: hits }) => hits,
        Err(err) => {
            tracing::warn!(ext_id, "ignoring malformed artwork.search payload: {err}");
            return Vec::new();
        }
    };

    let mut out = Vec::with_capacity(raw_hits.len().min(MAX_ARTWORK_HITS_PER_EXTENSION));
    let mut seen = HashSet::new();

    for hit in raw_hits.into_iter().take(MAX_RAW_HITS_INSPECTED) {
        if out.len() >= MAX_ARTWORK_HITS_PER_EXTENSION {
            break;
        }
        let Some(slot) = normalize_artwork_slot(&hit.slot) else {
            continue;
        };
        if requested_slot.is_some_and(|want| want != slot) {
            continue;
        }
        let Some(validated_url) = validate_artwork_url(allowed_hosts, offline_mode, &hit.url)
        else {
            continue;
        };
        if !seen.insert((slot, validated_url.clone())) {
            continue;
        }
        out.push(ExtensionArtworkHit {
            ext_id: ext_id.to_owned(),
            slot: slot.to_owned(),
            url: validated_url,
            width: sanitize_dimension(hit.width),
            height: sanitize_dimension(hit.height),
        });
    }
    out
}

fn sanitize_dimension(dim: Option<u32>) -> Option<u32> {
    dim.filter(|&n| n > 0 && n <= MAX_ARTWORK_DIMENSION)
}

/// Strictly validate an extension artwork URL:
/// - `https://` scheme only (rejects `file://`, `http://`, `data:`, `javascript:`, etc.)
/// - explicit globally routable host (rejects loopback/RFC1918/link-local/ULA IPs and `localhost`)
/// - exact host/port match against the extension's granted `permissions.hosts` allowlist.
pub(crate) fn validate_artwork_url(
    allowed_hosts: &[String],
    offline_mode: bool,
    raw_url: &str,
) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_ARTWORK_URL_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    let parsed = validate_mediated_url(allowed_hosts, offline_mode, trimmed).ok()?;
    if let Some(Host::Domain(domain)) = parsed.host() {
        let lower = domain.trim_end_matches('.').to_ascii_lowercase();
        if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
            return None;
        }
    }
    Some(parsed.into())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
    use serde_json::json;

    use crate::ext_host::factory::{SpawnedWorker, WorkerFactory, WorkerSpawnFuture};
    use crate::ext_host::{ExtHostConfig, ExtensionManifest, ExtensionPermissions};

    use super::*;

    enum MockReply {
        Ok(Value),
        Err(&'static str),
        Delay(Duration, Value),
    }

    struct ScriptedFactory {
        spawns: AtomicUsize,
        replies: Arc<HashMap<String, MockReply>>,
    }

    impl WorkerFactory for ScriptedFactory {
        fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture {
            self.spawns.fetch_add(1, Ordering::AcqRel);
            let replies = Arc::clone(&self.replies);
            let ext_id = key.ext_id.clone();
            Box::pin(async move {
                let (host_tx, worker_rx) = tokio::io::duplex(32 * 1024);
                let (worker_tx, host_rx) = tokio::io::duplex(32 * 1024);
                let (host_client, host_in) =
                    RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
                let (worker_client, mut worker_in) =
                    RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

                tokio::spawn(async move {
                    while let Some(inc) = worker_in.recv().await {
                        match inc.request.method.as_str() {
                            "load_extension" => {
                                let _ = inc.responder.ok(json!({ "loaded": true })).await;
                            }
                            "hook.invoke" => match replies.get(&ext_id) {
                                Some(MockReply::Ok(v)) => {
                                    let _ = inc.responder.ok(v.clone()).await;
                                }
                                Some(MockReply::Err(msg)) => {
                                    let _ = inc.responder.err(-32000, (*msg).to_owned()).await;
                                }
                                Some(MockReply::Delay(d, v)) => {
                                    tokio::time::sleep(*d).await;
                                    let _ = inc.responder.ok(v.clone()).await;
                                }
                                None => {
                                    let _ = inc.responder.ok(Value::Null).await;
                                }
                            },
                            "shutdown" => {
                                let _ = inc.responder.ok(json!({ "stopped": true })).await;
                                worker_client.flush().await;
                                break;
                            }
                            _ => {
                                let _ = inc.responder.err(-32601, "unknown method").await;
                            }
                        }
                    }
                });

                Ok(SpawnedWorker {
                    client: host_client,
                    incoming: host_in,
                    child: None,
                })
            })
        }
    }

    fn manifest(id: &str, hosts: &[&str]) -> ExtensionManifest {
        ExtensionManifest {
            manifest_version: 1,
            options: None,
            id: id.into(),
            name: format!("Ext {id}"),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: ExtensionPermissions {
                hosts: hosts.iter().map(|s| (*s).to_owned()).collect(),
                ..Default::default()
            },
        }
    }

    fn sample_req(slot: Option<&str>) -> ArtworkSearchRequest {
        ArtworkSearchRequest {
            runner: "steam".into(),
            app_name: "400".into(),
            title: "Portal".into(),
            slot: slot.map(str::to_owned),
        }
    }

    #[test]
    fn url_security_rejects_disallowed_schemes_private_ips_and_unlisted_hosts() {
        let allow = vec![
            "https://art.example.com".to_owned(),
            // Even if a malicious manifest somehow lists loopback/localhost, reject it.
            "https://127.0.0.1".to_owned(),
            "https://192.168.1.5".to_owned(),
            "https://localhost".to_owned(),
        ];

        assert_eq!(
            validate_artwork_url(&allow, false, "https://art.example.com/covers/portal.png")
                .as_deref(),
            Some("https://art.example.com/covers/portal.png")
        );
        // Reject file://, http://, credentials, loopback, RFC1918, IPv6 loopback, localhost, and unlisted hosts.
        for bad in [
            "file:///etc/passwd",
            "http://art.example.com/covers/portal.png",
            "https://user:pass@art.example.com/covers/portal.png",
            "https://127.0.0.1/cover.png",
            "https://10.0.0.1/cover.png",
            "https://192.168.1.5/cover.png",
            "https://[::1]/cover.png",
            "https://localhost/cover.png",
            "https://sub.localhost/cover.png",
            "https://other.example.net/cover.png",
            "javascript:alert(1)",
            "",
        ] {
            assert!(
                validate_artwork_url(&allow, false, bad).is_none(),
                "must reject URL: {bad}"
            );
        }
        // Offline mode rejects even valid allowlisted URLs.
        assert!(
            validate_artwork_url(&allow, true, "https://art.example.com/covers/portal.png")
                .is_none()
        );
    }

    #[test]
    fn slot_normalization_and_per_extension_hit_cap() {
        let allow = vec!["https://art.example.com".to_owned()];
        let mut raw_hits = Vec::new();
        for i in 0..35 {
            raw_hits.push(json!({
                "slot": if i % 2 == 0 { " Cover " } else { "WIDE" },
                "url": format!("https://art.example.com/img/{i}.png"),
                "width": 600,
                "height": 900,
            }));
        }
        raw_hits.push(json!({
            "slot": "invalid_slot",
            "url": "https://art.example.com/img/bad-slot.png"
        }));
        raw_hits.push(json!({
            "slot": "cover",
            "url": "http://art.example.com/img/insecure.png"
        }));

        let hits = sanitize_artwork_hits(
            "community.art",
            &allow,
            false,
            None,
            json!({ "hits": raw_hits }),
        );
        assert_eq!(hits.len(), MAX_ARTWORK_HITS_PER_EXTENSION);
        assert!(hits.iter().all(|h| h.ext_id == "community.art"));
        assert!(
            hits.iter()
                .all(|h| matches!(h.slot.as_str(), "cover" | "wide"))
        );

        // Requested slot filter keeps only matching canonical slot.
        let filtered = sanitize_artwork_hits(
            "community.art",
            &allow,
            false,
            Some("logo"),
            json!([
                { "slot": "cover", "url": "https://art.example.com/c.png" },
                { "slot": "LOGO", "url": "https://art.example.com/l.png", "width": 0, "height": 300 },
                { "slot": "square", "url": "https://art.example.com/s.png" }
            ]),
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].slot, "logo");
        assert_eq!(filtered[0].url, "https://art.example.com/l.png");
        assert_eq!(filtered[0].width, None);
        assert_eq!(filtered[0].height, Some(300));
    }

    #[tokio::test]
    async fn suppressed_offline_and_no_hosts_spawn_zero_workers() {
        let factory = Arc::new(ScriptedFactory {
            spawns: AtomicUsize::new(0),
            replies: Arc::new(HashMap::from([(
                "community.art".into(),
                MockReply::Ok(json!([
                    { "slot": "cover", "url": "https://art.example.com/c.png" }
                ])),
            )])),
        });
        let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory.clone());
        mgr.register_extension(
            "default",
            manifest("community.art", &["https://art.example.com"]),
            String::new(),
        );

        // Suppressed => zero spawns.
        mgr.set_suppressed(true);
        assert!(
            mgr.search_artwork(&sample_req(None), false, CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(factory.spawns.load(Ordering::Acquire), 0);

        // Offline => zero spawns.
        mgr.set_suppressed(false);
        assert!(
            mgr.search_artwork(&sample_req(None), true, CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(factory.spawns.load(Ordering::Acquire), 0);

        // Unknown requested slot => zero spawns.
        assert!(
            mgr.search_artwork(&sample_req(Some("bogus")), false, CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(factory.spawns.load(Ordering::Acquire), 0);

        // Extension without hosts permission => zero spawns.
        mgr.unload_extension("community.art").await.unwrap();
        mgr.register_extension(
            "default",
            manifest("community.no_hosts", &[]),
            String::new(),
        );
        assert!(
            mgr.search_artwork(&sample_req(None), false, CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(factory.spawns.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn search_artwork_enforces_allowlist_and_fails_open() {
        let replies = HashMap::from([
            ("community.broken".into(), MockReply::Err("network fail")),
            (
                "community.slow".into(),
                MockReply::Delay(
                    Duration::from_millis(250),
                    json!([{ "slot": "cover", "url": "https://slow.example.com/c.png" }]),
                ),
            ),
            (
                "community.good".into(),
                MockReply::Ok(json!({
                    "hits": [
                        { "slot": "cover", "url": "https://cdn.good.example/cover.png", "width": 600, "height": 900 },
                        { "slot": "cover", "url": "file:///etc/passwd" },
                        { "slot": "cover", "url": "http://cdn.good.example/http.png" },
                        { "slot": "cover", "url": "https://127.0.0.1/local.png" },
                        { "slot": "cover", "url": "https://evil.example/cover.png" },
                        { "slot": "background", "url": "https://cdn.good.example/bg.jpg", "width": 1920, "height": 620 }
                    ]
                })),
            ),
        ]);
        let factory = Arc::new(ScriptedFactory {
            spawns: AtomicUsize::new(0),
            replies: Arc::new(replies),
        });
        let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory);
        mgr.register_extension(
            "default",
            manifest("community.broken", &["https://broken.example"]),
            String::new(),
        );
        mgr.register_extension(
            "default",
            manifest("community.slow", &["https://slow.example.com"]),
            String::new(),
        );
        mgr.register_extension(
            "default",
            manifest("community.good", &["https://cdn.good.example"]),
            String::new(),
        );

        let hits = mgr
            .search_artwork_with_timeout(
                &sample_req(None),
                false,
                Duration::from_millis(80),
                CancellationToken::new(),
            )
            .await;

        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].ext_id, "community.good");
        assert_eq!(hits[0].slot, "cover");
        assert_eq!(hits[0].url, "https://cdn.good.example/cover.png");
        assert_eq!(hits[1].slot, "background");
        assert_eq!(hits[1].url, "https://cdn.good.example/bg.jpg");

        mgr.shutdown().await;
    }
}
