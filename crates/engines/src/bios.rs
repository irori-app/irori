//! The BIOS folder: an index of the user's files, built in the background
//! and cached by path, size and modification time so nothing is hashed
//! twice, and per-system status from it. Before a launch, the files a system
//! needs are linked under the names engines expect.
//!
//! Irori never downloads BIOS files; it only recognises the user's own.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, Result};
use irori_core_io::json_store;
use md5::{Digest as _, Md5};
use serde::{Deserialize, Serialize};

use crate::manifest::{BiosLayout, EngineManifest};
use crate::systems::{self, BiosRule, BiosSpec, System};

mod ps2;

/// Schema version for [`BiosIndex`]. Bumping forces a rescan of cached indexes
/// written by older Irori releases so newly supported formats are indexed.
pub const BIOS_INDEX_VERSION: u32 = 2;

/// Files larger than this are not BIOS images (the largest are a few MiB).
const MAX_BIOS_SIZE: u64 = 32 << 20;
/// Folder levels searched below the BIOS folder.
const MAX_DEPTH: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedFile {
    pub path: PathBuf,
    pub size: u64,
    /// Modification time, Unix seconds.
    pub mtime: u64,
    /// Lower-case MD5.
    pub md5: String,
    /// System id verified from the file's internal header (e.g. `"ps2"` for a
    /// 4–8 MiB PlayStation 2 `ROMDIR` image), allowing detection independent
    /// of filename or extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_system: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiosIndex {
    /// Schema version of this index (`0` for caches saved before versioning).
    #[serde(default)]
    pub version: u32,
    /// The primary shared BIOS folder (empty when none is set).
    pub root: PathBuf,
    /// Every indexed BIOS folder (shared folder and per-system folders).
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    pub files: Vec<IndexedFile>,
}

impl BiosIndex {
    /// Whether this cached index predates the current scanner schema and
    /// should be rescanned.
    pub fn is_stale(&self) -> bool {
        self.version != BIOS_INDEX_VERSION
    }

    /// Every non-empty root directory represented in this index.
    pub fn all_roots(&self) -> Vec<&Path> {
        let mut out = Vec::new();
        if !self.root.as_os_str().is_empty() {
            out.push(self.root.as_path());
        }
        for r in &self.roots {
            if !r.as_os_str().is_empty() && !out.contains(&r.as_path()) {
                out.push(r.as_path());
            }
        }
        out
    }
}

fn index_file() -> PathBuf {
    crate::dirs::cache().join("bios-index.json")
}

/// The saved index (empty when there is none).
pub fn cached_index() -> BiosIndex {
    json_store::read_or_default(&index_file())
}

/// File names Irori knows as BIOS files of some system (or engine override),
/// lower case.
fn known_names() -> Vec<String> {
    let mut out: Vec<String> = systems::all()
        .iter()
        .flat_map(|s| s.bios.files.iter().map(|f| f.name.to_lowercase()))
        .collect();
    if irori_core::Paths::try_get().is_some() {
        for m in crate::engines().iter() {
            for spec in m.bios_layout.system_bios.values() {
                out.extend(spec.files.iter().map(|f| f.name.to_lowercase()));
            }
        }
    }
    out
}

/// The compiled name patterns of every BIOS file that has one.
fn known_patterns() -> Vec<regex::Regex> {
    let mut out: Vec<regex::Regex> = systems::all()
        .iter()
        .flat_map(|s| s.bios.files.iter())
        .filter_map(|f| f.pattern.as_deref())
        .filter_map(|p| regex::Regex::new(p).ok())
        .collect();
    if irori_core::Paths::try_get().is_some() {
        for m in crate::engines().iter() {
            for spec in m.bios_layout.system_bios.values() {
                out.extend(
                    spec.files
                        .iter()
                        .filter_map(|f| f.pattern.as_deref())
                        .filter_map(|p| regex::Regex::new(p).ok()),
                );
            }
        }
    }
    out
}

/// Index `root`, reusing digests from `previous` for unchanged files, and
/// save the result. Only plausible BIOS files are hashed: known names,
/// known patterns, `.bin`/`.rom`/`.rom0`/`.img` files, or verified PS2
/// `ROMDIR` images of BIOS size. Blocking.
pub fn scan(root: &Path, previous: &BiosIndex) -> Result<BiosIndex> {
    scan_roots(&[root.to_path_buf()], previous)
}

/// Index every directory in `roots`, reusing digests from `previous` for
/// unchanged files, and save the combined result. Blocking.
pub fn scan_roots(roots: &[PathBuf], previous: &BiosIndex) -> Result<BiosIndex> {
    let index = scan_roots_in_memory(roots, previous);
    json_store::write(&index_file(), &index).context("saving the BIOS index")?;
    Ok(index)
}

fn scan_roots_in_memory(roots: &[PathBuf], previous: &BiosIndex) -> BiosIndex {
    let names = known_names();
    let patterns = known_patterns();
    let mut reuse: BTreeMap<&Path, &IndexedFile> = BTreeMap::new();
    for f in &previous.files {
        reuse.insert(f.path.as_path(), f);
    }
    let mut unique_roots: Vec<PathBuf> = Vec::new();
    for r in roots {
        if !r.as_os_str().is_empty() && !unique_roots.contains(r) {
            unique_roots.push(r.clone());
        }
    }
    let mut files_by_path: BTreeMap<PathBuf, IndexedFile> = BTreeMap::new();
    for root in &unique_roots {
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    if depth < MAX_DEPTH {
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                let size = meta.len();
                if size == 0 || size > MAX_BIOS_SIZE {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                let cached = reuse
                    .get(path.as_path())
                    .filter(|f| f.size == size && f.mtime == mtime);
                let plausible_by_name = names.contains(&name)
                    || patterns.iter().any(|p| p.is_match(&name))
                    || [".bin", ".rom", ".rom0", ".img"]
                        .iter()
                        .any(|e| name.ends_with(e));
                let detected_system = match cached {
                    Some(f) if previous.version == BIOS_INDEX_VERSION => f.detected_system.clone(),
                    _ if (ps2::MIN_PS2_BIOS_SIZE..=ps2::MAX_PS2_BIOS_SIZE).contains(&size)
                        && !ps2::is_non_bios_extension(&name)
                        && ps2::is_ps2_bios_image(&path, size) =>
                    {
                        Some("ps2".to_string())
                    }
                    _ => None,
                };
                if !plausible_by_name && detected_system.is_none() {
                    continue;
                }
                let md5 = match cached {
                    Some(f) => f.md5.clone(),
                    None => match md5_file(&path) {
                        Ok(d) => d,
                        Err(e) => {
                            tracing::debug!("hashing {}: {e:#}", path.display());
                            continue;
                        }
                    },
                };
                files_by_path.entry(path.clone()).or_insert(IndexedFile {
                    path,
                    size,
                    mtime,
                    md5,
                    detected_system,
                });
            }
        }
    }
    let files: Vec<IndexedFile> = files_by_path.into_values().collect();
    BiosIndex {
        version: BIOS_INDEX_VERSION,
        root: unique_roots.first().cloned().unwrap_or_default(),
        roots: unique_roots,
        files,
    }
}

fn md5_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// How one expected BIOS file stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileState {
    /// Found, and a known-good dump (or any dump works).
    Ready,
    /// A file of that name was found but it is not a dump Irori knows; it
    /// may not work.
    Unrecognized,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStatus {
    pub name: String,
    /// Found by a name pattern rather than one exact name.
    #[serde(default)]
    pub pattern: bool,
    /// Optional relative subdirectory inside the engine's system directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
    pub region: Option<String>,
    pub state: FileState,
    /// The user's file that provides it.
    pub found: Option<PathBuf>,
}

/// How a system's BIOS stands as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemState {
    /// The system needs no BIOS, or has every file it needs.
    Ready,
    /// Files are there but not all are known-good dumps.
    Unrecognized,
    /// A required file is missing; games won't start.
    Missing,
    /// Optional files are missing; games start, some features need them.
    Optional,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemBios {
    pub system: String,
    pub state: SystemState,
    pub files: Vec<FileStatus>,
}

/// The [`BiosSpec`] that applies when `system` runs under `layout`: the
/// engine's per-system override when declared, else `system.bios`.
pub fn effective_spec<'a>(system: &'a System, layout: &'a BiosLayout) -> &'a BiosSpec {
    layout.system_bios.get(&system.id).unwrap_or(&system.bios)
}

/// BIOS status of `system` from `index`. A file is found by its digest
/// whatever its name, else by its name.
pub fn status(system: &System, index: &BiosIndex) -> SystemBios {
    status_with_root(system, index, None)
}

/// Like [`status`], preferring matching files inside `preferred_root` (the
/// system's own BIOS folder) before falling back to other indexed folders.
pub fn status_with_root(
    system: &System,
    index: &BiosIndex,
    preferred_root: Option<&Path>,
) -> SystemBios {
    status_for_spec(&system.id, &system.bios, index, preferred_root)
}

/// BIOS status of `system` when played with `manifest`, applying any
/// per-engine [`BiosLayout::system_bios`] override.
pub fn status_for_engine(
    system: &System,
    manifest: &EngineManifest,
    index: &BiosIndex,
    preferred_root: Option<&Path>,
) -> SystemBios {
    status_for_spec(
        &system.id,
        effective_spec(system, &manifest.bios_layout),
        index,
        preferred_root,
    )
}

/// Evaluate `spec` against `index` for `system_id`.
pub fn status_for_spec(
    system_id: &str,
    spec: &BiosSpec,
    index: &BiosIndex,
    preferred_root: Option<&Path>,
) -> SystemBios {
    let find_matching = |pred: &dyn Fn(&IndexedFile) -> bool| -> Option<&IndexedFile> {
        if let Some(pref) = preferred_root
            && let Some(found) = index
                .files
                .iter()
                .find(|f| f.path.starts_with(pref) && pred(f))
        {
            return Some(found);
        }
        index.files.iter().find(|f| pred(f))
    };
    let files: Vec<FileStatus> = spec
        .files
        .iter()
        .map(|want| {
            let by_digest = find_matching(&|f| want.md5.contains(&f.md5));
            let by_detected = want
                .pattern
                .as_ref()
                .and_then(|_| find_matching(&|f| f.detected_system.as_deref() == Some(system_id)));
            let pattern = want
                .pattern
                .as_deref()
                .and_then(|p| regex::Regex::new(p).ok());
            let by_name = || {
                find_matching(&|f| {
                    f.path.file_name().is_some_and(|n| {
                        let n = n.to_string_lossy();
                        match &pattern {
                            Some(p) => p.is_match(&n),
                            None => n.eq_ignore_ascii_case(&want.name),
                        }
                    })
                })
            };
            let (state, found) = match (by_digest.or(by_detected), by_name()) {
                (Some(f), _) => (FileState::Ready, Some(f.path.clone())),
                (None, Some(f)) if want.md5.is_empty() => (FileState::Ready, Some(f.path.clone())),
                (None, Some(f)) => (FileState::Unrecognized, Some(f.path.clone())),
                (None, None) => (FileState::Missing, None),
            };
            FileStatus {
                name: want.name.clone(),
                pattern: want.pattern.is_some(),
                subdir: want.subdir.clone(),
                region: want.region.clone(),
                state,
                found,
            }
        })
        .collect();
    let ready = files.iter().filter(|f| f.state == FileState::Ready).count();
    let present = files.iter().filter(|f| f.found.is_some()).count();
    let state = if files.is_empty() {
        SystemState::Ready
    } else {
        match spec.rule {
            BiosRule::AnyOf if ready > 0 => SystemState::Ready,
            BiosRule::AnyOf if present > 0 => SystemState::Unrecognized,
            BiosRule::AnyOf => SystemState::Missing,
            BiosRule::All if ready == files.len() => SystemState::Ready,
            BiosRule::All if present == files.len() => SystemState::Unrecognized,
            BiosRule::All => SystemState::Missing,
            BiosRule::Optional if present == files.len() => SystemState::Ready,
            BiosRule::Optional => SystemState::Optional,
        }
    };
    SystemBios {
        system: system_id.to_string(),
        state,
        files,
    }
}

/// An existing BIOS folder discovered on this computer (EmuDeck, RetroDECK,
/// PCSX2, DuckStation, RetroArch, or a plain `BIOS` folder) that holds at
/// least one recognised BIOS file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedBiosFolder {
    /// Short source label (e.g. `"EmuDeck"`, `"PCSX2"`, `"BIOS"`).
    pub label: String,
    pub path: PathBuf,
    /// System ids whose BIOS files are found inside `path`.
    pub systems: Vec<String>,
}

/// Look in the usual BIOS locations on this computer (EmuDeck, RetroDECK,
/// standalone emulators, and `BIOS` folders on home and mounted drives),
/// skipping any directory already in `existing_roots`. Blocking.
pub fn detect_bios_folders(existing_roots: &[PathBuf]) -> Vec<DetectedBiosFolder> {
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        bases.push(home.clone());
        if cfg!(target_os = "macos") {
            let support = home.join("Library").join("Application Support");
            candidates.extend([
                ("PCSX2".into(), support.join("PCSX2").join("bios")),
                (
                    "DuckStation".into(),
                    support.join("DuckStation").join("bios"),
                ),
                ("RetroArch".into(), support.join("RetroArch").join("system")),
            ]);
        } else if cfg!(windows) {
            if let Some(docs) = dirs::document_dir() {
                candidates.extend([
                    ("PCSX2".into(), docs.join("PCSX2").join("bios")),
                    ("DuckStation".into(), docs.join("DuckStation").join("bios")),
                ]);
            }
            if let Some(cfg) = dirs::config_dir() {
                candidates.push(("RetroArch".into(), cfg.join("RetroArch").join("system")));
            }
        } else {
            let flatpak = home.join(".var").join("app");
            candidates.extend([
                (
                    "RetroArch".into(),
                    home.join(".config").join("retroarch").join("system"),
                ),
                (
                    "RetroArch".into(),
                    flatpak
                        .join("org.libretro.RetroArch")
                        .join("config")
                        .join("retroarch")
                        .join("system"),
                ),
                (
                    "PCSX2".into(),
                    home.join(".config").join("PCSX2").join("bios"),
                ),
                (
                    "PCSX2".into(),
                    flatpak
                        .join("net.pcsx2.PCSX2")
                        .join("config")
                        .join("PCSX2")
                        .join("bios"),
                ),
                (
                    "DuckStation".into(),
                    home.join(".local")
                        .join("share")
                        .join("duckstation")
                        .join("bios"),
                ),
                (
                    "DuckStation".into(),
                    flatpak
                        .join("org.duckstation.DuckStation")
                        .join("data")
                        .join("duckstation")
                        .join("bios"),
                ),
                (
                    "Flycast".into(),
                    home.join(".local")
                        .join("share")
                        .join("flycast")
                        .join("data"),
                ),
                (
                    "Flycast".into(),
                    flatpak
                        .join("org.flycast.Flycast")
                        .join("data")
                        .join("flycast")
                        .join("data"),
                ),
            ]);
        }
    }
    bases.extend(crate::rom_sources::mount_roots());
    for base in bases {
        candidates.extend([
            ("EmuDeck".into(), base.join("Emulation").join("bios")),
            ("RetroDECK".into(), base.join("retrodeck").join("bios")),
            ("ES-DE".into(), base.join("ES-DE").join("bios")),
            ("BIOS".into(), base.join("BIOS")),
            ("BIOS".into(), base.join("bios")),
            ("BIOS".into(), base.join("Games").join("BIOS")),
            ("BIOS".into(), base.join("Games").join("bios")),
        ]);
    }
    detect_bios_folders_from(&candidates, existing_roots)
}

fn detect_bios_folders_from(
    candidates: &[(String, PathBuf)],
    existing_roots: &[PathBuf],
) -> Vec<DetectedBiosFolder> {
    let mut seen: Vec<PathBuf> = existing_roots
        .iter()
        .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()))
        .collect();
    let mut found = Vec::new();
    for (label, path) in candidates {
        if !path.is_dir() {
            continue;
        }
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        if seen.contains(&canon) {
            continue;
        }
        seen.push(canon);
        let index = scan_roots_in_memory(std::slice::from_ref(path), &BiosIndex::default());
        if index.files.is_empty() {
            continue;
        }
        let sys_ids: Vec<String> = systems::all()
            .iter()
            .filter(|s| !s.bios.files.is_empty())
            .filter(|s| {
                let st = status(s, &index);
                st.files.iter().any(|f| f.found.is_some())
            })
            .map(|s| s.id.clone())
            .collect();
        if !sys_ids.is_empty() {
            found.push(DetectedBiosFolder {
                label: label.clone(),
                path: path.clone(),
                systems: sys_ids,
            });
        }
    }
    irori_core::util::sort_by_key(&mut found, |b| std::cmp::Reverse(b.systems.len()));
    found
}

/// Copy user-picked BIOS files into Irori's managed BIOS folder for `system_id`
/// and return that folder so the caller can index and save it. Blocking.
pub fn import_files_for_system(system_id: &str, files: &[PathBuf]) -> Result<PathBuf> {
    anyhow::ensure!(
        systems::get(system_id).is_some(),
        "unknown system {system_id}"
    );
    let dest = crate::dirs::managed_bios(system_id);
    import_files_into(&dest, files)?;
    Ok(dest)
}

fn import_files_into(dest: &Path, files: &[PathBuf]) -> Result<usize> {
    anyhow::ensure!(!files.is_empty(), "choose at least one BIOS file");
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut copied = 0usize;
    for src in files {
        let meta = std::fs::metadata(src).with_context(|| format!("reading {}", src.display()))?;
        anyhow::ensure!(meta.is_file(), "{} is not a file", src.display());
        anyhow::ensure!(
            meta.len() > 0 && meta.len() <= MAX_BIOS_SIZE,
            "{} is too large to be a BIOS file",
            src.display()
        );
        let name = src
            .file_name()
            .with_context(|| format!("{} has no filename", src.display()))?;
        let target = dest.join(name);
        if std::fs::canonicalize(src).ok() != std::fs::canonicalize(&target).ok() {
            std::fs::copy(src, &target)
                .with_context(|| format!("copying {} to {}", src.display(), target.display()))?;
        }
        copied += 1;
    }
    Ok(copied)
}

/// Result of linking BIOS files into an engine's BIOS directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkReport {
    /// Number of BIOS files linked (or already copied on non-Unix hosts).
    pub linked: usize,
    /// Unique canonical source directories referenced by linked symlinks
    /// (needed for read-only Flatpak sandbox grants).
    pub source_dirs: Vec<PathBuf>,
}

/// Link every found file of `system` into `target` under its expected
/// name, replacing older links. Returns how many were linked. Blocking.
pub fn link_into(system: &System, index: &BiosIndex, target: &Path) -> Result<usize> {
    link_into_with_layout(system, index, target, &BiosLayout::default())
}

/// Like [`link_into`], applying an engine's [`BiosLayout`] overrides. Blocking.
pub fn link_into_with_layout(
    system: &System,
    index: &BiosIndex,
    target: &Path,
    layout: &BiosLayout,
) -> Result<usize> {
    Ok(link_with_layout(system, index, target, layout)?.linked)
}

/// Like [`link_into_with_layout`], also returning the source directories
/// referenced by any created symlinks so Flatpak launches can grant minimal
/// read-only access. Blocking.
pub fn link_with_layout(
    system: &System,
    index: &BiosIndex,
    target: &Path,
    layout: &BiosLayout,
) -> Result<LinkReport> {
    let from_override = layout.system_bios.contains_key(&system.id);
    let spec = effective_spec(system, layout);
    let mut report = LinkReport::default();
    for file in status_for_spec(&system.id, spec, index, None).files {
        let Some(found) = file.found else { continue };
        let effective_subdir = match layout.system_subdirs.get(&system.id) {
            Some(sub) => (!sub.is_empty()).then_some(sub.as_str()),
            None if layout.ignore_system_subdir && !from_override => None,
            None => file.subdir.as_deref(),
        };
        let dest_dir = match effective_subdir {
            Some(sub) if crate::manifest::is_safe_relative_path(sub) => target.join(sub),
            _ => target.to_path_buf(),
        };
        // Files found by a pattern keep their own name; otherwise apply any
        // engine-specific filename mapping from `layout.file_names`.
        let dest = if file.pattern {
            let Some(name) = found
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| crate::manifest::is_safe_relative_path(n))
            else {
                continue;
            };
            dest_dir.join(name)
        } else if let Some(mapped) = layout
            .file_name_for(&file.name)
            .filter(|p| crate::manifest::is_safe_relative_path(p))
        {
            dest_dir.join(mapped)
        } else if crate::manifest::is_safe_relative_path(&file.name) {
            dest_dir.join(&file.name)
        } else {
            continue;
        };
        if dest == found {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&dest) {
            if !meta.file_type().is_symlink() {
                // Without symbolic links (Windows) Irori places copies; one of
                // the same size is already in place. Any other real file is
                // the user's and is never replaced.
                if cfg!(not(unix)) && std::fs::metadata(&found).is_ok_and(|f| f.len() == meta.len())
                {
                    report.linked += 1;
                    if system.id == "ps2" {
                        ps2::stage_companions(&found, &dest_dir, link, &mut report)?;
                    }
                }
                continue;
            }
            let _ = std::fs::remove_file(&dest);
        }
        link(&found, &dest).with_context(|| format!("linking {}", dest.display()))?;
        report.linked += 1;
        record_source_dir(&found, &mut report.source_dirs);
        if system.id == "ps2" {
            ps2::stage_companions(&found, &dest_dir, link, &mut report)?;
        }
    }
    Ok(report)
}

fn record_source_dir(found: &Path, source_dirs: &mut Vec<PathBuf>) {
    if let Some(parent) = found.parent() {
        let dir = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        if !dir.as_os_str().is_empty() && !source_dirs.contains(&dir) {
            source_dirs.push(dir);
        }
    }
    if let Ok(canon) = std::fs::canonicalize(found)
        && let Some(parent) = canon.parent()
    {
        let dir = parent.to_path_buf();
        if !dir.as_os_str().is_empty() && !source_dirs.contains(&dir) {
            source_dirs.push(dir);
        }
    }
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(not(unix))]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    // Symbolic links need developer mode on Windows; BIOS files are small.
    std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ()))
}

#[cfg(test)]
mod tests;
