//! Emulator save-file and save-state path resolution for managed and
//! standalone emulators.
//!
//! Resolves per-game save locations and compatible save-state locations using
//! [`crate::cheevos::Roots`], RetroArch's active `retroarch.cfg`, portable
//! layout isolation (`<data>/engines/home/<id>/`), and game serial detection.
//! Distinguishes single-file saves, per-game save directories, shared memory
//! card containers (explicitly marked unsupported so shared cards are never
//! clobbered), and unsupported emulators.

mod standalone;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use crate::cheevos::Roots;
use crate::discovery::{Installation, Origin};
use crate::host::Os;
use crate::retroarch::{config_value, is_users_own};

const RETROARCH_SAVE_EXTS: &[&str] = &[
    "srm", "sav", "eep", "sra", "fla", "mpk", "mcr", "mcd", "dsv", "rtc",
];
const EXTRA_OVERRIDE_EXTS: &[&str] = &["bup", "ram", "brm"];

/// Input context for resolving an emulated game's save and state locations.
#[derive(Debug, Clone)]
pub struct ResolveSaveInput<'a> {
    pub engine_id: &'a str,
    pub core: Option<&'a str>,
    pub system: &'a str,
    pub rom_path: &'a Path,
    pub rom_stem: &'a str,
    pub installation: Option<&'a Installation>,
    pub own_settings: bool,
    /// Explicit per-game `savesPath` override configured by the user.
    pub override_path: Option<&'a Path>,
}

/// Classification of how an emulator stores a game's saves on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveTargetKind {
    /// One (or a small set of) per-game save files inside `save_dir` named
    /// `<stem>.<ext>` (or `<stem>` when `default_ext` is empty for an explicit
    /// extensionless override file).
    SingleFile {
        save_dir: PathBuf,
        stem: String,
        extensions: Vec<String>,
        default_ext: String,
        states_dir: Option<PathBuf>,
        state_kind: StateFileKind,
    },
    /// A dedicated per-game save directory (synced as a deterministic zip).
    /// `scoped` is `true` only when the resolver verified the directory belongs
    /// exclusively to this single game (never for user-typed overrides or
    /// shared multi-game folders).
    GameDirectory {
        save_dir: PathBuf,
        states_dir: Option<PathBuf>,
        state_kind: StateFileKind,
        scoped: bool,
    },
    /// A shared memory card or volume holding multiple games' saves.
    /// Reported as unsupported in v1 so other games' progress is never touched.
    SharedContainer {
        container_path: PathBuf,
        reason: String,
    },
    /// The emulator or system has no automatic save layout mapping yet.
    Unsupported { reason: String },
}

/// Convention used to match per-game save-state files inside `states_dir`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StateFileKind {
    #[default]
    None,
    /// `<stem>.state`, `<stem>.state0`..`<stem>.state9`, `<stem>.state.auto`.
    Retroarch,
    /// `<stem>.ss0`..`<stem>.ss9`.
    Mgba,
    /// `<stem>.ml0`..`<stem>.ml9`, `<stem>.mln`.
    Melonds,
    /// `<stem>.s0`..`<stem>.s9`.
    Sameboy,
    /// `<stem>.st0`..`<stem>.st9`.
    N64Slot,
    /// `<stem>.yms` or `<stem>.*.yms`.
    Ymir,
    /// `<SERIAL>_*.ppst`.
    Ppsspp,
}

/// Resolved save and save-state mapping for one emulated game launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveTarget {
    pub engine_id: String,
    pub core: Option<String>,
    /// Canonical emulator slug sent to RomM (`"retroarch"` or engine ID).
    pub emulator_tag: String,
    pub kind: SaveTargetKind,
    /// Primary save file or folder path (used as `default_save_path` when set).
    pub primary_path: Option<PathBuf>,
}

impl SaveTarget {
    /// Whether this target supports automated RomM save sync in v1.
    pub fn is_supported(&self) -> bool {
        matches!(
            self.kind,
            SaveTargetKind::SingleFile { .. } | SaveTargetKind::GameDirectory { .. }
        )
    }

    /// Strict save-state compatibility guard: states are only synced when both
    /// emulator and core match identically (case-insensitively).
    pub fn is_state_compatible(
        &self,
        remote_emulator: Option<&str>,
        remote_core: Option<&str>,
    ) -> bool {
        let Some(rem_emu) = remote_emulator.map(str::trim).filter(|s| !s.is_empty()) else {
            return false;
        };
        if !rem_emu.eq_ignore_ascii_case(&self.emulator_tag) {
            return false;
        }
        match (
            self.core
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            remote_core.map(str::trim).filter(|s| !s.is_empty()),
        ) {
            (Some(local), Some(remote)) => local.eq_ignore_ascii_case(remote),
            (None, None) => true,
            _ => false,
        }
    }

    /// Discover the existing primary local save file for `SingleFile` targets,
    /// preferring the extension listed earliest when multiple exist.
    pub fn existing_single_save(&self) -> Option<PathBuf> {
        let SaveTargetKind::SingleFile {
            save_dir,
            stem,
            extensions,
            default_ext,
            ..
        } = &self.kind
        else {
            return None;
        };
        if extensions.is_empty() && default_ext.is_empty() {
            let exact = save_dir.join(stem);
            return exact.is_file().then_some(exact);
        }
        for ext in extensions {
            let candidate = save_dir.join(format!("{stem}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let entries = std::fs::read_dir(save_dir).ok()?;
        let stem_lower = stem.to_ascii_lowercase();
        let mut matches: Vec<PathBuf> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if !path.is_file() {
                    return None;
                }
                let fstem = path.file_stem()?.to_str()?;
                let fext = path.extension()?.to_str()?;
                let ext_ok = extensions.iter().any(|e| e.eq_ignore_ascii_case(fext));
                (ext_ok && fstem.to_ascii_lowercase() == stem_lower).then_some(path)
            })
            .collect();
        matches.sort();
        matches.into_iter().next()
    }

    /// Choose the safe local destination path for downloading a `SingleFile`
    /// save. Never joins an untrusted remote filename directly; only reuses an
    /// allowed save extension from `remote_file_name`.
    pub fn destination_single_save(&self, remote_file_name: Option<&str>) -> Option<PathBuf> {
        let SaveTargetKind::SingleFile {
            save_dir,
            stem,
            extensions,
            default_ext,
            ..
        } = &self.kind
        else {
            return None;
        };
        if let Some(existing) = self.existing_single_save() {
            return Some(existing);
        }
        if extensions.is_empty() && default_ext.is_empty() {
            return Some(save_dir.join(stem));
        }
        let chosen_ext = remote_file_name
            .and_then(|name| Path::new(name).extension().and_then(|e| e.to_str()))
            .and_then(|ext| {
                extensions
                    .iter()
                    .find(|allowed| allowed.eq_ignore_ascii_case(ext))
            })
            .map(String::as_str)
            .unwrap_or(default_ext.as_str());
        if chosen_ext.is_empty() {
            Some(save_dir.join(stem))
        } else {
            Some(save_dir.join(format!("{stem}.{chosen_ext}")))
        }
    }

    /// Discover local per-game save-state files for this target, sorted by name.
    pub fn discover_state_files(&self) -> Vec<PathBuf> {
        let (Some(states_dir), Some(prefix)) = (self.states_dir(), self.state_prefix()) else {
            return Vec::new();
        };
        let state_kind = self.state_kind();
        if state_kind == StateFileKind::None || prefix.is_empty() {
            return Vec::new();
        }
        let Ok(entries) = std::fs::read_dir(states_dir) else {
            return Vec::new();
        };
        let mut out: Vec<PathBuf> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if !path.is_file() {
                    return None;
                }
                let fname = path.file_name()?.to_str()?;
                matches_state_file(fname, prefix, state_kind).then_some(path)
            })
            .collect();
        out.sort();
        out
    }

    /// Return the states directory if save-state sync is mapped for this target.
    pub fn states_dir(&self) -> Option<&Path> {
        match &self.kind {
            SaveTargetKind::SingleFile { states_dir, .. }
            | SaveTargetKind::GameDirectory { states_dir, .. } => states_dir.as_deref(),
            _ => None,
        }
    }

    /// Return the state-file naming convention for this target.
    pub fn state_kind(&self) -> StateFileKind {
        match &self.kind {
            SaveTargetKind::SingleFile { state_kind, .. }
            | SaveTargetKind::GameDirectory { state_kind, .. } => *state_kind,
            _ => StateFileKind::None,
        }
    }

    /// Return the expected local file stem / prefix for state filenames.
    pub fn state_prefix(&self) -> Option<&str> {
        match &self.kind {
            SaveTargetKind::SingleFile { stem, .. } => Some(stem.as_str()),
            SaveTargetKind::GameDirectory { save_dir, .. } => {
                save_dir.file_name().and_then(|n| n.to_str())
            }
            _ => None,
        }
    }
}

/// Validate whether `file_name` matches a save state for `prefix` under `kind`.
pub fn matches_state_file(file_name: &str, prefix: &str, kind: StateFileKind) -> bool {
    let lower = file_name.to_ascii_lowercase();
    let pref = prefix.to_ascii_lowercase();
    match kind {
        StateFileKind::None => false,
        StateFileKind::Retroarch => {
            let Some(rest) = lower.strip_prefix(&pref) else {
                return false;
            };
            let Some(after) = rest.strip_prefix(".state") else {
                return false;
            };
            after.is_empty() || after == ".auto" || after.chars().all(|c| c.is_ascii_digit())
        }
        StateFileKind::Mgba => match_numbered_ext(&lower, &pref, ".ss"),
        StateFileKind::Melonds => {
            lower == format!("{pref}.mln") || match_numbered_ext(&lower, &pref, ".ml")
        }
        StateFileKind::Sameboy => match_numbered_ext(&lower, &pref, ".s"),
        StateFileKind::N64Slot => match_numbered_ext(&lower, &pref, ".st"),
        StateFileKind::Ymir => lower.starts_with(&pref) && lower.ends_with(".yms"),
        StateFileKind::Ppsspp => {
            lower.starts_with(&pref) && lower.ends_with(".ppst") && lower.contains('_')
        }
    }
}

fn match_numbered_ext(lower: &str, pref: &str, ext_prefix: &str) -> bool {
    let Some(rest) = lower.strip_prefix(pref) else {
        return false;
    };
    let Some(digits) = rest.strip_prefix(ext_prefix) else {
        return false;
    };
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

/// Resolve save and save-state targets for an emulated game.
pub fn resolve(input: &ResolveSaveInput<'_>, roots: &Roots) -> SaveTarget {
    let engine_id = input.engine_id.to_ascii_lowercase();
    let core = input
        .core
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let stem = effective_stem(input.rom_path, input.rom_stem);

    if let Some(custom) = input.override_path.filter(|p| !p.as_os_str().is_empty()) {
        return resolve_override(&engine_id, core, &stem, custom);
    }

    if engine_id == "retroarch" {
        return resolve_retroarch(input, roots, core, stem);
    }
    standalone::resolve_standalone(&engine_id, input, roots, core, stem)
}

pub(super) fn effective_stem(rom_path: &Path, rom_stem: &str) -> String {
    let trimmed = rom_stem.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    rom_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("save")
        .to_string()
}

pub(super) fn unsupported(engine_id: &str, core: Option<String>, reason: String) -> SaveTarget {
    SaveTarget {
        engine_id: engine_id.to_string(),
        core,
        emulator_tag: engine_id.to_string(),
        kind: SaveTargetKind::Unsupported { reason },
        primary_path: None,
    }
}

fn resolve_override(
    engine_id: &str,
    core: Option<String>,
    stem: &str,
    custom: &Path,
) -> SaveTarget {
    let is_explicit_file = custom.is_file()
        || (!custom.is_dir()
            && custom
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| {
                    RETROARCH_SAVE_EXTS
                        .iter()
                        .chain(EXTRA_OVERRIDE_EXTS.iter())
                        .any(|a| a.eq_ignore_ascii_case(ext))
                }));
    if is_explicit_file {
        let save_dir = custom
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let file_stem = custom
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(stem)
            .to_string();
        let explicit_ext = custom
            .extension()
            .and_then(|e| e.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let (extensions, default_ext) = match explicit_ext {
            Some(ext) => (vec![ext.clone()], ext),
            None => (Vec::new(), String::new()),
        };
        return SaveTarget {
            engine_id: engine_id.to_string(),
            core,
            emulator_tag: engine_id.to_string(),
            kind: SaveTargetKind::SingleFile {
                save_dir,
                stem: file_stem,
                extensions,
                default_ext,
                states_dir: None,
                state_kind: StateFileKind::None,
            },
            primary_path: Some(custom.to_path_buf()),
        };
    }
    SaveTarget {
        engine_id: engine_id.to_string(),
        core,
        emulator_tag: engine_id.to_string(),
        kind: SaveTargetKind::GameDirectory {
            save_dir: custom.to_path_buf(),
            states_dir: None,
            state_kind: StateFileKind::None,
            scoped: false,
        },
        primary_path: Some(custom.to_path_buf()),
    }
}

fn resolve_retroarch(
    input: &ResolveSaveInput<'_>,
    roots: &Roots,
    core: Option<String>,
    stem: String,
) -> SaveTarget {
    let cfg_path = retroarch_config_path(input.installation, input.own_settings, roots);
    let cfg_text = std::fs::read_to_string(&cfg_path).unwrap_or_default();
    let program_dir = input
        .installation
        .and_then(|i| i.program.parent())
        .map(Path::to_path_buf);
    let rom_dir = input
        .rom_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);

    let default_saves = if !input.own_settings {
        roots.retroarch_home.join("saves")
    } else if let Some(prog) = &program_dir {
        prog.join("saves")
    } else {
        roots.retroarch_home.join("saves")
    };
    let default_states = if !input.own_settings {
        roots.retroarch_home.join("states")
    } else if let Some(prog) = &program_dir {
        prog.join("states")
    } else {
        roots.retroarch_home.join("states")
    };

    let mut save_dir = resolve_retroarch_dir(
        config_value(&cfg_text, "savefile_directory").as_deref(),
        program_dir.as_deref(),
        rom_dir.as_deref(),
        &default_saves,
    );
    let mut states_dir = resolve_retroarch_dir(
        config_value(&cfg_text, "savestate_directory").as_deref(),
        program_dir.as_deref(),
        rom_dir.as_deref(),
        &default_states,
    );

    if cfg_bool(&cfg_text, "sort_savefiles_enable")
        && let Some(core_name) = core.as_deref()
    {
        save_dir = save_dir.join(core_name);
    }
    if cfg_bool(&cfg_text, "sort_savefiles_by_content_enable")
        && let Some(content_dir) = rom_dir
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
    {
        save_dir = save_dir.join(content_dir);
    }
    if cfg_bool(&cfg_text, "sort_savestates_enable")
        && let Some(core_name) = core.as_deref()
    {
        states_dir = states_dir.join(core_name);
    }
    if cfg_bool(&cfg_text, "sort_savestates_by_content_enable")
        && let Some(content_dir) = rom_dir
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
    {
        states_dir = states_dir.join(content_dir);
    }

    let target = SaveTarget {
        engine_id: "retroarch".to_string(),
        core,
        emulator_tag: "retroarch".to_string(),
        kind: SaveTargetKind::SingleFile {
            save_dir: save_dir.clone(),
            stem: stem.clone(),
            extensions: RETROARCH_SAVE_EXTS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            default_ext: "srm".to_string(),
            states_dir: Some(states_dir),
            state_kind: StateFileKind::Retroarch,
        },
        primary_path: None,
    };
    let primary_path = target
        .existing_single_save()
        .or_else(|| Some(save_dir.join(format!("{stem}.srm"))));
    SaveTarget {
        primary_path,
        ..target
    }
}

fn retroarch_config_path(
    install: Option<&Installation>,
    own_settings: bool,
    roots: &Roots,
) -> PathBuf {
    if own_settings {
        if let Some(inst) = install {
            if is_users_own(inst)
                && let Some(dir) = inst.program.parent()
            {
                return dir.join("retroarch.cfg");
            }
            if inst.origin == Origin::Flatpak {
                return roots
                    .home
                    .join(".var/app/org.libretro.RetroArch/config/retroarch/retroarch.cfg");
            }
        }
        return match roots.os {
            Os::Linux => roots.xdg_config.join("retroarch/retroarch.cfg"),
            Os::Macos => roots
                .home
                .join("Library/Application Support/RetroArch/config/retroarch.cfg"),
            Os::Windows => roots.home.join("AppData/Roaming/RetroArch/retroarch.cfg"),
        };
    }
    roots.retroarch_home.join("retroarch.cfg")
}

fn resolve_retroarch_dir(
    configured: Option<&str>,
    program_dir: Option<&Path>,
    rom_dir: Option<&Path>,
    fallback: &Path,
) -> PathBuf {
    let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback.to_path_buf();
    };
    if raw.eq_ignore_ascii_case("default") {
        return rom_dir.unwrap_or(fallback).to_path_buf();
    }
    if let Some(rel) = raw.strip_prefix(':') {
        let base = program_dir.unwrap_or(fallback);
        return base.join(rel.trim_start_matches(['/', '\\']));
    }
    let expanded = irori_core::paths::expand_home(raw);
    if expanded.is_absolute() {
        expanded
    } else {
        program_dir.unwrap_or(fallback).join(expanded)
    }
}

fn cfg_bool(text: &str, key: &str) -> bool {
    config_value(text, key).is_some_and(|v| v.eq_ignore_ascii_case("true"))
}
