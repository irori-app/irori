//! Resolve saved, developing and staged packs with one precedence rule.
//! No inventory scan until a consumer actually needs an installed asset.

pub(crate) mod external;
mod parts;
pub use parts::DesktopParts;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::{
    DiscoveredAssets, PackInventory, PackManifest, PackTarget, PacksService, PreviewMode,
    WallpaperSpec, validate_svg_bytes,
};
use irori_settings_schema::settings::PackSlotsPrefs;

/// One of the configurable declarative pack slots in [`PackSlotsPrefs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackSlotKind {
    Primary,
    Desktop,
    BigPicture,
    Icon,
    Glyph,
    Sound,
    Font,
    Artwork,
    Structure,
    Motion,
}

impl PackSlotKind {
    /// The first six positions are the stable v1 portable profile order.
    pub const BASE: usize = 6;
    pub const PARTS: [Self; 4] = [Self::Font, Self::Artwork, Self::Structure, Self::Motion];
    pub const ALL: [Self; Self::BASE + Self::PARTS.len()] = [
        Self::Primary,
        Self::Desktop,
        Self::BigPicture,
        Self::Icon,
        Self::Glyph,
        Self::Sound,
        Self::Font,
        Self::Artwork,
        Self::Structure,
        Self::Motion,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Desktop => "desktop",
            Self::BigPicture => "bigpicture",
            Self::Icon => "icon",
            Self::Glyph => "glyph",
            Self::Sound => "sound",
            Self::Font => "font",
            Self::Artwork => "artwork",
            Self::Structure => "structure",
            Self::Motion => "motion",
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
            part => prefs.desktop_sources.as_ref()?[part.part_index()?].as_deref(),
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
            part => part
                .explicit(prefs)
                .or_else(|| prefs.effective_desktop_pack())
                .filter(|id| *id != PackSlotsPrefs::BUILTIN),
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
            part => {
                if let Some(index) = part.part_index() {
                    let parts =
                        Arc::make_mut(prefs.desktop_sources.get_or_insert_with(Default::default));
                    parts[index] = cleaned;
                    if parts.iter().all(Option::is_none) {
                        prefs.desktop_sources = None;
                    }
                }
            }
        }
    }
}

/// Applying a single-surface theme preserves a previously inherited palette
/// on the other surface. Explicit pins always win, including built-in choices.
#[derive(Clone)]
pub struct PrimarySelection {
    id: String,
    preserve: Option<PackSlotKind>,
}

impl PrimarySelection {
    pub fn new(m: &PackManifest) -> Self {
        let preserve = if !m.supports_surface(PackTarget::Desktop) {
            Some(PackSlotKind::Desktop)
        } else if !m.supports_surface(PackTarget::Bigpicture) {
            Some(PackSlotKind::BigPicture)
        } else {
            None
        };
        Self {
            id: m.id.clone(),
            preserve,
        }
    }

    pub fn apply(&self, slots: &mut PackSlotsPrefs) {
        if let Some(slot) = self.preserve
            && slot.is_inherited(slots)
            && let Some(old) = slot.effective(slots)
            && old != self.id
        {
            slot.set(slots, Some(old.to_owned()));
        }
        slots.primary_pack = Some(self.id.clone());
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
    pub desktop_parts: [bool; 4],
    pub parts_only: bool,
}

impl PackAssetFlags {
    pub fn from_manifest_and_assets(
        manifest: &PackManifest,
        discovered: &DiscoveredAssets,
    ) -> Self {
        let has_wallpaper = discovered.wallpaper.is_some();
        let has_fonts = !discovered.fonts.is_empty() || !manifest.assets.fonts.is_empty();
        let shared = has_wallpaper || has_fonts || manifest.seed.is_some();
        // Only files and the seed can be shared implicitly. A built-in
        // typeface or a gradient is a real choice on its declared target.
        let desktop = manifest
            .desktop
            .as_ref()
            .filter(|_| manifest.supports_surface(PackTarget::Desktop));
        let tv = manifest
            .bigpicture
            .as_ref()
            .filter(|_| manifest.supports_surface(PackTarget::Bigpicture));
        let has_fonts = has_fonts
            || desktop.is_some_and(|d| d.font.is_some())
            || tv.is_some_and(|d| d.font.is_some());
        let has_wallpaper = has_wallpaper
            || desktop.is_some_and(|d| d.wallpaper.is_some())
            || tv.is_some_and(|d| d.background.is_some());
        let scenes = |surface| {
            manifest
                .extra
                .get("scenes")
                .and_then(serde_json::Value::as_object)
                .is_some_and(|v| {
                    crate::surfaces::EDITABLE
                        .iter()
                        .any(|(id, _)| crate::scenes::target(id) == surface && v.contains_key(*id))
                })
        };
        Self {
            has_desktop_theme: manifest.supports_surface(PackTarget::Desktop)
                && (shared || manifest.desktop.is_some() || scenes(PackTarget::Desktop)),
            has_bigpicture_theme: manifest.supports_surface(PackTarget::Bigpicture)
                && (shared || manifest.bigpicture.is_some() || scenes(PackTarget::Bigpicture)),
            has_icons: !discovered.icons.is_empty(),
            has_glyphs: discovered.has_glyphs(),
            has_sounds: discovered.sounds.has_any(),
            has_wallpaper,
            has_fonts,
            desktop_parts: Self::parts(manifest, discovered),
            parts_only: Self::parts_only(manifest),
        }
    }

    /// Whether a pack with these asset flags is compatible with `slot`.
    pub fn supports_slot(&self, slot: PackSlotKind) -> bool {
        match slot {
            PackSlotKind::Primary => true,
            PackSlotKind::Desktop => self.has_desktop_theme,
            PackSlotKind::BigPicture => self.has_bigpicture_theme,
            PackSlotKind::Icon => self.has_icons,
            PackSlotKind::Glyph => self.has_glyphs,
            PackSlotKind::Sound => self.has_sounds,
            part => part.part_index().is_some_and(|i| self.desktop_parts[i]),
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
    pub parts: Option<Arc<DesktopParts>>,
}

impl LoadedDesktopPack {
    /// Keep the preview resolver and the actual texture loader in agreement.
    /// A discovered image belongs to Desktop alone and only fills an empty slot.
    pub fn wallpaper(&self, tv: bool) -> Option<Cow<'_, WallpaperSpec>> {
        if tv {
            return self
                .manifest
                .bigpicture
                .as_ref()?
                .background
                .as_ref()
                .map(Cow::Borrowed);
        }
        if let Some(spec) = self
            .manifest
            .desktop
            .as_ref()
            .and_then(|d| d.wallpaper.as_ref())
        {
            return Some(Cow::Borrowed(spec));
        }
        let path = self.discovered.wallpaper.as_ref()?.to_str()?.into();
        Some(Cow::Owned(WallpaperSpec::Image {
            path,
            fit: None,
            blur_px: None,
            opacity: None,
            dim: None,
        }))
    }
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
        debug_assert_eq!(manifest.id, id);
        PrimarySelection::new(&manifest).apply(&mut view.slots);
        view.temporary = Some(LoadedDesktopPack {
            dir,
            manifest,
            discovered,
            parts: None,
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
        let icons =
            if desktop.is_some() && self.id(PackSlotKind::Icon) == self.id(PackSlotKind::Desktop) {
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

    /// Worker-side resolution of the active pack's author option values
    /// (defaults + saved global choices + profile overrides) for v2 scenes.
    pub fn resolved_options_for(
        &self,
        pack: &LoadedDesktopPack,
    ) -> Option<Arc<std::collections::BTreeMap<String, serde_json::Value>>> {
        let source = pack.layout_source()?;
        self.service.resolved_options(&source.manifest, &self.slots)
    }

    /// Worker-side resolution. A visual slot uses a private copy of the
    /// manifest. Resource-only slots never touch option files.
    pub fn get(&self, slot: PackSlotKind) -> Option<LoadedDesktopPack> {
        if slot == PackSlotKind::Desktop && self.slots.desktop_sources.is_some() {
            return self.mixed_desktop();
        }
        self.surface(slot)
    }

    fn surface(&self, slot: PackSlotKind) -> Option<LoadedDesktopPack> {
        let mut pack = self.raw(slot)?;
        let surface = match slot {
            PackSlotKind::Desktop => PackTarget::Desktop,
            PackSlotKind::BigPicture => PackTarget::Bigpicture,
            _ => return Some(pack),
        };
        if !pack.manifest.supports_surface(surface) {
            return None;
        }
        if let Some(path) = external::path(&pack.manifest, surface) {
            let seed = if pack.is_dev {
                external::load(&pack.dir, path)
            } else {
                self.inventory()
                    .external_seed(&pack.manifest.id, surface)
                    .cloned()
            };
            match surface {
                PackTarget::Desktop => pack.manifest.seed = seed,
                PackTarget::Bigpicture => pack.manifest.bigpicture.as_mut()?.seed = seed,
            }
        }
        self.service
            .resolve_options(&mut pack.manifest, &self.slots);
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
            parts: None,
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

#[cfg(test)]
mod surface_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn declared_resources_count_without_crossing_targets() {
        for (source, font, wallpaper, tv) in [
            (
                include_str!("../examples/resources/font/manifest.json"),
                true,
                false,
                true,
            ),
            (
                include_str!("../examples/resources/wallpaper/manifest.json"),
                false,
                true,
                false,
            ),
            (
                include_str!("../examples/resources/motion/manifest.json"),
                false,
                false,
                false,
            ),
        ] {
            let m = PackManifest::parse_bytes(source.as_bytes()).unwrap();
            let flags = PackAssetFlags::from_manifest_and_assets(&m, &DiscoveredAssets::default());
            assert_eq!((flags.has_fonts, flags.has_wallpaper), (font, wallpaper));
            assert!(flags.has_desktop_theme);
            assert_eq!(flags.has_bigpicture_theme, tv);
        }
    }

    #[test]
    fn v2_targets_limit_theme_and_shared_media_but_keep_independent_resources() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("example.tv");
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        std::fs::write(dir.join("icons/play.svg"), "<svg/>").unwrap();
        let mut manifest = json!({
            "manifest_version":2, "name":"Screen", "version":"1.0.0", "id":"example.tv",
            "seed":{"background":"#101010","surface":"#212121","foreground":"#ffffff","accent":"#ffaa55"}
        });
        let assets = DiscoveredAssets::from_relative_paths([
            Path::new("wallpaper.png"),
            Path::new("icons/play.svg"),
        ]);
        for (target, allowed, other) in [
            ("desktop", PackSlotKind::Desktop, PackSlotKind::BigPicture),
            (
                "bigpicture",
                PackSlotKind::BigPicture,
                PackSlotKind::Desktop,
            ),
        ] {
            manifest["targets"] = json!([target]);
            std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
            let svc = PacksService::new(root.path().to_owned());
            let mut slots = PackSlotsPrefs {
                primary_pack: Some("example.tv".into()),
                ..Default::default()
            };
            let view = PackComposition::saved(&svc, &slots);
            let m = view.get(allowed).unwrap().manifest;
            assert!(view.get(other).is_none());
            assert!(view.get(PackSlotKind::Icon).is_some());
            let flags = PackAssetFlags::from_manifest_and_assets(&m, &assets);
            assert!(flags.supports_slot(allowed) && flags.supports_slot(PackSlotKind::Icon));
            assert!(!flags.supports_slot(other));
            slots.primary_pack = Some("example.old".into());
            let selection = PrimarySelection::new(&m);
            selection.apply(&mut slots);
            assert_eq!(allowed.effective(&slots), Some("example.tv"));
            assert_eq!(other.effective(&slots), Some("example.old"));
            other.set(&mut slots, Some(PackSlotsPrefs::BUILTIN.into()));
            selection.apply(&mut slots);
            assert!(other.uses_builtin(&slots));
            let mut legacy = m;
            legacy.manifest_version = 1;
            assert!(legacy.supports_surface(PackTarget::Desktop));
            assert!(legacy.supports_surface(PackTarget::Bigpicture));
        }
    }
}

#[cfg(test)]
mod legacy_tests;
