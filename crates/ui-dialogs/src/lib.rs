//! Shared domain dialogs, rich-text and trailer viewers, log diagnostics, and
//! configuration panels built on top of [`irori_ui`].
//!
//! Extracted from `crates/ui` so the core reactive UI bridge stays compact
//! while feature crates pull heavier shared panels only when needed.

#![forbid(unsafe_code)]

use gpui_kit::App;

pub mod achievement_toast;
mod achievement_toast_assets;
mod achievement_toast_card;
pub use irori_ui_kit::achievement_toast_pose;
pub mod achievement_toast_settings;
pub mod art_slots;
pub mod aurelia_auth_problem;
pub mod controller_ui;
pub mod copies;
pub mod default_prefix_switch;
pub mod displays;
mod engine_problem;
pub mod exe_picker;
pub mod feedback;
pub mod fix;
pub mod game_log;
pub mod game_model;
pub mod hidden_lock;
pub mod journal;
mod launcher_problem;
pub mod library_model;
pub mod log_viewer;
pub mod lutris_summary;
mod missing_files;
#[cfg(target_os = "linux")]
pub mod next_hud;
pub mod perf;
pub mod rich_text;
mod rosetta_problem;
mod sandbox_problem;
pub mod save_conflict;
pub mod settings_transfer;
pub mod steam_switch_problem;
pub mod store_cards;
pub mod tour;
pub mod trailer;
pub mod wine_installs;
mod xbox_problem;

/// Install dialog-layer caches and register actionable error resolvers and
/// volatile cache clearers with [`irori_ui`]. Call after `irori_ui::init`.
pub fn init(cx: &mut App) {
    rich_text::install(cx);
    irori_ui::toast::register_error_resolver(steam_switch_problem::resolve_with_title, cx);
    irori_ui::toast::register_error_resolver(aurelia_auth_problem::resolve_with_title, cx);
    irori_ui::models::register_volatile_cache_clearer(clear_rich_text_caches, cx);
}

fn clear_rich_text_caches(cx: &mut App) {
    rich_text::clear_caches();
    rich_text::clear_image_caches(cx);
}

#[cfg(test)]
#[path = "init_tests.rs"]
mod init_tests;
