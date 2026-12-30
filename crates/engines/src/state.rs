//! What Irori installed and what the user chose, in `<state>/engines.json`:
//! managed versions per engine, the installation each engine uses by
//! default, custom program paths and installed RetroArch cores.
//!
//! The default installation of an engine changes only when the user picks
//! another one or presses Update; a game pinned to a version keeps it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::Result;
use irori_core::Paths;
use irori_core_io::json_store;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::manifest::ReleaseChannel;

/// Default number of previous managed versions kept for 1-click rollback.
pub const DEFAULT_KEEP_PREVIOUS: usize = 1;

/// An existing portable emulator folder adopted by the user for 1-click
/// in-place updates while preserving BIOS, saves, and user data folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalPortableInstall {
    /// Root folder of the adopted portable emulator.
    pub dir: PathBuf,
    /// Executable (or `.app` bundle on macOS) inside `dir`.
    pub program: PathBuf,
    /// Last version installed/recorded by Irori, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// RFC 3339 timestamp of the last adoption or update.
    #[serde(default)]
    pub updated_at: String,
    /// Extra relative paths (files or folders) the user asked to preserve
    /// alongside the manifest's built-in preservation list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_preserve: Vec<String>,
}

/// A version Irori downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedInstall {
    pub version: String,
    /// The install folder.
    pub dir: PathBuf,
    /// The program, inside `dir`.
    pub program: PathBuf,
    /// Size on disk in bytes.
    #[serde(default)]
    pub size: u64,
    /// RFC 3339.
    #[serde(default)]
    pub installed_at: String,
    /// Where it came from.
    #[serde(default)]
    pub url: String,
}

/// A RetroArch core Irori downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInstall {
    pub path: PathBuf,
    /// The buildbot's date of the build, `YYYY-MM-DD`.
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EngineState {
    /// Managed versions by engine id, oldest first.
    pub managed: BTreeMap<String, Vec<ManagedInstall>>,
    /// The installation each engine uses unless a game says otherwise
    /// (an [`Installation::id`](crate::Installation::id)).
    pub preferred: BTreeMap<String, String>,
    /// Programs the user pointed Irori at, by engine id.
    pub custom: BTreeMap<String, PathBuf>,
    /// Installed cores by core id.
    pub cores: BTreeMap<String, CoreInstall>,
    /// Engines whose exit hotkey the user has been shown.
    pub hotkey_shown: std::collections::BTreeSet<String>,
    /// User-scope Flathub app IDs installed by Irori, eligible for 1-click uninstall.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub managed_flatpaks: BTreeSet<String>,
    /// Per-engine release channel overrides chosen by the user.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channel_overrides: BTreeMap<String, ReleaseChannel>,
    /// Per-engine track-only overrides (`true` = notify of updates without 1-click download).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub track_only_overrides: BTreeMap<String, bool>,
    /// User-adopted external portable folders updated in-place while preserving
    /// BIOS, saves, configs, and portable folders.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub external_portables: BTreeMap<String, ExternalPortableInstall>,
    /// How many previous managed versions to retain for 1-click rollback
    /// (`None` uses [`DEFAULT_KEEP_PREVIOUS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_previous_versions: Option<usize>,
}

impl EngineState {
    pub fn managed_versions(&self, engine: &str) -> &[ManagedInstall] {
        self.managed.get(engine).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn keep_previous(&self) -> usize {
        self.keep_previous_versions.unwrap_or(DEFAULT_KEEP_PREVIOUS)
    }

    /// Effective track-only mode for `engine`, honoring any user override.
    pub fn effective_track_only(&self, engine: &str, manifest_default: bool) -> bool {
        self.track_only_overrides
            .get(engine)
            .copied()
            .unwrap_or(manifest_default)
    }

    /// Effective release channel for `engine`, honoring any user override.
    pub fn effective_channel(
        &self,
        engine: &str,
        manifest_default: ReleaseChannel,
    ) -> ReleaseChannel {
        self.channel_overrides
            .get(engine)
            .copied()
            .unwrap_or(manifest_default)
    }
}

fn file() -> PathBuf {
    Paths::get().state_dir().join("engines.json")
}

static LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

/// The saved state (empty when there is none or it is damaged).
pub fn load() -> EngineState {
    json_store::read_or_default(&file())
}

/// Change the saved state under a lock, so concurrent installs don't lose
/// each other's entries. Blocking: call from the blocking pool.
pub fn update<T>(change: impl FnOnce(&mut EngineState) -> T) -> Result<T> {
    let _guard = LOCK.lock();
    let mut state = load();
    let out = change(&mut state);
    json_store::write(&file(), &state)?;
    Ok(out)
}
