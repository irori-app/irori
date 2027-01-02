use super::*;

#[test]
fn validates_allowed_slot_trees_and_rejects_disallowed_nodes() {
    let badge = UiSlotNode::Badge {
        label: "14h".into(),
        tone: Some("accent".into()),
    };
    validate_slot_tree(UiSlotKind::GameCardBadge, &badge).unwrap();

    let bad_badge = UiSlotNode::Button {
        label: "Click".into(),
        action_id: "x".into(),
    };
    assert!(validate_slot_tree(UiSlotKind::GameCardBadge, &bad_badge).is_err());

    let section = UiSlotNode::Card {
        title: Some("HowLongToBeat".into()),
        children: vec![
            UiSlotNode::Metric {
                label: "Main Story".into(),
                value: "14h".into(),
            },
            UiSlotNode::Progress {
                label: Some("Completion".into()),
                value: 0.75,
            },
            UiSlotNode::Link {
                label: "Details".into(),
                href: "https://example.org/game/1".into(),
            },
        ],
    };
    validate_slot_tree(UiSlotKind::GamePageSection, &section).unwrap();

    let bad_link = UiSlotNode::Link {
        label: "XSS".into(),
        href: "javascript:alert(1)".into(),
    };
    assert!(validate_slot_tree(UiSlotKind::GamePageSection, &bad_link).is_err());

    let shelf = UiSlotNode::Shelf {
        title: "Short Games".into(),
        entries: vec![UiSlotShelfEntry {
            runner: "steam".into(),
            app_name: "620".into(),
            subtitle: Some("3h".into()),
        }],
    };
    validate_slot_tree(UiSlotKind::BigpictureShelf, &shelf).unwrap();
}

#[test]
fn enforces_depth_and_node_caps() {
    let mut node = UiSlotNode::Text {
        text: "leaf".into(),
        muted: false,
    };
    for _ in 0..MAX_SLOT_DEPTH {
        node = UiSlotNode::Column {
            children: vec![node],
        };
    }
    assert!(validate_slot_tree(UiSlotKind::GamePageSection, &node).is_err());

    let many = UiSlotNode::Column {
        children: (0..MAX_SLOT_NODES)
            .map(|i| UiSlotNode::Text {
                text: format!("item {i}"),
                muted: false,
            })
            .collect(),
    };
    assert!(validate_slot_tree(UiSlotKind::GamePageSection, &many).is_err());
}

#[test]
fn validates_https_links_and_action_outcomes() {
    assert!(validate_https_href("https://github.com/gab496218-ui/launchfix").is_ok());
    assert!(validate_https_href("http://github.com/gab496218-ui/launchfix").is_err());
    assert!(validate_https_href("javascript:alert(1)").is_err());
    assert!(validate_https_href("https://user:pass@github.com/repo").is_err());
    assert!(validate_https_href("https://github.com/foo bar").is_err());

    let valid = UiActionOutcome {
        node: Some(UiSlotNode::Card {
            title: Some("Launchfix".into()),
            children: vec![UiSlotNode::Text {
                text: "Updated".into(),
                muted: true,
            }],
        }),
        copy_text: Some("PROTON_ENABLE_NVAPI=1 %command%".into()),
        notice: Some("Copied launch options".into()),
    };
    assert!(validate_action_outcome(UiSlotKind::GamePageSection, &valid).is_ok());

    let oversized = UiActionOutcome {
        copy_text: Some("x".repeat(MAX_TEXT_CHARS + 1)),
        ..Default::default()
    };
    assert!(validate_action_outcome(UiSlotKind::GamePageSection, &oversized).is_err());

    let with_nul = UiActionOutcome {
        copy_text: Some("abc\0def".into()),
        ..Default::default()
    };
    assert!(validate_action_outcome(UiSlotKind::GamePageSection, &with_nul).is_err());
}

#[test]
fn irori_d_ts_matches_ui_slot_schema() {
    let dts = crate::dx::irori_d_ts();
    for expected in [
        "type: \"badge\"; label: string; tone?: UiSlotTone",
        "type: \"icon\"; name: string",
        "type: \"heading\"; text: string",
        "type: \"text\"; text: string; muted?: boolean",
        "type: \"metric\"; label: string; value: string",
        "type: \"progress\"; label?: string; value: number",
        "type: \"button\"; label: string; action_id: string",
        "type: \"link\"; label: string; href: string",
        "type: \"card\"; title?: string; children?: UiSlotNode[]",
        "type: \"row\"; children?: UiSlotNode[]",
        "type: \"column\"; children?: UiSlotNode[]",
        "type: \"shelf\"; title: string; entries?: UiSlotShelfEntry[]",
        "export interface GamePageSlotPayload",
        "export interface UiActionPayload",
        "export interface SidebarActionPayload",
        "input: UiActionPayload | SidebarActionPayload",
        "export interface UiActionOutcome",
    ] {
        assert!(
            dts.contains(expected),
            "irori.d.ts missing expected schema declaration: {expected}"
        );
    }
    assert!(
        !dts.contains("key_value"),
        "irori.d.ts must not contain stale key_value variant"
    );
}

#[test]
fn validates_sidebar_page_slot_trees_and_enforces_limits() {
    assert_eq!(UiSlotKind::SidebarPage.as_str(), "sidebar_page");
    let serialized = serde_json::to_string(&UiSlotKind::SidebarPage).unwrap();
    assert_eq!(serialized, "\"sidebar_page\"");
    let parsed: UiSlotKind = serde_json::from_str(&serialized).unwrap();
    assert_eq!(parsed, UiSlotKind::SidebarPage);

    let page = UiSlotNode::Column {
        children: vec![
            UiSlotNode::Heading {
                text: "Backlog Tracker".into(),
            },
            UiSlotNode::Card {
                title: Some("Summary".into()),
                children: vec![
                    UiSlotNode::Row {
                        children: vec![
                            UiSlotNode::Badge {
                                label: "Active".into(),
                                tone: Some("success".into()),
                            },
                            UiSlotNode::Button {
                                label: "Refresh".into(),
                                action_id: "refresh".into(),
                            },
                        ],
                    },
                    UiSlotNode::Link {
                        label: "Docs".into(),
                        href: "https://example.org/sidebar".into(),
                    },
                ],
            },
        ],
    };
    validate_slot_tree(UiSlotKind::SidebarPage, &page).unwrap();

    let bad_icon = UiSlotNode::Icon {
        name: "star".into(),
    };
    assert!(validate_slot_tree(UiSlotKind::SidebarPage, &bad_icon).is_err());

    let bad_shelf = UiSlotNode::Shelf {
        title: "Shelf".into(),
        entries: vec![],
    };
    assert!(validate_slot_tree(UiSlotKind::SidebarPage, &bad_shelf).is_err());

    let bad_link = UiSlotNode::Link {
        label: "Bad".into(),
        href: "javascript:void(0)".into(),
    };
    assert!(validate_slot_tree(UiSlotKind::SidebarPage, &bad_link).is_err());

    let mut deep = UiSlotNode::Text {
        text: "leaf".into(),
        muted: false,
    };
    for _ in 0..MAX_SLOT_DEPTH {
        deep = UiSlotNode::Column {
            children: vec![deep],
        };
    }
    assert!(validate_slot_tree(UiSlotKind::SidebarPage, &deep).is_err());

    let too_many = UiSlotNode::Column {
        children: (0..MAX_SLOT_NODES)
            .map(|i| UiSlotNode::Text {
                text: format!("row {i}"),
                muted: false,
            })
            .collect(),
    };
    assert!(validate_slot_tree(UiSlotKind::SidebarPage, &too_many).is_err());
}

#[test]
fn validates_named_slots_and_v2_ui_slot_nodes_with_host_allowlist() {
    let named = UiSlotKind::named("summary_pills").unwrap();
    assert_eq!(named.as_str(), "slot:summary_pills");
    let ser = serde_json::to_string(&named).unwrap();
    assert_eq!(ser, "\"slot:summary_pills\"");
    assert_eq!(serde_json::from_str::<UiSlotKind>(&ser).unwrap(), named);
    assert!(UiSlotKind::named("../bad").is_err());
    assert!(UiSlotKind::named("UPPER").is_err());

    let rich = UiSlotNode::Column {
        children: vec![
            UiSlotNode::Sparkline {
                values: vec![10, 40, 25, 80],
                label: Some("Activity".into()),
            },
            UiSlotNode::BarChart {
                bars: vec![UiSlotBar {
                    label: "Main".into(),
                    value: 14.5,
                    tone: Some("accent".into()),
                }],
                height_rem: Some(6.0),
            },
            UiSlotNode::StatGrid {
                columns: 2,
                items: vec![UiSlotMetric {
                    label: "Main Story".into(),
                    value: "14h".into(),
                    tone: None,
                }],
            },
            UiSlotNode::ChipList {
                items: vec![UiSlotChip {
                    label: "Steam Deck".into(),
                    tone: Some("success".into()),
                    icon: Some("check".into()),
                }],
            },
            UiSlotNode::Image {
                url: "https://cdn.example.org/badge.png".into(),
                aspect: Some(1.5),
                fit: Some("cover".into()),
                alt: Some("Badge".into()),
            },
            UiSlotNode::Tabs {
                active: "overview".into(),
                tabs: vec![
                    UiSlotTab {
                        id: "overview".into(),
                        label: "Overview".into(),
                    },
                    UiSlotTab {
                        id: "details".into(),
                        label: "Details".into(),
                    },
                ],
                content: Box::new(UiSlotNode::Text {
                    text: "Tab body".into(),
                    muted: false,
                }),
            },
        ],
    };

    // Without granted host, Image must be rejected.
    assert!(validate_slot_tree_with_hosts(&named, &rich, &[]).is_err());
    // With matching granted host, entire v2 tree validates cleanly.
    let allowed = vec!["https://cdn.example.org".to_string()];
    assert!(validate_slot_tree_with_hosts(&named, &rich, &allowed).is_ok());
}
