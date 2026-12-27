//! Unified declarative Theme and Layout Packs (`docs/EXTENSIONS.md` Section 2).

pub mod archive;
pub mod contrast;
pub mod manifest;

use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

pub use archive::{
    InstalledPack, MAX_ARCHIVE_ENTRIES, MAX_ASSET_BYTES, MAX_DECOMPRESSION_RATIO,
    MAX_MANIFEST_BYTES, MAX_PACK_UNPACKED_BYTES, RATIO_CHECK_FLOOR_BYTES, install_pack_archive,
    uninstall_pack_dir,
};
pub use contrast::{
    WCAG_TEXT_MIN, WCAG_UI_MIN, adjust_foreground_for_contrast, composite_over, contrast_ratio,
    parse_hex_rgb, parse_hex_rgba, validate_palette_pair,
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
    ///
    /// Rejects symlinked pack roots, pack directories, and manifest files via
    /// `symlink_metadata`, bounds manifest reads, and enforces `manifest.id == dir_name`.
    pub fn list_installed(&self) -> Vec<InstalledPack> {
        let Ok(root_meta) = std::fs::symlink_metadata(&self.packs_root) else {
            return Vec::new();
        };
        if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
            tracing::warn!(
                "ignoring symlinked or non-directory packs root {}",
                self.packs_root.display()
            );
            return Vec::new();
        }
        let Ok(entries) = std::fs::read_dir(&self.packs_root) else {
            return Vec::new();
        };
        let mut packs = Vec::new();
        for entry in entries.flatten() {
            let dir = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&dir) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                tracing::warn!("ignoring symlinked pack directory {}", dir.display());
                continue;
            }
            if !meta.file_type().is_dir() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(dir_name) = file_name.to_str() else {
                tracing::warn!("ignoring non-UTF-8 pack directory {}", dir.display());
                continue;
            };
            if dir_name.starts_with('.') {
                continue;
            }
            let manifest_path = dir.join("manifest.json");
            let Ok(manifest_meta) = std::fs::symlink_metadata(&manifest_path) else {
                continue;
            };
            if manifest_meta.file_type().is_symlink() || !manifest_meta.file_type().is_file() {
                tracing::warn!(
                    "ignoring symlinked or non-file pack manifest {}",
                    manifest_path.display()
                );
                continue;
            }
            let Ok(file) = std::fs::File::open(&manifest_path) else {
                continue;
            };
            let mut bytes = Vec::new();
            let limit = (MAX_MANIFEST_BYTES as u64).saturating_add(1);
            if file.take(limit).read_to_end(&mut bytes).is_err() {
                continue;
            }
            match PackManifest::parse_bytes(&bytes) {
                Ok(manifest) if manifest.id == dir_name => {
                    packs.push(InstalledPack { manifest, dir });
                }
                Ok(manifest) => tracing::warn!(
                    "ignoring pack in {} because manifest id `{}` does not match directory name `{dir_name}`",
                    dir.display(),
                    manifest.id
                ),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn write_manifest(dir: &Path, id: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let json = format!(
            r#"{{
                "manifest_version": 1,
                "id": "{id}",
                "name": "Pack {id}",
                "version": "1.0.0",
                "targets": ["desktop"]
            }}"#
        );
        std::fs::write(dir.join("manifest.json"), json).unwrap();
    }

    #[test]
    fn list_installed_rejects_mismatched_dir_name_and_staging_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");
        write_manifest(&packs_root.join("community.good"), "community.good");
        write_manifest(&packs_root.join("spoofed.dir"), "community.spoofed");
        write_manifest(
            &packs_root.join(".staging-community.good-1234"),
            "community.good",
        );

        let svc = PacksService::new(packs_root);
        let listed = svc.list_installed();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].manifest.id, "community.good");
    }

    #[cfg(unix)]
    #[test]
    fn list_installed_rejects_symlinks_for_pack_dir_manifest_and_root() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");
        let outside = tmp.path().join("outside");
        write_manifest(&outside.join("community.linked"), "community.linked");
        write_manifest(&packs_root.join("community.valid"), "community.valid");

        // Symlinked pack directory must be ignored.
        std::os::unix::fs::symlink(
            outside.join("community.linked"),
            packs_root.join("community.linked"),
        )
        .unwrap();

        // Real directory with symlinked manifest.json must be ignored.
        let sym_manifest_dir = packs_root.join("community.symmanifest");
        std::fs::create_dir_all(&sym_manifest_dir).unwrap();
        write_manifest(&outside.join("target"), "community.symmanifest");
        std::os::unix::fs::symlink(
            outside.join("target/manifest.json"),
            sym_manifest_dir.join("manifest.json"),
        )
        .unwrap();

        let svc = PacksService::new(packs_root.clone());
        let listed = svc.list_installed();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].manifest.id, "community.valid");

        // Symlinked packs_root itself must yield an empty list.
        let linked_root = tmp.path().join("linked-packs");
        std::os::unix::fs::symlink(&packs_root, &linked_root).unwrap();
        assert!(PacksService::new(linked_root).list_installed().is_empty());
    }
}
