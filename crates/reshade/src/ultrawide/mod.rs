//! 1-click Ultrawide fixes per game (`GraphicsMod::Ultrawide`).
//!
//! Combines three live, non-stale discovery layers with full 1-click journaled
//! reversibility (`.irori-original` backups, `.irori-disabled` toggle, automatic
//! proxy DLL conflict avoidance, Wine/Proton `WINEDLLOVERRIDES` + Steam
//! `user.reg` sync, and dynamic active-display resolution sync):
//!
//! 1. Live official community sources: Lyall's repositories on Codeberg
//!    (`codeberg.org/api/v1/users/Lyall/repos`) and `ThirteenAG/WidescreenFixesPack`
//!    releases on GitHub, fetched lazily with ETag/TTL disk caching.
//! 2. Optional remote community JSON catalog (`iroriUltrawideCatalogUrl`)
//!    with SHA-256 verification and declarative strategies.
//! 3. Built-in generic engine recipes (Unreal Engine `Engine.ini` resolved
//!    inside the game's Wine/Proton prefix `%LOCALAPPDATA%` or native Windows)
//!    plus assisted `HexPatch` and local `.zip`/`.7z` archive installs.

pub mod catalog;
pub mod install;
pub mod patch;
pub mod sources;

#[cfg(test)]
mod tests;

pub use catalog::{
    FixSourceKind, FixStrategy, HexPatchSpec, IniPatch, UltrawideCatalog, UltrawideCatalogEntry,
    UltrawideFixCandidate, match_and_rank,
};
pub use install::{
    BackupRecord, ProxyConflict, UltrawideConfig, UltrawideInstallResult, UltrawideRecord,
    apply_archive_fix, apply_assisted_hex_fix, apply_ini_fix, apply_launch_args_fix,
    detect_proxy_conflict, read_record, reconfigure_ini, remove_fix, set_enabled, sync_for_display,
};
pub use patch::{
    HEX_PRESET_16_9_F32, HexPreview, apply_hex_patch_bytes, aspect_f32_le_hex, aspect_f64_le_hex,
    discover_unreal_engine_ini, format_aspect_ratio, patch_ini_text, preview_hex_patch,
    resolve_config_path, u32_le_hex,
};
pub use sources::{
    CATALOG_TTL, CODEBERG_LYALL_REPOS_URL, MAX_CATALOG_BYTES, THIRTEENAG_RELEASES_URL,
    UltrawideEndpoints, fetch_live_catalog,
};
