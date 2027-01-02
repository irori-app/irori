use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use irori_core::{EventBus, Paths, cmd_spec::CancellationToken};
use irori_extensions::hooks::metadata_v2::{MatchBasis, MetadataCallStatus, MetadataFindRequest};
use irori_extensions::{ExtHostManager, ExtensionManifest};
use irori_services_userdata::{LibrarySnapshot, SettingsService, UserDataService};
use parking_lot::RwLock;
use serde_json::json;

use crate::{MetadataDeps, MetadataService};

fn locate_ext_host_binary() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bin = format!("irori-ext-host{}", std::env::consts::EXE_SUFFIX);
    for dir in [exe.parent()?, exe.parent()?.parent()?] {
        let p = dir.join(&bin);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[test]
fn metadata_service_dispatches_v2_hooks_and_respects_offline_suppression() {
    let rt: &'static tokio::runtime::Runtime =
        Box::leak(Box::new(tokio::runtime::Runtime::new().unwrap()));
    let tmp = tempfile::tempdir().unwrap();
    let _ = Paths::init(Paths::under(tmp.path()));
    let ext_host = match locate_ext_host_binary() {
        Some(bin) => Arc::new(ExtHostManager::with_binary_path(bin)),
        None => Arc::new(ExtHostManager::new()),
    };
    let bundle_js = r#"
        irori.on("metadata.find", () => ({ hits: [{ id: "g1", title: "Hades", matched_by: "exact_title" }] }));
        irori.on("metadata.fetch", (req) => ({
            id: req.id,
            description_html: req.id === "xss" ? "<p>Hi</p><script>x</script>" : "<p>Great <b>game</b></p>"
        }));
        irori.on("metadata.test", () => ({ ok: true }));
    "#;
    let manifest: ExtensionManifest = serde_json::from_value(json!({
        "manifest_version": 1, "id": "community.meta2", "name": "Meta2", "version": "1.0.0",
        "api_version": "1", "entry": "index.js",
        "events": ["metadata.find", "metadata.fetch", "metadata.test"],
        "permissions": { "library_read": true }
    }))
    .unwrap();
    ext_host.register_extension("default", manifest, bundle_js.into());
    let online = Arc::new(AtomicBool::new(false));
    let bus = EventBus::new();
    let svc = MetadataService::load(MetadataDeps {
        rt,
        bus: bus.clone(),
        settings: Arc::new(SettingsService::load(bus.clone(), Arc::new(|_, _, _| None))),
        userdata: Arc::new(UserDataService::load(bus)),
        stores: Arc::new(RwLock::default()),
        library: Arc::new(RwLock::new(Arc::new(LibrarySnapshot::default()))),
        online: Arc::clone(&online),
        stores_ready: Arc::new(AtomicBool::new(true)),
        isolated: true,
        ext_host: Arc::clone(&ext_host),
    });

    let req = MetadataFindRequest {
        title: "Hades".into(),
        ..Default::default()
    };
    // Offline -> zero spawns.
    assert!(
        rt.block_on(svc.find_extension_metadata(&req, CancellationToken::new()))
            .is_empty()
    );
    assert_eq!(ext_host.active_worker_count(), 0);

    // Suppressed -> zero spawns even when online.
    online.store(true, Ordering::Release);
    ext_host.set_suppressed(true);
    assert!(
        rt.block_on(svc.find_extension_metadata(&req, CancellationToken::new()))
            .is_empty()
    );
    assert_eq!(ext_host.active_worker_count(), 0);

    if locate_ext_host_binary().is_some() {
        ext_host.set_suppressed(false);
        let hits = rt.block_on(svc.find_extension_metadata(&req, CancellationToken::new()));
        assert_eq!(hits.len(), 1);
        let MetadataCallStatus::Ok(list) = &hits[0].1 else {
            panic!("expected Ok, got {:?}", hits[0].1)
        };
        assert_eq!(list[0].matched_by, Some(MatchBasis::ExactTitle));

        let MetadataCallStatus::Ok(fetched) = rt.block_on(svc.fetch_extension_metadata(
            "community.meta2",
            "g1",
            CancellationToken::new(),
        )) else {
            panic!("expected Ok fetch");
        };
        assert_eq!(fetched["description_html"], "<p>Great <b>game</b></p>");
        let MetadataCallStatus::Ok(xss) = rt.block_on(svc.fetch_extension_metadata(
            "community.meta2",
            "xss",
            CancellationToken::new(),
        )) else {
            panic!("expected Ok fetch for xss");
        };
        assert_eq!(xss["description_html"], serde_json::Value::Null);

        let MetadataCallStatus::Ok(probe) =
            rt.block_on(svc.test_extension_metadata("community.meta2", CancellationToken::new()))
        else {
            panic!("expected Ok test");
        };
        assert_eq!(probe["ok"], true);
    }
    rt.block_on(ext_host.shutdown());
}
