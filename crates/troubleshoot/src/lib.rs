#![forbid(unsafe_code)]
//! Launch diagnostics: safe PE header and import reader, Wine/Proton log
//! analysis, anticheat/system checks, and ordered fix recommendations.

pub mod analysis;
pub mod deps;
pub mod hints;
pub mod pe;

#[cfg(test)]
mod tests;

pub use analysis::{
    Detail, Diagnosis, Facts, Finding, Fix, FixContext, GpuVendor, LaunchHint,
    MAP_COUNT_RECOMMENDED, MAP_COUNT_WANTED, OfferedFix, diagnose, distro_ids, game_output_start,
    launch_hints, map_count_commands, missing_dlls, parse_map_count, parse_ptrace_scope,
    ptrace_scope_commands, runtime_verbs, verb_for_dll, vulkan_driver_command,
};
pub use deps::{MissingDep, missing_native_libs, verb_display_name, windows_redist_for_dll};
pub use pe::PeInfo;
