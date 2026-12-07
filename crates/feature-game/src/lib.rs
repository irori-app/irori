//! The game page and every per-game workflow: install, import, modify,
//! uninstall, move, cloud saves, logs and help after a failed start.
//!
//! The shell renders [`GamePage`] for `Route::Game(id)`, calls [`init`] once
//! at startup (translations, key bindings), may install [`GameHooks`] to override the
//! compatibility source (default: `irori_extras`) and to provide GOG
//! private-branch passwords, and passes the concrete Epic and GOG stores to
//! [`install_store_handles`] (EOS overlay, REDmod). A game's mods live in
//! the Mods tab ([`ModsPanel`]); the shell hands `nxm://` links to
//! [`open_nxm_dialog`] and `ror2mm://` links to
//! [`open_thunderstore_link_dialog`], Windows files opened with Irori to
//! [`open_windows_file_dialog`], and other programs' links pointed at Irori
//! to [`open_windows_uri_dialog`]. It routes
//! [`GamePageEvent::RequestEdit`] and [`GamePageEvent::RequestCategories`]
//! to the library's dialogs. Other features open
//! the same workflows through the `open_*` functions and reuse the game
//! commands in [`ops`] and the menu builder [`game_menu`], so a command
//! behaves the same from every entry point.

mod choice;
mod compat_source;
mod detail_rows;
mod dlc;
mod hltb_match;
mod hooks;
mod i18n;
mod igdb_match;
mod import_installers;
mod install;
mod launch_options;
mod launch_problem;
mod links;
mod load;
mod logs;
mod manage;
mod mods;
pub mod ops;
mod page;
mod play_with;
mod playtime_edit;
mod prepare_sheet;
mod recomp_setup;
mod redmod;
mod save_snapshots;
mod saves;
pub mod sizes;
pub mod state;
mod steam_match;
mod sync_saves;
#[cfg(test)]
mod ui_tests;
mod vndb_match;
mod windows_file;

use gpui_kit::{App, KeyBinding};

pub use detail_rows::open_detail_rows_dialog;
pub use hooks::{
    AnticheatReport, AnticheatStatus, BranchPasswordFn, CompatibilityFn, CompatibilityInfo,
    GameHooks, HowLongToBeat, ReviewScore, SteamDeckStatus, install_hooks, install_store_handles,
};
pub use i18n::CATALOGS;
pub use import_installers::open_import_installers_dialog;
pub use install::{
    InstallFooter, InstallMode, InstallSheet, installable_platforms, open_install_sheet,
    open_modify_sheet,
};
pub use irori_services::troubleshoot::{LaunchHint, game_output_start, launch_hints};
pub use launch_options::open_launch_options_dialog;
pub use launch_problem::{open_launch_problem_sheet, open_troubleshooter};
pub use links::open_links_dialog;
pub use logs::{LineLevel, LogTail, LogViewer, open_log_sheet, parse_tail};
pub use manage::{
    ImportForm, UninstallOptions, open_cancel_download_dialog, open_import_dialog,
    open_move_dialog, open_uninstall_dialog,
};
pub use mods::{ModsPanel, open_mods_sheet, open_nxm_dialog, open_thunderstore_link_dialog};
pub use page::{
    AchievementFilter, GAME_PAGE_CONTEXT, GamePage, GamePageEvent, InfoTab, game_menu,
    recent_game_menu,
};
pub use play_with::open_play_with_dialog;
pub use playtime_edit::open_playtime_dialog;
pub use prepare_sheet::{open_bundled_redists_sheet, open_prepare_result_sheet};
pub use recomp_setup::{
    install_recomp_store, intercept_before_launch as before_recomp_launch,
    resolve_launch_error as resolve_recomp_launch_error,
};
pub use redmod::{RedmodPanel, open_redmod_sheet};
pub use saves::{CloudSavesPanel, CloudSupport, open_cloud_saves_sheet};
pub use state::PrimaryAction;
pub use steam_match::open_steam_link_dialog;
pub use sync_saves::{offers_sync, sync_saves_now};
pub use windows_file::{open_windows_file_dialog, open_windows_uri_dialog};

gpui_kit::actions!(
    game_page,
    [
        /// Run the game page's primary action (Play, Install, Stop…).
        RunPrimaryAction,
        /// Add or remove the game from favourites.
        ToggleFavourite,
        /// Show the log of the last session.
        OpenGameLog,
        /// Open the per-game settings.
        OpenGameSettingsAction,
        /// Check why the last run failed ("Troubleshoot launch").
        TroubleshootLaunch,
        /// Cancel the launch being prepared (Escape while "Launching…").
        CancelLaunch,
        /// Bring the running game's window to the front.
        BackToGame,
        /// Play or pause the game's trailer.
        ToggleTrailer,
        /// Switch to the next info tab (RB / Page Down).
        NextInfoTab,
        /// Switch to the previous info tab (LB / Page Up).
        PrevInfoTab,
    ]
);

/// Whether Irori manages a Wine prefix and Wine version for `runner` on `host`.
/// External launchers (Steam, third-party launchers) own their own prefixes and
/// compatibility layers.
pub(crate) fn manages_wine(
    runner: irori_core::Runner,
    platform: Option<irori_core::InstallPlatform>,
    host: irori_core::HostPlatform,
) -> bool {
    runner.manages_installs() && platform.is_some_and(|p| host.needs_wine(p))
}

/// Register the game page's translations and key bindings. Call once after
/// `gpui_kit::init`.
pub fn init(cx: &mut App) {
    i18n::register();
    let ctx = Some(GAME_PAGE_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("ctrl-enter", RunPrimaryAction, ctx),
        KeyBinding::new("ctrl-d", ToggleFavourite, ctx),
        KeyBinding::new("ctrl-shift-l", OpenGameLog, ctx),
        KeyBinding::new("ctrl-shift-s", OpenGameSettingsAction, ctx),
        KeyBinding::new("ctrl-shift-t", TroubleshootLaunch, ctx),
        KeyBinding::new("escape", CancelLaunch, ctx),
        KeyBinding::new("ctrl-shift-enter", BackToGame, ctx),
        KeyBinding::new("ctrl-alt-p", ToggleTrailer, ctx),
        KeyBinding::new("pagedown", NextInfoTab, ctx),
        KeyBinding::new("pageup", PrevInfoTab, ctx),
    ]);
}
