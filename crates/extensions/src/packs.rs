//! Unified declarative Theme and Layout Packs (`docs/EXTENSIONS.md` Section 2).

pub mod archive;
pub mod contrast;
pub mod manifest;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

pub use archive::{
    InstalledPack, MAX_ARCHIVE_ENTRIES, MAX_ASSET_BYTES, MAX_MANIFEST_BYTES,
    MAX_PACK_UNPACKED_BYTES, install_pack_archive, uninstall_pack_dir,
};
pub use contrast::{
    WCAG_TEXT_MIN, WCAG_UI_MIN, adjust_foreground_for_contrast, contrast_ratio, parse_hex_rgb,
    validate_palette_pair,
};
pub use manifest::{
    BigPicturePackConfig, DesktopLayoutConfig, DesktopPackConfig, PackAssets, PackManifest,
    PackTarget,
};

/// Service facade managing installed declarative packs under `<data>/packs/`.
#[derive(Debug, Clone)]
pub struct PacksService {
    packs_root: PathBuf,
}

impl PacksService {
    pub fn new(packs_root: PathBuf) -> Self {
        Self { packs_root }
    }

    pub fn packs_root(&self) -> &Path {
        &self.packs_root
    }

    /// Install a `.irori-pack.zip` archive into `<packs_root>/<id>`.
    pub fn install_zip(&self, archive_path: &Path) -> Result<InstalledPack> {
        install_pack_archive(archive_path, &self.packs_root)
    }

    /// Preview the pack identity without extracting files.
    pub fn review_zip(&self, path: &Path) -> Result<PackManifest> {
        archive::preview(path)
    }

    /// A user-approved install never updates or deletes an existing pack.
    pub fn install_reviewed(&self, path: &Path, reviewed: &PackManifest) -> Result<InstalledPack> {
        archive::extract_archive(path, &self.packs_root, Some(reviewed))
    }

    /// List every valid installed pack under `packs_root`.
    pub fn list_installed(&self) -> Vec<InstalledPack> {
        let Ok(entries) = std::fs::read_dir(&self.packs_root) else {
            return Vec::new();
        };
        let mut packs = Vec::new();
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let manifest_path = dir.join("manifest.json");
            let Ok(bytes) = std::fs::read(&manifest_path) else {
                continue;
            };
            match PackManifest::parse_bytes(&bytes) {
                Ok(manifest) => packs.push(InstalledPack { manifest, dir }),
                Err(e) => tracing::warn!(
                    "ignoring invalid pack manifest {}: {e:#}",
                    manifest_path.display()
                ),
            }
        }
        packs.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        packs
    }

    /// Remove an installed pack by ID, confined strictly inside `packs_root` via `fs_guard`.
    pub fn uninstall(&self, pack_id: &str) -> Result<()> {
        if !manifest::is_valid_pack_id(pack_id) {
            bail!("invalid pack id: {pack_id}");
        }
        let target = self.packs_root.join(pack_id);
        uninstall_pack_dir(&self.packs_root, &target)
            .with_context(|| format!("uninstall pack {pack_id}"))
    }
}
