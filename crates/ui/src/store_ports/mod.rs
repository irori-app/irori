//! Narrow capability traits and plain DTOs decoupling feature UI crates from
//! concrete `crates/store-*` and protocol crates.
//!
//! `crates/irori` wires implementations for each compiled store at startup;
//! feature crates read these ports through `irori_ui::store_ports` so optional
//! stores can be compiled out without breaking any UI crate.

pub mod emulation;
pub mod epic;
pub mod gog;
pub mod launchers;
pub mod recomp;
pub mod sideload;
pub mod steam;

use std::sync::Arc;

use gpui_kit::{App, Global};

#[derive(Clone, Default)]
struct StorePorts {
    emulation: Option<Arc<dyn emulation::EmulationPort>>,
    epic: Option<Arc<dyn epic::EpicToolsPort>>,
    extensions: Option<ExtensionStoreBuilder>,
    gog: Option<Arc<dyn gog::GogToolsPort>>,
    launchers: Option<Arc<dyn launchers::LaunchersPort>>,
    recomp: Option<Arc<dyn recomp::RecompPort>>,
    sideload: Option<Arc<dyn sideload::SideloadPort>>,
    steam: Option<Arc<dyn steam::SteamPort>>,
}

impl Global for StorePorts {}

fn ensure_ports(cx: &mut App) -> &mut StorePorts {
    if !cx.has_global::<StorePorts>() {
        cx.set_global(StorePorts::default());
    }
    cx.global_mut::<StorePorts>()
}

/// Install (or clear) the Epic Games tools port.
pub fn install_epic_port(port: Option<Arc<dyn epic::EpicToolsPort>>, cx: &mut App) {
    ensure_ports(cx).epic = port;
}

/// Return the Epic Games tools port, when installed.
pub fn epic_port(cx: &App) -> Option<Arc<dyn epic::EpicToolsPort>> {
    cx.try_global::<StorePorts>().and_then(|p| p.epic.clone())
}

/// Install (or clear) the GOG tools port.
pub fn install_gog_port(port: Option<Arc<dyn gog::GogToolsPort>>, cx: &mut App) {
    ensure_ports(cx).gog = port;
}

/// Return the GOG tools port, when installed.
pub fn gog_port(cx: &App) -> Option<Arc<dyn gog::GogToolsPort>> {
    cx.try_global::<StorePorts>().and_then(|p| p.gog.clone())
}

/// Install (or clear) the third-party launchers port.
pub fn install_launchers_port(port: Option<Arc<dyn launchers::LaunchersPort>>, cx: &mut App) {
    ensure_ports(cx).launchers = port;
}

/// Return the third-party launchers port, when installed.
pub fn launchers_port(cx: &App) -> Option<Arc<dyn launchers::LaunchersPort>> {
    cx.try_global::<StorePorts>()
        .and_then(|p| p.launchers.clone())
}

/// Install (or clear) the Steam capability port.
pub fn install_steam_port(port: Option<Arc<dyn steam::SteamPort>>, cx: &mut App) {
    ensure_ports(cx).steam = port;
}

/// Return the Steam capability port, when installed.
pub fn steam_port(cx: &App) -> Option<Arc<dyn steam::SteamPort>> {
    cx.try_global::<StorePorts>().and_then(|p| p.steam.clone())
}

/// Install (or clear) the PC Recompilations capability port.
pub fn install_recomp_port(port: Option<Arc<dyn recomp::RecompPort>>, cx: &mut App) {
    ensure_ports(cx).recomp = port;
}

/// Return the PC Recompilations capability port, when installed.
pub fn recomp_port(cx: &App) -> Option<Arc<dyn recomp::RecompPort>> {
    cx.try_global::<StorePorts>().and_then(|p| p.recomp.clone())
}

/// Install (or clear) the emulation capability port.
pub fn install_emulation_port(port: Option<Arc<dyn emulation::EmulationPort>>, cx: &mut App) {
    ensure_ports(cx).emulation = port;
}

/// Return the emulation capability port, when installed.
pub fn emulation_port(cx: &App) -> Option<Arc<dyn emulation::EmulationPort>> {
    cx.try_global::<StorePorts>()
        .and_then(|p| p.emulation.clone())
}

/// Install (or clear) the sideload capability port.
pub fn install_sideload_port(port: Option<Arc<dyn sideload::SideloadPort>>, cx: &mut App) {
    ensure_ports(cx).sideload = port;
}

/// Return the sideload capability port, when installed.
pub fn sideload_port(cx: &App) -> Option<Arc<dyn sideload::SideloadPort>> {
    cx.try_global::<StorePorts>()
        .and_then(|p| p.sideload.clone())
}

pub enum ExtStoreSource {
    Installed(String),
    DevDir(std::path::PathBuf),
}

pub type ExtensionStoreBuilder = Arc<
    dyn Fn(ExtStoreSource, &irori_services::Backend) -> anyhow::Result<irori_core::DynStore>
        + Send
        + Sync,
>;

pub fn install_extensions_port(port: Option<ExtensionStoreBuilder>, cx: &mut App) {
    ensure_ports(cx).extensions = port;
}

pub fn extensions_port(cx: &App) -> Option<ExtensionStoreBuilder> {
    cx.try_global::<StorePorts>()
        .and_then(|p| p.extensions.clone())
}
