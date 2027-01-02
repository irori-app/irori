//! Hardened `.irori-pack.zip` extraction, deterministic archive building, and
//! confined removal via `irori_core_io::archive_guard` and `irori_core_io::fs_guard`.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::{
    archive_guard::{ensure_no_symlinks, relative_entry_path, zip_entry_path},
    fs_guard,
};
use sha2::{Digest as _, Sha256};
use zip::ZipArchive;

use crate::manifest::{MAX_MANIFEST_BYTES, PackManifest, ValidationProfile};
use crate::validate::{ValidationReport, validate_pack_dir};

/// Maximum total uncompressed pack size (16 MiB).
pub const MAX_PACK_UNPACKED_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum single asset file size (4 MiB).
pub const MAX_ASSET_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum archive entry count.
pub const MAX_ARCHIVE_ENTRIES: usize = 256;
/// Maximum unpacked-to-compressed expansion ratio enforced past [`RATIO_CHECK_FLOOR_BYTES`].
pub const MAX_DECOMPRESSION_RATIO: u64 = 100;
/// Minimum unpacked allowance before decompression-ratio enforcement triggers so
/// small, legitimate JSON/SVG assets succeed.
pub const RATIO_CHECK_FLOOR_BYTES: u64 = 64 * 1024;

/// A validated declarative pack installed on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledPack {
    pub manifest: PackManifest,
    pub dir: PathBuf,
}

/// Summary returned after building a `.irori-pack.zip` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackBuildResult {
    pub pack_id: String,
    pub version: String,
    pub output_path: PathBuf,
    pub entry_count: usize,
    pub archive_bytes: u64,
}

/// Inspect and validate an in-memory `.irori-pack.zip` byte buffer without
/// touching the filesystem (entry hygiene, ratio bounds, and `manifest.json`).
pub fn inspect_pack_archive_bytes(bytes: &[u8]) -> Result<PackManifest> {
    if bytes.len() as u64 > MAX_PACK_UNPACKED_BYTES {
        bail!(
            "pack archive is {} bytes, exceeding limit of {MAX_PACK_UNPACKED_BYTES}",
            bytes.len()
        );
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes)).context("read zip archive")?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        bail!(
            "pack archive contains {} entries, exceeding limit of {MAX_ARCHIVE_ENTRIES}",
            zip.len()
        );
    }
    let rel_paths = validate_archive_entries(&mut zip)?;
    let discovered = crate::discovery::DiscoveredAssets::from_relative_paths(
        rel_paths.iter().map(PathBuf::as_path),
    );
    read_and_validate_manifest(&mut zip, Some(&discovered))
}

/// Extract and validate a `.irori-pack.zip` archive into `packs_root/<id>`.
pub fn install_pack_archive(archive_path: &Path, packs_root: &Path) -> Result<InstalledPack> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("open pack archive {}", archive_path.display()))?;
    let archive_bytes = file
        .metadata()
        .with_context(|| format!("stat pack archive {}", archive_path.display()))?
        .len();
    install_reader(file, archive_bytes, packs_root, false, None)
}

pub(crate) fn install_reader(
    file: impl std::io::Read + std::io::Seek,
    archive_bytes: u64,
    packs_root: &Path,
    replace: bool,
    contents: Option<&mut crate::trial::TrialContents>,
) -> Result<InstalledPack> {
    let mut zip = ZipArchive::new(file).context("read zip archive")?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        bail!(
            "pack archive contains {} entries, exceeding limit of {MAX_ARCHIVE_ENTRIES}",
            zip.len()
        );
    }

    let rel_paths = validate_archive_entries(&mut zip)?;
    let discovered = crate::discovery::DiscoveredAssets::from_relative_paths(
        rel_paths.iter().map(PathBuf::as_path),
    );
    let manifest = read_and_validate_manifest(&mut zip, Some(&discovered))?;

    std::fs::create_dir_all(packs_root)
        .with_context(|| format!("create packs root {}", packs_root.display()))?;
    anyhow::ensure!(
        std::fs::symlink_metadata(packs_root)?.is_dir(),
        "invalid pack root"
    );
    let staging = packs_root.join(staging_dir_name(&manifest.id));
    std::fs::create_dir(&staging)
        .with_context(|| format!("create staging dir {}", staging.display()))?;

    let result = extract_entries(&mut zip, &staging, archive_bytes, contents).and_then(|()| {
        validate_pack_dir(&staging, ValidationProfile::HubStrict)
            .into_result()
            .map(|_| ())
    });

    if let Err(err) = result {
        cleanup_staging(packs_root, &staging);
        return Err(err);
    }

    let final_dir = packs_root.join(&manifest.id);
    if !replace {
        if let Err(err) = crate::local::check_available(&final_dir) {
            cleanup_staging(packs_root, &staging);
            return Err(err);
        }
    } else if std::fs::symlink_metadata(&final_dir).is_ok()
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

/// Validate a `.irori-pack.zip` file by extracting it into an isolated temp
/// directory and running [`validate_pack_dir`] under `profile`.
pub fn validate_pack_zip(
    archive_path: &Path,
    profile: ValidationProfile,
) -> Result<ValidationReport> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("open pack archive {}", archive_path.display()))?;
    let archive_bytes = file
        .metadata()
        .with_context(|| format!("stat pack archive {}", archive_path.display()))?
        .len();
    validate_reader(file, archive_bytes, profile)
}

pub(crate) fn validate_reader(
    file: impl std::io::Read + std::io::Seek,
    archive_bytes: u64,
    profile: ValidationProfile,
) -> Result<ValidationReport> {
    let mut zip = ZipArchive::new(file).context("read zip archive")?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        bail!(
            "pack archive contains {} entries, exceeding limit of {MAX_ARCHIVE_ENTRIES}",
            zip.len()
        );
    }
    let _rel_paths = validate_archive_entries(&mut zip)?;

    let staging_root =
        std::env::temp_dir().join(format!("irori-pack-check-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&staging_root)
        .with_context(|| format!("create check staging {}", staging_root.display()))?;
    let extract_res = extract_entries(&mut zip, &staging_root, archive_bytes, None);
    let report = match extract_res {
        Ok(()) => Ok(validate_pack_dir(&staging_root, profile)),
        Err(e) => Err(e),
    };
    if let Err(clean_err) = fs_guard::remove_dir_all(&staging_root) {
        tracing::warn!(
            "failed cleaning pack check staging {}: {clean_err:#}",
            staging_root.display()
        );
    }
    report
}

/// Validate `source_dir` under [`ValidationProfile::HubStrict`] and pack all
/// regular files deterministically into `output_zip`.
///
/// When `source_dir` contains `pack.ts`, `pack.mjs`, or `manifest.jsonc`, it is
/// compiled offline into a purely declarative `manifest.json` first and all
/// authoring source files (`.ts`, `.js`, `.jsonc`, `tsconfig.json`,
/// `irori-pack.d.ts`) are omitted from the resulting `.irori-pack.zip`.
pub fn build_pack_archive(source_dir: &Path, output_zip: &Path) -> Result<PackBuildResult> {
    let staged_tmp: Option<tempfile::TempDir>;
    let effective_dir: PathBuf = match irori_pack_scenes::compiler::detect_project_entry(source_dir)
    {
        Some(
            irori_pack_scenes::compiler::ProjectEntry::TypeScript(_)
            | irori_pack_scenes::compiler::ProjectEntry::JavaScript(_)
            | irori_pack_scenes::compiler::ProjectEntry::Jsonc(_),
        ) => {
            let compiled = irori_pack_scenes::compiler::compile_project_dir(source_dir, None)
                .with_context(|| {
                    format!("compile pack source project in {}", source_dir.display())
                })?;
            let tmp = tempfile::tempdir().context("create staging dir for compiled pack")?;
            let mut src_files = Vec::new();
            collect_pack_files(source_dir, Path::new(""), &mut src_files)?;
            for rel in src_files {
                if rel == Path::new("manifest.json")
                    || irori_pack_scenes::compiler::is_authoring_source_file(&rel)
                {
                    continue;
                }
                let dst = tmp.path().join(&rel);
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(source_dir.join(&rel), &dst)?;
            }
            let manifest_bytes = serde_json::to_vec_pretty(&compiled)?;
            std::fs::write(tmp.path().join("manifest.json"), manifest_bytes)?;
            let dir = tmp.path().to_path_buf();
            staged_tmp = Some(tmp);
            dir
        }
        _ => {
            staged_tmp = None;
            source_dir.to_path_buf()
        }
    };
    let _keep_staged = staged_tmp;
    let source_dir = effective_dir.as_path();

    let report = validate_pack_dir(source_dir, ValidationProfile::HubStrict);
    report.into_result()?;

    let discovered = crate::discovery::DiscoveredAssets::discover_dir(source_dir)?;
    let raw_manifest = std::fs::read(source_dir.join("manifest.json"))
        .with_context(|| format!("read {}/manifest.json", source_dir.display()))?;
    let manifest = PackManifest::parse_bytes_with_profile(
        &raw_manifest,
        ValidationProfile::HubStrict,
        None,
        Some(&discovered),
    )?;

    let mut files = Vec::new();
    collect_pack_files(source_dir, Path::new(""), &mut files)?;
    files.sort();
    if files.len() > MAX_ARCHIVE_ENTRIES {
        bail!(
            "pack contains {} files, exceeding maximum of {MAX_ARCHIVE_ENTRIES}",
            files.len()
        );
    }

    // Reject case-insensitive path collisions before writing the archive.
    let mut seen_lower: HashSet<String> = HashSet::with_capacity(files.len());
    let mut total_unpacked: u64 = 0;
    for rel in &files {
        let key = normalized_entry_key(rel);
        if !seen_lower.insert(key) {
            bail!("case-colliding file `{}` in pack directory", rel.display());
        }
        let meta = std::fs::symlink_metadata(source_dir.join(rel))?;
        if meta.len() > MAX_ASSET_BYTES {
            bail!(
                "file `{}` is {} bytes, exceeding {MAX_ASSET_BYTES} byte limit",
                rel.display(),
                meta.len()
            );
        }
        total_unpacked = total_unpacked.saturating_add(meta.len());
        if total_unpacked > MAX_PACK_UNPACKED_BYTES {
            bail!("pack exceeds {MAX_PACK_UNPACKED_BYTES} byte uncompressed limit");
        }
    }

    if let Some(parent) = output_zip.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create output parent {}", parent.display()))?;
    }

    let file = std::fs::File::create(output_zip)
        .with_context(|| format!("create {}", output_zip.display()))?;
    let mut writer = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    for rel in &files {
        let zip_name = rel.to_string_lossy().replace('\\', "/");
        writer
            .start_file(&zip_name, opts)
            .with_context(|| format!("start zip entry `{zip_name}`"))?;
        let bytes = std::fs::read(source_dir.join(rel))
            .with_context(|| format!("read `{}`", rel.display()))?;
        writer
            .write_all(&bytes)
            .with_context(|| format!("write zip entry `{zip_name}`"))?;
    }
    let finished = writer.finish().context("finalize pack zip archive")?;
    let archive_bytes = finished.metadata().map(|m| m.len()).unwrap_or(0);

    Ok(PackBuildResult {
        pack_id: manifest.id,
        version: manifest.version,
        output_path: output_zip.to_path_buf(),
        entry_count: files.len(),
        archive_bytes,
    })
}

/// Confined removal of a pack directory inside `packs_root` guarded by `fs_guard`.
pub fn uninstall_pack_dir(packs_root: &Path, pack_dir: &Path) -> Result<()> {
    remove_confined(packs_root, pack_dir)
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

fn collect_pack_files(root: &Path, rel_prefix: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let dir = root.join(rel_prefix);
    let entries = std::fs::read_dir(&dir).with_context(|| format!("read {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            bail!("symlinks are forbidden in pack sources: {}", path.display());
        }
        let child_rel = rel_prefix.join(&name);
        if meta.file_type().is_dir() {
            collect_pack_files(root, &child_rel, out)?;
        } else if meta.file_type().is_file() {
            let Some(clean) = relative_entry_path(&child_rel) else {
                bail!("unsafe pack relative path: {}", child_rel.display());
            };
            out.push(clean);
        }
    }
    Ok(())
}

fn validate_archive_entries<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
) -> Result<Vec<PathBuf>> {
    if zip.metadata().has_duplicate_names() {
        bail!("duplicate or case-colliding entries in pack archive");
    }
    let mut seen_paths: HashMap<String, String> = HashMap::with_capacity(zip.len());
    let mut seen_dirs: HashSet<String> = HashSet::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut rel_files: Vec<PathBuf> = Vec::with_capacity(zip.len());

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
        // Bound the ancestor index and the depth of later directory walks.
        anyhow::ensure!(
            rel.components().count() <= 32 && rel.as_os_str().len() <= 1024,
            "pack entry path exceeds 32 components or 1024 bytes"
        );
        let key = normalized_entry_key(&rel);
        let display = rel.display().to_string();
        if let Some(prev) = seen_paths.insert(key.clone(), display.clone()) {
            bail!(
                "duplicate or case-colliding entry in pack archive: `{display}` conflicts with `{prev}`"
            );
        }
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
            rel_files.push(rel);
        }
    }
    Ok(rel_files)
}

fn read_and_validate_manifest<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    discovered: Option<&crate::discovery::DiscoveredAssets>,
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
    PackManifest::parse_bytes_with_profile(&buf, ValidationProfile::HubStrict, None, discovered)
}

fn extract_entries<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    dest: &Path,
    archive_bytes: u64,
    mut contents: Option<&mut crate::trial::TrialContents>,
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
        if let Some(index) = contents.as_deref_mut() {
            index.add_directories(&rel, entry.is_dir())?;
        }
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
        let mut digest = contents.is_some().then(Sha256::new);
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
            if let Some(hash) = &mut digest {
                hash.update(&buf[..n]);
            }
            out.write_all(&buf[..n])
                .with_context(|| format!("write {}", out_path.display()))?;
        }
        if let (Some(index), Some(hash)) = (contents.as_deref_mut(), digest) {
            index.add_file(rel, entry_bytes, hash.finalize().into());
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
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
    fn installs_v2_archive_and_rejects_collisions_traversal_and_ratio_bombs() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");

        let good_zip = tmp.path().join("ember.irori-pack.zip");
        write_zip(
            &good_zip,
            &[(
                "manifest.json",
                br##"{
                    "manifest_version": 2,
                    "id": "community.ember-dusk",
                    "name": "Ember Dusk",
                    "version": "1.0.0",
                    "seed": {
                        "background": "#121016",
                        "surface": "#1c1824",
                        "foreground": "#f3effa",
                        "accent": "#ff6b2c"
                    }
                }"##,
            )],
        );
        let installed = install_pack_archive(&good_zip, &packs_root).unwrap();
        assert_eq!(installed.manifest.id, "community.ember-dusk");
        assert!(install_pack_archive(&good_zip, &packs_root).is_err());
        assert!(installed.dir.join("manifest.json").is_file());

        // Case collision rejected.
        let collide = tmp.path().join("collide.irori-pack.zip");
        write_zip(
            &collide,
            &[
                (
                    "manifest.json",
                    br#"{"manifest_version":2,"id":"community.c","name":"C","version":"1.0.0"}"#,
                ),
                ("Manifest.json", b"{}"),
            ],
        );
        assert!(install_pack_archive(&collide, &packs_root).is_err());

        // Traversal rejected.
        let escape = tmp.path().join("escape.irori-pack.zip");
        write_zip(
            &escape,
            &[
                (
                    "manifest.json",
                    br#"{"manifest_version":2,"id":"community.e","name":"E","version":"1.0.0"}"#,
                ),
                ("../pwn.txt", b"nope"),
            ],
        );
        assert!(install_pack_archive(&escape, &packs_root).is_err());

        // 100:1 decompression ratio bomb rejected.
        let bomb_zip = tmp.path().join("bomb.irori-pack.zip");
        {
            let file = std::fs::File::create(&bomb_zip).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(
                br##"{"manifest_version":2,"id":"community.bomb","name":"Bomb","version":"1.0.0","seed":{"background":"#121016","surface":"#1c1824","foreground":"#f3effa","accent":"#ff6b2c"}}"##,
            )
            .unwrap();
            zip.start_file("assets/zeros.bin", opts).unwrap();
            zip.write_all(&vec![0u8; 512 * 1024]).unwrap();
            zip.finish().unwrap();
        }
        let err = install_pack_archive(&bomb_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("decompression ratio"),
            "{err:#}"
        );

        // Staging dir uses unique UUIDs.
        let a = staging_dir_name("community.ember");
        let b = staging_dir_name("community.ember");
        assert_ne!(a, b);
    }
}
