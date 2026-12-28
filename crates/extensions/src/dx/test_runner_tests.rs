use super::*;
use crate::dx::{ExtensionKind, handle_ext_new};

fn test_host() -> ExtHostManager {
    let helper = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("irori-ext-host{}", std::env::consts::EXE_SUFFIX));
    assert!(
        helper.is_file(),
        "build -p irori-ext-host before the offline suite"
    );
    ExtHostManager::with_binary_path(helper)
}

#[test]
fn all_starters_return_useful_results_in_the_offline_worker() {
    use ExtensionKind::*;
    let root = tempfile::tempdir().unwrap();
    for kind in [General, UiSlot, Collection, Artwork, StoreAdapter] {
        let path = root.path().join(format!("community.{kind:?}"));
        handle_ext_new(&path, kind).unwrap();
        let args = [path.display().to_string()];
        let report = execute(&args, test_host()).unwrap();
        let out = &report["results"];
        match kind {
            General => assert!(
                out["metadata.resolve"]["summary"]
                    .as_str()
                    .unwrap()
                    .contains("Lantern Trail")
            ),
            UiSlot => assert_eq!(out["ui.slot"]["type"], "badge"),
            Collection => assert_eq!(
                out["collection.filter"][0]["game_keys"],
                json!(["steam:42"])
            ),
            Artwork => assert_eq!(
                out["artwork.search"][0]["url"],
                "https://example.org/lantern.jpg"
            ),
            StoreAdapter => {
                assert_eq!(report["permissions"], json!({"store_adapter":true}));
                assert_eq!(out.as_object().unwrap().len(), 2);
                assert_eq!(out["store.descriptor"]["read_only"], true);
                assert_eq!(out["store.descriptor"]["manages_installs"], false);
                assert_eq!(out["store.games"][0]["installable"], false);
            }
        }
    }
}

#[test]
fn simulated_time_input_and_origin_checks_use_real_js() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("community.fixture");
    handle_ext_new(&path, ExtensionKind::Artwork).unwrap();
    let file = path.join("index.js");
    std::fs::write(
        &file,
        r#"irori.registerHook("artwork.search", async p => {
        const r = await irori.callHost("host.http.fetch", {url:p.url});
        return [Date.now(),new Date().getTime(),new Date(79).getTime(),JSON.parse(r.body).ok];
    });"#,
    )
    .unwrap();
    let input = root.path().join("input.json");
    let responses = root.path().join("responses.json");
    std::fs::write(&input, r#"{"url":"https://example.org/mock"}"#).unwrap();
    std::fs::write(&responses, r#"{"https://example.org/mock":{"ok":true}}"#).unwrap();
    let mut args = vec![
        path.display().to_string(),
        "--event".into(),
        "artwork.search".into(),
        "--now-ms".into(),
        "42".into(),
        "--input".into(),
        input.display().to_string(),
        "--responses".into(),
        responses.display().to_string(),
    ];
    let report = execute(&args, test_host()).unwrap();
    assert_eq!(
        report["results"]["artwork.search"],
        json!([42, 42, 79, true])
    );
    std::fs::write(&input, r#"{"url":"https://unlisted.invalid/mock"}"#).unwrap();
    let err = execute(&args, test_host()).unwrap_err();
    assert!(format!("{err:#}").contains("permissions.hosts"), "{err:#}");
    args[2] = "store.games".into();
    assert!(
        execute(&args, test_host())
            .unwrap_err()
            .to_string()
            .contains("subscription")
    );
}

#[test]
fn test_runtime_has_no_real_secret_or_file_access() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("community.isolated");
    handle_ext_new(&path, ExtensionKind::General).unwrap();
    std::fs::write(
        path.join("index.js"),
        r#"irori.registerHook("metadata.resolve", async () =>
        irori.callHost("host.secrets.get", {key:"example"}));"#,
    )
    .unwrap();
    let err = execute(&[path.display().to_string()], test_host()).unwrap_err();
    assert!(
        format!("{err:#}").contains("unavailable in offline tests"),
        "{err:#}"
    );
}
