use super::*;
#[test]
fn desktop_controls_never_escape_their_slot() {
    for item in [
        serde_json::json!({"type":"transfer"}),
        serde_json::json!({"type":"chart","label":"Played","values":[0,3]}),
        serde_json::json!({"type":"guide","label":"Try","steps":["First","Second"],"action_id":"apply"}),
        serde_json::json!({"type":"table","headers":["Name"],"rows":[["Demo"]]}),
        serde_json::json!({"type":"summary","source":"demo.pulse","collection":"week"}),
        serde_json::json!({"type":"cover","collection":"week","index":1}),
        serde_json::json!({"type":"shortcut","source":"demo.pulse","command":"refresh"}),
    ] {
        let n = serde_json::from_value(item).unwrap();
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &n).is_ok());
        assert!(validate_slot_tree(UiSlotKind::GamePageSection, &n).is_err());
        assert!(validate_slot_tree(UiSlotKind::GameCardBadge, &n).is_err());
    }
}
#[test]
fn rejects_oversized_or_ragged_controls() {
    for node in [
        UiSlotNode::Chart {
            label: "Test".into(),
            values: vec![0; 29],
        },
        UiSlotNode::Table {
            headers: vec!["A".into()],
            rows: vec![vec![]],
        },
        UiSlotNode::Cover {
            collection: "recent".into(),
            index: 8,
            hero: false,
        },
        UiSlotNode::Guide {
            label: "Test".into(),
            action_id: "ok".into(),
            steps: vec!["ok".into(); 7],
        },
    ] {
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &node).is_err());
    }
}

use serde_json::json;
#[test]
fn sidebar_controls_are_bounded_and_slot_specific() {
    let control =
        |kind: &str| json!({"type":kind,"label":"Example","action_id":kind,"checked":true});
    let grid = json!({"type":"grid","columns":2,"children":[control("toggle"), control("input"), control("command")]});
    let tree = |v| serde_json::from_value::<UiSlotNode>(v).unwrap();
    let list = tree(json!({"type":"list","children":[grid]}));
    assert_eq!(list.controls().len(), 3);
    validate_slot_tree(UiSlotKind::SidebarPage, &list).unwrap();
    for kind in [
        UiSlotKind::GameCardBadge,
        UiSlotKind::GamePageSection,
        UiSlotKind::BigpictureShelf,
    ] {
        assert!(validate_slot_tree(kind, &list).is_err());
    }
    for invalid in [
        json!({"type":"command","label":"\n","action_id":"x"}),
        json!({"type":"grid","columns":0,"children":[]}),
        json!({"type":"grid","columns":5,"children":[]}),
        json!({"type":"list","children":[control("input"),control("input")]}),
        json!({"type":"list","children":[control("toggle"),{"type":"button","action_id":"toggle","label":"Other"}]}),
    ] {
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &tree(invalid)).is_err());
    }
}
