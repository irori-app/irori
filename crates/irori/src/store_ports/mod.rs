//! Implementations of `irori_ui::store_ports::*` wired to concrete stores
//! compiled into the `irori` binary.

#[cfg(feature = "store-emulation")]
mod emulation;
#[cfg(feature = "store-epic")]
mod epic;
#[cfg(feature = "store-gog")]
mod gog;
#[cfg(feature = "store-launchers")]
mod launchers;
#[cfg(feature = "store-recomp")]
mod recomp;
mod sideload;
#[cfg(feature = "store-steam")]
mod steam;

use gpui_kit::App;

/// Install every compiled store port into `irori_ui::store_ports`.
pub fn install(cx: &mut App) {
    #[cfg(feature = "store-epic")]
    if let Some(store) = crate::stores::EPIC.get() {
        irori_ui::store_ports::install_epic_port(Some(epic::new(store.main())), cx);
    }
    #[cfg(feature = "store-gog")]
    if let Some(store) = crate::stores::GOG.get() {
        irori_ui::store_ports::install_gog_port(Some(gog::new(store.clone())), cx);
    }
    #[cfg(feature = "store-launchers")]
    if let Some(store) = crate::stores::LAUNCHERS.get() {
        irori_ui::store_ports::install_launchers_port(Some(launchers::new(store.clone())), cx);
    }
    #[cfg(feature = "store-steam")]
    if let Some(store) = crate::stores::STEAM.get() {
        irori_ui::store_ports::install_steam_port(Some(steam::new(store.clone())), cx);
    }
    #[cfg(feature = "store-recomp")]
    if let Some(store) = crate::stores::RECOMP.get() {
        irori_ui::store_ports::install_recomp_port(Some(recomp::new(store.clone())), cx);
    }
    #[cfg(feature = "store-emulation")]
    if let Some(store) = crate::stores::EMULATION.get() {
        irori_ui::store_ports::install_emulation_port(Some(emulation::new(store.clone())), cx);
    }
    if let Some(store) = crate::stores::SIDELOAD.get() {
        irori_ui::store_ports::install_sideload_port(Some(sideload::new(store.clone())), cx);
    }
}
