//! Narrow capability port connecting `irori-services-discover` to `ItchStore`
//! without introducing a compile-time `store-itch` dependency in Layer 4.

use std::sync::Arc;

use anyhow::{Result, bail};
use futures::future::BoxFuture;
use irori_core::GameId;
use irori_extras::discounts::CatalogProduct;
use irori_services::Backend;
use parking_lot::RwLock;

/// Bridge implemented by `crates/irori` over `MultiAccountStore<ItchStore>`.
pub trait ItchDiscoverPort: Send + Sync + 'static {
    /// Whether any itch.io account slot is currently enabled and signed in.
    fn is_signed_in(&self) -> bool;

    /// Search itch.io games using the active signed-in itch.io account.
    fn search_games<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<Vec<CatalogProduct>>>;

    /// Verify and register a public free itch.io game so Irori's standard
    /// install pipeline can download and install it.
    fn prepare_free_install<'a>(&'a self, game_id: u64) -> BoxFuture<'a, Result<GameId>>;
}

#[derive(Default)]
pub(crate) struct ItchDiscoverSlot {
    port: RwLock<Option<Arc<dyn ItchDiscoverPort>>>,
}

impl ItchDiscoverSlot {
    pub(crate) fn install_port(&self, port: Arc<dyn ItchDiscoverPort>) {
        *self.port.write() = Some(port);
    }

    pub(crate) fn current_port(&self) -> Option<Arc<dyn ItchDiscoverPort>> {
        self.port.read().clone()
    }
}

/// Register the shell's itch.io discovery bridge on `backend`.
pub fn register_itch_port(backend: &Backend, port: Arc<dyn ItchDiscoverPort>) {
    backend
        .get_or_init_extension(ItchDiscoverSlot::default)
        .install_port(port);
}

impl crate::Svc<'_> {
    pub(crate) fn itch_port(&self) -> Option<Arc<dyn ItchDiscoverPort>> {
        self.get_or_init_extension(ItchDiscoverSlot::default)
            .current_port()
    }

    pub(crate) fn itch_discover_signed_in(&self) -> bool {
        self.itch_port().is_some_and(|p| p.is_signed_in())
    }

    pub(crate) async fn prepare_free_itch_install(&self, game_id: u64) -> Result<GameId> {
        let Some(port) = self.itch_port() else {
            bail!("itch.io is not available");
        };
        port.prepare_free_install(game_id).await
    }
}
