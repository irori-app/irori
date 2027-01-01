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

#[test]
fn stage_validation_rejects_invalid_coordinates_delays_actions_and_cycles() {
    let mut doc = json!({"version":1,"rows":1,
        "desk":{"stage":{"panes":{"collection":[0,0,100,100]},"timing":{"collection":350}}},
        "tiles":[{"span":1,"parts":[{"source":"resume","binding":{"click":"inspect"}}]}]});
    let mut issues = vec![];
    assert!(
        read(&doc, "widgets", None, &mut issues).is_some(),
        "{issues:?}"
    );
    assert!(issues.is_empty(), "{issues:?}");
    for stage in [
        json!({"panes":{"collection":[0,0,101,50]}}),
        json!({"panes":{"banner":[0,0,100,20]}}),
        json!({"panes":{"collection":[0,0,100,100],"top":[0,0,100,20]}}),
        json!({"timing":{"left":351}}),
        json!({"links":{"a":"b","b":"a"}}),
        json!({"rail":"unknown"}),
    ] {
        let mut bad = doc.clone();
        bad["desk"]["stage"] = stage;
        let mut issues = vec![];
        assert!(read(&bad, "widgets", None, &mut issues).is_none());
        assert_eq!(issues[0].field_path, "widgets.desk");
    }
    doc["tiles"][0]["parts"][0]["binding"]["click"] = json!("toggle");
    assert!(read(&doc, "widgets", None, &mut issues).is_some());
    doc["tiles"][0]["parts"][0]["binding"]["click"] = json!("run");
    assert!(read(&doc, "widgets", None, &mut issues).is_none());
}

#[test]
fn portable_console_contract_matches_the_editor_schema() {
    let schema: Value = serde_json::from_str(include_str!("../../../pack-v2.schema.json")).unwrap();
    let defs = &schema["$defs"];
    let doc = json!({"version":1,"rows":1,"tiles":[{"span":2,"parts":[{"source":"music"},{"source":"friends"}]}],
        "desk":{"stage":{"overlap":true,"layers":[],"transitions":{},"finishes":{}},
        "shelf":{"recipe":"panel","artwork":"square","format":"square","installed":true,"matte":2,"on_hover":true,
        "transition":{"duration":300},"console":{"columns":4,"banner_span":3,"raised":true}}}});
    let mut issues = vec![];
    let panel = read(&doc, "widgets", None, &mut issues).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let encoded = serde_json::to_value(panel).unwrap();
    for (name, sample) in [
        (
            "consoleStyle",
            serde_json::to_value(ConsoleStyle::default()).unwrap(),
        ),
        (
            "widgetFinish",
            serde_json::to_value(PaneFinish::default()).unwrap(),
        ),
    ] {
        for k in sample.as_object().unwrap().keys() {
            assert!(!defs[name]["properties"][k].is_null(), "{name}.{k}");
        }
    }
    for (v, s) in [
        (
            &encoded["desk"]["shelf"],
            &defs["widgetDesk"]["properties"]["shelf"],
        ),
        (&encoded["desk"]["stage"], &defs["widgetStage"]),
        (&encoded["desk"]["shelf"]["console"], &defs["consoleStyle"]),
        (
            &encoded["desk"]["shelf"]["transition"],
            &defs["widgetTransition"],
        ),
    ] {
        for key in v.as_object().unwrap().keys() {
            assert!(!s["properties"][key].is_null(), "{key}");
        }
    }
    let sources = &defs["widgets"]["properties"]["tiles"]["items"]["properties"]["parts"]["items"]
        ["properties"]["source"]["enum"];
    for part in encoded["tiles"][0]["parts"].as_array().unwrap() {
        assert!(sources.as_array().unwrap().contains(&part["source"]));
    }
    let mut bad = doc;
    bad["desk"]["shelf"]["console"]["columns"] = json!(2);
    assert!(read(&bad, "widgets", None, &mut issues).is_none());
}
