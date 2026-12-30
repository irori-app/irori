//! An offline recipe, never a serialization of UiPrefs or ThemeProfile.
//! No filenames, profile names, media, account data or commands. Every
//! reference resolves against the local inventory, never the network.
mod source;
use crate::{
    PacksService, composition::PackSlotKind as Slot, home::PRESETS,
    validate::read_bounded_no_symlink,
};
use anyhow::{Context as _, Result, ensure};
use irori_settings_schema::settings::{
    CoverCorners, CoverFit, CoverHover, CoverShape, Density, PackLayoutPrefs, PackSlotsPrefs,
    SceneChoices, ThemePreference, ThemeProfile, UiPrefs,
};
use serde::{Deserialize, Serialize};
use source::Source;
use std::{collections::BTreeMap, path::Path};

const LIMIT: usize = 96 * 1024;
const BUILTIN: &str = PackSlotsPrefs::BUILTIN;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    version: u8,
    sources: Vec<Source>,
    // null inherits. Zero forces built-in. Other indices are one-based.
    slots: Vec<Option<u8>>,
    layout: PackLayoutPrefs,
    scenes: SceneChoices,
    theme: ThemePreference,
    accent: Option<u32>,
    density: Density,
    corners: CoverCorners,
    hover: CoverHover,
    fit: CoverFit,
    shape: CoverShape,
    screen_layout: Option<u8>,
    screen_accent: Option<u32>,
    excluded_slots: Vec<bool>,
    excluded_variants: usize,
}

/// Only reviewed references can be used. Missing or different releases become
/// explicit local fallbacks, so installing a pack later cannot change the copy.
#[derive(Clone)]
pub struct Item {
    pub id: String,
    pub version: String,
    pub license: Option<String>,
    pub bytes: u64,
    pub available: bool,
}

pub struct Review {
    pub sources: Vec<Item>,
    pub excluded: usize,
    pub excluded_slots: Vec<Slot>,
    pub bytes: usize,
    pub inventory: u64,
    pub profile: ThemeProfile,
    data: Option<Vec<u8>>,
}

fn rgb(s: &str) -> Option<u32> {
    let raw = s.strip_prefix('#')?;
    (raw.len() == 6 && raw.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(raw, 16).ok())
        .flatten()
}

fn color(value: Option<u32>) -> Result<String> {
    ensure!(value.is_none_or(|c| c <= 0xff_ffff), "invalid RGB color");
    Ok(value.map(|c| format!("#{c:06x}")).unwrap_or_default())
}

impl Recipe {
    fn capture(service: &PacksService, look: &ThemeProfile, editable: &[&str]) -> Result<Self> {
        let inventory = service.inventory();
        let mut sources = Vec::<Source>::new();
        let extended = look.slots.desktop_sources.is_some();
        let n = if extended {
            Slot::ALL.len()
        } else {
            Slot::BASE
        };
        let mut slots = vec![None; n];
        let mut excluded_variants = 0;
        let mut excluded_slots = vec![false; n];
        for (i, slot) in Slot::ALL.into_iter().take(n).enumerate() {
            let Some(id) = slot.explicit(&look.slots) else {
                continue;
            };
            slots[i] = Some(0);
            if id == BUILTIN {
                continue;
            }
            let Some(pack) = inventory
                .get(id)
                .filter(|pack| Source::allowed(&pack.manifest))
            else {
                excluded_slots[i] = true;
                continue;
            };
            let index = if let Some(pos) = sources.iter().position(|s| s.id == id) {
                pos
            } else {
                sources.push(Source::capture(service, pack, &look.slots)?);
                sources.len() - 1
            };
            slots[i] = Some((index + 1) as u8);
        }
        let mut scenes = SceneChoices::default();
        for id in editable {
            if let Some(c) = look.scenes.get(id) {
                scenes.update(id, |out| {
                    *out = c.clone();
                    // Unregistered custom variant names are private to a project.
                    out.variant = None;
                });
                excluded_variants += usize::from(c.variant.is_some());
            }
        }
        let screen_layout = PRESETS
            .iter()
            .position(|&s| s == look.screen_layout)
            .map(|i| i as u8);
        Ok(Self {
            version: if extended { 2 } else { 1 },
            sources,
            slots,
            layout: look.layout,
            scenes,
            theme: look.theme,
            accent: rgb(&look.accent),
            density: look.density,
            corners: look.corners,
            hover: look.hover,
            fit: look.fit,
            shape: look.shape,
            screen_layout,
            screen_accent: rgb(&look.screen_accent),
            excluded_slots,
            excluded_variants,
        })
    }

    fn review(self, service: &PacksService, editable: &[&str], bytes: usize) -> Result<Review> {
        ensure!(
            matches!(self.version, 1 | 2)
                && self.slots.len()
                    == if self.version == 1 {
                        Slot::BASE
                    } else {
                        Slot::ALL.len()
                    }
                && self.excluded_slots.len() == self.slots.len()
                && self.sources.len() <= self.slots.len()
                && self.excluded_variants <= 64,
            "unsupported profile"
        );
        let inventory = service.inventory();
        let mut profile = ThemeProfile::capture(String::new(), &UiPrefs::default());
        let mut excluded_slots = Vec::new();
        for (i, slot) in Slot::ALL.into_iter().take(self.slots.len()).enumerate() {
            if self.excluded_slots[i] {
                ensure!(self.slots[i] == Some(0), "inconsistent excluded source");
                excluded_slots.push(slot);
            }
        }
        let mut ids = BTreeMap::new();
        let mut sources = Vec::new();
        for (i, source) in self.sources.iter().enumerate() {
            ensure!(
                self.slots.contains(&Some((i + 1) as u8)) && ids.insert(&source.id, i).is_none(),
                "unused or duplicate reference"
            );
            sources.push(source.resolve(&inventory, &mut profile.slots)?);
        }
        for (slot, entry) in Slot::ALL.into_iter().zip(self.slots) {
            let id = match entry {
                None => None,
                Some(0) => Some(BUILTIN),
                Some(n) => {
                    let reference = sources
                        .get(usize::from(n) - 1)
                        .context("invalid slot reference")?;
                    Some(if reference.available {
                        reference.id.as_str()
                    } else {
                        BUILTIN
                    })
                }
            };
            slot.set(&mut profile.slots, id.map(str::to_owned));
        }
        let mut scenes = SceneChoices::default();
        for id in editable {
            if let Some(c) = self.scenes.get(id) {
                ensure!(c.variant.is_none(), "unexpected local variant");
                scenes.update(id, |v| *v = c.clone());
            }
        }
        ensure!(scenes == self.scenes, "unknown or protected screen");
        profile.scenes = scenes;
        profile.layout = self.layout;
        profile.theme = self.theme;
        profile.accent = color(self.accent)?;
        profile.density = self.density;
        profile.corners = self.corners;
        profile.hover = self.hover;
        profile.fit = self.fit;
        profile.shape = self.shape;
        if let Some(i) = self.screen_layout {
            profile.screen_layout = PRESETS
                .get(usize::from(i))
                .context("unknown layout")?
                .to_string();
        }
        profile.screen_accent = color(self.screen_accent)?;
        Ok(Review {
            sources,
            profile,
            excluded: self.excluded_variants + excluded_slots.len(),
            excluded_slots,
            bytes,
            inventory: inventory.revision(),
            data: None,
        })
    }
}

impl Review {
    pub fn export(service: &PacksService, look: &ThemeProfile, editable: &[&str]) -> Result<Self> {
        let revision = service.inventory_revision();
        let recipe = Recipe::capture(service, look, editable)?;
        let data = serde_json::to_vec_pretty(&recipe)?;
        let mut review = Self::decode(service, &data, editable)?;
        ensure!(
            review.inventory == revision && review.sources.iter().all(|s| s.available),
            "pack inventory changed"
        );
        review.data = Some(data);
        Ok(review)
    }

    fn decode(service: &PacksService, data: &[u8], editable: &[&str]) -> Result<Self> {
        ensure!(data.len() <= LIMIT, "profile exceeds 96 KiB");
        let recipe: Recipe = serde_json::from_slice(data)?;
        // Reject extra members even inside forgiving local settings readers.
        ensure!(
            serde_json::to_value(&recipe)? == serde_json::from_slice::<serde_json::Value>(data)?,
            "unknown or invalid profile field"
        );
        recipe.review(service, editable, data.len())
    }

    pub fn open(service: &PacksService, path: &Path, editable: &[&str]) -> Result<Self> {
        Self::decode(service, &read_bounded_no_symlink(path, LIMIT)?, editable)
    }

    pub fn can_save(&self) -> bool {
        self.data.is_some()
    }

    pub fn save_new(&self, path: &Path) -> Result<()> {
        let data = self
            .data
            .as_deref()
            .context("review the export before saving")?;
        super::transfer::save_new(path, data)
    }
}

#[cfg(test)]
mod tests;
