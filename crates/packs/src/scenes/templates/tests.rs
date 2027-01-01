use super::*;
use serde_json::{Value, json};
const LIB: &str = "desktop.library";
fn raw() -> Value {
    json!({"version":1,"definitions":{"sample":{"name":"Studio","version":1,"author":"Irori","license":"MIT","controls":["gap","reverse"],"defaults":{"gap":0.35},"root":{"kind":"row","children":[{"kind":"cover","width":3.5},{"kind":"title"}]}}},"bindings":{"list":{"use_id":"sample"},"grid":{"use_id":"sample","values":{"reverse":true}}}})
}
#[test]
fn sparse_instance_edits_survive_round_trip_and_unbind() {
    let book = read(&raw(), LIB).unwrap();
    let mut scene = Scene::default();
    let (next, focus) = scene
        .edited(LIB, "cards", Edit::Cards(Some(book.clone())))
        .unwrap();
    assert!(scene.cards.is_none());
    assert_eq!(focus, "cards");
    scene = serde_json::from_slice(&serde_json::to_vec(&next).unwrap()).unwrap();
    assert_eq!(scene, next);
    let mut changed = book.as_ref().clone();
    changed.bindings.get_mut(&Slot::List).unwrap().values.gap = Some(1.);
    assert_eq!(changed.resolve(Slot::Grid).unwrap().1.gap, Some(0.35));
    assert_eq!(changed.resolve(Slot::List).unwrap().1.reverse, None);
    assert_eq!(changed.resolve(Slot::Grid).unwrap().1.reverse, Some(true));
    let (empty, _) = scene.edited(LIB, "cards", Edit::Cards(None)).unwrap();
    assert_eq!(empty, Scene::default());
}
#[test]
fn reload_reuses_unchanged_recipes_but_does_not_alias_edits() {
    let a = read(&raw(), LIB).unwrap();
    let b = read(&raw(), LIB).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    let mut raw = raw();
    raw["bindings"]["grid"]["values"]["reverse"] = json!(false);
    let c = read(&raw, LIB).unwrap();
    assert!(Arc::ptr_eq(
        &a.definitions["sample"],
        &c.definitions["sample"]
    ));
    raw["definitions"]["sample"]["version"] = json!(2);
    let d = read(&raw, LIB).unwrap();
    assert_ne!(a.definitions, d.definitions);
}
#[test]
fn no_foreign_destination_or_extension_privileges() {
    for id in [
        "desktop.game",
        "desktop.navigation",
        "screen.library",
        "screen.game",
    ] {
        assert!(read(&raw(), id).is_err());
    }
    let mut v = raw();
    v["definitions"]["sample"]["provider"] = json!("../file");
    assert!(read(&v, LIB).is_err());
    v["definitions"]["sample"]["provider"] = json!("example.badge");
    assert!(read(&v, LIB).is_ok());
    v["definitions"]["sample"]["command"] = json!("launch");
    assert!(read(&v, LIB).is_err());
}
#[test]
fn invalid_dimensions_anchors_signals_and_references_are_rejected() {
    for (key, value) in [
        ("width", json!(-1)),
        ("percent", json!(75)),
        ("when", json!({"all":["url"]})),
        ("when", json!({"all":["played"],"not":["played"]})),
        ("anchor", json!("top_left")),
        ("kind", json!("webview")),
    ] {
        let mut v = raw();
        v["definitions"]["sample"]["root"]["children"][0][key] = value;
        assert!(read(&v, LIB).is_err(), "{key}");
    }
    for values in [
        json!({"gap":3}),
        json!({"badges":true}),
        json!({"unknown":true}),
    ] {
        let mut v = raw();
        v["bindings"]["list"]["values"] = values;
        assert!(read(&v, LIB).is_err());
    }
    let mut v = raw();
    v["definitions"]["sample"]["on"] = json!({"selection":"absent"});
    assert!(read(&v, LIB).is_err());
}
#[test]
fn bounded_depth_and_repeated_images() {
    let mut v = raw();
    let root = &mut v["definitions"]["sample"]["root"];
    root["children"][1] = json!({"kind":"cover"});
    assert!(read(&v, LIB).is_err());
    let mut part = json!({"kind":"title"});
    for _ in 0..6 {
        part = json!({"kind":"column","children":[part]})
    }
    v["definitions"]["sample"]["root"] = part;
    assert!(read(&v, LIB).is_err());
}
#[test]
fn predicates_combine_presence_and_width_without_code() {
    let w:When=serde_json::from_value(json!({"all":["played"],"any":["favourite","installed"],"not":["focused"],"from":12,"below":40})).unwrap();
    let data = |s| matches!(s, Signal::Installed | Signal::Played);
    assert!(!w.test(11.9, data));
    assert!(w.test(12., data));
    assert!(!w.test(40., data));
    assert!(!w.test(20., |_| true));
    assert!(!w.test(20., |_| false));
}
#[test]
fn stable_provider_is_optional_and_scoped_to_game() {
    let v = json!({"version":1,"definitions":{},"sections":{"first":"example.studio","third":"example.more"}});
    assert!(read(&v, LIB).is_err());
    let game = read(&v, "desktop.game").unwrap();
    assert_eq!(pin(Some(&game), 0), Some("example.studio"));
    assert_eq!(pin(Some(&game), 1), None);
    assert_eq!(pin(None, 2), None);
}
#[test]
fn schema_includes_desktop_styles_and_component_vocabulary() {
    let v: Value = serde_json::from_str(include_str!("../../pack-v2.schema.json")).unwrap();
    let defs = &v["$defs"];
    for key in "spotlight dock title_links deck region legend picture art widget tone mirror search_first separate rounding stroke".split_whitespace(){
 assert!(defs["style"]["properties"][key].is_object(),"{key}");
 }
    assert_eq!(
        defs["scene"]["properties"]["cards"]["$ref"],
        "#/$defs/cards"
    );
    assert!(
        defs["node"]["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("widget"))
    );
}

fn prisma() -> Scene {
    serde_json::from_str(include_str!("../../../examples/prisma-library.json")).unwrap()
}

#[test]
fn desktop_stage_preserves_geometry_across_round_trip_and_compact_fallback() {
    let doc = prisma();
    let copy: Scene = serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
    assert_eq!(doc, copy);
    let p = copy.prepare(LIB).unwrap();
    let spec = p.cards.as_ref().unwrap().layouts.last().unwrap();
    for width in [80., 38., 96.] {
        let mut plan = p
            .board(
                geometry::Viewport::content(width, 1.),
                40.,
                Facts::default(),
                &Default::default(),
                board::Sources::SAMPLE,
            )
            .unwrap();
        let original = plan.get("cards").unwrap().rect;
        assert!(plan.arrange(spec, width));
        assert_eq!(plan.get("cards").unwrap().rect.y, 40. * 0.44);
        assert_eq!(plan.get("favourites").unwrap().rect.width, width * 0.72);
        let mut narrow = p
            .board(
                geometry::Viewport::content(width, 1.),
                40.,
                Facts::default(),
                &Default::default(),
                board::Sources::SAMPLE,
            )
            .unwrap();
        assert!(!narrow.arrange(spec, 10.));
        assert_eq!(narrow.get("cards").unwrap().rect, original);
    }
    assert!(copy.prepare("desktop.game").is_err());
    assert!(copy.prepare("desktop.settings").is_err());
}

#[test]
fn wrong_regions_unknown_states_and_unbounded_timelines_are_rejected() {
    for (path, invalid) in [
        ("/areas/cards", json!([0, 0, 1, 1])),
        ("/areas/feature", json!([-1, 0, 1, 1])),
        ("/orbit/node", json!("filters")),
        ("/orbit/states/focus/on/toggle", json!("missing")),
        ("/orbit/states/focus/path/0/2", json!(-1)),
        ("/orbit/states/focus/turn", json!(90)),
        ("/orbit/states/focus/visible", json!(11)),
        ("/orbit/steps/0/ms", json!(600)),
        ("/orbit/steps/0/bezier", json!([0, 1, 2, 1])),
        ("/orbit/steps/1/to", json!(0.9)),
    ] {
        let mut data = serde_json::to_value(prisma()).unwrap();
        *data["cards"]["layouts"][0].pointer_mut(path).unwrap() = invalid;
        let doc: Scene = serde_json::from_value(data).unwrap();
        assert!(doc.prepare(LIB).is_err(), "{path}");
    }
    let mut data = serde_json::to_value(prisma()).unwrap();
    data["cards"]["layouts"][0]["areas"]
        .as_object_mut()
        .unwrap()
        .remove("feature");
    assert!(
        serde_json::from_value::<Scene>(data)
            .unwrap()
            .prepare(LIB)
            .is_err()
    );
}

#[test]
fn typed_predicates_reject_missing_values_and_have_no_executable_fields() {
    let raw = json!({"every":[{"field":"progress","op":"lt","value":90}],"either":[{"field":"minutes","op":"gt","value":60},{"field":"year","op":"eq","value":2000}]});
    let l: stage::Layer = serde_json::from_value(raw.clone()).unwrap();
    assert!(!l.accepts(|_| None));
    assert!(l.accepts(|m| Some(if m == stage::Metric::Year { 2000. } else { 0. })));
    assert!(!l.accepts(|_| Some(90.)));
    assert!(l.accepts(|_| Some(75.)));
    let mut bad = raw;
    bad["script"] = json!("unsupported");
    assert!(serde_json::from_value::<stage::Layer>(bad).is_err());
}

#[test]
fn old_recipes_do_not_acquire_stage_fields() {
    let book = read(&raw(), LIB).unwrap();
    let value = serde_json::to_value(book).unwrap();
    assert!(value.get("layouts").is_none());
    assert!(
        value["definitions"]["sample"]["root"]
            .get("layer")
            .is_none()
    );
}
