//! Re-exports of pure formatting and gaming-tool readiness helpers from
//! `irori_settings_registry::sysinfo_format`.

pub(crate) use irori_settings_registry::sysinfo_format::{
    ToolStatus, clean_cpu_model, clean_gpu_name, gpu_driver, host_gaming_tools, memory_percent,
};
#[cfg(test)]
use {
    irori_runtime::sysinfo::{GpuInfo, SoftwareVersions, UmuInfo, UmuManager},
    irori_settings_registry::sysinfo_format::host_gaming_tools_for,
};

#[cfg(test)]
#[path = "sysinfo_format_tests.rs"]
mod tests;
