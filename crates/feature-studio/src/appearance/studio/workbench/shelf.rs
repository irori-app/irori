//! Portable project components. Only leaf styles cross a host boundary.
//! Native actions, focus order and IDs remain owned by the destination.
use super::*;
pub(super) use irori_packs::share::studio::editing::copy_component as copy;

pub(super) fn list(rows: &mut Vec<Row>, d: &Design, surface: Surface, node: &Node) {
    if !surface
        .template()
        .is_some_and(|t| t.blocks().contains(&node.kind))
    {
        return;
    }
    let mut cards = vec![];
    for (id, scene) in d.scenes.iter().filter(|(id, _)| id.as_str() != surface.id) {
        let Some(doc) = &scene.composition else {
            continue;
        };
        for (key, def) in &doc.components {
            if def.root.kind.container() || matches!(def.root.kind, Kind::Layer | Kind::Instance) {
                continue;
            }
            let mut card = OptionButton::new(
                format!("{} · {}", def.name, commands::label(def.root.kind)),
                Action::Project(flow::ProjectEdit::Component(id.clone(), key.clone())),
                false,
            );
            card.art = Some(gallery::Art::Block(def.root.kind));
            cards.push(card);
        }
    }
    if !cards.is_empty() {
        rows.push(vec![OptionButton::new(
            t("addons.lab.saved"),
            Action::ReadOnly,
            false,
        )]);
        rows.extend(cards.chunks(3).map(|line| line.to_vec()));
    }
}
