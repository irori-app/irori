//! Pure data types describing executable detection results and candidate provenance.
//!
//! Filesystem scanning and binary probing live in `irori_core_io::exe_detect`;
//! keeping the plain serializable types here lets `GameInfo`, `InstalledInfo`,
//! and `Store::executable_candidates` stay decoupled from I/O utilities.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::InstallPlatform;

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

/// Full outcome of running executable detection over a game folder.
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

/// Configuration for one executable detection pass.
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
