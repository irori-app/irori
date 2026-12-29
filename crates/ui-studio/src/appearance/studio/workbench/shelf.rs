//! Portable project components. Only leaf styles cross a host boundary.
//! Native actions, focus order and IDs remain owned by the destination.
use super::*;
use anyhow::{Context as _, ensure};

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

pub(super) fn copy(
    d: &mut Design,
    source: &str,
    key: &str,
    dest: &str,
    current: &str,
) -> anyhow::Result<()> {
    let mut def = d
        .scenes
        .get(source)
        .and_then(|scene| scene.composition.as_ref())
        .and_then(|doc| doc.components.get(key))
        .context("missing component")?
        .clone();
    let scene = d.scenes_mut().get_mut(dest).context("missing screen")?;
    let doc = scene.composition.as_mut().context("missing layout")?;
    let target = doc.root.find(current).context("missing block")?;
    ensure!(
        def.root.children.is_empty()
            && !def.root.kind.container()
            && !matches!(def.root.kind, Kind::Layer | Kind::Instance),
        "native slots only"
    );
    // Specialize the saved style for this host without importing a second
    // copy of the native control. Repeated drops share the local definition.
    def.root.kind = target.kind;
    let name = doc
        .components
        .iter()
        .find(|(_, c)| **c == def)
        .map(|(k, _)| k.clone())
        .or_else(|| {
            (1..=16)
                .map(|n| format!("part-{n}"))
                .find(|k| !doc.components.contains_key(k))
        })
        .context("component limit")?;
    doc.components.entry(name.clone()).or_insert(def);
    *scene = scene.edited(dest, current, Edit::Reuse(name))?.0;
    scenes::check_project(&d.scenes)
}
