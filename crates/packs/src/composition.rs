//! Resolve saved, developing and staged packs with one precedence rule.
//! No inventory scan until a consumer actually needs an installed asset.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::{
    DiscoveredAssets, PackInventory, PackManifest, PacksService, PreviewMode, validate_svg_bytes,
};
use irori_core::settings::PackSlotsPrefs;

/// One of the 6 configurable declarative pack slots in [`PackSlotsPrefs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackSlotKind {
    Primary,
    Desktop,
    BigPicture,
    Icon,
    Glyph,
    Sound,
}

impl PackSlotKind {
    pub const ALL: [Self; 6] = [
        Self::Primary,
        Self::Desktop,
        Self::BigPicture,
        Self::Icon,
        Self::Glyph,
        Self::Sound,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Desktop => "desktop",
            Self::BigPicture => "bigpicture",
            Self::Icon => "icon",
            Self::Glyph => "glyph",
            Self::Sound => "sound",
        }
    }

    /// Raw selection, including the reserved built-in marker, without fallback.
    pub fn explicit(self, prefs: &PackSlotsPrefs) -> Option<&str> {
        let raw = match self {
            Self::Primary => prefs.primary_pack.as_deref(),
            Self::Desktop => prefs.desktop_pack.as_deref(),
            Self::BigPicture => prefs.bigpicture_pack.as_deref(),
            Self::Icon => prefs.icon_pack.as_deref(),
            Self::Glyph => prefs.glyph_pack.as_deref(),
            Self::Sound => prefs.sound_pack.as_deref(),
        };
        raw.map(str::trim).filter(|s| !s.is_empty())
    }

    pub fn uses_builtin(self, prefs: &PackSlotsPrefs) -> bool {
        self.explicit(prefs) == Some(PackSlotsPrefs::BUILTIN)
    }

    /// Effective pack ID resolved for this slot (falling back to `primary_pack`
    /// for specific slots).
    pub fn effective(self, prefs: &PackSlotsPrefs) -> Option<&str> {
        match self {
            Self::Primary => self
                .explicit(prefs)
                .filter(|id| *id != PackSlotsPrefs::BUILTIN),
            Self::Desktop => prefs.effective_desktop_pack(),
            Self::BigPicture => prefs.effective_bigpicture_pack(),
            Self::Icon => prefs.effective_icon_pack(),
            Self::Glyph => prefs.effective_glyph_pack(),
            Self::Sound => prefs.effective_sound_pack(),
        }
    }

    /// True when this slot has no explicit override and inherits `primary_pack`.
    pub fn is_inherited(self, prefs: &PackSlotsPrefs) -> bool {
        self != Self::Primary && self.explicit(prefs).is_none() && self.effective(prefs).is_some()
    }

    /// Assign or clear this slot in `prefs`.
    pub fn set(self, prefs: &mut PackSlotsPrefs, pack_id: Option<String>) {
        let cleaned = pack_id
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty());
        match self {
            Self::Primary => prefs.primary_pack = cleaned,
            Self::Desktop => prefs.desktop_pack = cleaned,
            Self::BigPicture => prefs.bigpicture_pack = cleaned,
            Self::Icon => prefs.icon_pack = cleaned,
            Self::Glyph => prefs.glyph_pack = cleaned,
            Self::Sound => prefs.sound_pack = cleaned,
        }
    }
}

/// Asset capabilities discovered for an installed pack off the UI thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackAssetFlags {
    pub has_desktop_theme: bool,
    pub has_bigpicture_theme: bool,
    pub has_icons: bool,
    pub has_glyphs: bool,
    pub has_sounds: bool,
    pub has_wallpaper: bool,
    pub has_fonts: bool,
}

impl PackAssetFlags {
    pub fn from_manifest_and_assets(
        manifest: &PackManifest,
        discovered: &DiscoveredAssets,
    ) -> Self {
        Self {
            has_desktop_theme: manifest.seed.is_some() || manifest.desktop.is_some(),
            has_bigpicture_theme: manifest.seed.is_some() || manifest.bigpicture.is_some(),
            has_icons: !discovered.icons.is_empty(),
            has_glyphs: discovered.has_glyphs(),
            has_sounds: discovered.sounds.has_any(),
            has_wallpaper: discovered.wallpaper.is_some(),
            has_fonts: !discovered.fonts.is_empty() || !manifest.assets.fonts.is_empty(),
        }
    }

    /// Whether a pack with these asset flags is compatible with `slot`.
    pub fn supports_slot(&self, slot: PackSlotKind) -> bool {
        match slot {
            PackSlotKind::Primary => true,
            PackSlotKind::Desktop => self.has_desktop_theme || self.has_wallpaper || self.has_fonts,
            PackSlotKind::BigPicture => {
                self.has_bigpicture_theme || self.has_wallpaper || self.has_fonts
            }
            PackSlotKind::Icon => self.has_icons,
            PackSlotKind::Glyph => self.has_glyphs,
            PackSlotKind::Sound => self.has_sounds,
        }
    }
}

/// Loaded desktop pack manifest and folder-convention assets ready for resolution.
#[derive(Debug, Clone)]
pub struct LoadedDesktopPack {
    pub dir: PathBuf,
    pub manifest: PackManifest,
    pub discovered: DiscoveredAssets,
    pub is_dev: bool,
}

/// A/B switches share an epoch. Each new preview gets its own, including
/// repeated previews of the same id and version. No manifest clone on paint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PreviewStamp {
    #[default]
    Saved,
    Dev(u64),
    Palette(u64),
    Trial(u64, crate::TrialCompareView),
}
impl PacksService {
    pub fn preview_stamp(&self) -> PreviewStamp {
        let Ok(mode) = self.preview.read() else {
            return PreviewStamp::Saved;
        };
        let epoch = self
            .inventory
            .preview_generation
            .load(std::sync::atomic::Ordering::Acquire);
        match &*mode {
            PreviewMode::None => PreviewStamp::Saved,
            PreviewMode::DevWatch(_) => PreviewStamp::Dev(epoch),
            PreviewMode::SeedPeek(_) => PreviewStamp::Palette(epoch),
            PreviewMode::ActiveTrial(trial) => PreviewStamp::Trial(epoch, trial.compare_view),
        }
    }
}

pub struct PackComposition<'a> {
    service: &'a PacksService,
    slots: PackSlotsPrefs,
    temporary: Option<LoadedDesktopPack>,
    inventory: OnceLock<Arc<PackInventory>>,
}

impl<'a> PackComposition<'a> {
    pub fn saved(service: &'a PacksService, slots: &PackSlotsPrefs) -> Self {
        Self {
            service,
            slots: slots.clone(),
            temporary: None,
            inventory: OnceLock::new(),
        }
    }

    /// A full preview substitutes only the primary slot. Pins survive Keep.
    /// Peeking at a palette never changes asset selection.
    pub fn active(service: &'a PacksService, slots: &PackSlotsPrefs) -> Self {
        Self::resolve(service, slots, false)
    }

    /// Preload both sides of a comparison, even if Original is visible.
    pub fn candidate(service: &'a PacksService, slots: &PackSlotsPrefs) -> Self {
        Self::resolve(service, slots, true)
    }

    fn resolve(service: &'a PacksService, slots: &PackSlotsPrefs, candidate: bool) -> Self {
        let mut view = Self::saved(service, slots);
        let (id, dir, manifest, discovered) = match service.preview_mode() {
            PreviewMode::DevWatch(dev) => (dev.pack_id, dev.dir, dev.manifest, dev.discovered),
            PreviewMode::ActiveTrial(session) if candidate || !session.is_showing_original() => (
                session.pack_id,
                session.trial_dir,
                session.manifest,
                session.discovered,
            ),
            _ => return view,
        };
        view.slots.primary_pack = Some(id);
        view.temporary = Some(LoadedDesktopPack {
            dir,
            manifest,
            discovered,
            is_dev: true,
        });
        view
    }

    /// Prepare a consistent desktop and icon pair on the loading worker.
    pub fn desktop_assets(
        &self,
        load_pack_icons: fn(&Path, &DiscoveredAssets) -> IconOverlayStore,
    ) -> (Option<LoadedDesktopPack>, Option<IconOverlayStore>) {
        let desktop = self.get(PackSlotKind::Desktop);
        let custom;
        let icons = if self.id(PackSlotKind::Icon) == self.id(PackSlotKind::Desktop) {
            desktop.as_ref()
        } else {
            custom = self.get(PackSlotKind::Icon);
            custom.as_ref()
        }
        .filter(|p| !p.discovered.icons.is_empty())
        .map(|p| load_pack_icons(&p.dir, &p.discovered));
        (desktop, icons)
    }

    pub fn id(&self, slot: PackSlotKind) -> Option<&str> {
        slot.effective(&self.slots)
    }

    pub fn inventory(&self) -> &PackInventory {
        self.inventory.get_or_init(|| self.service.inventory())
    }

    /// Worker-side resolution. A visual slot uses a private copy of the
    /// manifest. Resource-only slots never touch option files.
    pub fn get(&self, slot: PackSlotKind) -> Option<LoadedDesktopPack> {
        let mut pack = self.raw(slot)?;
        if matches!(slot, PackSlotKind::Desktop | PackSlotKind::BigPicture) {
            self.service.resolve_options(&mut pack.manifest);
        }
        Some(pack)
    }

    fn raw(&self, slot: PackSlotKind) -> Option<LoadedDesktopPack> {
        let id = self.id(slot)?;
        if let Some(pack) = &self.temporary
            && pack.manifest.id == id
        {
            return Some(pack.clone());
        }
        let inventory = self.inventory();
        let entry = inventory.get(id)?;
        Some(LoadedDesktopPack {
            dir: entry.dir.clone(),
            manifest: entry.manifest.clone(),
            discovered: inventory.assets(id)?.clone(),
            is_dev: false,
        })
    }
}

/// Shared, immutable on A/B swaps. Only validated bytes reach the asset source.
#[derive(Debug, Default, Clone)]
pub struct IconOverlayStore {
    pub source: PathBuf,
    overrides: Arc<HashMap<String, Vec<u8>>>,
}

impl IconOverlayStore {
    pub fn is_empty(&self) -> bool {
        self.overrides.is_empty()
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.overrides.get(path).map(Vec::as_slice)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn insert_svg(
        &mut self,
        path: impl Into<String>,
        svg_bytes: Vec<u8>,
    ) -> anyhow::Result<()> {
        validate_svg_bytes(&svg_bytes)?;
        Arc::make_mut(&mut self.overrides).insert(path.into(), svg_bytes);
        Ok(())
    }

    /// Load and validate all conventional icon SVGs discovered in `pack_dir`.
    pub fn load(
        pack_dir: &Path,
        discovered: &DiscoveredAssets,
        normalize_store: impl Fn(&str) -> Option<&'static str>,
    ) -> Self {
        let mut store = Self {
            source: pack_dir.to_path_buf(),
            ..Self::default()
        };
        for (prefix, map, norm_store) in [
            ("icons/", &discovered.icons.lucide, false),
            ("icons/stores/", &discovered.icons.stores, true),
            ("icons/systems/", &discovered.icons.systems, false),
            ("icons/brand/", &discovered.icons.brand, false),
        ] {
            for (id, rel) in map {
                let stem = if norm_store {
                    normalize_store(id).unwrap_or(id)
                } else {
                    id.as_str()
                };
                let full = pack_dir.join(rel);
                if let Err(e) =
                    crate::validate::read_bounded_no_symlink(&full, crate::MAX_SVG_BYTES)
                        .and_then(|b| store.insert_svg(format!("{prefix}{stem}.svg"), b))
                {
                    tracing::warn!("skipping pack icon {}: {e:#}", full.display());
                }
            }
        }
        store
    }
}
