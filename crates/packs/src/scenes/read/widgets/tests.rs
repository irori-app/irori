use super::*;
use serde_json::json;
#[test]
fn explain_optional_fields() {
    let mut diagnostics = vec![];
    let doc = json!({"version":1,"rows":1,"tiles":[{"span":1,"parts":[{"source":"clock"},{"source":"shelf","bad_key":true}]}]});
    assert!(read(&doc, "widgets", None, &mut diagnostics).is_none());
    assert_eq!(diagnostics[0].field_path, "widgets.tiles[0].parts[1]");
    assert!(diagnostics[0].message.contains("bad_key"));
}
#[test]
fn semantic_warnings_do_not_reject_old_panels() {
    let mut diagnostics = vec![];
    let doc = json!({"version":1,"rows":1,"tiles":[{"span":1,"parts":[{"source":"rediscover","value":"365"},{"source":"decor","value":"{playtime}"},{"source":"media","value":"preview.png"}]}]});
    assert!(read(&doc, "widgets", None, &mut diagnostics).is_some());
    assert_eq!(diagnostics.len(), 3);
    assert!(diagnostics[0].message.contains("90 days"));
}
#[test]
fn packaged_schema_includes_desktop_contract() {
    let schema: Value = serde_json::from_str(include_str!("../../../pack-v2.schema.json")).unwrap();
    let defs = &schema["$defs"];
    assert_eq!(
        defs["scene"]["properties"]["widgets"]["$ref"],
        "#/$defs/widgets"
    );
    assert_eq!(
        defs["widgetDesk"]["properties"]["kit"]["$ref"],
        "#/$defs/widgetKit"
    );
    assert_eq!(
        defs["widgets"]["properties"]["tiles"]["items"]["properties"]["parts"]["items"]["properties"]
            ["binding"]["$ref"],
        "#/$defs/widgetBinding"
    );
}
