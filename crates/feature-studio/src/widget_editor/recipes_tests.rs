use super::*;
#[test]
fn sample_catalog_has_descriptive_names_and_slot_bindings() {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packs/examples/community.irori-icones/manifest.json"
    ))
    .unwrap();
    let book: Templates = serde_json::from_value(data["scenes"][LIB]["cards"].clone()).unwrap();
    let mut c = Catalog::default();
    c.add(&book);
    c.add(&book);
    assert_eq!(c.data.len(), book.definitions.len());
    assert!(c.data.contains_key("cinema"));
    assert!(c.data.has_any_slots());
}
