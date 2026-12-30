//! Shared weighted executable detector for stores without a mandatory game
//! manifest (`itch.io`, `ZOOM Platform`, `Recomp`, `Sideload`).
//!
//! Blocking filesystem inspection: always run off the UI thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use irori_core::InstallPlatform;
pub use irori_core::executable::{
    DEFAULT_MAX_DEPTH, DetectDecision, DetectOptions, DetectResult, ExecutableCandidate,
    ExecutableSignal, ExecutableSource,
};

mod binary;
mod score;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone)]
pub(super) struct RawEntry {
    pub(super) rel_path: PathBuf,
    pub(super) platform: InstallPlatform,
    pub(super) is_script: bool,
    pub(super) is_64bit: bool,
    pub(super) size: u64,
    pub(super) depth: usize,
}

/// Information about the directories and sidecar files inside one folder, used
/// to detect engine layouts without extra filesystem passes.
#[derive(Debug, Default)]
pub(super) struct DirIndex {
    pub(super) subdirs_lower: HashSet<String>,
    pub(super) files_lower: HashSet<String>,
    /// Original-case subdirectory names for case-insensitive `<Name>_Data` matching.
    pub(super) data_dir_stems: HashSet<String>,
    /// Lowercased stems of `.pck` files (Godot).
    pub(super) pck_stems: HashSet<String>,
    /// Lowercased stems of non-script binaries in this folder (for wrapper script boost).
    pub(super) binary_stems: HashSet<String>,
}

/// Detect and rank runnable executables under `root`.
pub fn detect(root: &Path, opts: &DetectOptions) -> DetectResult {
    if !root.is_dir() {
        return DetectResult {
            best: None,
            decision: DetectDecision::None,
            candidates: Vec::new(),
        };
    }

    let mut manifest_rel_paths: HashSet<PathBuf> = HashSet::new();
    let mut manifest_stems: HashSet<String> = HashSet::new();

    if opts.check_itch_manifest
        && let Some(rel) = binary::itch_manifest_path(root, opts.platform)
    {
        manifest_rel_paths.insert(rel);
    }
    if opts.check_desktop_manifests {
        for rel in binary::desktop_manifest_paths(root) {
            manifest_rel_paths.insert(rel);
        }
    }
    for raw in &opts.preferred_names {
        let trimmed = raw.trim().trim_start_matches("./");
        if trimmed.is_empty() {
            continue;
        }
        let rel = PathBuf::from(trimmed);
        if rel.is_relative()
            && !rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            && root.join(&rel).exists()
        {
            manifest_rel_paths.insert(rel);
        } else if let Some(stem) = Path::new(trimmed)
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        {
            manifest_stems.insert(stem);
        }
    }

    let mut raw_entries: Vec<RawEntry> = Vec::new();
    let mut dir_indices: HashMap<PathBuf, DirIndex> = HashMap::new();
    walk_dir(
        root,
        root,
        0,
        opts,
        &manifest_rel_paths,
        &mut raw_entries,
        &mut dir_indices,
    );

    // Ensure an explicitly named manifest path is always included even if it
    // lives inside a skipped directory or uses a tool-like name (e.g. `.itch.toml`
    // pointing to `bin/launcher.exe`).
    for rel in &manifest_rel_paths {
        if raw_entries.iter().any(|r| r.rel_path == *rel) {
            continue;
        }
        let abs = root.join(rel);
        let Ok(meta) = std::fs::metadata(&abs) else {
            continue;
        };
        let depth = rel.components().count().saturating_sub(1);
        let platform = opts
            .platform
            .unwrap_or_else(|| infer_platform_from_path(&abs));
        raw_entries.push(RawEntry {
            rel_path: rel.clone(),
            platform,
            is_script: abs
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sh") || e.eq_ignore_ascii_case("bat")),
            is_64bit: false,
            size: if meta.is_file() { meta.len() } else { 0 },
            depth,
        });
    }

    if raw_entries.is_empty() {
        return DetectResult {
            best: None,
            decision: DetectDecision::None,
            candidates: Vec::new(),
        };
    }

    let root_folder = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let root_folder_sq = squash(&root_folder);
    let title_sq = squash(&opts.title);

    let mut candidates: Vec<ExecutableCandidate> = raw_entries
        .into_iter()
        .map(|entry| {
            score::score_entry(
                entry,
                &dir_indices,
                &manifest_rel_paths,
                &manifest_stems,
                &root_folder_sq,
                &title_sq,
                opts.platform.is_none(),
            )
        })
        .collect();

    // Sort highest score first; tie-break by file size descending, then path
    // ascending for determinism.
    irori_core::util::sort_by(&mut candidates, |a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });

    let decision = score::decide(&candidates);
    let best = candidates.first().cloned();
    DetectResult {
        best,
        decision,
        candidates,
    }
}

fn infer_platform_from_path(path: &Path) -> InstallPlatform {
    let lower = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if lower.ends_with(".exe") || lower.ends_with(".bat") || lower.ends_with(".cmd") {
        InstallPlatform::Windows
    } else if lower.ends_with(".app") {
        InstallPlatform::Mac
    } else {
        InstallPlatform::Linux
    }
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    opts: &DetectOptions,
    manifest_rel_paths: &HashSet<PathBuf>,
    out: &mut Vec<RawEntry>,
    dir_indices: &mut HashMap<PathBuf, DirIndex>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let rel_dir = dir
        .strip_prefix(root)
        .unwrap_or(Path::new(""))
        .to_path_buf();
    let mut index = DirIndex::default();
    let mut subdirs_to_walk: Vec<PathBuf> = Vec::new();

    for entry in rd.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let lower = file_name.to_ascii_lowercase();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();

        if file_type.is_dir() {
            index.subdirs_lower.insert(lower.clone());
            if let Some(stem) = lower.strip_suffix("_data")
                && !stem.is_empty()
            {
                index.data_dir_stems.insert(stem.to_string());
            }
            if lower.ends_with(".app") {
                let wanted_mac = matches!(opts.platform, Some(InstallPlatform::Mac))
                    || (opts.platform.is_none() && cfg!(target_os = "macos"));
                if wanted_mac
                    && (manifest_rel_paths.contains(&rel)
                        || !binary::is_never_the_game(&lower, opts.skip_dosbox_scummvm))
                {
                    out.push(RawEntry {
                        rel_path: rel,
                        platform: InstallPlatform::Mac,
                        is_script: false,
                        is_64bit: true,
                        size: 0,
                        depth,
                    });
                }
                continue;
            }
            if depth < opts.max_depth && !binary::is_ignored_dir(&lower, opts.skip_dosbox_scummvm) {
                subdirs_to_walk.push(path);
            }
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        index.files_lower.insert(lower.clone());
        if let Some(stem) = lower.strip_suffix(".pck")
            && !stem.is_empty()
        {
            index.pck_stems.insert(stem.to_string());
        }

        let is_manifest = manifest_rel_paths.contains(&rel);
        if !is_manifest && binary::is_never_the_game(&lower, opts.skip_dosbox_scummvm) {
            continue;
        }

        let Some(probe) = binary::probe_file(&path, &lower, opts.platform) else {
            continue;
        };
        if !probe.is_script {
            let st = stem_lower(&path);
            if !st.is_empty() {
                index.binary_stems.insert(st);
            }
        }
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        out.push(RawEntry {
            rel_path: rel,
            platform: probe.platform,
            is_script: probe.is_script,
            is_64bit: probe.is_64bit,
            size,
            depth,
        });
    }

    dir_indices.insert(rel_dir, index);

    for sub in subdirs_to_walk {
        walk_dir(
            root,
            &sub,
            depth + 1,
            opts,
            manifest_rel_paths,
            out,
            dir_indices,
        );
    }
}

/// Lowercased file stem (stripping `.x86_64`, `.x86`, `.exe`, `.sh`, `.app`,
/// `.appimage`, etc.).
pub(crate) fn stem_lower(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    for ext in [
        ".x86_64",
        ".x86",
        ".exe",
        ".sh",
        ".bat",
        ".cmd",
        ".app",
        ".appimage",
    ] {
        if let Some(stripped) = name.strip_suffix(ext) {
            return stripped.to_string();
        }
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or(name)
}

/// Normalize a name for fuzzy comparison by removing case, spaces, and
/// punctuation.
pub fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
