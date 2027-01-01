use super::*;
use crate::dx::{handle_ext_build_to, visual::*};

fn run(path: &Path, args: &[&str]) -> Value {
    let mut request = vec![path.display().to_string()];
    request.extend(args.iter().map(|v| (*v).to_owned()));
    execute(&request, test_host()).unwrap()["results"].clone()
}

fn project(layout: Layout) -> Recipe {
    let mut recipe = Recipe::studio();
    recipe.title = "Aurora".into();
    recipe.select(layout);
    recipe
}

fn check(recipe: &Recipe) -> Value {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("community.studio");
    let zip = tmp.path().join("demo.zip");
    recipe.save_as(&folder).unwrap();
    assert_eq!(Recipe::reopen(&folder).unwrap().as_ref(), Some(recipe));
    assert_eq!(
        handle_ext_build_to(&folder, Some(&zip)).unwrap().exit_code,
        0
    );
    let data = run(&folder, &[]);
    assert_eq!(data, run(&zip, &[]));
    data
}

#[test]
fn generated_panel_matches_preview_and_order_after_roundtrip() {
    let mut recipe = project(Layout::Panel);
    recipe.preset(true);
    recipe.design_mut().toggle_block(Block::Hero);
    recipe.design_mut().move_block(2, 0);
    recipe.design_mut().move_block(500, 0);
    let data = check(&recipe);
    assert_eq!(data["ui.slot"]["children"][0]["hero"], true);
    assert_eq!(data["ui.slot"]["children"][1]["type"], "summary");
    assert_eq!(
        data["collection.filter"][0]["series"],
        json!(recipe.preview_series())
    );
    assert_eq!(recipe.preview_series(), [3, 1, 1, 0]);
    assert_eq!(recipe.preview().first(), Some(&"Cobalt"));
    assert_eq!(data["collection.filter"][0]["game_keys"][0], "steam:4");
}
#[test]
fn any_and_all_match_generated_conditions_and_legacy() {
    let mut r = project(Layout::Collection);
    r.unplayed = false;
    r.design_mut().time = Time::Long;
    assert!(r.preview().is_empty());
    assert_eq!(check(&r)["collection.filter"][0]["metric"], 0);
    r.design_mut().any = true;
    r.design_mut().chart = Chart::Installed;
    let data = check(&r);
    assert_eq!(data["collection.filter"][0]["metric"], 4);
    assert_eq!(data["collection.filter"][0]["series"], json!([3, 1]));
    assert_eq!(r.preview_series(), [3, 1]);
    r.design_mut().any = false;
    r.design_mut().time = Time::Short;
    assert_eq!(r.preview(), ["Vale Verde"]);
    assert_eq!(
        check(&r)["collection.filter"][0]["game_keys"],
        json!(["steam:1"])
    );
    let legacy:Recipe=serde_json::from_str(r#"{"layout":"panel","title":"old","installed":true,"unplayed":false,"alphabetical":false,"public":false}"#).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("community.first");
    legacy.save_as(&folder).unwrap();
    let js = std::fs::read_to_string(folder.join("index.js")).unwrap();
    assert!(!js.contains("design"));
    assert_eq!(legacy.preview(), ["Solstice", "Vale Verde", "Aurora"]);
}

#[test]
fn request_and_importer_support_all_mappings_offline() {
    for (target, key) in [
        (Target::Metric, "metric"),
        (Target::Text, "text"),
        (Target::Progress, "progress"),
        (Target::Chart, "chart"),
    ] {
        let mut r = project(Layout::Request);
        r.source.as_mut().unwrap().select(target);
        let data = check(&r);
        assert_eq!(data["ui.slot"]["children"][0]["action_id"], "refresh");
        assert_eq!(data["ui.action"]["node"]["children"][0]["type"], key);
    }
    for (target, key, expected) in [
        (Target::Summary, "summary", json!("Aurora")),
        (Target::Developer, "developer", json!("Lumen")),
        (Target::Publisher, "publisher", json!("Lumen")),
        (Target::Rating, "rating", json!(84)),
    ] {
        let mut recipe = project(Layout::Import);
        recipe.source.as_mut().unwrap().select(target);
        let data = check(&recipe);
        assert_eq!(data["metadata.resolve"][key], expected);
    }
}

#[test]
fn custom_fixture_is_test_only_and_offline_exceptions_return_no_imported_metadata() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("community.mapping");
    let mut r = project(Layout::Import);
    let s = r.source.as_mut().unwrap();
    s.endpoint = "https://example.org/catalog/{id}".to_string();
    s.pointer = "/payload/0/label".to_string();
    let sample = s
        .responses(r#"{"payload":[{"label":"Never export this"}]}"#)
        .unwrap();
    let temp = root.path().join("responses.json");
    std::fs::write(&temp, serde_json::to_string(&sample).unwrap()).unwrap();
    r.save_as(&dir).unwrap();
    let data = run(&dir, &["--responses", temp.to_str().unwrap()]);
    assert_eq!(data["metadata.resolve"]["summary"], "Never export this");
    for mode in ["denied", "unavailable", "empty"] {
        let output = run(&dir, &["--scenario", mode]);
        assert!(output["metadata.resolve"].is_null());
    }
    assert!(
        !std::fs::read_to_string(dir.join("index.js"))
            .unwrap()
            .contains("Never export this")
    );
}

#[test]
fn refuse_unbounded_or_unsafe_projects() {
    let mut s = Source::for_layout(Layout::Request).unwrap();
    for bad in [
        "http://example.org",
        "https://example.org?q=secret",
        "https://user:pw@example.org",
        "https://127.0.0.1/x",
        "https://localhost/",
        "https://a.local/",
        "https://test.example.org/{id}",
        "https://{id}.example.org/",
    ] {
        s.endpoint = bad.into();
        assert!(s.origin().is_err(), "{bad}");
    }
    s.endpoint = "https://example.org/abc".into();
    for bad in [
        "a.b.c",
        "/constructor",
        "/a//b",
        "/0/1/2/3/4/5/6/7/8",
        "/0/~3",
        "/__proto__/x",
    ] {
        s.pointer = bad.to_string();
        assert!(!s.valid_pointer());
    }
    s.select(Target::Chart);
    s.pointer = "/data/trend".into();
    assert!(s.responses(SAMPLE_BODY).is_ok());
    assert!(s.responses(r#"{"data":{"trend":[-1]}}"#).is_err());
    assert!(s.responses(r#"{"data":{"trend":[2.1]}}"#).is_err());
    assert!(s.responses(&" ".repeat(MAX_SAMPLE + 1)).is_err());
    let mut r = project(Layout::Panel);
    r.design_mut().blocks = vec![Block::Hero, Block::Hero];
    assert!(
        r.save_as(&tempfile::tempdir().unwrap().path().join("community.test"))
            .is_err()
    );
}

#[test]
fn shelf_filters_and_sorts_a_bounded_library_sample() {
    let mut recipe = project(Layout::Collection);
    recipe.design_mut().shelf = true;
    let data = check(&recipe);
    assert_eq!(data["ui.slot"]["type"], "shelf");
    assert_eq!(
        data["ui.slot"]["entries"],
        json!([
            {"runner":"steam","app_name":"3"}, {"runner":"steam","app_name":"0"}
        ])
    );
    recipe.select(Layout::Panel);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("community.dual");
    recipe.save_as(&path).unwrap();
    let fixture = tmp.path().join("sample.json");
    std::fs::write(&fixture, r#"{"slot":"bigpicture_shelf"}"#).unwrap();
    let args = ["--event", "ui.slot", "--input", fixture.to_str().unwrap()];
    assert_eq!(data["ui.slot"], run(&path, &args)["ui.slot"]);
    assert_eq!(run(&path, &[])["ui.slot"]["type"], "card");
}

#[test]
fn rejects_misleading_labels_and_protects_the_last_block() {
    let mut recipe = project(Layout::Panel);
    for bad in [
        "",
        "  ",
        "\n",
        "blocked\u{2066}",
        "\u{202e}game",
        "012345678901234567890123456789012",
    ] {
        recipe.title = bad.to_owned();
        assert!(!recipe.valid_title());
    }
    let d = recipe.design_mut();
    d.toggle_block(Block::Covers);
    d.toggle_block(Block::Summary);
    assert_eq!(d.blocks, [Block::Summary]);
    d.move_block(0, 1);
    assert_eq!(d.blocks, [Block::Summary]);
}
