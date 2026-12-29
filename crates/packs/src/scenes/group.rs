//! Transactional group edits. No intermediate document reaches a renderer.
use super::*;
use irori_core::settings::SceneChoice;
use std::collections::BTreeSet;

#[derive(Debug)]
pub enum AlignmentIssue {
    Overlap(String, String),
    NoChange,
}
impl std::fmt::Display for AlignmentIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Overlap(a, b) => write!(f, "overlapping captions {a} and {b}"),
            Self::NoChange => f.write_str("no visible change"),
        }
    }
}
impl std::error::Error for AlignmentIssue {}

impl Scene {
    pub fn align_selection(
        &self,
        selected: &BTreeSet<String>,
        surface: &str,
        vertical: bool,
        position: u8,
        facts: Facts,
    ) -> Result<Scene> {
        let scene = self;
        anyhow::ensure!(
            selected.len() >= 2 && matches!(position, 0 | 50 | 100),
            "invalid selection"
        );
        let old = scene.prepare(surface)?;
        let Some(root) = old.root.as_ref() else {
            anyhow::bail!("missing layout")
        };
        let mut next = scene.clone();
        let Some(doc) = &mut next.composition else {
            anyhow::bail!("missing layout")
        };
        for id in selected {
            let Some(node) = doc.root.find_mut(id) else {
                anyhow::bail!("block {id} missing")
            };
            if is_layer(root, id) {
                if vertical {
                    node.style.pivot_y = None;
                    node.style.shift_y = None;
                    node.style.offset_y = None;
                    node.style.y_percent = Some(position);
                } else {
                    node.style.pivot_x = None;
                    node.style.shift_x = None;
                    node.style.offset_x = None;
                    node.style.x_percent = Some(position);
                }
            } else {
                anyhow::ensure!(
                    !vertical && root.parent_of(id).is_some_and(|p| p.kind == Kind::Column),
                    "{}",
                    "only stack layers or column children can align"
                );
                node.style.align = Some(match position {
                    0 => Anchor::Start,
                    50 => Anchor::Center,
                    _ => Anchor::End,
                });
            }
        }
        let prepared = next.prepare(surface)?;
        let Some(new_root) = prepared.root.as_ref() else {
            anyhow::bail!("missing layout")
        };
        let choice = SceneChoice {
            layout: true,
            ..Default::default()
        };
        let mut moved = false;
        for width in [40., 60., 80., 120., 160.] {
            let state = Facts {
                usable_rem: width,
                ..facts
            };
            if let Some(plan) = prepared.layout(&choice, state) {
                if let Some((a, b)) = plan.caption_conflict(new_root) {
                    anyhow::bail!(AlignmentIssue::Overlap(a.to_owned(), b.to_owned()));
                }
                if !moved && let Some(prev) = old.layout(&choice, state) {
                    moved = selected.iter().any(|id| {
                        prev.get(id)
                            .zip(plan.get(id))
                            .is_some_and(|(a, b)| a.rect != b.rect)
                    });
                }
            }
        }
        anyhow::ensure!(moved, AlignmentIssue::NoChange);
        Ok(next)
    }
}

pub fn is_layer(root: &Node, id: &str) -> bool {
    root.parent_of(id).is_some_and(|p| p.kind == Kind::Stack)
        && root.find(id).is_some_and(|n| n.kind.decoration())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surfaces::Template;
    #[test]
    fn overlapping_labels_never_replace_the_previous_scene() {
        let scene = Preset::Cinema.scene(Template::Game);
        let (scene, first) = scene
            .edited("desktop.game", "stage", Edit::Insert(Kind::Layer))
            .unwrap();
        let (mut scene, second) = scene
            .edited("desktop.game", "stage", Edit::Insert(Kind::Layer))
            .unwrap();
        let mut selected = BTreeSet::new();
        for (id, x) in [(&first, 0), (&second, 100)] {
            selected.insert(id.to_owned());
            let layer = scene
                .composition
                .as_mut()
                .unwrap()
                .root
                .find_mut(id)
                .unwrap();
            layer.caption = Some("Caption".into());
            layer.style.x_percent = Some(x);
            layer.style.y_percent = Some(90);
        }
        let original = scene.clone();
        let problem = scene
            .align_selection(&selected, "desktop.game", false, 50, Facts::default())
            .unwrap_err()
            .to_string();
        assert!(
            problem.contains(&first) && problem.contains(&second),
            "{problem}"
        );
        assert_eq!(scene, original);
    }
}
