//! Store handles and narrow store bridges the shell hands to the settings
//! feature for store-specific panels (the backend only exposes `dyn Store`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use gpui_kit::{App, Global};
use irori_steam::SteamStore;

/// Boxed `Send` future returned by [`LaunchBoxStore`] methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Narrow bridge from the ROM library store for the LaunchBox settings panel.
pub trait LaunchBoxStore: Send + Sync {
    /// Bytes used on disk by the stored LaunchBox metadata list, if present.
    fn launchbox_stored(&self) -> BoxFuture<'_, Option<u64>>;
    /// Remove the stored LaunchBox metadata list from disk.
    fn remove_launchbox(&self) -> BoxFuture<'_, anyhow::Result<()>>;
}

struct StoreHandles {
    steam: Option<Arc<SteamStore>>,
}

impl Global for StoreHandles {}

/// Give the settings feature the concrete Steam store, enabling the
/// compatibility tool choice of Steam games on Linux.
///
/// Call once at startup, after `irori_ui::init` and before the settings page
/// is first opened; forms built earlier keep hiding the groups. Passing
/// `None` (the store disabled) hides its group. A later call replaces the
/// handles.
pub fn install_store_handles(steam: Option<Arc<SteamStore>>, cx: &mut App) {
    cx.set_global(StoreHandles { steam });
}

struct EmulationHandle(Arc<dyn LaunchBoxStore>);

impl Global for EmulationHandle {}

/// Give the settings feature the LaunchBox storage bridge, for the LaunchBox
/// panel of Advanced -> Artwork (the stored game list and removing it).
pub fn install_emulation_store(store: Arc<dyn LaunchBoxStore>, cx: &mut App) {
    cx.set_global(EmulationHandle(store));
}

/// The LaunchBox storage bridge, when the shell installed it.
pub(crate) fn emulation(cx: &App) -> Option<Arc<dyn LaunchBoxStore>> {
    cx.try_global::<EmulationHandle>().map(|h| h.0.clone())
}

/// The Steam store, when the shell installed it.
pub(crate) fn steam(cx: &App) -> Option<Arc<SteamStore>> {
    cx.try_global::<StoreHandles>()
        .and_then(|h| h.steam.clone())
}
