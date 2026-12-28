//! `metadata.resolve` extension hook dispatch for additional game metadata.

use std::collections::HashSet;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use irori_core::process::CancellationToken;
use serde::Deserialize;
use serde_json::Value;

use crate::ext_host::{CallCancelledError, ExtHostManager, WorkerKey};

use super::{ExtensionMetadataResult, MetadataResolveRequest};

/// Per-extension deadline for `metadata.resolve` hook invocations.
pub const METADATA_RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
const METADATA_RESOLVE_TIMEOUT_MS: u64 = 5_000;

/// Maximum characters preserved in a returned game summary.
pub const MAX_SUMMARY_CHARS: usize = 4_096;
/// Maximum number of genre or tag entries accepted per extension result.
pub const MAX_LIST_ITEMS: usize = 32;
/// Maximum characters preserved per genre or tag entry.
pub const MAX_LIST_ITEM_CHARS: usize = 64;
/// Maximum characters preserved for `release_date`, `developer`, and `publisher`.
pub const MAX_SHORT_FIELD_CHARS: usize = 128;

#[derive(Debug, Default, Deserialize)]
struct RawMetadataResponse {
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    rating: Option<f64>,
    #[serde(default)]
    developer: Option<String>,
    #[serde(default)]
    publisher: Option<String>,
}

impl ExtHostManager {
    /// Query enabled extensions implementing `metadata.resolve` for `req`.
    ///
    /// Returns immediately with zero worker spawns when extensions are
    /// suppressed, `cancel` is already triggered, or no enabled extension
    /// declares `permissions.library_read`.
    pub async fn resolve_metadata(
        &self,
        req: &MetadataResolveRequest,
        cancel: CancellationToken,
    ) -> Vec<ExtensionMetadataResult> {
        self.resolve_metadata_with_timeout(req, METADATA_RESOLVE_TIMEOUT, cancel)
            .await
    }

    /// Convenience wrapper constructing [`MetadataResolveRequest`] from
    /// primitive fields for callers without a direct `irori-extensions` import.
    pub async fn resolve_metadata_for(
        &self,
        runner: &str,
        app_name: &str,
        title: &str,
        release_year: Option<u32>,
        cancel: CancellationToken,
    ) -> Vec<ExtensionMetadataResult> {
        let req = MetadataResolveRequest {
            runner: runner.to_owned(),
            app_name: app_name.to_owned(),
            title: title.to_owned(),
            release_year,
        };
        self.resolve_metadata(&req, cancel).await
    }

    pub(crate) async fn resolve_metadata_with_timeout(
        &self,
        req: &MetadataResolveRequest,
        timeout: Duration,
        cancel: CancellationToken,
    ) -> Vec<ExtensionMetadataResult> {
        if self.is_suppressed() || cancel.is_cancelled() {
            return Vec::new();
        }
        let eligible: Vec<String> = self
            .subscribers("metadata.resolve")
            .into_iter()
            .map(|m| m.id)
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }
        let payload = match serde_json::to_value(req) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("failed to serialize metadata.resolve request: {e}");
                return Vec::new();
            }
        };
        let timeout_ms = u64::try_from(timeout.as_millis())
            .unwrap_or(METADATA_RESOLVE_TIMEOUT_MS)
            .clamp(1, METADATA_RESOLVE_TIMEOUT_MS);

        let futs: Vec<Pin<Box<dyn Future<Output = Option<ExtensionMetadataResult>> + Send + '_>>> =
            eligible
                .into_iter()
                .map(|ext_id| {
                    let payload = payload.clone();
                    let cancel = cancel.clone();
                    Box::pin(async move {
                        let key = WorkerKey::default_slot(&ext_id);
                        let call = self.invoke_hook_for_slot(
                            &key,
                            "metadata.resolve",
                            payload,
                            None,
                            Some(timeout_ms),
                            cancel,
                        );
                        match tokio::time::timeout(timeout, call).await {
                            Ok(Ok(val)) => sanitize_metadata_result(&ext_id, val),
                            Ok(Err(err)) if CallCancelledError::is_in(&err) => {
                                tracing::debug!(ext_id, "metadata.resolve cancelled");
                                None
                            }
                            Ok(Err(err)) => {
                                tracing::warn!(
                                    ext_id,
                                    "metadata.resolve hook failed (fail-open): {err:#}"
                                );
                                None
                            }
                            Err(_) => {
                                tracing::warn!(
                                    ext_id,
                                    timeout_ms,
                                    "metadata.resolve hook timed out (fail-open)"
                                );
                                None
                            }
                        }
                    })
                        as Pin<
                            Box<dyn Future<Output = Option<ExtensionMetadataResult>> + Send + '_>,
                        >
                })
                .collect();

        join_all_borrowed(futs)
            .await
            .into_iter()
            .flatten()
            .collect()
    }
}

/// Sanitize and bound a raw `metadata.resolve` JSON payload, tagging it with
/// the supervisor-verified `ext_id`.
pub(crate) fn sanitize_metadata_result(
    ext_id: &str,
    value: Value,
) -> Option<ExtensionMetadataResult> {
    if value.is_null() {
        return None;
    }
    let raw: RawMetadataResponse = match serde_json::from_value(value) {
        Ok(parsed) => parsed,
        Err(err) => {
            tracing::warn!(ext_id, "ignoring malformed metadata.resolve payload: {err}");
            return None;
        }
    };

    let summary = raw
        .summary
        .as_deref()
        .and_then(|s| sanitize_multiline(s, MAX_SUMMARY_CHARS));
    let genres = sanitize_string_list(&raw.genres, MAX_LIST_ITEMS, MAX_LIST_ITEM_CHARS);
    let tags = sanitize_string_list(&raw.tags, MAX_LIST_ITEMS, MAX_LIST_ITEM_CHARS);
    let release_date = raw
        .release_date
        .as_deref()
        .and_then(|s| sanitize_single_line(s, MAX_SHORT_FIELD_CHARS));
    let rating = raw.rating.and_then(clamp_rating);
    let developer = raw
        .developer
        .as_deref()
        .and_then(|s| sanitize_single_line(s, MAX_SHORT_FIELD_CHARS));
    let publisher = raw
        .publisher
        .as_deref()
        .and_then(|s| sanitize_single_line(s, MAX_SHORT_FIELD_CHARS));

    let has_any = summary.is_some()
        || !genres.is_empty()
        || !tags.is_empty()
        || release_date.is_some()
        || rating.is_some()
        || developer.is_some()
        || publisher.is_some();
    if !has_any {
        return None;
    }

    Some(ExtensionMetadataResult {
        ext_id: ext_id.to_owned(),
        summary,
        genres,
        tags,
        release_date,
        rating,
        developer,
        publisher,
    })
}

fn clamp_rating(raw: f64) -> Option<u8> {
    if !raw.is_finite() {
        return None;
    }
    let clamped = raw.clamp(0.0, 100.0).round();
    Some(clamped as u8)
}

fn sanitize_multiline(raw: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bounded: String = trimmed.chars().take(max_chars).collect();
    let final_str = bounded.trim_end();
    (!final_str.is_empty()).then(|| final_str.to_owned())
}

fn sanitize_single_line(raw: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bounded: String = trimmed.chars().take(max_chars).collect();
    let final_str = bounded.trim_end();
    (!final_str.is_empty()).then(|| final_str.to_owned())
}

fn sanitize_string_list(items: &[String], max_items: usize, max_chars: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len().min(max_items));
    let mut seen = HashSet::new();
    for item in items {
        if out.len() >= max_items {
            break;
        }
        let Some(clean) = sanitize_single_line(item, max_chars) else {
            continue;
        };
        if seen.insert(clean.to_ascii_lowercase()) {
            out.push(clean);
        }
    }
    out
}

pub(super) async fn join_all_borrowed<T>(
    mut futs: Vec<Pin<Box<dyn Future<Output = T> + Send + '_>>>,
) -> Vec<T> {
    let mut results: Vec<Option<T>> = (0..futs.len()).map(|_| None).collect();
    let mut remaining = futs.len();
    poll_fn(|cx| {
        for (fut, slot) in futs.iter_mut().zip(results.iter_mut()) {
            if slot.is_none()
                && let Poll::Ready(val) = fut.as_mut().poll(cx)
            {
                *slot = Some(val);
                remaining = remaining.saturating_sub(1);
            }
        }
        if remaining == 0 {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    results.into_iter().flatten().collect()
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

    #[derive(Default)]
    struct ScriptedFactory {
        calls: Arc<AtomicUsize>,
        spawns: AtomicUsize,
        replies: Arc<HashMap<String, MockReply>>,
    }

    impl WorkerFactory for ScriptedFactory {
        fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture {
            self.spawns.fetch_add(1, Ordering::AcqRel);
            let calls = self.calls.clone();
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
                            "hook.invoke" => {
                                calls.fetch_add(1, Ordering::Relaxed);
                                match replies.get(&ext_id) {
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
                                }
                            }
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

    fn manifest(id: &str, library_read: bool) -> ExtensionManifest {
        ExtensionManifest {
            events: Default::default(),
            manifest_version: 1,
            id: id.into(),
            name: format!("Ext {id}"),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: ExtensionPermissions {
                library_read,
                ..Default::default()
            },
        }
    }

    fn sample_req() -> MetadataResolveRequest {
        MetadataResolveRequest {
            runner: "steam".into(),
            app_name: "400".into(),
            title: "Portal".into(),
            release_year: Some(2007),
        }
    }

    #[test]
    fn sanitize_enforces_all_bounds_and_clamps_rating() {
        let long_summary = "é".repeat(5_000);
        let long_genres: Vec<String> = (0..50)
            .map(|i| format!("Genre-{i}-{}", "x".repeat(80)))
            .collect();
        let long_tags: Vec<String> = (0..45)
            .map(|i| format!("Tag-{i}-{}", "y".repeat(80)))
            .collect();
        let long_dev = "D".repeat(200);
        let long_pub = "P".repeat(200);
        let long_date = "2024-01-01-".to_owned() + &"9".repeat(200);

        let sanitized = sanitize_metadata_result(
            "community.real",
            json!({
                "ext_id": "forged.id",
                "summary": format!("  {long_summary}\u{0000}  "),
                "genres": long_genres,
                "tags": long_tags,
                "rating": 250,
                "developer": long_dev,
                "publisher": long_pub,
                "release_date": long_date,
            }),
        )
        .expect("non-empty sanitized metadata");

        assert_eq!(sanitized.ext_id, "community.real");
        assert_eq!(
            sanitized.summary.as_deref().map(|s| s.chars().count()),
            Some(MAX_SUMMARY_CHARS)
        );
        assert_eq!(sanitized.genres.len(), MAX_LIST_ITEMS);
        assert!(
            sanitized
                .genres
                .iter()
                .all(|g| g.chars().count() == MAX_LIST_ITEM_CHARS)
        );
        assert_eq!(sanitized.tags.len(), MAX_LIST_ITEMS);
        assert!(
            sanitized
                .tags
                .iter()
                .all(|t| t.chars().count() == MAX_LIST_ITEM_CHARS)
        );
        assert_eq!(sanitized.rating, Some(100));
        assert_eq!(
            sanitized.developer.as_deref().map(|s| s.chars().count()),
            Some(MAX_SHORT_FIELD_CHARS)
        );
        assert_eq!(
            sanitized.publisher.as_deref().map(|s| s.chars().count()),
            Some(MAX_SHORT_FIELD_CHARS)
        );
        assert_eq!(
            sanitized.release_date.as_deref().map(|s| s.chars().count()),
            Some(MAX_SHORT_FIELD_CHARS)
        );

        let negative = sanitize_metadata_result("community.neg", json!({ "rating": -15 }))
            .expect("clamped negative rating");
        assert_eq!(negative.rating, Some(0));

        assert!(sanitize_metadata_result("community.empty", json!({})).is_none());
        assert!(sanitize_metadata_result("community.null", Value::Null).is_none());
    }

    #[tokio::test]
    async fn generated_badges_do_not_receive_metadata() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sample");
        crate::handle_ext_new(&dir, crate::ExtensionKind::UiSlot).unwrap();
        let (badge, source) = crate::load_extension_dir(&dir).unwrap();
        assert!(!badge.permissions.library_read);
        assert!(badge.events.accepts("ui.slot"));
        let mut unexpected = 0;
        for count in [0, 1, 10, 100] {
            let factory = Arc::new(ScriptedFactory::default());
            let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory.clone());
            for i in 0..count {
                let mut m = badge.clone();
                m.id = format!("community.sample{i}");
                mgr.register_extension("default", m, source.clone());
            }
            let t = std::time::Instant::now();
            let records = mgr
                .resolve_metadata(&sample_req(), CancellationToken::new())
                .await;
            let micros = t.elapsed().as_micros();
            let calls = factory.calls.load(Ordering::Relaxed);
            let spawns = factory.spawns.load(Ordering::Relaxed);
            println!("badges={count} calls={calls} spawns={spawns} us={micros}");
            assert!(records.is_empty());
            unexpected += calls + spawns;
            mgr.shutdown().await;
        }
        assert_eq!(unexpected, 0);
    }

    #[tokio::test]
    async fn subscriptions_never_grant_access_or_cross_accounts() {
        let factory = Arc::new(ScriptedFactory::default());
        let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory.clone());
        let id = "community.reader";
        let mut m = manifest(id, true);
        m.permissions.ui_slots = vec!["game_card_badge".into()];
        m.events = serde_json::from_str(r#"["ui.slot"]"#).unwrap();
        mgr.register_extension("default", m.clone(), String::new());
        // This other account supports metadata. It must not select the default account.
        mgr.register_extension("account-2", manifest(id, true), String::new());
        let mut denied = manifest("community.denied", false);
        denied.events = serde_json::from_str(r#"["metadata.resolve"]"#).unwrap();
        mgr.register_extension("default", denied, String::new());
        assert!(mgr.subscribers("metadata.resolve").is_empty());
        assert!(mgr.subscribers("collection.filter").is_empty());
        assert_eq!(mgr.subscribers("ui.slot/game_card_badge"), vec![m.clone()]);
        assert!(mgr.subscribers("ui.slot/sidebar_page").is_empty());
        assert!(
            mgr.resolve_metadata(&sample_req(), CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(factory.spawns.load(Ordering::Acquire), 0);
        m.events = serde_json::from_str(r#"["metadata.resolve"]"#).unwrap();
        mgr.register_extension("default", m.clone(), String::new());
        assert_eq!(mgr.subscribers("metadata.resolve"), vec![m]);
        assert!(mgr.subscribers("collection.filter").is_empty());
        assert!(mgr.subscribers("ui.slot/game_card_badge").is_empty());
        mgr.unload_extension_slot("default", id).await.unwrap();
        assert!(mgr.subscribers("metadata.resolve").is_empty());
        assert!(
            mgr.registered_manifest(&WorkerKey::new(id, "account-2"))
                .is_some()
        );
    }

    #[tokio::test]
    async fn suppressed_and_ineligible_extensions_spawn_zero_workers() {
        let factory = Arc::new(ScriptedFactory {
            calls: Arc::default(),
            spawns: AtomicUsize::new(0),
            replies: Arc::new(HashMap::from([(
                "community.meta".into(),
                MockReply::Ok(json!({ "summary": "Should not run" })),
            )])),
        });
        let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory.clone());
        mgr.register_extension("default", manifest("community.meta", true), String::new());
        mgr.set_suppressed(true);

        let suppressed = mgr
            .resolve_metadata(&sample_req(), CancellationToken::new())
            .await;
        assert!(suppressed.is_empty());
        assert_eq!(factory.spawns.load(Ordering::Acquire), 0);

        mgr.set_suppressed(false);
        mgr.unload_extension("community.meta").await.unwrap();
        // Extension without library_read must never be spawned for metadata.resolve.
        mgr.register_extension(
            "default",
            manifest("community.art_only", false),
            String::new(),
        );
        let ineligible = mgr
            .resolve_metadata(&sample_req(), CancellationToken::new())
            .await;
        assert!(ineligible.is_empty());
        assert_eq!(factory.spawns.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn resolve_metadata_fails_open_on_error_and_timeout() {
        let replies = HashMap::from([
            ("community.broken".into(), MockReply::Err("boom")),
            (
                "community.slow".into(),
                MockReply::Delay(Duration::from_millis(250), json!({ "summary": "too late" })),
            ),
            (
                "community.good".into(),
                MockReply::Ok(json!({
                    "summary": "A mind-bending puzzle classic.",
                    "genres": ["Puzzle", "puzzle", "First-Person"],
                    "tags": ["Sci-Fi", "Singleplayer"],
                    "rating": 97,
                    "developer": "Valve",
                    "publisher": "Valve",
                    "release_date": "2007-10-10"
                })),
            ),
        ]);
        let factory = Arc::new(ScriptedFactory {
            calls: Arc::default(),
            spawns: AtomicUsize::new(0),
            replies: Arc::new(replies),
        });
        let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory);
        mgr.register_extension("default", manifest("community.broken", true), String::new());
        mgr.register_extension("default", manifest("community.slow", true), String::new());
        mgr.register_extension("default", manifest("community.good", true), String::new());

        let results = mgr
            .resolve_metadata_with_timeout(
                &sample_req(),
                Duration::from_millis(80),
                CancellationToken::new(),
            )
            .await;

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].ext_id, "community.good");
        assert_eq!(
            results[0].summary.as_deref(),
            Some("A mind-bending puzzle classic.")
        );
        assert_eq!(results[0].genres, vec!["Puzzle", "First-Person"]);
        assert_eq!(results[0].tags, vec!["Sci-Fi", "Singleplayer"]);
        assert_eq!(results[0].rating, Some(97));
        assert_eq!(results[0].developer.as_deref(), Some("Valve"));
        assert_eq!(results[0].publisher.as_deref(), Some("Valve"));
        assert_eq!(results[0].release_date.as_deref(), Some("2007-10-10"));

        mgr.shutdown().await;
    }
}
