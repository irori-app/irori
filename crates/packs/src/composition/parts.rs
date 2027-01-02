//! Pinned Desktop sources. Keep file roots with their owners and never
//! add another author's assets or declarations to an exportable manifest.
use super::PackSlotKind as Slot;
use super::*;
use crate::{
    PackDiagnostic,
    scenes::{self, Compiled, Prepared},
};
use std::collections::BTreeMap;

impl Slot {
    pub fn part_index(self) -> Option<usize> {
        Self::PARTS.iter().position(|p| *p == self)
    }
}

impl PackAssetFlags {
    pub(super) fn parts_only(m: &PackManifest) -> bool {
        m.seed.is_none()
            && m.controls.is_none()
            && m.desktop.as_ref().is_none_or(|d| {
                d == &crate::manifest::DesktopPackConfig {
                    font: d.font.clone(),
                    wallpaper: d.wallpaper.clone(),
                    ..Default::default()
                }
            })
            && m.bigpicture.as_ref().is_none_or(|s| {
                s == &crate::manifest::BigPicturePackConfig {
                    font: s.font.clone(),
                    ..Default::default()
                }
            })
    }
    pub(super) fn parts(m: &PackManifest, d: &DiscoveredAssets) -> [bool; 4] {
        if !m.supports_surface(PackTarget::Desktop) {
            return [false; 4];
        }
        let desktop = m.desktop.as_ref();
        let has = |key: &str| {
            m.extra
                .get("scenes")
                .and_then(|s| s.as_object())
                .is_some_and(|map| {
                    crate::surfaces::EDITABLE.iter().any(|(id, _)| {
                        scenes::target(id) == PackTarget::Desktop
                            && map.get(*id).and_then(|v| v.get(key)).is_some()
                    })
                })
        };
        [
            desktop.is_some_and(|s| s.font.is_some())
                || !d.fonts.is_empty()
                || !m.assets.fonts.is_empty(),
            desktop.is_some_and(|s| s.wallpaper.is_some()) || d.wallpaper.is_some(),
            has("composition"),
            has("motion"),
        ]
    }
}

#[derive(Clone, Debug, Default)]
enum Source {
    #[default]
    Follow,
    Builtin,
    Package(Arc<LoadedDesktopPack>),
}

impl Source {
    fn get<'a>(&'a self, base: &'a LoadedDesktopPack) -> Option<&'a LoadedDesktopPack> {
        match self {
            Self::Follow => Some(base),
            Self::Builtin => None,
            Self::Package(p) => Some(p),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DesktopParts {
    font: Source,
    artwork: Source,
    layout: Source,
    motion: Source,
}

impl PackComposition<'_> {
    pub(super) fn mixed_desktop(&self) -> Option<LoadedDesktopPack> {
        let base = self.surface(Slot::Desktop);
        let mut loaded = BTreeMap::<&str, Arc<LoadedDesktopPack>>::new();
        let mut select = |slot: Slot| {
            if slot.explicit(&self.slots).is_none() {
                return Source::Follow;
            }
            let Some(id) = self.id(slot) else {
                return Source::Builtin;
            };
            if base.as_ref().is_some_and(|p| p.manifest.id == id) {
                return Source::Follow;
            }
            if let Some(p) = loaded.get(id) {
                return Source::Package(p.clone());
            }
            let Some(mut p) = self
                .raw(slot)
                .filter(|p| p.manifest.supports_surface(PackTarget::Desktop))
            else {
                return Source::Builtin;
            };
            self.service.resolve_options(&mut p.manifest, &self.slots);
            let p = Arc::new(p);
            loaded.insert(id, p.clone());
            Source::Package(p)
        };
        let parts = DesktopParts {
            font: select(Slot::Font),
            artwork: select(Slot::Artwork),
            layout: select(Slot::Structure),
            motion: select(Slot::Motion),
        };
        let mut pack = match base {
            Some(p) => p,
            None if loaded.is_empty() => return None,
            // Empty in-memory carrier for a built-in palette. It cannot be
            // installed. Never borrow the accent, ID or files of an overlay.
            None => LoadedDesktopPack {
                manifest: serde_json::from_str(
                    r#"{"manifest_version":2,"name":"Irori","id":"@irori","version":"0.0.0"}"#,
                )
                .ok()?,
                discovered: Default::default(),
                dir: PathBuf::new(),
                parts: None,
                is_dev: false,
            },
        };
        pack.parts = Some(Arc::new(parts));
        Some(pack)
    }
}

impl LoadedDesktopPack {
    pub fn matches_desktop(&self, prefs: &PackSlotsPrefs) -> bool {
        prefs.effective_desktop_pack() == Some(self.manifest.id.as_str())
            || (self.manifest.id == PackSlotsPrefs::BUILTIN && prefs.desktop_sources.is_some())
    }
    pub fn background_source(&self, tv: bool) -> Option<&Self> {
        match &self.parts {
            Some(parts) if !tv => parts.artwork.get(self),
            _ => Some(self),
        }
    }

    /// Return the pack providing desktop layout scenes (pinned layout part when
    /// Desktop sources are mixed, otherwise `self`).
    pub fn layout_source(&self) -> Option<&Self> {
        match &self.parts {
            Some(parts) => parts.layout.get(self),
            None => Some(self),
        }
    }
    /// Read-only comparison. Preserve linked components from the layout
    /// document, and only take compatible, resolved effects from the runtime.
    pub fn comparison_scenes(
        &self,
        target: PackTarget,
        choices: &irori_settings_schema::settings::SceneChoices,
    ) -> scenes::Project {
        let mut project = scenes::Project::default();
        let source = match self.parts.as_deref() {
            Some(parts) if target == PackTarget::Desktop => parts.layout.get(self),
            _ => Some(self),
        };
        let Some(raw) = source.and_then(|p| p.manifest.extra.get("scenes")) else {
            return project;
        };
        let actual = self.prepared_scenes();
        for (id, screen) in &actual.0 {
            if scenes::target(id) != target
                || (screen.root.is_none() && screen.v2.is_none() && screen.widgets.is_none())
            {
                continue;
            }
            let Some(choice) = choices.get(id).filter(|c| c.layout) else {
                continue;
            };
            let raw_comp = raw.get(id).and_then(|v| v.get("composition"));
            let is_v2 = raw_comp
                .and_then(|v| v.get("version"))
                .and_then(serde_json::Value::as_u64)
                == Some(u64::from(scenes::v2::COMPOSITION_VERSION_V2));
            let composition = if is_v2 {
                None
            } else {
                raw_comp
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
            };
            let composition_v2 = if is_v2 {
                raw_comp
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
            } else {
                None
            };
            if composition.is_none() && composition_v2.is_none() && screen.widgets.is_none() {
                continue;
            }
            let scene = scenes::Scene {
                widgets: screen.widgets.clone(),
                cards: screen.cards.clone(),
                composition,
                composition_v2,
                options: screen.options.resolve(choice),
                motion: if choice.motion {
                    screen.motion.clone()
                } else {
                    None
                },
            };
            if scene.prepare(id).is_ok() {
                project.insert(id.clone(), scene);
            }
        }
        project
    }

    pub fn prepared_scenes(&self) -> Arc<Compiled> {
        let mut diagnostics = Vec::new();
        let scenes = self.compiled(&mut diagnostics);
        for item in diagnostics {
            tracing::warn!(pack_id = %self.manifest.id, path = %item.field_path, message = %item.message, "ignoring scene request");
        }
        Arc::new(scenes)
    }

    pub fn font_source(&self, tv: bool) -> Option<&Self> {
        match &self.parts {
            Some(parts) if !tv => parts.font.get(self),
            _ => Some(self),
        }
    }
    pub fn typeface(&self, tv: bool) -> anyhow::Result<crate::typeface::Request> {
        let Some(p) = self.font_source(tv) else {
            return Ok(Default::default());
        };
        crate::typeface::prepare(&p.dir, &p.manifest, &p.discovered, tv)
    }
    pub fn compiled(&self, issues: &mut Vec<PackDiagnostic>) -> Compiled {
        let Some(parts) = self.parts.as_ref() else {
            return Compiled::read(&self.manifest, issues);
        };
        let structure = parts.layout.get(self);
        let effects = parts.motion.get(self);
        let mut read = |p: Option<&Self>| {
            p.map(|p| Compiled::read(&p.manifest, issues))
                .unwrap_or_default()
        };
        let mut layout = read(structure);
        if structure
            .zip(effects)
            .is_some_and(|(a, b)| std::ptr::eq(a, b))
        {
            return layout;
        }
        let mut animation = read(effects);
        for &(id, template) in crate::surfaces::EDITABLE {
            if scenes::target(id) != PackTarget::Desktop {
                continue;
            }
            let motion = animation.0.remove(id);
            if !layout.0.contains_key(id) && motion.is_none() {
                continue;
            }
            let entry = layout.0.entry(id.into()).or_insert_with(|| Prepared {
                widgets: None,
                cards: None,
                template,
                root: None,
                v2: None,
                options: Default::default(),
                motion: None,
            });
            entry.options.intensity = motion.as_ref().and_then(|m| m.options.intensity);
            entry.motion = motion.and_then(|m| m.motion).and_then(|mut m| {
                // IDs outside this composition cannot be remapped by position.
                m.rules.retain(|r| {
                    r.target == "surface"
                        || entry
                            .root
                            .as_ref()
                            .and_then(|root| root.find(&r.target))
                            .is_some_and(|node| node.receives(template, r.event))
                });
                (!m.rules.is_empty()).then_some(m)
            });
        }
        layout.0.retain(|_, item| {
            item.widgets.is_some()
                || item.root.is_some()
                || item.v2.is_some()
                || item.motion.is_some()
        });
        layout
    }
}
