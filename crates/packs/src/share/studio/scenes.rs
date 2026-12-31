//! Private project data never crosses the public review boundary by accident.
use super::*;
use crate::scenes::{Scene, target};
use crate::surfaces::template;
use serde::Deserialize as _;
use serde_json::Value;
use std::sync::Arc;

/// Returns true when `value` is a valid `composition.version: 2` scene for `id`.
pub(super) fn is_valid_v2_scene(id: &str, value: &Value) -> bool {
    let Some(tmpl) = template(id) else {
        return false;
    };
    let Some(comp) = value.get("composition") else {
        return false;
    };
    if comp.get("version").and_then(Value::as_u64) != Some(2) {
        return false;
    }
    irori_pack_scenes::v2::CompositionV2::deserialize(comp)
        .ok()
        .and_then(|doc| doc.compile(tmpl).ok())
        .is_some()
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Private {
    pub(super) fields: BTreeMap<String, Value>,
    scenes: BTreeMap<String, Value>,
}

impl Design {
    pub fn scenes_mut(&mut self) -> &mut crate::scenes::Project {
        Arc::make_mut(&mut self.scenes)
    }

    /// True when this design preserves one or more `composition.version: 2` scenes.
    pub fn has_v2_scenes(&self) -> bool {
        !self.preserved_v2.is_empty()
    }

    /// Sorted scene IDs of preserved `composition.version: 2` layouts.
    pub fn v2_scene_ids(&self) -> Vec<&str> {
        self.preserved_v2.keys().map(String::as_str).collect()
    }

    pub(super) fn preserve_v2_scene(&mut self, id: String, value: Value) {
        Arc::make_mut(&mut self.preserved_v2).insert(id, value);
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
        for (id, value) in self.preserved_v2.iter() {
            scenes.insert(id.clone(), value.clone());
        }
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
        let mut preserved_v2 = BTreeMap::new();
        for (id, value) in raw {
            if is_valid_v2_scene(&id, &value) {
                preserved_v2.insert(id, value);
                continue;
            }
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
        self.preserved_v2 = Arc::new(preserved_v2);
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
            if template(id).is_some() && m.supports_surface(target(id)) {
                if is_valid_v2_scene(id, value) {
                    self.preserve_v2_scene(id.clone(), value.clone());
                } else if let Ok(scene) = serde_json::from_value::<Scene>(value.clone())
                    && scene.prepare(id).is_ok()
                {
                    self.scenes_mut().insert(id.clone(), scene);
                }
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
        let mut exported: BTreeMap<String, Value> = BTreeMap::new();
        for (id, value) in self.preserved_v2.iter() {
            if m.supports_surface(target(id)) {
                exported.insert(id.clone(), value.clone());
            }
        }
        for (id, scene) in self.scenes.iter() {
            if m.supports_surface(target(id)) && !exported.contains_key(id) {
                // Serialize f32 card dimensions using their shortest decimal form before
                // widening into JSON numbers, just as the ZIP reader does.
                let val = if scene.cards.is_some() {
                    serde_json::from_slice(&serde_json::to_vec(scene)?)?
                } else {
                    serde_json::to_value(scene)?
                };
                exported.insert(id.clone(), val);
            }
        }
        if !exported.is_empty() {
            m.extra.insert(
                "scenes".into(),
                Value::Object(exported.into_iter().collect()),
            );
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
