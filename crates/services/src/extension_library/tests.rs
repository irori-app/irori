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
