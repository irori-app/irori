//! Layered scoring and ambiguity decision rules for [`super::detect`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use irori_core::InstallPlatform;

use super::binary;
use super::{
    DetectDecision, DirIndex, ExecutableCandidate, ExecutableSignal, ExecutableSource, RawEntry,
    squash, stem_lower,
};

/// Score threshold at or above which a candidate has a certain signal
/// (manifest or engine layout).
const CERTAIN_SCORE: i32 = 1000;

/// Minimum lead the top candidate must hold over the runner-up to decide
/// without asking the user.
const CONFIDENT_MARGIN: i32 = 80;

/// Minimum score required for a non-certain pick to count as confident when
/// multiple candidates exist.
const STRONG_MIN_SCORE: i32 = 200;

pub(super) fn score_entry(
    entry: RawEntry,
    dir_indices: &HashMap<PathBuf, DirIndex>,
    manifest_rel_paths: &HashSet<PathBuf>,
    manifest_stems: &HashSet<String>,
    root_folder_sq: &str,
    title_sq: &str,
    mixed_platforms: bool,
) -> ExecutableCandidate {
    let mut score: i32 = 0;
    let mut signals: Vec<ExecutableSignal> = Vec::new();
    let mut source = ExecutableSource::BestGuess;

    let file_name_lower = entry
        .rel_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let stem_low = stem_lower(&entry.rel_path);
    let stem_sq = squash(&stem_low);
    let parent_rel = entry.rel_path.parent().unwrap_or(Path::new(""));
    let parent_name_sq = parent_rel
        .file_name()
        .map(|n| squash(&n.to_string_lossy()))
        .unwrap_or_default();

    // 1. Certain: manifest or caller preferred_names.
    if manifest_rel_paths.contains(&entry.rel_path)
        || (!stem_low.is_empty() && manifest_stems.contains(&stem_low))
    {
        score += 2000;
        signals.push(ExecutableSignal::Manifest);
        source = ExecutableSource::Manifest;
    }

    // 2. Certain: engine layouts inside the candidate's own folder.
    if let Some(dir_idx) = dir_indices.get(parent_rel)
        && let Some(engine_sig) = detect_engine_layout(&entry, &file_name_lower, &stem_low, dir_idx)
    {
        score += 1200;
        signals.push(engine_sig);
        if source != ExecutableSource::Manifest {
            source = ExecutableSource::EngineLayout;
        }
    }

    // 3. Strong: folder name similarity (root folder ranks above a nested
    //    subfolder's own name so `Tools/Tools.exe` never outranks `<Title>.exe`
    //    at the root).
    let root_match = match_kind(&stem_sq, root_folder_sq);
    let parent_match = match_kind(&stem_sq, &parent_name_sq);
    let (folder_bonus, folder_sig) = match (root_match, parent_match) {
        (NameMatchKind::Exact, _) => (350, Some(ExecutableSignal::FolderNameExact)),
        (NameMatchKind::Contains, _) => (240, Some(ExecutableSignal::FolderNameContains)),
        (NameMatchKind::Prefix, _) => (140, Some(ExecutableSignal::FolderNamePrefix)),
        (NameMatchKind::None, NameMatchKind::Exact) => {
            (260, Some(ExecutableSignal::FolderNameExact))
        }
        (NameMatchKind::None, NameMatchKind::Contains) => {
            (180, Some(ExecutableSignal::FolderNameContains))
        }
        (NameMatchKind::None, NameMatchKind::Prefix) => {
            (100, Some(ExecutableSignal::FolderNamePrefix))
        }
        (NameMatchKind::None, NameMatchKind::None) => (0, None),
    };
    if let Some(sig) = folder_sig {
        score += folder_bonus;
        signals.push(sig);
        if source == ExecutableSource::BestGuess {
            source = ExecutableSource::NameMatch;
        }
    }

    // 4. Strong: game title similarity.
    match match_kind(&stem_sq, title_sq) {
        NameMatchKind::Exact => {
            score += 380;
            signals.push(ExecutableSignal::TitleExact);
            if source == ExecutableSource::BestGuess {
                source = ExecutableSource::NameMatch;
            }
        }
        NameMatchKind::Contains => {
            score += 260;
            signals.push(ExecutableSignal::TitleContains);
            if source == ExecutableSource::BestGuess {
                source = ExecutableSource::NameMatch;
            }
        }
        NameMatchKind::Prefix => {
            score += 140;
            signals.push(ExecutableSignal::TitlePrefix);
            if source == ExecutableSource::BestGuess {
                source = ExecutableSource::NameMatch;
            }
        }
        NameMatchKind::None => {}
    }

    // 5. Moderate: shallow depth.
    let depth_bonus = 40i32
        .saturating_sub((entry.depth as i32).saturating_mul(15))
        .max(0);
    if depth_bonus > 0 {
        score += depth_bonus;
        signals.push(ExecutableSignal::ShallowDepth);
    }

    // 6. Moderate: native build over Windows when mixed platforms are scanned,
    //    and 64-bit over 32-bit (margin > CONFIDENT_MARGIN so `Game.x86_64`
    //    cleanly wins over a sibling `Game.x86`).
    if mixed_platforms && entry.platform != InstallPlatform::Windows {
        score += 120;
        signals.push(ExecutableSignal::NativeBuild);
    }
    let path_lower = entry.rel_path.to_string_lossy().to_ascii_lowercase();
    let is_64 = entry.is_64bit
        || path_lower.contains("x86_64")
        || path_lower.contains("win64")
        || path_lower.contains("amd64")
        || path_lower.contains("64");
    if is_64 {
        score += 90;
        signals.push(ExecutableSignal::SixtyFourBit);
    }

    // 7. Moderate: shell script beside a binary of the same name (beats a
    //    64-bit sibling binary by > CONFIDENT_MARGIN because wrapper scripts
    //    set up `LD_LIBRARY_PATH` / working dir first).
    if entry.is_script {
        let has_sibling_binary = dir_indices
            .get(parent_rel)
            .is_some_and(|idx| idx.binary_stems.contains(&stem_low));
        if has_sibling_binary {
            score += 180;
            signals.push(ExecutableSignal::WrapperScript);
        } else if file_name_lower == "start.sh" {
            score += 100;
            signals.push(ExecutableSignal::WrapperScript);
        }
    }

    // 8. Negative: tool / launcher / config / settings / editor / server penalty
    //    (skipped if the game's title or folder contains the word, or if explicitly
    //    named in a manifest).
    if source != ExecutableSource::Manifest {
        let is_tool = binary::TOOL_WORDS.iter().any(|word| {
            stem_sq.contains(word)
                && !title_sq.contains(word)
                && !root_folder_sq.contains(word)
                && !parent_name_sq.contains(word)
        });
        if is_tool {
            score -= 500;
            signals.push(ExecutableSignal::ToolPenalty);
        }
    }

    ExecutableCandidate {
        rel_path: entry.rel_path,
        platform: entry.platform,
        score,
        source,
        signals,
        size: entry.size,
        depth: entry.depth,
    }
}

fn detect_engine_layout(
    entry: &RawEntry,
    file_name_lower: &str,
    stem_low: &str,
    dir_idx: &DirIndex,
) -> Option<ExecutableSignal> {
    if stem_low.is_empty() {
        return None;
    }

    // Unity: `<Name>_Data/` beside `<Name>.exe` / `<Name>.x86_64` / `<Name>.x86` /
    // `<Name>.app` / extensionless `<Name>`.
    if dir_idx.data_dir_stems.contains(stem_low) {
        return Some(ExecutableSignal::UnityLayout);
    }

    // Unreal: `<Project>/` and `Engine/` beside `<Project>.exe` / `<Project>.sh` / `<Project>`.
    if dir_idx.subdirs_lower.contains("engine") && dir_idx.subdirs_lower.contains(stem_low) {
        return Some(ExecutableSignal::UnrealLayout);
    }

    // Godot: `<Name>.pck` beside `<Name>.exe` / `<Name>.x86_64` / `<Name>.x86` / `<Name>`.
    if dir_idx.pck_stems.contains(stem_low) {
        return Some(ExecutableSignal::GodotLayout);
    }

    // Ren'Py: `renpy/` and `game/` beside `<Name>.sh` / `<Name>.exe` / `<Name>.app`.
    if dir_idx.subdirs_lower.contains("renpy") && dir_idx.subdirs_lower.contains("game") {
        let matches_renpy_entry = match entry.platform {
            InstallPlatform::Linux => file_name_lower.ends_with(".sh"),
            InstallPlatform::Windows => file_name_lower.ends_with(".exe"),
            InstallPlatform::Mac => file_name_lower.ends_with(".app"),
            InstallPlatform::Browser => false,
        };
        if matches_renpy_entry {
            return Some(ExecutableSignal::RenPyLayout);
        }
    }

    // RPG Maker MV/MZ (NW.js): `www/` or `package.json` beside `Game.exe` / `nw` / `Game`.
    if dir_idx.subdirs_lower.contains("www") || dir_idx.files_lower.contains("package.json") {
        let is_rpg_maker_entry = matches!(
            file_name_lower,
            "game.exe" | "nw" | "nw.exe" | "game" | "game.app"
        );
        if is_rpg_maker_entry {
            return Some(ExecutableSignal::RpgMakerLayout);
        }
    }

    None
}

pub(super) fn decide(candidates: &[ExecutableCandidate]) -> DetectDecision {
    let Some(first) = candidates.first() else {
        return DetectDecision::None;
    };
    if candidates.len() == 1 {
        return if first.score >= CERTAIN_SCORE {
            DetectDecision::Certain
        } else {
            DetectDecision::Confident
        };
    }
    let Some(second) = candidates.get(1) else {
        return DetectDecision::Confident;
    };

    if first.score >= CERTAIN_SCORE {
        if second.score >= CERTAIN_SCORE
            && first.score.saturating_sub(second.score) < CONFIDENT_MARGIN
        {
            DetectDecision::Ambiguous
        } else {
            DetectDecision::Certain
        }
    } else if first.score >= STRONG_MIN_SCORE
        && first.score.saturating_sub(second.score) >= CONFIDENT_MARGIN
    {
        DetectDecision::Confident
    } else {
        DetectDecision::Ambiguous
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum NameMatchKind {
    None,
    Prefix,
    Contains,
    Exact,
}

fn match_kind(candidate: &str, target: &str) -> NameMatchKind {
    if candidate.is_empty() || target.is_empty() {
        return NameMatchKind::None;
    }
    if candidate == target {
        return NameMatchKind::Exact;
    }
    if candidate.len() >= 3
        && target.len() >= 3
        && (target.contains(candidate) || candidate.contains(target))
    {
        return NameMatchKind::Contains;
    }
    if candidate.len() >= 3
        && target.len() >= 3
        && candidate.chars().take(3).eq(target.chars().take(3))
    {
        return NameMatchKind::Prefix;
    }
    NameMatchKind::None
}
