use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};

use crate::ext_host::WorkerKey;
use crate::ext_host::factory::{SpawnedWorker, WorkerFactory, WorkerSpawnFuture};
use crate::ext_host::{DEFAULT_SLOT_ID, ExtHostConfig, ExtensionPermissions};

use super::*;

#[derive(Clone)]
enum MockFeedBehavior {
    Return(Value),
    Error(String),
    Delay(Duration),
}

struct MockFeedFactory {
    spawns: Arc<AtomicUsize>,
    behaviors: Arc<BTreeMap<String, MockFeedBehavior>>,
}

impl WorkerFactory for MockFeedFactory {
    fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture {
        let spawns = Arc::clone(&self.spawns);
        let behavior = self
            .behaviors
            .get(&key.ext_id)
            .cloned()
            .unwrap_or(MockFeedBehavior::Return(Value::Null));

        Box::pin(async move {
            spawns.fetch_add(1, Ordering::AcqRel);
            let (host_tx, worker_rx) = tokio::io::duplex(256 * 1024);
            let (worker_tx, host_rx) = tokio::io::duplex(256 * 1024);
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
                        "hook.invoke" => match &behavior {
                            MockFeedBehavior::Return(val) => {
                                let _ = inc.responder.ok(val.clone()).await;
                            }
                            MockFeedBehavior::Error(msg) => {
                                let _ = inc.responder.err(-32000, msg.clone()).await;
                            }
                            MockFeedBehavior::Delay(dur) => {
                                tokio::time::sleep(*dur).await;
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

fn feed_manifest(id: &str, name: &str, hosts: Vec<&str>) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: ExtensionPermissions {
            hosts: hosts.into_iter().map(str::to_owned).collect(),
            ..Default::default()
        },
    }
}

fn manager_with_behaviors(
    behaviors: BTreeMap<String, MockFeedBehavior>,
) -> (ExtHostManager, Arc<AtomicUsize>) {
    let spawns = Arc::new(AtomicUsize::new(0));
    let factory = Arc::new(MockFeedFactory {
        spawns: Arc::clone(&spawns),
        behaviors: Arc::new(behaviors),
    });
    let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory);
    (mgr, spawns)
}

#[test]
fn validates_public_https_urls_strictly() {
    assert_eq!(
        validate_public_https_url("https://news.example.com/post/1"),
        Some("https://news.example.com/post/1".into())
    );
    assert_eq!(
        validate_public_https_url("https://1.1.1.1/news"),
        Some("https://1.1.1.1/news".into())
    );

    let rejected = [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "http://example.com/insecure",
        "data:text/html,<h1>hi</h1>",
        "https://127.0.0.1/news",
        "https://127.0.1.1/news",
        "https://[::1]/news",
        "https://[::ffff:127.0.0.1]/news",
        "https://localhost/news",
        "https://sub.localhost/news",
        "https://printer.local/news",
        "https://intranet/news",
        "https://10.0.0.1/private",
        "https://172.16.0.1/private",
        "https://192.168.1.10/private",
        "https://169.254.169.254/latest/meta-data",
        "https://[fc00::1]/ula",
        "https://[fe80::1]/link-local",
        "https://user:pass@example.com/creds",
        "https://example.com/with\nnewline",
        "",
    ];
    for bad in rejected {
        assert!(
            validate_public_https_url(bad).is_none(),
            "expected URL to be rejected: {bad}"
        );
    }
}

#[tokio::test]
async fn enforces_50_item_cap_and_text_truncation() {
    let long_title = "É".repeat(300);
    let long_summary = "あ".repeat(1_200);
    let long_source = "S".repeat(200);

    let mut raw_items = Vec::new();
    for i in 0..75 {
        raw_items.push(json!({
            "id": format!("item-{i}"),
            "title": if i == 0 { long_title.clone() } else { format!("Article {i}") },
            "url": format!("https://news.example.com/articles/{i}"),
            "source_name": if i == 0 { long_source.clone() } else { "Gaming Wire".into() },
            "summary": if i == 0 { long_summary.clone() } else { format!("Summary {i}") },
            "image_url": format!("https://cdn.example.com/img/{i}.webp"),
            "published_at": "2026-11-27T12:00:00Z"
        }));
    }

    let mut behaviors = BTreeMap::new();
    behaviors.insert(
        "community.wire".into(),
        MockFeedBehavior::Return(json!({ "items": raw_items })),
    );
    let (mgr, spawns) = manager_with_behaviors(behaviors);
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest(
            "community.wire",
            "Community Wire",
            vec!["https://news.example.com"],
        ),
        String::new(),
    );

    let items = mgr.fetch_feed_items(false, CancellationToken::new()).await;
    assert_eq!(spawns.load(Ordering::Acquire), 1);
    assert_eq!(items.len(), MAX_FEED_ITEMS_PER_EXTENSION);
    assert_eq!(items[0].ext_id, "community.wire");
    assert_eq!(items[0].title.chars().count(), MAX_FEED_TITLE_CHARS);
    assert_eq!(
        items[0].summary.as_deref().unwrap().chars().count(),
        MAX_FEED_SUMMARY_CHARS
    );
    assert_eq!(
        items[0].source.as_deref().unwrap().chars().count(),
        MAX_FEED_SOURCE_NAME_CHARS
    );
    assert_eq!(
        items[0].image_url.as_deref(),
        Some("https://cdn.example.com/img/0.webp")
    );

    mgr.shutdown().await;
}

#[tokio::test]
async fn rejects_unsafe_urls_and_strips_unsafe_image_urls() {
    let mut behaviors = BTreeMap::new();
    behaviors.insert(
        "community.mixed".into(),
        MockFeedBehavior::Return(json!([
            {
                "id": "bad-js",
                "title": "XSS",
                "url": "javascript:alert(1)"
            },
            {
                "id": "bad-file",
                "title": "Local File",
                "url": "file:///etc/passwd"
            },
            {
                "id": "bad-http",
                "title": "Plain HTTP",
                "url": "http://news.example.com/insecure"
            },
            {
                "id": "bad-loopback",
                "title": "Loopback",
                "url": "https://127.0.0.1/internal"
            },
            {
                "id": "bad-rfc1918",
                "title": "Private Net",
                "url": "https://192.168.1.50/admin"
            },
            {
                "id": "good-article-bad-img",
                "title": "Valid News",
                "url": "https://news.example.com/valid-post",
                "image_url": "https://127.0.0.1/pixel.png",
                "summary": "Safe\x00 summary\nwith\twhitespace",
                "published_at": 1_764_244_800u64
            }
        ])),
    );
    let (mgr, _spawns) = manager_with_behaviors(behaviors);
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest(
            "community.mixed",
            "Mixed Feed",
            vec!["https://news.example.com"],
        ),
        String::new(),
    );

    let items = mgr.fetch_feed_items(false, CancellationToken::new()).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "good-article-bad-img");
    assert_eq!(items[0].url, "https://news.example.com/valid-post");
    assert_eq!(items[0].image_url, None);
    assert_eq!(items[0].source.as_deref(), Some("Mixed Feed"));
    assert_eq!(
        items[0].summary.as_deref(),
        Some("Safe summary with whitespace")
    );
    assert_eq!(items[0].published_at.as_deref(), Some("1764244800"));

    mgr.shutdown().await;
}

#[tokio::test]
async fn fails_open_when_one_extension_errors() {
    let mut behaviors = BTreeMap::new();
    behaviors.insert(
        "community.broken".into(),
        MockFeedBehavior::Error("boom".into()),
    );
    behaviors.insert(
        "community.healthy".into(),
        MockFeedBehavior::Return(json!([
            {
                "id": "ok-1",
                "title": "Healthy Update",
                "url": "https://news.example.com/healthy"
            }
        ])),
    );
    let (mgr, spawns) = manager_with_behaviors(behaviors);
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest(
            "community.broken",
            "Broken Feed",
            vec!["https://broken.example.com"],
        ),
        String::new(),
    );
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest(
            "community.healthy",
            "Healthy Feed",
            vec!["https://news.example.com"],
        ),
        String::new(),
    );

    let items = mgr.fetch_feed_items(false, CancellationToken::new()).await;
    assert_eq!(spawns.load(Ordering::Acquire), 2);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].ext_id, "community.healthy");
    assert_eq!(items[0].title, "Healthy Update");

    mgr.shutdown().await;
}

#[tokio::test]
async fn fails_open_when_one_extension_times_out() {
    let mut behaviors = BTreeMap::new();
    behaviors.insert(
        "community.slow".into(),
        MockFeedBehavior::Delay(Duration::from_millis(500)),
    );
    behaviors.insert(
        "community.fast".into(),
        MockFeedBehavior::Return(json!([{
            "id": "fast-1",
            "title": "Fast Update",
            "url": "https://news.example.com/fast"
        }])),
    );
    let (mgr, _spawns) = manager_with_behaviors(behaviors);
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest(
            "community.slow",
            "Slow Feed",
            vec!["https://slow.example.com"],
        ),
        String::new(),
    );
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest(
            "community.fast",
            "Fast Feed",
            vec!["https://news.example.com"],
        ),
        String::new(),
    );

    let items = mgr
        .fetch_feed_items_with_timeout(false, CancellationToken::new(), Duration::from_millis(50))
        .await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].ext_id, "community.fast");
    assert_eq!(items[0].title, "Fast Update");

    mgr.shutdown().await;
}

#[tokio::test]
async fn zero_spawns_when_suppressed_offline_or_no_host_extensions() {
    let mut behaviors = BTreeMap::new();
    behaviors.insert(
        "community.feed".into(),
        MockFeedBehavior::Return(json!([{
            "id": "1",
            "title": "Should not spawn",
            "url": "https://news.example.com/1"
        }])),
    );
    let (mgr, spawns) = manager_with_behaviors(behaviors);

    // Extension without `hosts` permission must never be spawned for `feed.items`.
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest("community.ui_only", "UI Only", vec![]),
        String::new(),
    );
    let items = mgr.fetch_feed_items(false, CancellationToken::new()).await;
    assert!(items.is_empty());
    assert_eq!(spawns.load(Ordering::Acquire), 0);

    // Register a host-enabled extension, then verify suppressed, offline, and cancelled paths.
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        feed_manifest(
            "community.feed",
            "Feed Ext",
            vec!["https://news.example.com"],
        ),
        String::new(),
    );

    mgr.set_suppressed(true);
    assert!(
        mgr.fetch_feed_items(false, CancellationToken::new())
            .await
            .is_empty()
    );
    assert_eq!(spawns.load(Ordering::Acquire), 0);

    mgr.set_suppressed(false);
    assert!(
        mgr.fetch_feed_items(true, CancellationToken::new())
            .await
            .is_empty()
    );
    assert_eq!(spawns.load(Ordering::Acquire), 0);

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(mgr.fetch_feed_items(false, cancelled).await.is_empty());
    assert_eq!(spawns.load(Ordering::Acquire), 0);
}
