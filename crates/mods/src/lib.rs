//! Irori's per-game mod manager, below the UI and the backend.
//!
//! Mods never live in the game folder. Each game has a folder of its own
//! (`<data>/mods/<runner>/<app>/`, see [`ModLibrary`]) holding `mods.json`
//! (the mods in load order, with name, version, source and whether each is
//! enabled) and one folder per mod whose files already mirror the game
//! folder. Applying them ([`deploy`]) happens only while the game runs:
//!
//! - On Linux with `fuse-overlayfs`, an overlay of the enabled mods is
//!   mounted over the game folder ([`overlay`]); the folder itself is never
//!   written.
//! - Elsewhere, files are linked in (hard link, symbolic link, else a copy)
//!   and every step is recorded in a deployment manifest first, so
//!   [`deploy::undeploy`] puts the folder back exactly, even after a crash.
//!   A game file a mod replaces is renamed beside itself, never deleted.
//!
//! Mods come from archives ([`archive`], zip, 7z and rar), FOMOD installers
//! ([`fomod`]), Thunderstore ([`thunderstore`]) and Nexus Mods ([`nexus`]).
//! [`conflicts`] tells which files several mods provide and which one wins.
//! For Bethesda games, [`bethesda`] lists the mods' plugins in `Plugins.txt`
//! while they are applied, in the order [`loot`] sorted them if asked to. Under Wine, [`proxy`] names the DLLs mods put beside the game's program,
//! which Wine must load from the game folder.

pub mod archive;
pub mod bethesda;
pub mod case_alias;
pub mod collection_record;
pub mod config_editor;
pub mod conflicts;
pub mod deploy;
pub mod fomod;
mod fsutil;
pub mod gamebanana;
pub mod groups;
pub mod layout;
mod library;
pub mod loaders;
pub mod loot;
pub mod mirror;
mod model;
mod net;
pub mod nexus;
pub mod overlay;
pub mod pe_version;
pub mod profiles;
pub mod provider;
pub mod proxy;
pub mod recomp;
pub mod thunderstore;
pub mod workshop;

pub use config_editor::{
    ConfigDocument, ConfigEntry, ConfigFileSummary, ConfigFormat, ConfigSection, ConfigValue,
};
pub use conflicts::{Conflicts, FileConflict, ModConflicts};
pub use deploy::{Applied, Deployment, Layer, LinkKind};
pub use fsutil::{CaseAligner, align_case};
pub use library::{ModLibrary, Staging, WRITTEN_LAYER};
pub use model::{
    DeployMethod, ModEntry, ModList, ModProfile, ModSource, ModTool, ModToolPreset, UnityModLoader,
    is_valid_id,
};
pub use net::{DownloadProgress, MAX_MOD_BYTES, download_to};
pub use provider::{
    ModDependencyRef, ModProviderKind, ModSort, ModUpdateInfo, ModVersionEntry, RichBodyFormat,
    StoreModAction, StoreModCard, StoreModDetail, StoreSearchPage,
};

#[cfg(test)]
mod tests;
