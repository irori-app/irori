use super::*;
use serde_json::Value;
const LIB: &str = "desktop.library";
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
fn navigation_style_keeps_legacy_and_positioned_shortcuts() {
    use irori_pack_scenes::scenes::{NavLink, Style, TitleLinks, TitleZone};
    let style: Style = serde_json::from_value(serde_json::json!({
        "title_links": ["stores", {"link":"search","zone":"center"}]
    }))
    .unwrap();
    let links: TitleLinks = style.title_links.unwrap();
    assert_eq!(links.zone(NavLink::Stores), Some(TitleZone::Right));
    assert_eq!(links.zone(NavLink::Search), Some(TitleZone::Center));
    assert!(links.zone(NavLink::Library).is_none());
}
