//! Curated open-source ReShade shader packs (usable by both ReShade and Linux
//! `vkBasalt`), downloaded and cached safely from official GitHub repositories.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::archive_guard::relative_entry_path;
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;
use serde::{Deserialize, Serialize};

use crate::fetch;

const MAX_PACK_FILES: usize = 10_000;
const MAX_PACK_BYTES: u64 = 256 << 20;

/// Identifier of a curated ReShade shader pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShaderPackId {
    StandardEffects,
    SweetFx,
    Quint,
    AstrayFx,
    Prod80,
}

/// Static metadata for one shader pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderPackSpec {
    pub id: ShaderPackId,
    pub slug: &'static str,
    pub name: &'static str,
    pub author: &'static str,
    pub description_key: &'static str,
    pub archive_url: &'static str,
}

/// All 5 curated shader packs (mirroring ReShade's official installer / Goverlay).
pub const SHADER_PACKS: &[ShaderPackSpec] = &[
    ShaderPackSpec {
        id: ShaderPackId::StandardEffects,
        slug: "crosire-standard",
        name: "Standard Effects (crosire)",
        author: "crosire",
        description_key: "settings.postfx.pack.standard.desc",
        archive_url: "https://github.com/crosire/reshade-shaders/archive/refs/heads/slim.zip",
    },
    ShaderPackSpec {
        id: ShaderPackId::SweetFx,
        slug: "sweetfx",
        name: "SweetFX (CeeJayDK)",
        author: "CeeJayDK",
        description_key: "settings.postfx.pack.sweetfx.desc",
        archive_url: "https://github.com/CeeJayDK/SweetFX/archive/refs/heads/master.zip",
    },
    ShaderPackSpec {
        id: ShaderPackId::Quint,
        slug: "quint",
        name: "qUINT (Marty McFly)",
        author: "Marty McFly",
        description_key: "settings.postfx.pack.quint.desc",
        archive_url: "https://github.com/martymcmodding/qUINT/archive/refs/heads/master.zip",
    },
    ShaderPackSpec {
        id: ShaderPackId::AstrayFx,
        slug: "astrayfx",
        name: "AstrayFX (BlueSkyDefender)",
        author: "BlueSkyDefender",
        description_key: "settings.postfx.pack.astrayfx.desc",
        archive_url: "https://github.com/BlueSkyDefender/AstrayFX/archive/refs/heads/master.zip",
    },
    ShaderPackSpec {
        id: ShaderPackId::Prod80,
        slug: "prod80",
        name: "Prod80 Color Grading",
        author: "prod80",
        description_key: "settings.postfx.pack.prod80.desc",
        archive_url: "https://github.com/prod80/prod80-ReShade-Repository/archive/refs/heads/master.zip",
    },
];

impl ShaderPackId {
    pub fn spec(self) -> &'static ShaderPackSpec {
        SHADER_PACKS
            .iter()
            .find(|s| s.id == self)
            .unwrap_or(&SHADER_PACKS[0])
    }
}

fn marker_path(reshade_shaders_dir: &Path, pack: ShaderPackId) -> PathBuf {
    reshade_shaders_dir.join(format!(".irori-pack-{}", pack.spec().slug))
}

/// Which curated packs are already installed inside `reshade_shaders_dir`.
pub fn installed_packs(reshade_shaders_dir: &Path) -> Vec<ShaderPackId> {
    if !reshade_shaders_dir.is_dir() {
        return Vec::new();
    }
    let any_marker = SHADER_PACKS
        .iter()
        .any(|spec| marker_path(reshade_shaders_dir, spec.id).is_file());
    let has_standard_dir = reshade_shaders_dir.join("Shaders").is_dir();
    SHADER_PACKS
        .iter()
        .filter(|spec| {
            marker_path(reshade_shaders_dir, spec.id).is_file()
                || (!any_marker
                    && spec.id == ShaderPackId::StandardEffects
                    && has_standard_dir
                    && reshade_shaders_dir
                        .join("Shaders")
                        .join("ReShade.fxh")
                        .is_file())
        })
        .map(|s| s.id)
        .collect()
}

/// Discover all `.fx` shaders under `reshade_shaders_dir/Shaders`, returning
/// `(effect_stem, absolute_path)` sorted alphabetically by stem.
pub fn list_fx_effects(reshade_shaders_dir: &Path) -> Vec<(String, PathBuf)> {
    let shaders_root = reshade_shaders_dir.join("Shaders");
    if !shaders_root.is_dir() {
        return Vec::new();
    }
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut stack = vec![shaders_root];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited += 1;
            if visited > MAX_PACK_FILES {
                break;
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("fx"))
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                found.entry(stem.to_string()).or_insert(path);
            }
        }
    }
    found.into_iter().collect()
}

/// Extract `Shaders/...` and `Textures/...` entries from a GitHub zip archive,
/// stripping the top-level repository directory prefix.
fn extract_pack_files(archive: &[u8]) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive))
        .context("Shader pack archive is not a valid zip")?;
    let mut out = Vec::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(rel) = entry.enclosed_name().and_then(|p| relative_entry_path(&p)) else {
            continue;
        };
        // Strip top-level archive folder (e.g. `SweetFX-master/`).
        let mut comps = rel.components();
        let _root = comps.next();
        let rest: PathBuf = comps.collect();
        let Some(top) = rest
            .components()
            .next()
            .and_then(|c| c.as_os_str().to_str())
        else {
            continue;
        };
        if !top.eq_ignore_ascii_case("Shaders") && !top.eq_ignore_ascii_case("Textures") {
            continue;
        }
        if rest.components().count() < 2 {
            continue;
        }
        if out.len() >= MAX_PACK_FILES {
            bail!("Shader pack exceeds maximum file count");
        }
        total = total.saturating_add(entry.size());
        if total > MAX_PACK_BYTES {
            bail!("Shader pack exceeds maximum extracted size");
        }
        let mut bytes = Vec::with_capacity(entry.size().min(16 << 20) as usize);
        (&mut entry).take(MAX_PACK_BYTES).read_to_end(&mut bytes)?;
        // Normalize `Shaders` / `Textures` casing on case-sensitive Linux filesystems.
        let mut normalized = PathBuf::from(if top.eq_ignore_ascii_case("Shaders") {
            "Shaders"
        } else {
            "Textures"
        });
        for c in rest.components().skip(1) {
            normalized.push(c.as_os_str());
        }
        out.push((normalized, bytes));
    }
    if out.is_empty() {
        bail!("Shader pack archive contains no Shaders or Textures");
    }
    Ok(out)
}

/// Download (with local cache under `<cache>/reshade/packs/`) and install
/// `pack` into `dest_reshade_shaders` (`.../reshade-shaders`). Returns the
/// number of files written.
pub async fn install_pack(
    pack: ShaderPackId,
    dest_reshade_shaders: &Path,
    progress: &ProgressSink,
    cancel: &CancellationToken,
) -> Result<usize> {
    let spec = pack.spec();
    let cache_dir = crate::layer::GraphicsMod::Reshade.cache_dir().join("packs");
    let cache_path = cache_dir.join(format!("{}.zip", spec.slug));
    let archive = if let Ok(bytes) = tokio::fs::read(&cache_path).await
        && !bytes.is_empty()
    {
        bytes
    } else {
        let dir = cache_dir.clone();
        tokio::fs::create_dir_all(&dir).await?;
        let bytes = fetch::fetch_bytes(spec.archive_url, &dir, progress, cancel).await?;
        let _ = tokio::fs::write(&cache_path, &bytes).await;
        bytes
    };
    let dest = dest_reshade_shaders.to_path_buf();
    irori_core::task::spawn_blocking(move || -> Result<usize> {
        let files = extract_pack_files(&archive)?;
        fs::create_dir_all(&dest)?;
        let count = files.len();
        let mut manifest = String::new();
        for (rel, bytes) in files {
            let target = dest.join(&rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&target, bytes)?;
            let line = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            manifest.push_str(&line);
            manifest.push('\n');
        }
        let _ = fs::write(marker_path(&dest, pack), manifest.as_bytes());
        Ok(count)
    })
    .await?
}

fn read_marker_files(marker: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(marker) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && (line.contains('/') || line.contains('\\')))
        .filter_map(|line| relative_entry_path(Path::new(line)))
        .collect()
}

fn pack_files_from_cache(cache_dir: &Path, pack: ShaderPackId) -> Vec<PathBuf> {
    let cache_path = cache_dir.join(format!("{}.zip", pack.spec().slug));
    let Ok(bytes) = fs::read(&cache_path) else {
        return Vec::new();
    };
    extract_pack_files(&bytes)
        .map(|entries| entries.into_iter().map(|(rel, _)| rel).collect())
        .unwrap_or_default()
}

fn owned_pack_files(pack: ShaderPackId, dest: &Path, cache_dir: &Path) -> Vec<PathBuf> {
    let from_marker = read_marker_files(&marker_path(dest, pack));
    if !from_marker.is_empty() {
        return from_marker;
    }
    pack_files_from_cache(cache_dir, pack)
}

fn prune_empty_dirs(root: &Path) {
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            prune_empty_dirs(&path);
        }
    }
    let _ = fs::remove_dir(root);
}

fn uninstall_pack_with_cache(
    pack: ShaderPackId,
    dest_reshade_shaders: &Path,
    cache_dir: &Path,
) -> Result<usize> {
    let owned = owned_pack_files(pack, dest_reshade_shaders, cache_dir);
    let mut protected: BTreeSet<PathBuf> = BTreeSet::new();
    for other in installed_packs(dest_reshade_shaders) {
        if other == pack {
            continue;
        }
        for rel in owned_pack_files(other, dest_reshade_shaders, cache_dir) {
            protected.insert(rel);
        }
    }

    let mut removed = 0usize;
    for rel in owned {
        if protected.contains(&rel) {
            continue;
        }
        let Some(safe_rel) = relative_entry_path(&rel) else {
            continue;
        };
        let target = dest_reshade_shaders.join(&safe_rel);
        if target.is_file() && fs::remove_file(&target).is_ok() {
            removed += 1;
        }
    }
    let _ = fs::remove_file(marker_path(dest_reshade_shaders, pack));
    prune_empty_dirs(&dest_reshade_shaders.join("Shaders"));
    prune_empty_dirs(&dest_reshade_shaders.join("Textures"));
    Ok(removed)
}

/// Remove a curated shader pack from `dest_reshade_shaders`, preserving any
/// shared shader/texture files still owned by other installed packs. Returns
/// the number of files deleted.
pub fn uninstall_pack(pack: ShaderPackId, dest_reshade_shaders: &Path) -> Result<usize> {
    let cache_dir = crate::layer::GraphicsMod::Reshade.cache_dir().join("packs");
    uninstall_pack_with_cache(pack, dest_reshade_shaders, &cache_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn build_pack_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default();
            for (name, data) in entries {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn extracts_shaders_and_textures_and_lists_fx_effects() {
        let archive = build_pack_zip(&[
            ("SweetFX-master/README.md", b"docs"),
            (
                "SweetFX-master/Shaders/Vibrance.fx",
                b"technique Vibrance {}",
            ),
            (
                "SweetFX-master/Shaders/Sub/Curves.fx",
                b"technique Curves {}",
            ),
            ("SweetFX-master/Textures/lut.png", b"png"),
        ]);
        let files = extract_pack_files(&archive).unwrap();
        assert_eq!(files.len(), 3);

        let dir = tempfile::tempdir().unwrap();
        for (rel, bytes) in files {
            let p = dir.path().join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, bytes).unwrap();
        }
        let effects = list_fx_effects(dir.path());
        let names: Vec<&str> = effects.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["Curves", "Vibrance"]);
    }

    #[test]
    fn uninstall_pack_removes_owned_files_and_preserves_shared_files() {
        let dest = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();

        let std_zip = build_pack_zip(&[
            ("std/Shaders/ReShade.fxh", b"shared header"),
            ("std/Shaders/Deband.fx", b"deband"),
            ("std/Textures/lut.png", b"png"),
        ]);
        let sweet_zip = build_pack_zip(&[
            ("sweet/Shaders/ReShade.fxh", b"shared header"),
            ("sweet/Shaders/Vibrance.fx", b"vibrance"),
        ]);
        fs::write(cache.path().join("crosire-standard.zip"), &std_zip).unwrap();
        fs::write(cache.path().join("sweetfx.zip"), &sweet_zip).unwrap();

        for (rel, bytes) in extract_pack_files(&std_zip).unwrap() {
            let p = dest.path().join(&rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, bytes).unwrap();
        }
        fs::write(
            marker_path(dest.path(), ShaderPackId::StandardEffects),
            "Shaders/ReShade.fxh\nShaders/Deband.fx\nTextures/lut.png\n",
        )
        .unwrap();

        for (rel, bytes) in extract_pack_files(&sweet_zip).unwrap() {
            let p = dest.path().join(&rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, bytes).unwrap();
        }
        fs::write(marker_path(dest.path(), ShaderPackId::SweetFx), "sweetfx").unwrap();

        assert_eq!(
            installed_packs(dest.path()),
            vec![ShaderPackId::StandardEffects, ShaderPackId::SweetFx]
        );

        let removed_std =
            uninstall_pack_with_cache(ShaderPackId::StandardEffects, dest.path(), cache.path())
                .unwrap();
        assert_eq!(removed_std, 2);
        assert!(!dest.path().join("Shaders/Deband.fx").exists());
        assert!(!dest.path().join("Textures/lut.png").exists());
        assert!(dest.path().join("Shaders/ReShade.fxh").is_file());
        assert!(dest.path().join("Shaders/Vibrance.fx").is_file());
        assert_eq!(installed_packs(dest.path()), vec![ShaderPackId::SweetFx]);

        let removed_sweet =
            uninstall_pack_with_cache(ShaderPackId::SweetFx, dest.path(), cache.path()).unwrap();
        assert_eq!(removed_sweet, 2);
        assert!(!dest.path().join("Shaders/Vibrance.fx").exists());
        assert!(!dest.path().join("Shaders/ReShade.fxh").exists());
        assert!(installed_packs(dest.path()).is_empty());
    }
}
