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
use irori_core::json_store;
use md5::{Digest as _, Md5};
use serde::{Deserialize, Serialize};

use crate::systems::{self, BiosRule, System};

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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiosIndex {
    /// The primary shared BIOS folder (empty when none is set).
    pub root: PathBuf,
    /// Every indexed BIOS folder (shared folder and per-system folders).
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    pub files: Vec<IndexedFile>,
}

impl BiosIndex {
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

/// File names Irori knows as BIOS files of some system, lower case.
fn known_names() -> Vec<String> {
    systems::all()
        .iter()
        .flat_map(|s| s.bios.files.iter().map(|f| f.name.to_lowercase()))
        .collect()
}

/// The compiled name patterns of every BIOS file that has one.
fn known_patterns() -> Vec<regex::Regex> {
    systems::all()
        .iter()
        .flat_map(|s| s.bios.files.iter())
        .filter_map(|f| f.pattern.as_deref())
        .filter_map(|p| regex::Regex::new(p).ok())
        .collect()
}

/// Index `root`, reusing digests from `previous` for unchanged files, and
/// save the result. Only plausible BIOS files are hashed: known names, or
/// `.bin`/`.rom`/`.img` files of BIOS size. Blocking.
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
                let plausible = names.contains(&name)
                    || patterns.iter().any(|p| p.is_match(&name))
                    || [".bin", ".rom", ".img"].iter().any(|e| name.ends_with(e));
                if !plausible {
                    continue;
                }
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                let md5 = match reuse.get(path.as_path()) {
                    Some(f) if f.size == size && f.mtime == mtime => f.md5.clone(),
                    _ => match md5_file(&path) {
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
                });
            }
        }
    }
    let files: Vec<IndexedFile> = files_by_path.into_values().collect();
    BiosIndex {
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
    let files: Vec<FileStatus> = system
        .bios
        .files
        .iter()
        .map(|want| {
            let by_digest = find_matching(&|f| want.md5.contains(&f.md5));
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
            let (state, found) = match (by_digest, by_name()) {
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
        match system.bios.rule {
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
        system: system.id.clone(),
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

/// Link every found file of `system` into `target` under its expected
/// name, replacing older links. Returns how many were linked. Blocking.
pub fn link_into(system: &System, index: &BiosIndex, target: &Path) -> Result<usize> {
    let mut linked = 0;
    for file in status(system, index).files {
        let Some(found) = file.found else { continue };
        let dest_dir = match file.subdir.as_deref() {
            Some(sub)
                if !sub.is_empty()
                    && !Path::new(sub).is_absolute()
                    && Path::new(sub)
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_))) =>
            {
                let d = target.join(sub);
                std::fs::create_dir_all(&d).with_context(|| format!("creating {}", d.display()))?;
                d
            }
            _ => {
                std::fs::create_dir_all(target)
                    .with_context(|| format!("creating {}", target.display()))?;
                target.to_path_buf()
            }
        };
        // Files found by a pattern keep their own name.
        let name = if file.pattern {
            found
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| file.name.clone())
        } else {
            file.name.clone()
        };
        let dest = dest_dir.join(&name);
        if dest == found {
            continue;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&dest) {
            if !meta.file_type().is_symlink() {
                // Without symbolic links (Windows) Irori places copies; one of
                // the same size is already in place. Any other real file is
                // the user's and is never replaced.
                if cfg!(not(unix)) && std::fs::metadata(&found).is_ok_and(|f| f.len() == meta.len())
                {
                    linked += 1;
                }
                continue;
            }
            let _ = std::fs::remove_file(&dest);
        }
        link(&found, &dest).with_context(|| format!("linking {}", dest.display()))?;
        linked += 1;
    }
    Ok(linked)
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
mod tests {
    use super::*;

    fn psx() -> &'static System {
        systems::get("psx").unwrap()
    }

    #[test]
    fn scans_hashes_once_and_reports_status() {
        let root = crate::test_root("bios");
        let bios = root.join("bios");
        std::fs::create_dir_all(bios.join("sony")).unwrap();
        // A file with a known name but unknown content.
        std::fs::write(bios.join("sony/SCPH5501.BIN"), b"not a real bios").unwrap();
        std::fs::write(bios.join("notes.txt"), b"ignored").unwrap();
        let index = scan(&bios, &BiosIndex::default()).unwrap();
        assert_eq!(index.files.len(), 1);
        let s = status(psx(), &index);
        assert_eq!(s.state, SystemState::Unrecognized);
        assert_eq!(s.files[0].state, FileState::Unrecognized);

        // A known digest is recognised whatever the file is called.
        let mut index = index;
        index.files.push(IndexedFile {
            path: bios.join("renamed.bin"),
            size: 524288,
            mtime: 0,
            md5: "8dd7d5296a650fac7319bce665a6a53c".into(),
        });
        let s = status(psx(), &index);
        assert_eq!(s.state, SystemState::Ready);
        let jp = s.files.iter().find(|f| f.name == "scph5500.bin").unwrap();
        assert_eq!(jp.state, FileState::Ready);

        // Unchanged files keep their digest without hashing.
        let mut previous = cached_index();
        previous.files[0].md5 = "cafe".into();
        let again = scan(&bios, &previous).unwrap();
        assert_eq!(again.files[0].md5, "cafe");
    }

    #[test]
    fn systems_without_files_are_missing_or_optional() {
        let empty = BiosIndex::default();
        assert_eq!(status(psx(), &empty).state, SystemState::Missing);
        let gba = systems::get("gba").unwrap();
        assert_eq!(status(gba, &empty).state, SystemState::Optional);
        let snes = systems::get("snes").unwrap();
        assert_eq!(status(snes, &empty).state, SystemState::Ready);
    }

    #[test]
    fn patterns_find_bios_files_with_many_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("SCPH-70012_BIOS_V12.bin");
        std::fs::write(&file, b"x").unwrap();
        let index = BiosIndex {
            root: dir.path().into(),
            roots: vec![dir.path().into()],
            files: vec![IndexedFile {
                path: file.clone(),
                size: 1,
                mtime: 0,
                md5: "00".into(),
            }],
        };
        let ps2 = systems::get("ps2").unwrap();
        assert_eq!(status(ps2, &index).state, SystemState::Ready);
        assert_eq!(
            status(ps2, &BiosIndex::default()).state,
            SystemState::Missing
        );
        let target = dir.path().join("bios");
        assert_eq!(link_into(ps2, &index, &target).unwrap(), 1);
        assert!(target.join("SCPH-70012_BIOS_V12.bin").exists());
    }

    #[test]
    fn links_found_files_under_expected_names() {
        let dir = tempfile::tempdir().unwrap();
        let mine = dir.path().join("my-gba.bin");
        std::fs::write(&mine, b"x").unwrap();
        let index = BiosIndex {
            root: dir.path().into(),
            roots: vec![dir.path().into()],
            files: vec![IndexedFile {
                path: mine.clone(),
                size: 1,
                mtime: 0,
                md5: "a860e8c0b6d573d191e4ec7db1b1e4f6".into(),
            }],
        };
        let target = dir.path().join("system");
        let gba = systems::get("gba").unwrap();
        assert_eq!(link_into(gba, &index, &target).unwrap(), 1);
        assert_eq!(std::fs::read(target.join("gba_bios.bin")).unwrap(), b"x");
        // Linking again replaces the link.
        assert_eq!(link_into(gba, &index, &target).unwrap(), 1);
    }

    #[test]
    fn scans_multiple_per_system_roots_and_prefers_system_folder() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared");
        let ps2_dir = dir.path().join("ps2-only");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&ps2_dir).unwrap();
        let shared_ps2 = shared.join("SCPH-70012_BIOS_V12.bin");
        let dedicated_ps2 = ps2_dir.join("SCPH-70012_BIOS_V12.bin");
        std::fs::write(&shared_ps2, b"shared").unwrap();
        std::fs::write(&dedicated_ps2, b"dedicated").unwrap();

        let index = scan_roots_in_memory(&[shared.clone(), ps2_dir.clone()], &BiosIndex::default());
        assert_eq!(index.all_roots(), vec![shared.as_path(), ps2_dir.as_path()]);

        let ps2 = systems::get("ps2").unwrap();
        let st = status_with_root(ps2, &index, Some(&ps2_dir));
        assert_eq!(st.state, SystemState::Ready);
        assert_eq!(st.files[0].found.as_deref(), Some(dedicated_ps2.as_path()));
    }

    #[test]
    fn detects_existing_bios_folders_and_skips_configured_ones() {
        let dir = tempfile::tempdir().unwrap();
        let emudeck = dir.path().join("emudeck-bios");
        let empty = dir.path().join("empty");
        let configured = dir.path().join("already-set");
        std::fs::create_dir_all(&emudeck).unwrap();
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(&configured).unwrap();
        std::fs::write(emudeck.join("SCPH-70012_BIOS_V12.bin"), b"ps2").unwrap();
        std::fs::write(configured.join("SCPH-70012_BIOS_V12.bin"), b"ps2").unwrap();

        let candidates = vec![
            ("EmuDeck".into(), emudeck.clone()),
            ("Empty".into(), empty),
            ("Configured".into(), configured.clone()),
        ];
        let detected = detect_bios_folders_from(&candidates, &[configured]);
        assert_eq!(detected.len(), 1);
        assert_eq!(detected[0].label, "EmuDeck");
        assert_eq!(detected[0].path, emudeck);
        assert!(detected[0].systems.contains(&"ps2".to_string()));
    }

    #[test]
    fn imports_individual_bios_files_into_managed_folder() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("SCPH-70012_BIOS_V12.bin");
        let dest = dir.path().join("managed").join("ps2");
        std::fs::write(&src, b"ps2-dump").unwrap();

        let count = import_files_into(&dest, &[src]).unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            std::fs::read(dest.join("SCPH-70012_BIOS_V12.bin")).unwrap(),
            b"ps2-dump"
        );
    }

    #[test]
    fn links_subdir_bios_files_into_expected_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let src_root = dir.path().join("bios");
        let sys_dir = dir.path().join("system");
        std::fs::create_dir_all(&src_root).unwrap();
        std::fs::write(src_root.join("cdimono1.zip"), b"PKcdi").unwrap();
        let index = scan_roots_in_memory(std::slice::from_ref(&src_root), &BiosIndex::default());
        let cdi = systems::get("cdi").unwrap();
        assert_eq!(status(cdi, &index).state, SystemState::Ready);
        assert_eq!(link_into(cdi, &index, &sys_dir).unwrap(), 1);
        assert!(sys_dir.join("same_cdi/bios/cdimono1.zip").exists());
    }
}
