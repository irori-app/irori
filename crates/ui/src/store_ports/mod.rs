//! Narrow capability traits and plain DTOs decoupling feature UI crates from
//! concrete `crates/store-*` and protocol crates.
//!
//! `crates/irori` wires implementations for each compiled store at startup;
//! feature crates read these ports through `irori_ui::store_ports` so optional
//! stores can be compiled out without breaking any UI crate.

pub mod battlenet;
pub mod emulation;
pub mod epic;
pub mod gog;
pub mod launchers;
pub mod recomp;
pub mod sideload;
pub mod steam;

use std::sync::Arc;

use gpui_kit::{App, Global};
use irori_settings_schema::DynStore;

#[derive(Clone, Default)]
struct StorePorts {
    battlenet: Option<Arc<dyn battlenet::BattleNetPort>>,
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

macro_rules! port_accessors {
    ($( $field:ident, $install:ident, $get:ident, $trait:path, $label:literal; )*) => {
        $(
            #[doc = concat!("Install (or clear) the ", $label, ".")]
            pub fn $install(port: Option<Arc<dyn $trait>>, cx: &mut App) {
                ensure_ports(cx).$field = port;
            }

            #[doc = concat!("Return the ", $label, ", when installed.")]
            pub fn $get(cx: &App) -> Option<Arc<dyn $trait>> {
                cx.try_global::<StorePorts>().and_then(|p| p.$field.clone())
            }
        )*
    };
}

port_accessors! {
    battlenet, install_battlenet_port, battlenet_port, battlenet::BattleNetPort, "Battle.net capability port";
    epic, install_epic_port, epic_port, epic::EpicToolsPort, "Epic Games tools port";
    gog, install_gog_port, gog_port, gog::GogToolsPort, "GOG tools port";
    launchers, install_launchers_port, launchers_port, launchers::LaunchersPort, "third-party launchers port";
    steam, install_steam_port, steam_port, steam::SteamPort, "Steam capability port";
    recomp, install_recomp_port, recomp_port, recomp::RecompPort, "PC Recompilations capability port";
    emulation, install_emulation_port, emulation_port, emulation::EmulationPort, "emulation capability port";
    sideload, install_sideload_port, sideload_port, sideload::SideloadPort, "sideload capability port";
}

pub enum ExtStoreSource {
    Installed(String),
    DevSession(Arc<irori_extensions::ext_host::development::DevProject>),
}

pub type ExtensionStoreBuilder =
    Arc<dyn Fn(ExtStoreSource, &irori_services::Backend) -> anyhow::Result<DynStore> + Send + Sync>;

pub fn install_extensions_port(port: Option<ExtensionStoreBuilder>, cx: &mut App) {
    ensure_ports(cx).extensions = port;
}

pub fn extensions_port(cx: &App) -> Option<ExtensionStoreBuilder> {
    cx.try_global::<StorePorts>()
        .and_then(|p| p.extensions.clone())
}
