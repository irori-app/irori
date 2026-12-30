//! macOS Windows Steam bottle support: auto-detection of CrossOver, Whisky,
//! and Irori-managed Wine prefixes holding a Windows Steam client, safe
//! Windows-to-POSIX path translation via `dosdevices/`, scoped bottle launch
//! and shutdown operations, multi-account switching (`loginusers.vdf` +
//! `user.reg`), and explicit 1-click `SteamSetup.exe` installation.

mod appinfo;
mod detect;
mod ops;
mod paths;
mod registry;
mod runtime;
mod store;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use irori_settings_schema::{MacSteamBottleConfig, MacSteamBottleKind};

pub use detect::{BottleScanRoots, DetectedBottle, detect_bottles, detect_bottles_in};
pub use ops::{
    BOTTLE_IDLE_TIMEOUT, bottle_command, client_link_command, create_managed_bottle,
    create_managed_bottle_named, is_bottle_steam_process, is_bottle_steam_running, kill_bottle,
    launch_game_command, list_mac_bottle_runtimes, open_steam_command, resolve_managed_prefix,
    runtime_display_name, select_best_mac_runtime, select_runtime_for_bottle,
    shutdown_bottle_steam, shutdown_command, steam_exe_windows_path, wait_bottle_idle,
};
pub use paths::{bottle_libraries, posix_to_windows, resolve_case_insensitive, windows_to_posix};
pub use registry::{
    parse_reg_query_auto_login_user, prepare_bottle_account_for_launch, read_auto_login_user,
    set_auto_login_user_text, switch_bottle_account, sync_bottle_auto_login_live,
    write_auto_login_user,
};
pub(crate) use store::LocalScanResult;

/// Official Valve Windows Steam installer URL (explicit 1-click user action only).
pub const STEAM_SETUP_URL: &str =
    "https://cdn.fastly.steamstatic.com/client/installer/SteamSetup.exe";

/// Standard relative Steam installation paths under `drive_c`.
const STEAM_DRIVE_C_CANDIDATES: [&[&str]; 2] = [
    &["Program Files (x86)", "Steam"],
    &["Program Files", "Steam"],
];

/// Locate the Windows Steam folder inside a bottle prefix (`drive_c/Program Files (x86)/Steam`
/// or `drive_c/Program Files/Steam`), requiring `steam.exe` to exist inside it.
pub fn steam_dir_in_bottle(bottle_prefix: &Path) -> Option<PathBuf> {
    let drive_c = paths::drive_c_dir(bottle_prefix)?;
    for segments in STEAM_DRIVE_C_CANDIDATES {
        let dir = paths::resolve_existing_segments(&drive_c, segments)?;
        if paths::resolve_existing_segments(&dir, &["steam.exe"]).is_some_and(|p| p.is_file()) {
            return Some(dir);
        }
    }
    None
}

/// Locate `steam.exe` inside a bottle prefix.
pub fn steam_exe_in_bottle(bottle_prefix: &Path) -> Option<PathBuf> {
    let steam_dir = steam_dir_in_bottle(bottle_prefix)?;
    paths::resolve_existing_segments(&steam_dir, &["steam.exe"]).filter(|p| p.is_file())
}

/// Active macOS bottle configuration from `app`, if enabled and non-empty.
pub fn active_bottle_config(
    app: &irori_settings_schema::AppSettings,
) -> Option<MacSteamBottleConfig> {
    app.mac_steam_bottle
        .as_ref()
        .filter(|cfg| cfg.is_active())
        .cloned()
}

/// Build a [`MacSteamBottleConfig`] from a detected or custom bottle path.
pub fn config_from_prefix(
    kind: MacSteamBottleKind,
    bottle_name: Option<String>,
    prefix_path: PathBuf,
    wine_bin: Option<PathBuf>,
) -> MacSteamBottleConfig {
    MacSteamBottleConfig {
        kind,
        bottle_name,
        prefix_path,
        wine_bin,
        enabled: true,
    }
}
