//! Per-collection launch preparation for local eXo games.
//!
//! Keeps collection-specific config derivation and argument injection out of
//! `EmulationStore::launch` so all 9 eXo collections share one clean launch
//! pipeline.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::cmd_spec::CommandSpec;
use irori_engines::{EngineKind, EngineManifest, GameFile};
use serde_json::Value;

use super::{
    ExoCollectionKind, ExoEntryMeta, apple2gs, conf, dreamm, interactive_fiction, scummvm, win9x,
};

/// Extra launch adjustments produced while preparing an eXo title.
pub struct PreparedExoLaunch {
    pub cwd: Option<PathBuf>,
    pub flatpak_root: PathBuf,
    scummvm_platform: Option<&'static str>,
    box86: Option<win9x::Box86Launch>,
}

impl PreparedExoLaunch {
    /// Apply any collection-specific CLI flags, working directory, and Flatpak
    /// root filesystem grant to `command`.
    pub fn apply(&self, command: &mut CommandSpec, is_flatpak: bool) {
        if let Some(platform) = self.scummvm_platform {
            scummvm::inject_platform_arg(command, platform);
        }
        if let Some(box86) = self.box86.as_ref() {
            win9x::inject_86box_args(command, box86);
        }
        if let Some(cwd) = self.cwd.as_ref() {
            command.cwd = Some(cwd.clone());
        }
        if is_flatpak {
            inject_flatpak_filesystem(command, &self.flatpak_root);
        }
    }
}

/// Update a `RomEntry`'s installed state and effective launch path after
/// extracting or removing a local eXo archive.
pub fn sync_installed_state(entry: &mut crate::scan::RomEntry, installed: bool) {
    let Some(meta) = entry.exo.as_mut() else {
        return;
    };
    meta.installed = installed;
    if installed && meta.collection == ExoCollectionKind::ExoAppleIigs && meta.conf_path.is_none() {
        meta.conf_path = apple2gs::find_config(&meta.config_dir, &meta.game_dir);
    }
    entry.path = super::compute_entry_path(
        meta.collection,
        installed,
        &meta.game_dir,
        &meta.config_dir,
        meta.conf_path.as_deref(),
        meta.archive_path.as_deref(),
    );
}

/// Grant a Flatpak emulator access to an extra host directory (such as an eXo
/// collection root referenced by a generated launch `.conf` under cache).
pub fn inject_flatpak_filesystem(command: &mut CommandSpec, dir: &Path) {
    let is_flatpak = command
        .program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "flatpak");
    let is_run = command
        .args
        .first()
        .and_then(|a| a.to_str())
        .is_some_and(|a| a == "run");
    if !is_flatpak || !is_run || dir.as_os_str().is_empty() {
        return;
    }
    let flag = std::ffi::OsString::from(format!("--filesystem={}", dir.display()));
    if !command.args.contains(&flag) {
        command.args.insert(1, flag);
    }
}

/// Prepare `effective_game` for launching `exo` under `manifest`, writing any
/// derived configs into `launch_dir` without modifying `exo.exo_root`.
pub fn prepare(
    exo: &ExoEntryMeta,
    manifest: &EngineManifest,
    launch_dir: &Path,
    app_key: &str,
    values: &BTreeMap<String, Value>,
    effective_game: &mut GameFile,
) -> Result<PreparedExoLaunch> {
    let mut prepared = PreparedExoLaunch {
        cwd: None,
        flatpak_root: exo.exo_root.clone(),
        scummvm_platform: None,
        box86: None,
    };

    match exo.collection {
        ExoCollectionKind::ExoWin9x => {
            if manifest.id == "86box" {
                let launch = win9x::prepare_86box_cfg(exo, launch_dir, app_key)?;
                effective_game.path = launch.cfg_path.clone();
                prepared.cwd = Some(launch.vm_dir.clone());
                prepared.box86 = Some(launch);
            } else if manifest.kind == EngineKind::Dosbox {
                let path = win9x::prepare_dosbox_x_conf(exo, launch_dir, app_key, values)?;
                effective_game.path = path;
                prepared.cwd = Some(conf::exo_host_base(exo));
            }
        }
        ExoCollectionKind::ExoAppleIigs => {
            let cfg = apple2gs::prepare_gsplus_config(exo, launch_dir, app_key)?;
            prepared.cwd = cfg.parent().map(Path::to_path_buf);
            effective_game.path = cfg;
        }
        ExoCollectionKind::ExoDreamm => {
            let target = dreamm::resolve_launch_target(exo)?;
            prepared.cwd = Some(target.clone());
            effective_game.path = target;
        }
        ExoCollectionKind::ExoIf => {
            let story = interactive_fiction::resolve_launch_target(exo)?;
            prepared.cwd = story.parent().map(Path::to_path_buf);
            effective_game.path = story;
        }
        ExoCollectionKind::ExoScummVm => {
            if manifest.kind == EngineKind::Scummvm {
                effective_game.path = exo.game_dir.clone();
                prepared.scummvm_platform = scummvm::detect_platform_code(&exo.config_dir);
            }
        }
        ExoCollectionKind::ExoDos
        | ExoCollectionKind::ExoWin3x
        | ExoCollectionKind::ExoDemoscene
        | ExoCollectionKind::ExoRlp => {
            if manifest.kind == EngineKind::Dosbox {
                let path = conf::prepare_dosbox_conf(exo, launch_dir, app_key, values)?;
                effective_game.path = path;
                prepared.cwd = Some(conf::exo_host_base(exo));
            }
        }
    }

    Ok(prepared)
}
