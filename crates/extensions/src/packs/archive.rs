//! Safe `.irori-pack.zip` archive extraction and confined removal via
//! `irori_core_io::archive_guard` and `irori_core_io::fs_guard`.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::{
    archive_guard::{ensure_no_symlinks, zip_entry_path},
    fs_guard,
};
use zip::ZipArchive;

use super::contrast::{WCAG_TEXT_MIN, WCAG_UI_MIN, validate_palette_pair};
use super::manifest::PackManifest;

/// Maximum total uncompressed pack size (16 MiB).
pub const MAX_PACK_UNPACKED_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum single asset file size (4 MiB).
pub const MAX_ASSET_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum `manifest.json` size (256 KiB).
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Maximum archive entry count.
pub const MAX_ARCHIVE_ENTRIES: usize = 256;
/// Maximum unpacked-to-compressed expansion ratio enforced past [`RATIO_CHECK_FLOOR_BYTES`].
pub const MAX_DECOMPRESSION_RATIO: u64 = 100;
/// Minimum unpacked allowance before decompression-ratio enforcement triggers so
/// small, legitimate JSON/SVG assets succeed.
pub const RATIO_CHECK_FLOOR_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct InstalledPack {
    pub manifest: PackManifest,
    pub dir: PathBuf,
}

/// Extract and validate a `.irori-pack.zip` archive into `packs_root/<id>`.
pub fn install_pack_archive(archive_path: &Path, packs_root: &Path) -> Result<InstalledPack> {
    extract_archive(archive_path, packs_root, None)
}

/// Read a manifest without installing anything. The chosen manifest is compared
/// again when the user accepts, against the same open file used for extraction.
pub(super) fn preview(path: &Path) -> Result<PackManifest> {
    let mut zip = ZipArchive::new(std::fs::File::open(path)?)?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        bail!("too many archive entries");
    }
    read_and_validate_manifest(&mut zip)
}

pub(super) fn extract_archive(
    archive_path: &Path,
    packs_root: &Path,
    reviewed: Option<&PackManifest>,
) -> Result<InstalledPack> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("open pack archive {}", archive_path.display()))?;
    let archive_bytes = file
        .metadata()
        .with_context(|| format!("stat pack archive {}", archive_path.display()))?
        .len();
    let mut zip = ZipArchive::new(file).context("read zip archive")?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        bail!(
            "pack archive contains {} entries, exceeding limit of {MAX_ARCHIVE_ENTRIES}",
            zip.len()
        );
    }

    // 1. Reject symlinks, unsafe paths, duplicate entries, and case-insensitive
    //    collisions across the entire archive before reading manifest.json.
    validate_archive_entries(&mut zip)?;

    // 2. Validate manifest.json first before extracting anything.
    let manifest = read_and_validate_manifest(&mut zip)?;

    if let Some(reviewed) = reviewed {
        if reviewed != &manifest {
            bail!("pack changed after review");
        }
        if packs_root.join(&manifest.id).try_exists()? {
            bail!("pack already installed");
        }
    }
    std::fs::create_dir_all(packs_root)
        .with_context(|| format!("create packs root {}", packs_root.display()))?;
    let staging = packs_root.join(staging_dir_name(&manifest.id));
    std::fs::create_dir(&staging)
        .with_context(|| format!("create staging dir {}", staging.display()))?;

    let result = extract_entries(&mut zip, &staging, archive_bytes)
        .and_then(|()| validate_pack_palettes(&staging, &manifest));

    if let Err(err) = result {
        cleanup_staging(packs_root, &staging);
        return Err(err);
    }

    let final_dir = packs_root.join(&manifest.id);
    if reviewed.is_some() && std::fs::symlink_metadata(&final_dir).is_ok() {
        cleanup_staging(packs_root, &staging);
        bail!("pack already installed");
    }
    if std::fs::symlink_metadata(&final_dir).is_ok()
        && let Err(err) = remove_confined(packs_root, &final_dir)
    {
        cleanup_staging(packs_root, &staging);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&staging, &final_dir)
        .with_context(|| format!("promote pack {} into {}", manifest.id, final_dir.display()))
    {
        cleanup_staging(packs_root, &staging);
        return Err(err);
    }

    Ok(InstalledPack {
        manifest,
        dir: final_dir,
    })
}

pub(crate) fn staging_dir_name(pack_id: &str) -> String {
    format!(".staging-{pack_id}-{}", uuid::Uuid::new_v4())
}

fn cleanup_staging(packs_root: &Path, staging: &Path) {
    if let Err(clean_err) = remove_confined(packs_root, staging) {
        tracing::warn!(
            "failed cleaning pack staging dir {}: {clean_err:#}",
            staging.display()
        );
    }
}

fn ratio_byte_cap(compressed_bytes: u64, hard_max: u64) -> u64 {
    compressed_bytes
        .saturating_mul(MAX_DECOMPRESSION_RATIO)
        .max(RATIO_CHECK_FLOOR_BYTES)
        .min(hard_max)
}

fn normalized_entry_key(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect::<Vec<_>>()
        .join("/")
}

fn validate_archive_entries<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
) -> Result<()> {
    if zip.metadata().has_duplicate_names() {
        bail!("duplicate or case-colliding entries in pack archive");
    }
    let mut seen_paths: HashMap<String, String> = HashMap::with_capacity(zip.len());
    let mut seen_dirs: HashSet<String> = HashSet::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).context("read zip entry")?;
        let raw_name = entry.name().ok().map(|s| s.into_owned());
        if entry.is_symlink() {
            bail!(
                "symlinks are forbidden in declarative packs: {}",
                raw_name.as_deref().unwrap_or("<non-utf8>")
            );
        }
        let Some(rel) = zip_entry_path(entry.enclosed_name(), raw_name.as_deref()) else {
            bail!(
                "unsafe entry path in pack archive: {}",
                raw_name.as_deref().unwrap_or("<non-utf8>")
            );
        };
        let key = normalized_entry_key(&rel);
        let display = rel.display().to_string();
        if let Some(prev) = seen_paths.insert(key.clone(), display.clone()) {
            bail!(
                "duplicate or case-colliding entry in pack archive: `{display}` conflicts with `{prev}`"
            );
        }
        // Check parent directory prefixes against already-seen files so a file
        // cannot collide with a directory prefix case-insensitively.
        let mut prefix = String::new();
        let parts: Vec<&str> = key.split('/').collect();
        for part in parts.iter().take(parts.len().saturating_sub(1)) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if seen_files.contains(&prefix) {
                bail!("entry path `{display}` collides with file `{prefix}` in pack archive");
            }
            seen_dirs.insert(prefix.clone());
        }
        if entry.is_dir() {
            seen_dirs.insert(key);
        } else {
            if seen_dirs.contains(&key) {
                bail!("file entry `{display}` collides with directory in pack archive");
            }
            seen_files.insert(key);
        }
    }
    Ok(())
}

/// Confined removal of a pack directory inside `packs_root` guarded by `fs_guard`.
pub fn uninstall_pack_dir(packs_root: &Path, pack_dir: &Path) -> Result<()> {
    remove_confined(packs_root, pack_dir)
}

fn remove_confined(packs_root: &Path, target: &Path) -> Result<()> {
    let meta = match std::fs::symlink_metadata(target) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(e).with_context(|| format!("inspect pack dir {}", target.display()));
        }
    };
    if meta.file_type().is_symlink() {
        bail!(
            "refusing to remove symlinked pack path {}",
            target.display()
        );
    }
    let root_canon = std::fs::canonicalize(packs_root)
        .with_context(|| format!("canonicalize packs root {}", packs_root.display()))?;
    let target_canon = std::fs::canonicalize(target)
        .with_context(|| format!("canonicalize pack target {}", target.display()))?;
    if !target_canon.starts_with(&root_canon) || target_canon == root_canon {
        bail!(
            "refusing to remove {} outside packs root {}",
            target.display(),
            packs_root.display()
        );
    }
    fs_guard::check_deletable(&target_canon, None, &[])?;
    fs_guard::remove_dir_all(&target_canon)
        .with_context(|| format!("remove {}", target_canon.display()))
}

fn read_and_validate_manifest<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
) -> Result<PackManifest> {
    let mut entry = zip
        .by_name("manifest.json")
        .context("pack archive is missing root manifest.json")?;
    if entry.is_symlink() {
        bail!("pack manifest.json cannot be a symlink");
    }
    let ratio_cap = ratio_byte_cap(entry.compressed_size(), MAX_MANIFEST_BYTES as u64);
    if entry.size() > ratio_cap {
        bail!("pack manifest.json exceeds size or decompression ratio limit ({ratio_cap} bytes)");
    }
    let mut buf = Vec::new();
    let limit = ratio_cap.saturating_add(1);
    entry
        .by_ref()
        .take(limit)
        .read_to_end(&mut buf)
        .context("read pack manifest.json")?;
    if buf.len() as u64 > ratio_cap {
        bail!("pack manifest.json exceeds size or decompression ratio limit ({ratio_cap} bytes)");
    }
    PackManifest::parse_bytes(&buf)
}

fn extract_entries<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    dest: &Path,
    archive_bytes: u64,
) -> Result<()> {
    let archive_ratio_cap = ratio_byte_cap(archive_bytes, MAX_PACK_UNPACKED_BYTES);
    let mut total_bytes: u64 = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).context("read zip entry")?;
        let raw_name = entry.name().ok().map(|s| s.into_owned());
        if entry.is_symlink() {
            bail!(
                "symlinks are forbidden in declarative packs: {}",
                raw_name.as_deref().unwrap_or("<non-utf8>")
            );
        }
        let Some(rel) = zip_entry_path(entry.enclosed_name(), raw_name.as_deref()) else {
            bail!(
                "unsafe entry path in pack archive: {}",
                raw_name.as_deref().unwrap_or("<non-utf8>")
            );
        };
        ensure_no_symlinks(dest, &rel)?;
        let out_path = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)
                .with_context(|| format!("create dir {}", out_path.display()))?;
            continue;
        }
        let entry_ratio_cap = ratio_byte_cap(entry.compressed_size(), MAX_ASSET_BYTES);
        if entry.size() > MAX_ASSET_BYTES {
            bail!(
                "pack entry `{}` exceeds {} byte single-asset limit",
                rel.display(),
                MAX_ASSET_BYTES
            );
        }
        if entry.size() > entry_ratio_cap {
            bail!(
                "pack entry `{}` exceeds safe decompression ratio limit ({MAX_DECOMPRESSION_RATIO}:1)",
                rel.display()
            );
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create parent {}", parent.display()))?;
        }
        let mut out = std::fs::File::create(&out_path)
            .with_context(|| format!("create {}", out_path.display()))?;
        let mut buf = [0u8; 16 * 1024];
        let mut entry_bytes: u64 = 0;
        loop {
            let n = entry.read(&mut buf).context("decompress pack entry")?;
            if n == 0 {
                break;
            }
            entry_bytes += n as u64;
            total_bytes += n as u64;
            if entry_bytes > MAX_ASSET_BYTES {
                bail!(
                    "pack entry `{}` exceeds {} byte single-asset limit",
                    rel.display(),
                    MAX_ASSET_BYTES
                );
            }
            if entry_bytes > entry_ratio_cap {
                bail!(
                    "pack entry `{}` exceeds safe decompression ratio limit ({MAX_DECOMPRESSION_RATIO}:1)",
                    rel.display()
                );
            }
            if total_bytes > MAX_PACK_UNPACKED_BYTES {
                bail!("pack archive exceeds {MAX_PACK_UNPACKED_BYTES} byte uncompressed limit");
            }
            if total_bytes > archive_ratio_cap {
                bail!(
                    "pack archive exceeds safe decompression ratio limit ({MAX_DECOMPRESSION_RATIO}:1)"
                );
            }
            std::io::Write::write_all(&mut out, &buf[..n])
                .with_context(|| format!("write {}", out_path.display()))?;
        }
    }
    Ok(())
}

fn validate_pack_palettes(pack_dir: &Path, manifest: &PackManifest) -> Result<()> {
    if let Some(rel) = manifest.desktop.as_ref().and_then(|d| d.palette.as_deref()) {
        validate_palette_file(pack_dir, rel)?;
    }
    if let Some(rel) = manifest
        .bigpicture
        .as_ref()
        .and_then(|b| b.theme.as_deref())
    {
        validate_palette_file(pack_dir, rel)?;
    }
    Ok(())
}

fn validate_palette_file(pack_dir: &Path, rel: &str) -> Result<()> {
    let Some(clean) = irori_core_io::archive_guard::relative_entry_path(Path::new(rel)) else {
        bail!("unsafe palette path `{rel}` in pack manifest");
    };
    let path = pack_dir.join(clean);
    let raw =
        std::fs::read(&path).with_context(|| format!("read pack palette {}", path.display()))?;
    let val: serde_json::Value =
        serde_json::from_slice(&raw).with_context(|| format!("parse {}", path.display()))?;
    let bg = val
        .get("background")
        .or_else(|| val.get("surface"))
        .and_then(|v| v.as_str());
    let fg = val
        .get("foreground")
        .or_else(|| val.get("text"))
        .and_then(|v| v.as_str());
    if let (Some(fg), Some(bg)) = (fg, bg) {
        validate_palette_pair("foreground/background", fg, bg, WCAG_TEXT_MIN)?;
    }
    if let (Some(accent), Some(bg)) = (val.get("accent").and_then(|v| v.as_str()), bg) {
        validate_palette_pair("accent/background", accent, bg, WCAG_UI_MIN)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn installs_valid_pack_and_rejects_traversal_and_low_contrast() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");

        let good_zip = tmp.path().join("good.irori-pack.zip");
        write_zip(
            &good_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.midnight",
                        "name": "Midnight",
                        "version": "1.0.0",
                        "targets": ["desktop"],
                        "desktop": { "palette": "desktop/palette.json" }
                    }"#,
                ),
                (
                    "desktop/palette.json",
                    br##"{"background":"#121216","foreground":"#F2F2F7","accent":"#5DA9FF"}"##,
                ),
            ],
        );
        let installed = install_pack_archive(&good_zip, &packs_root).unwrap();
        assert_eq!(installed.manifest.id, "community.midnight");
        assert!(installed.dir.join("desktop/palette.json").is_file());

        let service = crate::packs::PacksService::new(packs_root.clone());
        let mut reviewed = service.review_zip(&good_zip).unwrap();
        let saved = installed.dir.join("unrelated.txt");
        std::fs::write(&saved, b"keep").unwrap();
        assert!(service.install_reviewed(&good_zip, &reviewed).is_err());
        assert_eq!(std::fs::read(saved).unwrap(), b"keep");
        service.uninstall(&reviewed.id).unwrap();
        reviewed.name.push('!');
        assert!(service.install_reviewed(&good_zip, &reviewed).is_err());
        assert!(service.list_installed().is_empty());
        reviewed.name.pop();
        service.install_reviewed(&good_zip, &reviewed).unwrap();
        assert_eq!(service.list_installed().len(), 1);

        // Path traversal rejected.
        let bad_path_zip = tmp.path().join("traversal.irori-pack.zip");
        write_zip(
            &bad_path_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.bad",
                        "name": "Bad",
                        "version": "1.0.0",
                        "targets": ["desktop"]
                    }"#,
                ),
                ("../escape.txt", b"nope"),
            ],
        );
        assert!(install_pack_archive(&bad_path_zip, &packs_root).is_err());

        // Low-contrast palette rejected cleanly.
        let low_contrast_zip = tmp.path().join("low.irori-pack.zip");
        write_zip(
            &low_contrast_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.low",
                        "name": "Low",
                        "version": "1.0.0",
                        "targets": ["desktop"],
                        "desktop": { "palette": "desktop/palette.json" }
                    }"#,
                ),
                (
                    "desktop/palette.json",
                    br##"{"background":"#222222","foreground":"#2A2A2A"}"##,
                ),
            ],
        );
        assert!(install_pack_archive(&low_contrast_zip, &packs_root).is_err());

        // Confined uninstall refuses escaping paths and removes valid packs cleanly.
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let escaped = packs_root.join("community.midnight/../../outside");
        assert!(uninstall_pack_dir(&packs_root, &escaped).is_err());
        assert!(outside.is_dir());
        assert!(uninstall_pack_dir(&packs_root, &packs_root).is_err());
        uninstall_pack_dir(&packs_root, &installed.dir).unwrap();
        assert!(!installed.dir.exists());
    }

    #[test]
    fn rejects_duplicate_entries_and_case_insensitive_collisions() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");
        let manifest = br#"{
            "manifest_version": 1,
            "id": "community.collide",
            "name": "Collide",
            "version": "1.0.0",
            "targets": ["desktop"]
        }"#;

        // Exact normalized duplicate (`manifest.json` and `./manifest.json`) rejected.
        let norm_dup_zip = tmp.path().join("norm-dup.irori-pack.zip");
        write_zip(
            &norm_dup_zip,
            &[("manifest.json", manifest), ("./manifest.json", manifest)],
        );
        let err = install_pack_archive(&norm_dup_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("duplicate or case-colliding"),
            "unexpected error: {err:#}"
        );

        // Raw byte-identical duplicate ZIP entry (as crafted by external tools) rejected.
        let raw_dup_zip = tmp.path().join("raw-dup.irori-pack.zip");
        write_zip(
            &raw_dup_zip,
            &[("manifest.json", manifest), ("Xanifest.json", manifest)],
        );
        let mut raw_bytes = std::fs::read(&raw_dup_zip).unwrap();
        let needle = b"Xanifest.json";
        let repl = b"manifest.json";
        for i in 0..=raw_bytes.len().saturating_sub(needle.len()) {
            if &raw_bytes[i..i + needle.len()] == needle {
                raw_bytes[i..i + needle.len()].copy_from_slice(repl);
            }
        }
        std::fs::write(&raw_dup_zip, raw_bytes).unwrap();
        let err = install_pack_archive(&raw_dup_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("duplicate or case-colliding"),
            "unexpected error: {err:#}"
        );

        // Case-insensitive root collision (`Manifest.json` vs `manifest.json`) rejected.
        let case_zip = tmp.path().join("case.irori-pack.zip");
        write_zip(
            &case_zip,
            &[("manifest.json", manifest), ("Manifest.json", b"{}")],
        );
        let err = install_pack_archive(&case_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("duplicate or case-colliding"),
            "unexpected error: {err:#}"
        );

        // Case-insensitive nested collision rejected.
        let nested_zip = tmp.path().join("nested.irori-pack.zip");
        write_zip(
            &nested_zip,
            &[
                ("manifest.json", manifest),
                ("desktop/palette.json", b"{}"),
                ("Desktop/Palette.json", b"{}"),
            ],
        );
        assert!(install_pack_archive(&nested_zip, &packs_root).is_err());

        // File vs directory prefix collision rejected.
        let prefix_zip = tmp.path().join("prefix.irori-pack.zip");
        write_zip(
            &prefix_zip,
            &[
                ("manifest.json", manifest),
                ("desktop", b"file"),
                ("Desktop/palette.json", b"{}"),
            ],
        );
        assert!(install_pack_archive(&prefix_zip, &packs_root).is_err());
    }

    #[test]
    fn staging_dir_uses_unique_uuid_suffix() {
        let first = staging_dir_name("community.midnight");
        let second = staging_dir_name("community.midnight");
        assert_ne!(first, second);
        let suffix = first
            .strip_prefix(".staging-community.midnight-")
            .expect("uuid staging prefix");
        assert!(uuid::Uuid::parse_str(suffix).is_ok());
    }

    #[test]
    fn rejects_decompression_ratio_bomb_and_alpha_invisible_palette() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");

        // 512 KiB of zeros deflates to ~550 bytes (ratio ~950:1 > 100:1).
        let bomb_payload = vec![0u8; 512 * 1024];
        let bomb_zip = tmp.path().join("bomb.irori-pack.zip");
        {
            let file = std::fs::File::create(&bomb_zip).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(
                br#"{
                    "manifest_version": 1,
                    "id": "community.bomb",
                    "name": "Bomb",
                    "version": "1.0.0",
                    "targets": ["desktop"]
                }"#,
            )
            .unwrap();
            zip.start_file("assets/zeros.bin", opts).unwrap();
            zip.write_all(&bomb_payload).unwrap();
            zip.finish().unwrap();
        }
        let err = install_pack_archive(&bomb_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("decompression ratio"),
            "unexpected error: {err:#}"
        );
        // No leftover staging directories remain after rejection.
        let leftover: Vec<_> = std::fs::read_dir(&packs_root).unwrap().flatten().collect();
        assert!(leftover.is_empty());

        // Archive palette with near-transparent foreground fails contrast check.
        let alpha_zip = tmp.path().join("alpha.irori-pack.zip");
        write_zip(
            &alpha_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.alpha",
                        "name": "Alpha",
                        "version": "1.0.0",
                        "targets": ["desktop"],
                        "desktop": { "palette": "desktop/palette.json" }
                    }"#,
                ),
                (
                    "desktop/palette.json",
                    br##"{"background":"#000000","foreground":"#FFFFFF02"}"##,
                ),
            ],
        );
        assert!(install_pack_archive(&alpha_zip, &packs_root).is_err());
    }
}
