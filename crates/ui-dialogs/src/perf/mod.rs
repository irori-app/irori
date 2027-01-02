//! Shared GPUI-aware performance controller for HUD, Frame Generation,
//! vkBasalt, Gamescope, OptiScaler, and Steam Launch Options synchronization.
//!
//! Re-exports pure Layer 3 domain tables and host probes from `irori-runtime`
//! so feature crates stay decoupled from `store-*` and need zero extra
//! `Cargo.toml` dependencies.

pub mod frame_preview;
pub mod hud_metrics;
mod mako_quality;
pub use mako_quality::MakoQuality;

pub use irori_runtime::hud::mangohud_conf::resolve_palette_colors;
mod hud_changed;
pub use hud_changed::{game_hud_overridden, hud_changed};
pub mod mutate;
pub mod snapshot;
pub mod steam;
pub mod steam_guide;
pub mod steam_launch_bar;

pub use irori_runtime::{perf_domain, perf_probes};
pub use mutate::{
    PerfMutationEffects, mutate_game_perf, mutate_hud_enabled, mutate_hud_profile,
    mutate_optiscaler_game, set_rtss_limiter, set_unified_fps_limit, set_unified_fps_limit_method,
};
pub use snapshot::{PerfAvailability, PerfConflict, PerfScope, PerfSnapshot, detect_conflicts};
pub use steam::{
    SteamProbeCache, SteamSyncStatus, compose_steam_for_game, flush_steam_sidecars,
    recompute_steam_sync,
};
pub use steam_guide::open_steam_launch_guide_dialog;
