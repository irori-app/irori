//! Transient selection, never serialized. Apply a group in a single edit so
//! intermediate states (including temporarily overlapping captions) never paint.
use super::*;
use scenes::group::{AlignmentIssue, is_layer};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Selection(BTreeSet<String>);
impl Selection {
    pub(super) fn contains(&self, id: &str) -> bool {
        self.0.contains(id)
    }
    pub(super) fn toggle(&mut self, id: &str) {
        if !self.0.remove(id) {
            self.0.insert(id.to_owned());
        }
    }
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
    pub(super) fn commands(
        &mut self,
        rows: &mut Vec<Row>,
        root: &Node,
        resolved: &Node,
        selected: &str,
        desktop_game: bool,
    ) {
        let movable = |id: &str| {
            is_layer(resolved, id)
                || resolved
                    .parent_of(id)
                    .is_some_and(|parent| parent.kind == Kind::Column)
        };
        self.0.retain(|id| root.find(id).is_some() && movable(id));
        let mut row = Vec::new();
        if selected != root.id && movable(selected) {
            row.push(OptionButton::new(
                format!("{} · {}", t("addons.scene.multi"), self.0.len()),
                Action::Mark(selected.into()),
                self.contains(selected),
            ));
        }
        if !self.0.is_empty() {
            row.push(OptionButton::new(
                t("manage.steam_collections.select_none"),
                Action::Unmark,
                false,
            ));
        }
        rows.push(row);
        if self.0.len() < 2 {
            return;
        }
        let layers = self.0.iter().all(|id| is_layer(resolved, id));
        for vertical in [false, true] {
            if vertical && !layers {
                continue;
            }
            let axis = t(if vertical {
                "addons.scene.y"
            } else {
                "addons.scene.x"
            });
            let mut row = vec![];
            for (position, key) in [
                (0, "addons.studio.start"),
                (50, "addons.studio.center"),
                (100, "addons.studio.end"),
            ] {
                let active = self.0.iter().all(|id| {
                    resolved
                        .find(id)
                        .is_some_and(|n| n.style.position_percent(vertical) == position)
                });
                let mut button = OptionButton::new(
                    format!("{axis} · {}", t(key)),
                    Action::Align(vertical, position),
                    active,
                );
                if active {
                    button.action = Action::ReadOnly;
                }
                row.push(button);
            }
            if desktop_game && layers && self.0.len() >= 3 {
                row.push(OptionButton::new(
                    format!("{axis} · {}", t("addons.studio.distribute")),
                    Action::Align(vertical, scenes::group::DISTRIBUTE),
                    false,
                ));
            }
            rows.push(row);
        }
    }
}

impl Workspace {
    pub(super) fn can_mark(&self) -> bool {
        self.advanced
            && matches!(self.pane, Pane::Design | Pane::Motion)
            && self.variant.is_none()
            && !self.shared
    }

    pub(super) fn align_group(
        &mut self,
        session: &mut Session,
        surface: Surface,
        vertical: bool,
        position: u8,
    ) -> bool {
        let Some(scene) = session.current().scenes.get(surface.id) else {
            return false;
        };
        match scene.align_selection(&self.marked.0, surface.id, vertical, position, self.facts()) {
            Ok(next) => session.change(|d| {
                d.scenes_mut().insert(surface.id.into(), next);
            }),
            Err(err) => {
                self.problem = Some(match err.downcast_ref::<AlignmentIssue>() {
                    Some(AlignmentIssue::Overlap(a, b)) => {
                        format!("{} · {a}, {b}", t("addons.scene.overlap")).into()
                    }
                    Some(AlignmentIssue::NoChange) => t("addons.scene.move.unchanged"),
                    None => format!("{err:#}").into(),
                });
                false
            }
        }
    }
}
