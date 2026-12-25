//! Pure serializable data types shared across [`super`] and its submodules.

use irori_core::{GameId, InstallPlatform};
use serde::{Deserialize, Serialize};

/// Which parts of a backup to write or restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupParts {
    pub settings: bool,
    pub game_settings: bool,
    pub library: bool,
    pub playtime: bool,
    /// Where store games were installed, to attach them again.
    pub installs: bool,
}

impl BackupParts {
    pub const ALL: BackupParts = BackupParts {
        settings: true,
        game_settings: true,
        library: true,
        playtime: true,
        installs: true,
    };

    pub fn any(self) -> bool {
        self.settings || self.game_settings || self.library || self.playtime || self.installs
    }
}

/// A store game installed when the backup was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstallRecord {
    /// `GameId::key()`.
    pub game: String,
    pub title: String,
    pub path: String,
    pub platform: InstallPlatform,
}

/// What a path a restore needs is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// A game's install folder.
    Install,
    /// A game's (or the defaults') Wine prefix.
    Prefix,
    /// A game's (or the defaults') Wine or Proton build.
    WineBuild,
}

/// One path a restore needs, checked on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCheck {
    pub kind: PathKind,
    /// The game it belongs to; `None` for the defaults.
    pub game: Option<GameId>,
    pub title: String,
    /// As the backup wrote it.
    pub original: String,
    /// After the remaps (for a Wine build, its name).
    pub path: String,
    pub found: bool,
}

/// One Wine/Proton prefix included inside a `.tar.zst` library backup bundle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupPrefixEntry {
    /// Entry path inside the `.tar.zst` bundle (`prefixes/<slug>.tar.zst`).
    pub archive_entry: String,
    /// Human-readable folder name.
    pub name: String,
    /// Original prefix path on the source machine (remapped on restore).
    pub original_path: String,
    /// Estimated uncompressed payload bytes when packed.
    pub payload_bytes: u64,
}
