use super::*;
use crate::dx::{ExtensionKind, handle_ext_new};

fn test_host() -> ExtHostManager {
    let helper = irori_helper_ipc::bin_locate::find_workspace_binary(
        "irori-ext-host",
        option_env!("CARGO_BIN_EXE_irori-ext-host"),
    )
    .expect("build -p irori-ext-host before the offline suite");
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

#[test]
fn published_fixtures_match_all_concrete_types_and_execute_in_quickjs() {
    use std::collections::BTreeSet;
    let rows: Vec<Value> = serde_json::from_str(SAMPLES).unwrap();
    let dts = crate::dx::irori_d_ts();
    let typed = dts
        .split_once("interface StarterHooks {")
        .unwrap()
        .1
        .split_once("\n  }")
        .unwrap()
        .0
        .lines()
        .filter_map(|line| line.split('"').nth(1))
        .collect::<BTreeSet<_>>();
    let hooks = dts
        .split_once("type HookName =")
        .unwrap()
        .1
        .split_once(';')
        .unwrap()
        .0
        .lines()
        .filter_map(|line| line.split('"').nth(1))
        .collect::<BTreeSet<_>>();
    let keys = rows
        .iter()
        .map(|item| item["key"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(keys.len(), rows.len());
    assert_eq!(keys, typed);
    assert_eq!(keys, hooks);
    for row in &rows {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("community.lantern");
        handle_ext_new(&path, ExtensionKind::General).unwrap();
        let file = path.join("extension.json");
        let mut manifest: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let name = row["key"].as_str().unwrap();
        let flag = row["grant"].as_str().unwrap();
        manifest["events"] = json!([name]);
        manifest["permissions"] = match flag {
            "hosts" => json!({"hosts":["https://example.org"]}),
            "game_events" => json!({"game_events":true,"library_read":true}),
            "ui_slots" => json!({"ui_slots":[row["input"]["slot"]]}),
            _ => json!({(flag):true}),
        };
        if name == "ui.action" {
            let _: crate::UiActionPayload = serde_json::from_value(row["input"].clone()).unwrap();
            manifest["events"] = json!(["ui.slot", "ui.action"]);
        }
        std::fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
        let source = format!(
            "irori.registerHook({}, (p) => {{
            const fixture = {};
            // IPC may reorder object keys. Arrays and all field values must still match.
            const encode = value => JSON.stringify(value, (_, v) =>
              v && typeof v === 'object' && !Array.isArray(v)
                ? Object.fromEntries(Object.keys(v).sort().map(k => [k, v[k]])) : v);
            for (const k of Object.keys(fixture)) {{
              if (encode(p[k]) !== encode(fixture[k])) throw Error(k);
            }}
            return {};
        }});",
            row["key"], row["input"], row["output"]
        );
        std::fs::write(path.join("index.js"), source).unwrap();
        let args = [path.display().to_string(), "--event".into(), name.into()];
        let report = execute(&args, test_host()).unwrap_or_else(|err| panic!("{name}: {err:#}"));
        assert_eq!(report["results"].get(name), Some(&row["output"]), "{name}");
    }
}

#[test]
fn sidebar_fixtures_never_expose_a_game_and_badges_cannot_handle_actions() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("community.buttons");
    handle_ext_new(&path, ExtensionKind::UiSlot).unwrap();
    let file = path.join("extension.json");
    let mut m: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    m["events"] = json!(["ui.slot", "ui.action"]);
    let args = [
        path.display().to_string(),
        "--event".into(),
        "ui.action".into(),
    ];
    std::fs::write(
        path.join("index.js"),
        r#"irori.registerHook("ui.action", p => {
      if ("game" in p || "title" in p || !p.os) throw Error("invalid sidebar payload");
      return { notice: p.slot };
    });"#,
    )
    .unwrap();
    m["permissions"]["ui_slots"] = json!(["game_card_badge", "sidebar_page"]);
    std::fs::write(&file, serde_json::to_vec(&m).unwrap()).unwrap();
    assert_eq!(
        execute(&args, test_host()).unwrap()["results"]["ui.action"]["notice"],
        "sidebar_page"
    );
    m["permissions"]["ui_slots"] = json!(["game_card_badge"]);
    std::fs::write(&file, serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(execute(&args, test_host()).is_err());
}

#[test]
fn offline_runner_tests_the_archive_and_rejects_bad_nodes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("community.demo");
    handle_ext_new(&path, ExtensionKind::UiSlot).unwrap();
    let zip = tmp.path().join("sample.zip");
    let args = [zip.display().to_string()];
    crate::dx::handle_ext_build_to(&path, Some(&zip)).unwrap();
    assert_eq!(
        execute(&args, test_host()).unwrap()["results"]["ui.slot"]["type"],
        "badge"
    );
    std::fs::write(
        path.join("index.js"),
        r#"irori.registerHook("ui.slot",()=>({type:"badje"}));"#,
    )
    .unwrap();
    crate::dx::handle_ext_build_to(&path, Some(&zip)).unwrap();
    assert!(format!("{:#}", execute(&args, test_host()).unwrap_err()).contains("badje"));
}

#[test]
fn community_and_insights_exercise_realistic_default_responses() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/official");
    let run = |name: &str| execute(&[base.join(name).display().to_string()], test_host()).unwrap();
    let news = run("community");
    assert_eq!(news["results"]["feed.items"][0]["title"], "Demo");
    let reviews = run("insights");
    assert_eq!(
        reviews["results"]["ui.action"]["node"]["children"][0]["value"],
        "80%"
    );
    assert!(reviews["elapsed_ms"].is_number());
}

#[test]
fn visual_preview_matches_the_saved_project_and_distributed_archive() {
    use crate::dx::visual::{GAMES, Layout, Recipe};
    for layout in [Layout::Collection, Layout::Panel, Layout::Badge] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("community.first");
        let recipe = Recipe {
            layout,
            title: "First play".into(),
            public: true,
            ..Recipe::default()
        };
        recipe.save_as(&dir).unwrap();
        let zip = root.path().join("out.zip");
        assert_eq!(
            crate::dx::handle_ext_build_to(&dir, Some(&zip))
                .unwrap()
                .exit_code,
            0
        );
        let run = |p: &Path, mode: &str| {
            execute(
                &[p.display().to_string(), "--scenario".into(), mode.into()],
                test_host(),
            )
            .unwrap()["results"]
                .clone()
        };
        let project = run(&dir, "normal");
        assert_eq!(project, run(&zip, "normal"));
        if layout == Layout::Badge {
            assert_eq!(project["ui.slot"]["label"], "First play");
            continue;
        }
        let keys: Vec<_> = recipe
            .preview()
            .iter()
            .map(|title| {
                format!(
                    "steam:{}",
                    GAMES.iter().position(|g| g.0 == *title).unwrap()
                )
            })
            .collect();
        assert_eq!(project["collection.filter"][0]["game_keys"], json!(keys));
        assert_eq!(run(&zip, "empty")["collection.filter"][0]["metric"], 0);
    }
}

#[test]
fn explicitly_missing_responses_do_not_succeed_silently() {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/official/insights");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mock.json");
    std::fs::write(&file, "{}").unwrap();
    let err = execute(
        &[
            base.display().to_string(),
            "--responses".into(),
            file.display().to_string(),
        ],
        test_host(),
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("scenario"));
}

#[path = "visual/tests.rs"]
mod canvas_tests;
