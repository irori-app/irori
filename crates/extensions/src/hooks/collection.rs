//! `collection.filter` extension hook dispatch for dynamic extension collections.

use std::collections::HashSet;
use std::time::Duration;

use irori_core::cmd_spec::CancellationToken;
use serde::Serialize;
use serde_json::{Value, json};

use crate::ext_host::ExtHostManager;

use super::{CollectionFilterInput, ExtensionCollectionResult};

/// Per-extension deadline for `collection.filter` invocations (3 seconds).
pub const COLLECTION_FILTER_TIMEOUT_MS: u64 = 3_000;
/// Maximum dynamic collections accepted from a single extension.
pub const MAX_COLLECTIONS_PER_EXTENSION: usize = 16;
/// Maximum validated game keys accepted in a single extension collection.
pub const MAX_GAMES_PER_COLLECTION: usize = 10_000;

const MAX_COLLECTION_FIELD_CHARS: usize = 128;

#[derive(Serialize)]
struct CollectionFilterWireGame<'a> {
    key: String,
    runner: &'a str,
    app_name: &'a str,
    title: &'a str,
    genres: &'a [String],
    tags: &'a [String],
    playtime_mins: u64,
    is_installed: bool,
}

impl ExtHostManager {
    /// Evaluate enabled `collection.filter` extensions against `games`.
    ///
    /// Returns immediately with zero worker spawns when safe-mode suppression
    /// is active, `cancel` is already cancelled, or no enabled extension
    /// declares `library_read` permission. Each extension runs under a bounded
    /// 3 s timeout in fail-open mode, capped at [`MAX_COLLECTIONS_PER_EXTENSION`]
    /// collections and [`MAX_GAMES_PER_COLLECTION`] game keys per collection,
    /// with returned IDs strictly filtered against `games`.
    pub async fn eval_collection_filters(
        &self,
        games: &[CollectionFilterInput],
        cancel: CancellationToken,
    ) -> Vec<ExtensionCollectionResult> {
        if self.is_suppressed() || cancel.is_cancelled() {
            return Vec::new();
        }

        if !self.has_collection_filters() {
            return Vec::new();
        }
        let Some((valid_keys, payload)) = build_filter_payload(games) else {
            tracing::warn!("collection snapshot exceeds the extension IPC budget");
            return Vec::new();
        };
        self.queries
            .collections
            .fetch(
                self,
                || Ok(payload),
                Duration::from_millis(COLLECTION_FILTER_TIMEOUT_MS),
                cancel,
                |manifest, value| parse_extension_collections(&manifest.id, value, &valid_keys),
            )
            .await
    }

    /// Avoid building a game snapshot for badges with broad legacy permissions.
    pub fn has_collection_filters(&self) -> bool {
        !self.subscribers("collection.filter").is_empty()
    }

    pub fn extension_revision(&self) -> u64 {
        self.queries.revision().wrapping_add(
            self.options_revision
                .load(std::sync::atomic::Ordering::Acquire),
        )
    }

    /// O(1) subscription check for a provider and slot without spawning a worker.
    pub fn is_slot_subscribed(&self, ext_id: &str, slot: &crate::ui_slot::UiSlotKind) -> bool {
        if self.is_suppressed() || self.is_auto_disabled(ext_id) {
            return false;
        }
        let slot_name = slot.as_str();
        let key = crate::ext_host::WorkerKey::default_slot(ext_id);
        if let Some(subscribed) = self.registered_ui_slot(&key, slot_name.as_ref()) {
            return subscribed;
        }
        let Some(store) = self.consent_store() else {
            return false;
        };
        store
            .read_grant(ext_id)
            .ok()
            .flatten()
            .is_some_and(|grant| {
                grant
                    .granted_permissions
                    .ui_slots
                    .iter()
                    .any(|s| s == slot_name.as_ref())
            })
    }
}

// Leave room for the JSON-RPC envelope. Count escaped wire bytes without
// allocating an unbounded JSON string or sending incomplete game lists.
struct Budget(usize);
impl std::io::Write for Budget {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(buf.len())
            .ok_or(std::io::ErrorKind::FileTooLarge)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn build_filter_payload(games: &[CollectionFilterInput]) -> Option<(HashSet<String>, Value)> {
    let mut budget = Budget(irori_helper_ipc::content_length_rpc::EXT_HOST_MAX_FRAME_BYTES - 4096);
    let mut valid_keys = HashSet::with_capacity(games.len());
    let mut wire_games = Vec::with_capacity(games.len());

    for game in games {
        let runner = game.runner.trim();
        let app_name = game.app_name.trim();
        if runner.is_empty() || app_name.is_empty() {
            continue;
        }
        let key = format!("{runner}:{app_name}");
        valid_keys.insert(key.clone());
        let row = CollectionFilterWireGame {
            key,
            runner,
            app_name,
            title: game.title.as_str(),
            genres: game.genres.as_slice(),
            tags: game.tags.as_slice(),
            playtime_mins: game.playtime_mins,
            is_installed: game.is_installed,
        };
        serde_json::to_writer(&mut budget, &row).ok()?;
        budget.0 = budget.0.checked_sub(1)?;
        wire_games.push(row);
    }

    Some((valid_keys, json!({ "games": wire_games })))
}

fn sanitize_field(raw: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(max_chars).collect())
}

fn extract_game_key(entry: &Value) -> Option<String> {
    match entry {
        Value::String(raw) => {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Value::Object(map) => {
            let runner = map.get("runner").and_then(Value::as_str)?.trim();
            let app_name = map.get("app_name").and_then(Value::as_str)?.trim();
            if runner.is_empty() || app_name.is_empty() {
                return None;
            }
            Some(format!("{runner}:{app_name}"))
        }
        _ => None,
    }
}

fn scalar(v: &Value) -> Option<Value> {
    match v {
        Value::String(s)
            if !s.trim().is_empty()
                && s.chars().count() <= 48
                && !s.chars().any(|c| {
                    c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                }) =>
        {
            Some(v.clone())
        }
        Value::Bool(_) | Value::Number(_) => Some(v.clone()),
        _ => None,
    }
}
fn parse_extension_collections(
    ext_id: &str,
    value: Value,
    valid_keys: &HashSet<String>,
) -> Vec<ExtensionCollectionResult> {
    let raw_items = match value {
        Value::Array(items) => items,
        Value::Object(mut obj) => {
            if let Some(Value::Array(items)) = obj.remove("collections") {
                items
            } else if obj.contains_key("id") || obj.contains_key("name") {
                vec![Value::Object(obj)]
            } else {
                tracing::warn!(
                    ext_id,
                    "collection.filter returned object without `collections` array"
                );
                return Vec::new();
            }
        }
        _ => {
            tracing::warn!(ext_id, "collection.filter returned unexpected JSON payload");
            return Vec::new();
        }
    };

    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();

    for item in raw_items {
        if out.len() >= MAX_COLLECTIONS_PER_EXTENSION {
            tracing::warn!(
                ext_id,
                cap = MAX_COLLECTIONS_PER_EXTENSION,
                "truncating extension collections to per-extension cap"
            );
            break;
        }
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(id) = obj
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| sanitize_field(s, MAX_COLLECTION_FIELD_CHARS))
        else {
            continue;
        };
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let Some(name) = obj
            .get("name")
            .and_then(Value::as_str)
            .and_then(|s| sanitize_field(s, MAX_COLLECTION_FIELD_CHARS))
        else {
            continue;
        };

        let raw_keys = obj
            .get("game_keys")
            .or_else(|| obj.get("games"))
            .or_else(|| obj.get("game_ids"))
            .and_then(Value::as_array);

        let mut game_keys = Vec::new();
        let mut seen_game_keys = HashSet::new();
        if let Some(entries) = raw_keys {
            for entry in entries {
                if game_keys.len() >= MAX_GAMES_PER_COLLECTION {
                    tracing::warn!(
                        ext_id,
                        collection_id = %id,
                        cap = MAX_GAMES_PER_COLLECTION,
                        "truncating extension collection membership to cap"
                    );
                    break;
                }
                let Some(candidate) = extract_game_key(entry) else {
                    continue;
                };
                if valid_keys.contains(&candidate) && seen_game_keys.insert(candidate.clone()) {
                    game_keys.push(candidate);
                }
            }
        }

        let public = obj.get("public").and_then(Value::as_bool) == Some(true);
        let values = if public {
            obj.get("values")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(k, _)| seen_game_keys.contains(*k))
                .filter_map(|(k, v)| Some((k.clone(), scalar(v)?)))
                .take(1024)
                .collect()
        } else {
            Default::default()
        };
        out.push(ExtensionCollectionResult {
            ext_id: ext_id.to_owned(),
            id,
            name,
            game_keys,
            ranked: obj.get("ranked").and_then(Value::as_bool) == Some(true),
            sort_only: obj.get("sort_only").and_then(Value::as_bool) == Some(true),
            public,
            values,
            value: obj.get("value").filter(|_| public).and_then(scalar),
            metric: obj
                .get("metric")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
            caption: obj
                .get("caption")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| {
                    !s.is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
                })
                .map(str::to_owned),
            series: obj
                .get("series")
                .and_then(Value::as_array)
                .filter(|v| v.len() <= 28)
                .and_then(|v| {
                    v.iter()
                        .map(|x| u16::try_from(x.as_u64()?).ok())
                        .collect::<Option<Vec<_>>>()
                })
                .unwrap_or_default(),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn public_values_require_visible_members_and_scalars() {
        let keys = ["r:a", "r:b"].map(str::to_owned).into_iter().collect();
        for public in [true, false] {
            let result = super::parse_extension_collections(
                "test",
                serde_json::json!({"id":"test","name":"A","game_keys":["r:a","r:secret"],"public":public,"value":true,"values":{"r:a":"Yes","r:b":false,"r:secret":"hidden"}}),
                &keys,
            );
            assert_eq!(result[0].values.len(), usize::from(public));
            assert_eq!(result[0].value.is_some(), public);
            assert!(!result[0].values.contains_key("r:secret"));
        }
        assert!(super::scalar(&serde_json::json!({"path":"x"})).is_none());
    }
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
    use parking_lot::Mutex;
    use serde_json::json;

    use crate::ext_host::factory::{SpawnedWorker, WorkerFactory, WorkerSpawnFuture};
    use crate::ext_host::{
        DEFAULT_SLOT_ID, ExtHostConfig, ExtensionManifest, ExtensionPermissions, WorkerKey,
    };

    use super::*;

    type HookResponder =
        Arc<dyn Fn(&str, &Value) -> std::result::Result<Value, String> + Send + Sync>;
    type DelayMap = Arc<Mutex<HashMap<String, u64>>>;

    struct MockCollectionFactory {
        spawns: Arc<AtomicUsize>,
        responder: HookResponder,
        delays_ms: DelayMap,
    }

    impl WorkerFactory for MockCollectionFactory {
        fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture {
            let spawns = self.spawns.clone();
            let responder = self.responder.clone();
            let delays_ms = self.delays_ms.clone();
            let ext_id = key.ext_id.clone();
            Box::pin(async move {
                spawns.fetch_add(1, Ordering::AcqRel);
                let (host_tx, worker_rx) = tokio::io::duplex(64 * 1024);
                let (worker_tx, host_rx) = tokio::io::duplex(64 * 1024);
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
                                let delay = delays_ms.lock().get(&ext_id).copied().unwrap_or(0);
                                if delay > 0 {
                                    tokio::time::sleep(Duration::from_millis(delay)).await;
                                }
                                let payload = &inc.request.params["payload"];
                                match responder(&ext_id, payload) {
                                    Ok(val) => {
                                        let _ = inc.responder.ok(val).await;
                                    }
                                    Err(msg) => {
                                        let _ = inc.responder.err(-32000, msg).await;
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
            commands: Vec::new(),
            events: Default::default(),
            manifest_version: 1,
            options: None,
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

    fn sample_games() -> Vec<CollectionFilterInput> {
        vec![
            CollectionFilterInput {
                runner: "steam".into(),
                app_name: "620".into(),
                title: "Portal 2".into(),
                genres: vec!["Puzzle".into()],
                tags: vec!["Co-op".into()],
                playtime_mins: 180,
                is_installed: true,
            },
            CollectionFilterInput {
                runner: "gog".into(),
                app_name: "1207658924".into(),
                title: "Hollow Knight".into(),
                genres: vec!["Metroidvania".into()],
                tags: vec!["Indie".into()],
                playtime_mins: 600,
                is_installed: false,
            },
        ]
    }

    fn manager_with(responder: HookResponder) -> (ExtHostManager, Arc<AtomicUsize>, DelayMap) {
        let spawns = Arc::new(AtomicUsize::new(0));
        let delays_ms = Arc::new(Mutex::new(HashMap::new()));
        let factory = Arc::new(MockCollectionFactory {
            spawns: spawns.clone(),
            responder,
            delays_ms: delays_ms.clone(),
        });
        let mgr = ExtHostManager::from_parts(None, ExtHostConfig::default(), factory);
        (mgr, spawns, delays_ms)
    }

    #[tokio::test]
    async fn zero_spawns_when_suppressed_or_no_extension_declares_library_read() {
        let (mgr, spawns, _) = manager_with(Arc::new(|_, _| Ok(json!([]))));

        // No extensions registered -> zero spawns.
        assert!(
            mgr.eval_collection_filters(&sample_games(), CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(spawns.load(Ordering::Acquire), 0);

        // Extension without library_read -> zero spawns.
        mgr.register_extension(
            DEFAULT_SLOT_ID,
            manifest("ext.no_read", false),
            String::new(),
        );
        assert!(
            mgr.eval_collection_filters(&sample_games(), CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(spawns.load(Ordering::Acquire), 0);

        // Extension with library_read, but manager suppressed -> zero spawns.
        mgr.register_extension(DEFAULT_SLOT_ID, manifest("ext.reader", true), String::new());
        mgr.set_suppressed(true);
        assert!(
            mgr.eval_collection_filters(&sample_games(), CancellationToken::new())
                .await
                .is_empty()
        );
        assert_eq!(spawns.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn filters_out_bogus_and_duplicate_game_ids() {
        let (mgr, spawns, _) = manager_with(Arc::new(|_, payload| {
            assert_eq!(payload["games"].as_array().unwrap().len(), 2);
            Ok(json!({
                "collections": [
                    {
                        "id": "short-puzzles",
                        "name": "Short Puzzles",
                        "game_keys": [
                            "steam:620",
                            "steam:620",
                            "steam:999999",
                            "evil:injected",
                            { "runner": "gog", "app_name": "1207658924" },
                            { "runner": "gog", "app_name": "bogus" }
                        ]
                    }
                ]
            }))
        }));
        mgr.register_extension(DEFAULT_SLOT_ID, manifest("ext.colls", true), String::new());

        let out = mgr
            .eval_collection_filters(&sample_games(), CancellationToken::new())
            .await;
        assert_eq!(spawns.load(Ordering::Acquire), 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].ext_id, "ext.colls");
        assert_eq!(out[0].id, "short-puzzles");
        assert_eq!(out[0].name, "Short Puzzles");
        assert_eq!(out[0].game_keys, vec!["steam:620", "gog:1207658924"]);
        mgr.shutdown().await;
    }

    #[tokio::test]
    async fn caps_collections_per_extension_and_fails_open() {
        let (mgr, _, _) = manager_with(Arc::new(|ext_id, _| {
            if ext_id == "ext.a_broken" {
                return Err("boom".into());
            }
            let items: Vec<Value> = (0..24)
                .map(|i| {
                    json!({
                        "id": format!("c{i}"),
                        "name": format!("Collection {i}"),
                        "game_keys": ["steam:620"]
                    })
                })
                .collect();
            Ok(Value::Array(items))
        }));
        mgr.register_extension(
            DEFAULT_SLOT_ID,
            manifest("ext.a_broken", true),
            String::new(),
        );
        mgr.register_extension(DEFAULT_SLOT_ID, manifest("ext.b_many", true), String::new());

        let out = mgr
            .eval_collection_filters(&sample_games(), CancellationToken::new())
            .await;
        assert_eq!(out.len(), MAX_COLLECTIONS_PER_EXTENSION);
        assert!(out.iter().all(|c| c.ext_id == "ext.b_many"));
        mgr.shutdown().await;
    }

    #[test]
    fn escaped_input_over_budget_never_sends_partial_collections() {
        let mut games = sample_games();
        games[0].title = "\u{1}".repeat(1_500_000);
        assert!(build_filter_payload(&games).is_none());
    }

    #[test]
    fn parser_enforces_max_games_per_collection_cap() {
        let total = MAX_GAMES_PER_COLLECTION + 50;
        let valid_keys: HashSet<String> = (0..total).map(|i| format!("steam:{i}")).collect();
        let raw_keys: Vec<Value> = (0..total).map(|i| json!(format!("steam:{i}"))).collect();
        let payload = json!([{
            "id": "huge",
            "name": "Huge Collection",
            "game_keys": raw_keys
        }]);

        let parsed = parse_extension_collections("ext.big", payload, &valid_keys);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].game_keys.len(), MAX_GAMES_PER_COLLECTION);
    }
}

#[cfg(test)]
#[test]
fn series_are_optional_bounded_and_never_change_membership() {
    for (input, expected) in [
        (json!([2, 3, 5]), vec![2, 3, 5]),
        (json!([-1]), vec![]),
        (json!(vec![0; 29]), vec![]),
        (json!([65536]), vec![]),
    ] {
        let data =
            json!({"id":"charts","name":"Weekly","game_keys":["ok","untrusted"],"series":input});
        let rows =
            parse_extension_collections("provider", data, &HashSet::from(["ok".to_string()]));
        assert_eq!(rows[0].series, expected);
        assert_eq!(rows[0].game_keys, ["ok"]);
    }
}

#[cfg(test)]
#[test]
fn metrics_are_bounded_and_do_not_change_membership() {
    for (n, label, expected) in [
        (12_i64, "Played", Some(12_u32)),
        (-2, "bad\ntext", None),
        (4_294_967_296, "", None),
    ] {
        let input =
            json!({"id":"played","name":"Stats","metric":n,"caption":label,"game_keys":["1","2"]});
        let rows = parse_extension_collections("example", input, &HashSet::from(["1".to_string()]));
        let row = rows.first().unwrap();
        assert_eq!(row.metric, expected);
        assert_eq!(row.caption.as_deref(), expected.map(|_| "Played"));
        assert_eq!(row.game_keys, ["1"]);
    }
}
