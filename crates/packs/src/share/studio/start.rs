//! Start from a built-in design or the two independently resolved visual slots.
//! No inventory access, package identity, file or profile survives the snapshot.
use super::*;
use crate::{
    scenes::{Preset, Scene, target},
    surfaces::{EDITABLE, Template},
};
use irori_settings_schema::settings::{SceneChoice, SceneChoices};
use serde_json::Value;

/// Only values for the requested slot travel to the document worker.
pub struct Snapshot<T> {
    visual: Option<T>,
    enabled: Vec<(String, Value, SceneChoice)>,
}

impl<T> Snapshot<T> {
    pub fn builtin(visual: T) -> Self {
        Self {
            visual: Some(visual),
            enabled: vec![],
        }
    }

    fn capture(
        visual: T,
        surface: PackTarget,
        source: &PackManifest,
        choices: &SceneChoices,
    ) -> Self {
        if !source.supports_surface(surface) || !Design::can_copy(source) {
            return Self {
                visual: None,
                enabled: vec![],
            };
        }
        let mut result = Self::builtin(visual);
        if let Some(raw) = source
            .extra
            .get("scenes")
            .and_then(Value::as_object)
            .filter(|v| v.len() <= 32)
        {
            for &(id, _) in EDITABLE {
                if target(id) == surface
                    && let Some(pref) = choices.get(id)
                    && (pref.layout || pref.motion)
                    && let Some(value) = raw.get(id)
                {
                    result
                        .enabled
                        .push((id.into(), value.clone(), pref.clone()));
                }
            }
        }
        result
    }

    fn add_scenes(&mut self, design: &mut Design) {
        for (id, raw, choice) in self.enabled.drain(..) {
            if scenes::is_valid_v2_scene(&id, &raw) {
                if choice.layout {
                    design.preserve_v2_scene(id, raw);
                }
                continue;
            }
            let Ok(mut scene) = serde_json::from_value::<Scene>(raw) else {
                continue;
            };
            scene.options = scene.options.resolve(&choice);
            if !choice.layout {
                scene.composition = None;
                scene.widgets = None;
                scene.options.cover_right = None;
                scene.options.details = None;
                scene.options.filter_label = None;
                scene.options.caption = None;
                scene.options.row_size = None;
                scene.options.density = None;
                // A block rule cannot address an omitted composition.
                if let Some(m) = &mut scene.motion {
                    m.rules.retain(|rule| rule.target == "surface");
                }
            }
            if !choice.motion {
                scene.motion = None;
                scene.options.intensity = None;
            }
            if (scene.widgets.is_some() || scene.composition.is_some() || scene.motion.is_some())
                && scene.prepare(&id).is_ok()
            {
                design.scenes_mut().insert(id, scene);
            }
        }
    }
}

impl Snapshot<Desktop> {
    pub fn desktop(visual: Desktop, source: &PackManifest, choices: &SceneChoices) -> Self {
        Self::capture(visual, PackTarget::Desktop, source, choices)
    }
}
impl Snapshot<Screen> {
    pub fn screen(visual: Screen, source: &PackManifest, choices: &SceneChoices) -> Self {
        Self::capture(visual, PackTarget::Bigpicture, source, choices)
    }
}

impl Design {
    /// V1 extras do not declare a v2 redistribution policy.
    pub fn can_copy(source: &PackManifest) -> bool {
        source.manifest_version == 2
            && source.extra.get("allow_remix").and_then(Value::as_bool) == Some(true)
            && (source.supports_surface(PackTarget::Desktop)
                || source.supports_surface(PackTarget::Bigpicture))
    }

    /// Returns a new document and the slots that needed the built-in fallback.
    pub fn current(
        mut desktop: Snapshot<Desktop>,
        mut screen: Option<Snapshot<Screen>>,
    ) -> Result<(Self, Option<Scope>)> {
        let fallback = match (
            desktop.visual.is_none(),
            screen.as_ref().is_some_and(|s| s.visual.is_none()),
        ) {
            (true, true) => Some(Scope::Both),
            (true, false) => Some(Scope::Desktop),
            (false, true) => Some(Scope::BigScreen),
            (false, false) => None,
        };
        if fallback.is_some() {
            let base = Self::template()?.draft;
            desktop.visual.get_or_insert(base.desktop);
            if let Some(tv) = &mut screen {
                tv.visual.get_or_insert(base.screen);
            }
        }
        let visual = desktop.visual.take().context("no desktop palette")?;
        let mut design = Self::new(Draft {
            name: String::new(),
            scope: if screen.is_some() {
                Scope::Both
            } else {
                Scope::Desktop
            },

            screen: screen
                .as_mut()
                .and_then(|s| s.visual.take())
                .unwrap_or_else(|| Screen::new(visual.seed.clone())),
            desktop: visual,
        });
        desktop.add_scenes(&mut design);
        if let Some(tv) = &mut screen {
            tv.add_scenes(&mut design);
        }
        Ok((design, fallback))
    }

    /// New documents use host defaults and never inherit the author's permission.
    pub fn starter(preset: Preset) -> Result<Self> {
        let mut design = Self::template()?;
        design.draft.name.clear();
        if preset == Preset::Blank {
            design.draft.desktop = Desktop::new(design.draft.desktop.seed);
            design.draft.screen = Screen::new(design.draft.screen.seed);
        } else {
            let (page, home) = crate::regions::example_regions(preset == Preset::Compact)?;
            design.draft.desktop.game_page = Some(page);
            design.draft.screen.home = Some(home);
        }
        for &(id, template) in EDITABLE {
            let mut scene = preset.scene(template);
            if template == Template::Game && matches!(preset, Preset::Showcase | Preset::Compact) {
                scene.options.cover_right = Some(preset == Preset::Showcase);
            }
            design.scenes_mut().insert(id.into(), scene);
        }
        design.check()?;
        Ok(design)
    }
}

#[cfg(test)]
mod tests;
