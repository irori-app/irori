use super::*;
#[test]
fn reports_provider_and_collection_without_embedding_local_game_data() {
    let mut d = Design::template().unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../packs/examples/community.irori-horizonte/manifest.json"
    )))
    .unwrap();
    d.scenes = serde_json::from_value(fixture["scenes"].clone()).unwrap();
    let report = Report::build(&d);
    let collection = report
        .0
        .iter()
        .find(|e| e.kind == Kind::Collection)
        .unwrap();
    assert_eq!(collection.value, "example.pulso:weekly");
    assert!(matches!(
        collection.target,
        Some(DependencyTarget::Part(..))
    ));
    assert!(
        report
            .0
            .iter()
            .any(|e| e.kind == Kind::Badge && e.value == "example.badge")
    );
    assert!(
        report
            .0
            .iter()
            .filter(|e| e.kind == Kind::Local)
            .all(|e| e.value.is_empty())
    );
}
