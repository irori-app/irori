//! The launcher binds the library provider after backend creation. The worker
//! never supplies its own identity or grants. Simulated calls share this gate.
use super::*;
use crate::ExtensionPermissions;
use futures::future::BoxFuture;

pub type LibraryHandler = Arc<
    dyn Fn(ReverseRpcContext, String, Value) -> BoxFuture<'static, Result<Value>> + Send + Sync,
>;

/// Pack read and write library scopes into `(read_bits, write_bits)` bitmasks.
pub fn permission_scope_bits(p: &ExtensionPermissions) -> (u16, u16) {
    use irori_addon_options::{LibraryReadScope as R, LibraryWriteScope as W};
    let reads = [
        R::Games,
        R::Playtime,
        R::Activity,
        R::Art,
        R::Notes,
        R::Paths,
        R::Hidden,
    ];
    let writes = [
        W::Status,
        W::Categories,
        W::Structure,
        W::Metadata,
        W::Favourite,
        W::Rating,
        W::Notes,
        W::Achievements,
        W::Unlocks,
        W::Playtime,
        W::Hidden,
    ];
    let mut rbits = 0u16;
    for (i, s) in reads.into_iter().enumerate() {
        if p.has_library_read(s) {
            rbits |= 1 << i;
        }
    }
    let mut wbits = 0u16;
    for (i, s) in writes.into_iter().enumerate() {
        if p.has_library_write(s) {
            wbits |= 1 << i;
        }
    }
    (rbits, wbits)
}

pub(crate) fn authorized(p: &ExtensionPermissions, method: &str) -> bool {
    let Some(spec) = super::ops_table::lookup(method) else {
        return false;
    };
    spec.target == super::ops_table::OpTarget::Library && spec.gate.permits(p)
}

pub(crate) fn is_read_only_library_method(method: &str) -> bool {
    matches!(
        method,
        "host.library.list"
            | "host.library.query"
            | "host.library.get"
            | "host.library.selected"
            | "host.library.stats_period"
            | "host.library.undo_list"
            | "host.collections.list"
            | "host.categories.list"
            | "host.smart_categories.list"
            | "host.statuses.list"
            | "host.achievements.list"
            | "host.achievements.get_set"
            | "host.sessions.list"
            | "host.launch.running"
            | "host.downloads.list"
    )
}

impl HostCapabilities {
    /// Register a connector to a weak backend. Standalone CLI and preview
    /// hosts have no connector and therefore never fall back to live data.
    pub fn bind_library(&self, handler: LibraryHandler) {
        *self.library.write() = Some(handler);
    }

    pub(super) async fn library_call(
        &self,
        ctx: ReverseRpcContext,
        req: RpcRequest,
    ) -> std::result::Result<Value, RpcError> {
        if ctx.key.ext_id != ctx.manifest.id || !authorized(&ctx.manifest.permissions, &req.method)
        {
            return Err(rpc_err(ERR_PERMISSION_DENIED, "missing library capability"));
        }
        let handler = self
            .library
            .read()
            .clone()
            .ok_or_else(|| rpc_err(ERR_CAPABILITY_FAILED, "library unavailable"))?;
        // Do not let a worker queue unbounded snapshots or disk jobs.
        let _permit = self
            .library_budget
            .try_acquire()
            .map_err(|_| rpc_err(ERR_CAPABILITY_FAILED, "library busy"))?;
        // The sandbox adds a correlation id to every outbound request.
        // Exclude transport metadata before validating the SDK parameters.
        let mut params = req.params;
        if let Some(fields) = params.as_object_mut() {
            fields.remove("_invocation_id");
        }
        handler(ctx, req.method, params).await.map_err(|_| {
            rpc_err(
                ERR_CAPABILITY_FAILED,
                "invalid or unavailable library operation",
            )
        })
    }
}

/// Offline Studio and CLI. Deliberately stateless. No access to a profile,
/// storage, a running launcher, or the real queue.
pub(crate) fn fixture(method: &str, params: &Value, scenario: &str) -> Result<Value> {
    use anyhow::{bail, ensure};
    use serde_json::json;
    ensure!(
        !matches!(scenario, "denied" | "unavailable"),
        "simulated data failure"
    );
    let empty = scenario == "empty";
    let page = |rows: Vec<Value>| -> Result<Value> {
        let offset = params["offset"].as_u64().unwrap_or(0);
        let limit = params["limit"].as_u64().unwrap_or(50);
        ensure!(
            (1..=100).contains(&limit) && offset <= 1_000_000,
            "invalid window"
        );
        let total = if empty { 0 } else { rows.len() };
        let items = rows
            .into_iter()
            .take(total)
            .skip(offset as usize)
            .take(limit as usize)
            .collect::<Vec<_>>();
        Ok(json!({"total":total,"items":items}))
    };
    if !matches!(
        method,
        "host.library.list"
            | "host.downloads.list"
            | "host.downloads.pause"
            | "host.downloads.resume"
    ) {
        ensure!(!empty && params["key"].is_string(), "game required");
    }
    let at = "2025-01-01T00:00:00Z";
    match method {
        // The single-game hook sample lives outside the five-game Studio list.
        "host.library.get" if params["key"] == "steam:42" => Ok(json!({
            "key":"steam:42","runner":"steam","app_name":"42","title":"Lantern Trail",
            "installed":true,"is_installed":true,"playtime_mins":45,"favourite":false,"rating":4
        })),
        "host.library.list" | "host.library.get" => {
            let mut rows=crate::dx::visual::GAMES.iter().enumerate().map(|(n,(name,installed,minutes))|json!({
                "key":format!("steam:{n}"),"runner":"steam","app_name":n.to_string(),"title":name,
                "installed":installed,"is_installed":installed,"playtime_mins":minutes,"favourite":false,"rating":null
            }));
            if method == "host.library.get" {
                return rows
                    .find(|item| item["key"] == params["key"])
                    .ok_or_else(|| anyhow::anyhow!("unknown demo game"));
            }
            page(rows.collect())
        }
        "host.collections.list" => page(vec![json!("Co-op")]),
        "host.collections.update" | "host.library.update" => Ok(json!({"changed":true})),
        "host.achievements.list" => page(vec![json!({"id":"first","name":"First steps","at":at})]),
        "host.achievements.import" => {
            Ok(json!({"added":params["unlocks"].as_array().map_or(0,Vec::len)}))
        }
        "host.sessions.list" if params["key"] == "steam:42" => page(vec![
            json!({"started":at,"seconds":1500,"manual":false,"crashed":false}),
            json!({"started":"2024-12-31T20:00:00Z","seconds":1200,"manual":true,"crashed":false}),
        ]),
        "host.sessions.list" => page(vec![
            json!({"started":at,"seconds":60,"manual":true,"crashed":false}),
        ]),
        "host.sessions.add" => Ok(json!({"added":true})),
        "host.downloads.list" => {
            let items = if empty {
                json!([])
            } else {
                json!([{"key":"steam:2","state":"queued","kind":"install","download_size":1024}])
            };
            Ok(json!({"paused":false,"truncated":false,"items":items}))
        }
        "host.downloads.pause" | "host.downloads.resume" => {
            Ok(json!({"paused":method=="host.downloads.pause","changed":true}))
        }
        _ => bail!("unknown data capability"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sample_action_can_resolve_its_game_and_session_offline() {
        let params = json!({"key":"steam:42"});
        let data = |method| fixture(method, &params, "normal").unwrap();
        let game = data("host.library.get");
        assert_eq!(game["title"], "Lantern Trail");
        let sessions = data("host.sessions.list");
        assert_eq!(
            sessions["items"][0]["started"],
            data("host.achievements.list")["items"][0]["at"]
        );
        let seconds: u64 = sessions["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["seconds"].as_u64())
            .sum();
        assert_eq!(game["playtime_mins"], seconds / 60);
        for scenario in ["empty", "unavailable", "denied"] {
            assert!(fixture("host.library.get", &params, scenario).is_err());
        }
    }

    #[test]
    fn new_grants_are_opt_in_and_legacy_permissions_keep_their_fingerprint() {
        let legacy = r#"{"hosts":[],"library_read":true,"metadata_write":false,"pre_launch_hook":false,"store_adapter":false,"ui_slots":[],"kv":false,"secrets":false,"fs_read_roots":[],"launch_uri_schemes":[],"multi_account":false}"#;
        let before: ExtensionPermissions = serde_json::from_str(legacy).unwrap();
        assert_eq!(serde_json::to_string(&before).unwrap(), legacy);
        assert!(authorized(&before, "host.library.list"));
        for (method, grant, needs_library_read) in [
            ("host.library.update", "library_write", true),
            ("host.collections.list", "collections_read", true),
            ("host.collections.update", "collections_write", true),
            ("host.achievements.list", "achievements_read", true),
            ("host.achievements.import", "achievements_write", true),
            ("host.sessions.list", "sessions_read", true),
            ("host.sessions.add", "sessions_write", true),
            ("host.downloads.list", "downloads_read", false),
            ("host.downloads.pause", "downloads_control", false),
            ("host.downloads.resume", "downloads_control", false),
        ] {
            let mut next: ExtensionPermissions =
                serde_json::from_value(json!({(grant):true})).unwrap();
            assert_eq!(authorized(&next, method), !needs_library_read);
            assert!(!authorized(&before, method));
            next.library_read = true;
            let diff = crate::consent::PermissionDiff::compute(&before, &next);
            assert_eq!(diff.added_flags, [grant]);
            assert!(authorized(&next, method));
        }
        assert!(!authorized(&before, "host.library.delete"));
    }

    #[test]
    fn r49_catalog_receipt_still_authorizes_the_original_manifest() {
        let bytes=br#"{"manifest_version":1,"id":"community.demo","name":"Demo","version":"1.0.0","api_version":"1","entry":"index.js","permissions":{"hosts":[],"library_read":true,"metadata_write":false,"pre_launch_hook":false,"store_adapter":false,"ui_slots":[],"kv":false,"secrets":false,"fs_read_roots":[],"launch_uri_schemes":[],"multi_account":false}}"#;
        let mut original: crate::ExtensionManifest = serde_json::from_slice(bytes).unwrap();
        let digest = crate::sha256_hex(b"/* demo */");
        let grant = crate::ExtensionGrant {
            ext_id: original.id.clone(),
            version: original.version.clone(),
            bundle_sha256: digest.clone(),
            catalog_zip_sha256: Some(crate::sha256_hex(b"demo archive")),
            catalog_manifest_sha256: Some(crate::sha256_hex(bytes)),
            granted_permissions: original.permissions.clone(),
            revoked_hosts: vec![],
            granted_at_unix: 100,
        };
        let root = tempfile::tempdir().unwrap();
        let store = crate::ConsentStore::new(crate::ExtensionStorageLayout::under(root.path()));
        store
            .verify_bundle_with_grant(&original, &digest, Some(&grant))
            .unwrap();
        original.permissions.collections_write = true;
        assert!(
            store
                .verify_bundle_with_grant(&original, &digest, Some(&grant))
                .is_err()
        );
    }

    #[test]
    fn offline_pages_are_bounded_and_support_failure_scenarios() {
        let method = "host.library.list";
        let args = json!({"offset":2,"limit":1});
        assert_eq!(
            fixture(method, &args, "normal").unwrap()["items"][0]["title"],
            "Bruma"
        );
        assert_eq!(fixture(method, &args, "empty").unwrap()["total"], 0);
        assert!(fixture(method, &args, "denied").is_err());
        assert!(fixture(method, &json!({"limit":101}), "normal").is_err());
    }
}
