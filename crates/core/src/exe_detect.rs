//! Shared weighted executable detector for stores without a mandatory game
//! manifest (`itch.io`, `ZOOM Platform`, `Recomp`, `Sideload`).
//!
//! Every runnable candidate under an install folder is scored from layered
//! signals:
//!
//! 1. Certain (`>= 1000`): store/bundled manifests (`.itch.toml`, `.desktop`,
//!    caller `preferred_names`) and engine layouts (Unity, Unreal, Godot,
//!    Ren'Py, RPG Maker MV/MZ).
//! 2. Strong (`+120` to `+350`): executable stem matching the install folder
//!    name or the game's title.
//! 3. Moderate (`+10` to `+70`): shallow depth, native Linux build over
//!    Windows, 64-bit over 32-bit, shell wrapper script beside a binary.
//! 4. Negative (`-500`): tool/launcher/config/editor/server/crash names
//!    (skipped when the game's own title or folder contains that word).
//! 5. Tiebreak: file size descending, then path ascending.
//!
//! Blocking filesystem inspection: always run off the UI thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::InstallPlatform;

mod binary;
pub use binary::{auxiliary_process, auxiliary_program, wine_loader, wine_program};
mod score;

#[cfg(test)]
mod tests;

/// Default maximum folder depth walked below the install root.
pub const DEFAULT_MAX_DEPTH: usize = 4;

/// High-level reason the detector chose a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutableSource {
    #[default]
    Unknown,
    Manifest,
    EngineLayout,
    NameMatch,
    BestGuess,
    UserChosen,
}

impl ExecutableSource {
    pub fn is_unknown(&self) -> bool {
        *self == Self::Unknown
    }

    /// Concise English label for game logs.
    pub fn log_label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Manifest => "manifest",
            Self::EngineLayout => "engine layout",
            Self::NameMatch => "folder/title name",
            Self::BestGuess => "best guess",
            Self::UserChosen => "chosen by user",
        }
    }
}

/// Individual weighted signal that contributed to a candidate's score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutableSignal {
    Manifest,
    UnityLayout,
    UnrealLayout,
    GodotLayout,
    RenPyLayout,
    RpgMakerLayout,
    FolderNameExact,
    FolderNameContains,
    FolderNamePrefix,
    TitleExact,
    TitleContains,
    TitlePrefix,
    ShallowDepth,
    NativeBuild,
    SixtyFourBit,
    WrapperScript,
    ToolPenalty,
}

impl ExecutableSignal {
    pub fn log_name(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::UnityLayout => "unity_layout",
            Self::UnrealLayout => "unreal_layout",
            Self::GodotLayout => "godot_layout",
            Self::RenPyLayout => "renpy_layout",
            Self::RpgMakerLayout => "rpg_maker_layout",
            Self::FolderNameExact => "folder_exact",
            Self::FolderNameContains => "folder_contains",
            Self::FolderNamePrefix => "folder_prefix",
            Self::TitleExact => "title_exact",
            Self::TitleContains => "title_contains",
            Self::TitlePrefix => "title_prefix",
            Self::ShallowDepth => "shallow_depth",
            Self::NativeBuild => "native_build",
            Self::SixtyFourBit => "64_bit",
            Self::WrapperScript => "wrapper_script",
            Self::ToolPenalty => "tool_penalty",
        }
    }
}

/// One scored runnable candidate relative to the install root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutableCandidate {
    /// Path relative to the game's install root.
    pub rel_path: PathBuf,
    pub platform: InstallPlatform,
    pub score: i32,
    pub source: ExecutableSource,
    pub signals: Vec<ExecutableSignal>,
    pub size: u64,
    pub depth: usize,
}

impl ExecutableCandidate {
    /// Path as a slash-separated display string.
    pub fn rel_string(&self) -> String {
        self.rel_path.to_string_lossy().into_owned()
    }

    /// One-line explanation suitable for game logs.
    pub fn log_line(&self) -> String {
        let sigs: Vec<&str> = self.signals.iter().map(|s| s.log_name()).collect();
        format!(
            "{} [source={}, score={}, signals={}]",
            self.rel_path.display(),
            self.source.log_label(),
            self.score,
            if sigs.is_empty() {
                "none".to_string()
            } else {
                sigs.join(",")
            }
        )
    }
}

/// Confidence level of [`DetectResult::best`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectDecision {
    /// Decided by a manifest or exact engine layout.
    Certain,
    /// Decided clearly by a strong name signal (or lone candidate).
    Confident,
    /// No certain/strong signal decided or the top two candidates are close.
    Ambiguous,
    /// No runnable candidate was found.
    None,
}

/// Full outcome of running [`detect`] over a game folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectResult {
    pub best: Option<ExecutableCandidate>,
    pub decision: DetectDecision,
    /// All runnable candidates, sorted highest score first.
    pub candidates: Vec<ExecutableCandidate>,
}

impl DetectResult {
    pub fn is_ambiguous(&self) -> bool {
        self.decision == DetectDecision::Ambiguous
    }

    /// Concise summary written to install/update/game logs so wrong picks are
    /// easy to diagnose.
    pub fn log_summary(&self) -> String {
        let Some(best) = &self.best else {
            return "executable detection: no runnable candidate found".into();
        };
        let status = match self.decision {
            DetectDecision::Certain => "certain",
            DetectDecision::Confident => "confident",
            DetectDecision::Ambiguous => "ambiguous",
            DetectDecision::None => "none",
        };
        let mut msg = format!(
            "executable detection ({status}): picked {}",
            best.log_line()
        );
        if let Some(second) = self.candidates.get(1) {
            msg.push_str(&format!("; runner-up: {}", second.log_line()));
        }
        msg
    }
}

/// Configuration for one [`detect`] pass.
#[derive(Debug, Clone)]
pub struct DetectOptions {
    /// Game title used for title-similarity matching and tool-word exemptions.
    pub title: String,
    /// Target build platform, or `None` to consider any platform runnable on
    /// this host (used by sideload folder scans).
    pub platform: Option<InstallPlatform>,
    pub max_depth: usize,
    /// Store-provided preferred executable paths or stems (manifest tier).
    pub preferred_names: Vec<String>,
    /// Read `.itch.toml` in `root` when present.
    pub check_itch_manifest: bool,
    /// Read top-level `.desktop` files in `root` when present.
    pub check_desktop_manifests: bool,
    /// Skip `dosbox` / `scummvm` binaries and folders.
    pub skip_dosbox_scummvm: bool,
}

impl Default for DetectOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            platform: None,
            max_depth: DEFAULT_MAX_DEPTH,
            preferred_names: Vec::new(),
            check_itch_manifest: false,
            check_desktop_manifests: true,
            skip_dosbox_scummvm: false,
        }
    }
}

impl DetectOptions {
    pub fn for_platform(platform: InstallPlatform) -> Self {
        Self {
            platform: Some(platform),
            ..Default::default()
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn with_itch_manifest(mut self, enabled: bool) -> Self {
        self.check_itch_manifest = enabled;
        self
    }

    pub fn with_preferred_names(mut self, names: Vec<String>) -> Self {
        self.preferred_names = names;
        self
    }

    pub fn with_max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    pub fn with_skip_dosbox_scummvm(mut self, skip: bool) -> Self {
        self.skip_dosbox_scummvm = skip;
        self
    }
}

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
    crate::util::sort_by(&mut candidates, |a, b| {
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
