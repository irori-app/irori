//! The selected editing layer is transient. The preview tab uses automatic
//! conditions and the published document never stores an editor selection.
use super::*;

pub(super) fn label(name: &str) -> SharedString {
    match name {
        "portable" => t("addons.scene.block.game.play_with.portable"),
        "wide" => t("addons.scene.wide"),
        _ => name.to_owned().into(),
    }
}

pub(super) fn controls(node: &Node, active: Option<&str>) -> Row {
    let mut row = vec![
        OptionButton::new(
            label("portable"),
            Action::Portable,
            active == Some("portable"),
        ),
        OptionButton::new(
            label("wide"),
            Action::Variant(Some("wide".into())),
            active == Some("wide"),
        ),
        OptionButton::new(
            t("addons.scene.origin.base"),
            Action::Variant(None),
            active.is_none(),
        ),
    ];
    for rule in &node.variants {
        if !matches!(rule.name.as_str(), "portable" | "wide") {
            row.push(OptionButton::new(
                label(&rule.name),
                Action::Variant(Some(rule.name.clone())),
                active == Some(rule.name.as_str()),
            ));
        }
    }
    row
}

pub(super) fn change(name: Option<&str>, style: Style, shared: bool) -> Edit {
    match name {
        Some(name) if name != "portable" => Edit::Variant {
            name: name.into(),
            style,
            shared,
        },
        _ => Edit::Appearance {
            style,
            portable: name.is_some(),
            shared,
        },
    }
}
