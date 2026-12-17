//! Shared GPUI-aware performance controller for HUD, Frame Generation,
//! vkBasalt, Gamescope, OptiScaler, and Steam Launch Options synchronization.
//!
//! Re-exports pure Layer 3 domain tables and host probes from `irori-runtime`
//! so feature crates stay decoupled from `store-*` and need zero extra
//! `Cargo.toml` dependencies.

pub mod mutate;
pub mod snapshot;
pub mod steam;

pub use irori_runtime::{perf_domain, perf_probes};
pub use mutate::{
    PerfMutationEffects, mutate_game_perf, mutate_hud_enabled, mutate_hud_profile,
    mutate_optiscaler_game, set_unified_fps_limit, set_unified_fps_limit_method,
};
pub use snapshot::{PerfAvailability, PerfConflict, PerfScope, PerfSnapshot, detect_conflicts};
pub use steam::{
    SteamProbeCache, SteamSyncStatus, compose_steam_for_game, flush_steam_sidecars,
    recompute_steam_sync,
};
