//! Private project data never crosses the public review boundary by accident.
use super::*;
use crate::scenes::{Scene, target};
use crate::surfaces::template;
use serde_json::Value;
use std::sync::Arc;

#[derive(Default, Debug, PartialEq)]
pub(super) struct Private {
    pub(super) fields: BTreeMap<String, Value>,
    scenes: BTreeMap<String, Value>,
}

impl Design {
    pub fn scenes_mut(&mut self) -> &mut crate::scenes::Project {
        Arc::make_mut(&mut self.scenes)
    }

    pub fn exclusions(&self) -> Vec<String> {
        self.private
            .fields
            .keys()
            .cloned()
            .chain(
                self.private
                    .scenes
                    .keys()
                    .map(|key| format!("scenes.{key}")),
            )
            .collect()
    }

    /// An explicit, undoable author action. Never called by save or review.
    pub fn drop_optional_data(&mut self) {
        self.private = Arc::default();
    }

    pub(super) fn stored_scenes(&self) -> Result<BTreeMap<String, Value>> {
        let mut scenes = self.private.scenes.clone();
        for (id, scene) in self.scenes.iter() {
            ensure!(
                !scenes.contains_key(id),
                "preserved scene already uses {id}"
            );
            scenes.insert(id.clone(), serde_json::to_value(scene)?);
        }
        Ok(scenes)
    }

    pub(super) fn restore_scenes(
        &mut self,
        raw: BTreeMap<String, Value>,
        fields: BTreeMap<String, Value>,
    ) -> Result<()> {
        ensure!(
            raw.len() <= 32 && serde_json::to_vec(&raw)?.len() <= crate::MAX_MANIFEST_BYTES,
            "draft scene data too large"
        );
        let mut private = Private {
            fields,
            ..Default::default()
        };
        for (id, value) in raw {
            let future = ["motion", "composition", "cards", "widgets"]
                .iter()
                .any(|key| {
                    value
                        .get(key)
                        .and_then(|v| v.get("version"))
                        .and_then(Value::as_u64)
                        .is_some_and(|v| v > 1)
                });
            if template(&id).is_none()
                || future
                || value.as_object().is_some_and(|o| {
                    o.keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "composition" | "motion" | "options" | "cards" | "widgets"
                        )
                    })
                })
            {
                private.scenes.insert(id, value);
                continue;
            }
            let scene: Scene =
                serde_json::from_value(value).with_context(|| format!("scenes.{id}"))?;
            scene.prepare(&id)?;
            self.scenes_mut().insert(id, scene);
        }
        self.private = Arc::new(private);
        Ok(())
    }

    pub(super) fn copy_supported_scenes(&mut self, m: &PackManifest) {
        let Some(raw) = m
            .extra
            .get("scenes")
            .and_then(Value::as_object)
            .filter(|v| v.len() <= 32)
        else {
            return;
        };
        for (id, value) in raw {
            if template(id).is_some()
                && m.supports_surface(target(id))
                && let Ok(scene) = serde_json::from_value::<Scene>(value.clone())
                && scene.prepare(id).is_ok()
            {
                self.scenes_mut().insert(id.clone(), scene);
            }
        }
    }

    pub(super) fn export_scenes(&self, m: &mut PackManifest) -> Result<()> {
        let exclusions = self.exclusions();
        ensure!(
            exclusions.is_empty(),
            "private fields need review before export: {}",
            exclusions.join(", ")
        );
        crate::scenes::check_project(&self.scenes)?;
        let mut exported = BTreeMap::new();
        for (id, scene) in self.scenes.iter() {
            if m.supports_surface(target(id)) {
                exported.insert(id, scene);
            }
        }
        if !exported.is_empty() {
            // Serialize f32 card dimensions using their shortest decimal form before
            // widening into JSON numbers, just as the ZIP reader does.
            let value = if exported.values().any(|s| s.cards.is_some()) {
                serde_json::from_slice(&serde_json::to_vec(&exported)?)?
            } else {
                serde_json::to_value(exported)?
            };
            m.extra.insert("scenes".into(), value);
            ensure!(
                serde_json::to_vec_pretty(m)?.len() <= crate::MAX_MANIFEST_BYTES,
                "manifest too large"
            );
        }
        Ok(())
    }

    pub(super) fn scenes_bytes(&self) -> usize {
        fn size(node: &crate::scenes::Node) -> usize {
            std::mem::size_of_val(node)
                + node.id.capacity()
                + node
                    .variants
                    .iter()
                    .map(|v| std::mem::size_of_val(v) + v.name.capacity())
                    .sum::<usize>()
                + node.caption.as_ref().map_or(0, String::capacity)
                + node.component.as_ref().map_or(0, String::capacity)
                + node.children.iter().map(size).sum::<usize>()
        }
        self.scenes
            .iter()
            .map(|(id, scene)| {
                let mut bytes = id.capacity() + std::mem::size_of_val(scene);
                if let Some(doc) = &scene.composition {
                    bytes += size(&doc.root);
                    for (key, c) in &doc.components {
                        bytes += key.capacity()
                            + c.name.capacity()
                            + c.credits.capacity()
                            + c.license.capacity()
                            + size(&c.root);
                    }
                }
                if let Some(widgets) = &scene.widgets {
                    bytes += serde_json::to_vec(widgets).map_or(0, |b| b.len());
                }
                if let Some(cards) = &scene.cards {
                    bytes += serde_json::to_vec(cards).map_or(0, |b| b.len());
                }
                if let Some(motion) = &scene.motion {
                    for rule in &motion.rules {
                        bytes += std::mem::size_of_val(rule) + rule.target.capacity();
                    }
                }
                bytes
            })
            .sum()
    }
}
