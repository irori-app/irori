use irori_extensions::{UiSlotNode, UiSlotShelfEntry};
use irori_ui_kit::components::ext_slot::ExtSlotWidget;
use irori_ui_kit::components::pill::PillTone;

use super::ui_slot_node_to_widget;

#[test]
fn converts_valid_game_page_nodes_and_filters_unsafe_links_or_disallowed_variants() {
    let tree = UiSlotNode::Card {
        title: Some("Launchfix".into()),
        children: vec![
            UiSlotNode::Badge {
                label: "Tested".into(),
                tone: Some("success".into()),
            },
            UiSlotNode::Heading {
                text: "Proton".into(),
            },
            UiSlotNode::Text {
                text: "Fixes crash on launch".into(),
                muted: true,
            },
            UiSlotNode::Metric {
                label: "Launch options".into(),
                value: "PROTON_ENABLE_NVAPI=1 %command%".into(),
            },
            UiSlotNode::Progress {
                label: Some("Confidence".into()),
                value: 0.9,
            },
            UiSlotNode::Row {
                children: vec![
                    UiSlotNode::Button {
                        label: "Copy".into(),
                        action_id: "copy_launch_options".into(),
                    },
                    UiSlotNode::Link {
                        label: "Source".into(),
                        href: "https://github.com/gab496218-ui/launchfix".into(),
                    },
                    UiSlotNode::Link {
                        label: "Insecure".into(),
                        href: "http://example.com".into(),
                    },
                    UiSlotNode::Icon {
                        name: "star".into(),
                    },
                ],
            },
        ],
    };

    let widget = ui_slot_node_to_widget(&tree).expect("valid card converts");
    let ExtSlotWidget::Card { title, children } = widget else {
        panic!("expected Card");
    };
    assert_eq!(title.as_deref(), Some("Launchfix"));
    assert_eq!(children.len(), 6);
    assert!(matches!(
        &children[0],
        ExtSlotWidget::Badge {
            tone: PillTone::Success,
            ..
        }
    ));
    let ExtSlotWidget::Row { children: row } = &children[5] else {
        panic!("expected Row");
    };
    // Only Button + safe https Link survive; http Link and Icon are stripped.
    assert_eq!(row.len(), 2);
    assert!(
        matches!(&row[0], ExtSlotWidget::Button { action_id, .. } if action_id == "copy_launch_options")
    );
    assert!(
        matches!(&row[1], ExtSlotWidget::Link { href, .. } if href == "https://github.com/gab496218-ui/launchfix")
    );

    let shelf = UiSlotNode::Shelf {
        title: "Shelf".into(),
        entries: vec![UiSlotShelfEntry {
            runner: "steam".into(),
            app_name: "440".into(),
            subtitle: None,
        }],
    };
    assert!(ui_slot_node_to_widget(&shelf).is_none());
}
