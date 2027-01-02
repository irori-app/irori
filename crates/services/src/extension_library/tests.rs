use super::*;
use irori_core::Runner;

/// Run separately because the application selects a process-global profile.
/// Place a local irori-ext-host beside the test executable to include the
/// process boundary in this test.
#[test]
#[ignore = "needs an isolated temporary profile"]
fn live_library_data_roundtrip() {
    use irori_extensions::{DEFAULT_SLOT_ID, WorkerKey, load_extension_dir};
    let temp = tempfile::tempdir().unwrap();
    assert!(irori_core::Paths::init(irori_core::Paths::under(
        temp.path()
    )));
    let backend = Backend::start_for_tests(|_, _| {
        vec![crate::tests::ListStore::store(
            Runner::Steam,
            &[
                ("123", "Solstice"),
                ("124", "Hidden"),
                ("/private/path", "Path"),
            ],
        )]
    })
    .unwrap();
    assert!(
        backend
            .runtime()
            .block_on(backend.wait_until_stores_ready(std::time::Duration::from_secs(3)))
    );
    let store = backend.ext_host.consent_store().unwrap();
    backend.userdata.update(None, |user| {
        user.hidden.insert("steam:124".into());
    });
    let source = temp.path().join("candidate");
    std::fs::create_dir_all(&source).unwrap();
    let permissions = json!({"library_read":true,"library_write":true,"collections_read":true,"collections_write":true,"downloads_read":true,"achievements_read":true,"achievements_write":true,"sessions_read":true,"sessions_write":true});
    std::fs::write(source.join("extension.json"),json!({"manifest_version":1,"api_version":"1","id":"demo.library","name":"Demo","version":"1.0.0","entry":"index.js","permissions":permissions}).to_string()).unwrap();
    std::fs::write(
        source.join("index.js"),
        r#"irori.registerHook("collection.filter", async () => {
        const {items} = await irori.callHost("host.library.list",{});
        const session = await irori.callHost("host.sessions.list",{key:items[0].key});
        const progress = await irori.callHost("host.achievements.list",{key:items[0].key});
        const key = items[0].key;
        const edit = await irori.callHost("host.library.update",{key,rating:5});
        const membership = await irori.callHost("host.collections.update",{key,category:"Co-op",member:true});
        const names = await irori.callHost("host.collections.list",{key});
        const game = await irori.callHost("host.library.get",{key});
        const queue = await irori.callHost("host.downloads.list",{});
        return [items.length,items[0].rating,session.total,progress.total,edit.changed,game.rating,membership.changed,names.items,queue.items.length];
    });"#,
    )
    .unwrap();
    let (manifest, bundle) = load_extension_dir(&source).unwrap();
    let ctx = ReverseRpcContext {
        key: WorkerKey::default_slot(&manifest.id),
        manifest: manifest.clone(),
    };
    backend
        .ext_host
        .register_extension(DEFAULT_SLOT_ID, manifest, bundle);
    let call = |method: &str, params: Value| {
        backend.runtime().block_on(dispatch(
            backend.clone(),
            ctx.clone(),
            method.to_string(),
            params,
        ))
    };
    let key = json!({"key":"steam:123"});
    let update = json!({"key":"steam:123","favourite":true,"rating":4});
    assert!(call("host.library.update", update.clone()).is_err());
    store.install_with_consent(&source).unwrap();
    assert_eq!(call("host.library.list", json!({})).unwrap()["total"], 1);
    assert!(call("host.library.get", json!({"key":"steam:124"})).is_err());
    assert!(call("host.library.update", json!({"key":"steam:124","rating":2})).is_err());
    assert_eq!(
        call("host.library.update", update.clone()).unwrap()["changed"],
        true
    );
    assert_eq!(
        call("host.library.update", update.clone()).unwrap()["changed"],
        false
    );
    let mut session =
        json!({"key":"steam:123","id":"abc","started":"2025-01-01T00:00:00Z","seconds":180});
    assert_eq!(
        call("host.sessions.add", session.clone()).unwrap()["added"],
        true
    );
    assert_eq!(
        call("host.sessions.add", session.clone()).unwrap()["added"],
        false
    );
    session["seconds"] = json!(300);
    assert!(call("host.sessions.add", session).is_err());
    assert_eq!(call("host.sessions.list", key.clone()).unwrap()["total"], 1);
    let game = call("host.library.get", key.clone()).unwrap();
    assert_eq!(game["rating"], 4);
    assert_eq!(game["playtime_mins"], 3);
    let unlocks = json!({"key":"steam:123","unlocks":[{"id":"first","name":"First","at":"2025-01-01T00:00:00Z"}]});
    for expected in [1, 0] {
        assert_eq!(
            call("host.achievements.import", unlocks.clone()).unwrap()["added"],
            expected
        );
    }
    let history = call("host.achievements.list", key.clone()).unwrap();
    assert_eq!(history["total"], 1);
    assert_eq!(history["items"][0]["id"], "ext:demo.library:first");
    if backend.ext_host.resolve_binary().unwrap().is_file() {
        let observed = backend
            .runtime()
            .block_on(backend.ext_host.invoke_hook(
                "demo.library",
                "collection.filter",
                json!({"games":[]}),
            ))
            .unwrap();
        assert_eq!(observed, json!([1, 4, 1, 1, true, 5, true, ["Co-op"], 0]));
        eprintln!("Verified library, session and achievement RPC in an isolated worker.");
    }
    backend.ext_host.set_suppressed(true);
    assert!(call("host.library.update", update).is_err());
    assert!(call("host.library.get", key).is_err());
    backend.runtime().block_on(backend.ext_host.shutdown());
}

#[test]
fn add_local_wires_through_sideload_bridge_and_undo_uninstalls() {
    use irori_services_web_downloads::{SideloadBridge, SideloadCandidate};
    use parking_lot::Mutex;

    struct FakeSideloadBridge(Mutex<Vec<SideloadCandidate>>);
    #[irori_core::async_trait]
    impl SideloadBridge for FakeSideloadBridge {
        async fn scan_extracted(&self, _root: &std::path::Path) -> Option<SideloadCandidate> {
            None
        }
        async fn register_game(
            &self,
            candidate: SideloadCandidate,
        ) -> anyhow::Result<irori_core::GameId> {
            let mut list = self.0.lock();
            let id = irori_core::GameId::new(Runner::Sideload, format!("ext-sl-{}", list.len()));
            list.push(candidate);
            Ok(id)
        }
    }

    struct FakeSideloadStore(Arc<Mutex<Vec<(String, bool)>>>);
    #[irori_core::async_trait]
    impl irori_core::Store<irori_settings_schema::GameSettings> for FakeSideloadStore {
        fn runner(&self) -> Runner {
            Runner::Sideload
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<irori_core::UserInfo> {
            None
        }
        fn login_flow(&self) -> irori_core::LoginFlow {
            irori_core::LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
            anyhow::bail!("no")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<irori_core::GameInfo>> {
            Vec::new()
        }
        fn game(&self, _: &str) -> Option<Arc<irori_core::GameInfo>> {
            None
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
            Ok(Default::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: irori_core::InstallPlatform,
            _: &irori_core::InstallInfoQuery,
        ) -> anyhow::Result<irori_core::InstallInfo> {
            anyhow::bail!("no")
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &irori_core::InstallRequest,
            _: irori_settings_schema::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("no")
        }
        async fn update(
            &self,
            _: &str,
            _: &irori_core::UpdateRequest,
            _: irori_settings_schema::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("no")
        }
        async fn repair(
            &self,
            _: &str,
            _: irori_settings_schema::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("no")
        }
        async fn uninstall(
            &self,
            app_name: &str,
            args: irori_core::RemoveArgs,
        ) -> anyhow::Result<()> {
            self.0.lock().push((app_name.to_owned(), args.delete_files));
            Ok(())
        }
        async fn import(
            &self,
            _: &str,
            _: &std::path::Path,
            _: irori_core::InstallPlatform,
        ) -> anyhow::Result<()> {
            anyhow::bail!("no")
        }
        async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
            anyhow::bail!("no")
        }
        async fn launch(
            &self,
            _: &str,
            _: &irori_settings_schema::LaunchRequest,
            _: irori_settings_schema::OpContext,
        ) -> anyhow::Result<irori_core::LaunchPlan> {
            anyhow::bail!("no")
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
    let removed = Arc::new(Mutex::new(Vec::new()));
    let rem_for_store = Arc::clone(&removed);
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(FakeSideloadStore(Arc::clone(&rem_for_store)))
            as irori_settings_schema::DynStore]
    })
    .unwrap();
    let bridge = Arc::new(FakeSideloadBridge(Mutex::new(Vec::new())));
    backend.web.set_sideload_bridge(bridge.clone());

    let exe = tmp.path().join("mygame.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    let added = backend
        .runtime()
        .block_on(finish_op(
            &backend,
            "ext.local",
            "host.library.add_local",
            Operation::AddLocal {
                title: "My Local Game".into(),
                path: exe.clone(),
                label: "Add local game".into(),
            },
        ))
        .unwrap();
    assert_eq!(added["key"], "sideload:ext-sl-0");
    assert_eq!(bridge.0.lock().len(), 1);
    assert_eq!(bridge.0.lock()[0].executable, exe);

    let undone = backend
        .runtime()
        .block_on(finish_op(
            &backend,
            "ext.local",
            "host.library.undo",
            Operation::RemoveLocal {
                app_name: "ext-sl-0".into(),
                undo_id: added["undo_id"].as_str().unwrap().to_owned(),
                label: "Add local game".into(),
            },
        ))
        .unwrap();
    assert_eq!(undone["undone"], true);
    assert_eq!(removed.lock().as_slice(), &[("ext-sl-0".to_owned(), false)]);
    backend.runtime().block_on(backend.ext_host.shutdown());
}
