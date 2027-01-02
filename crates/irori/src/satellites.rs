//! Optional service satellite registration and thin feature-gated wrappers.

#[cfg(all(feature = "services-discover", feature = "store-itch"))]
use std::sync::Arc;

use irori_services::Backend;

/// Register the enabled service satellite crates on `backend`.
pub(crate) fn register_service_satellites(_backend: &Backend) {
    #[cfg(feature = "services-backups")]
    irori_services_backups::register(_backend);
    #[cfg(feature = "services-mods")]
    irori_services_mods::register(_backend);
    #[cfg(feature = "services-discover")]
    {
        irori_services_discover::register(_backend);
        #[cfg(feature = "store-itch")]
        if let Some(itch) = crate::stores::ITCH.get().cloned() {
            irori_services_discover::register_itch_port(
                _backend,
                Arc::new(ItchDiscoverBridge(itch)),
            );
        }
    }
    #[cfg(feature = "services-media-tuning")]
    irori_services_media_tuning::register(_backend);
    #[cfg(feature = "services-prefixes")]
    irori_services_prefixes::register(_backend);
}

#[cfg(all(feature = "services-discover", feature = "store-itch"))]
struct ItchDiscoverBridge(Arc<irori_services::MultiAccountStore<irori_itch::ItchStore>>);

#[cfg(all(feature = "services-discover", feature = "store-itch"))]
impl ItchDiscoverBridge {
    fn active_store(&self) -> Option<Arc<irori_itch::ItchStore>> {
        use irori_core::Store as _;
        (&*self.0).into_iter().find(|s| s.user().is_some())
    }
}

#[cfg(all(feature = "services-discover", feature = "store-itch"))]
fn itch_game_to_catalog_product(
    game: irori_itch::ItchCatalogGame,
) -> irori_extras::discounts::CatalogProduct {
    use irori_extras::discounts::{CatalogPrice, CatalogProduct, DealStore, Money, format_money};

    let cover = (!game.still_cover_url.trim().is_empty())
        .then(|| game.still_cover_url.clone())
        .or_else(|| (!game.cover_url.trim().is_empty()).then(|| game.cover_url.clone()));
    let mut os = Vec::new();
    if game.platforms.windows {
        os.push("windows".into());
    }
    if game.platforms.linux {
        os.push("linux".into());
    }
    if game.platforms.osx {
        os.push("osx".into());
    }
    let is_free = game.min_price == 0;
    let sale_rate = game.sale.as_ref().map_or(0, |s| s.rate.min(100));
    let final_cents = if sale_rate > 0 && sale_rate < 100 {
        (game.min_price * u64::from(100 - sale_rate)) / 100
    } else if sale_rate == 100 {
        0
    } else {
        game.min_price
    };
    let effective_free = is_free || final_cents == 0;
    let final_amt = final_cents as f64 / 100.0;
    let base_amt = game.min_price as f64 / 100.0;
    let price = CatalogPrice {
        r#final: if effective_free {
            String::new()
        } else {
            format_money(final_amt, "USD")
        },
        base: if game.min_price > final_cents {
            format_money(base_amt, "USD")
        } else {
            String::new()
        },
        discount: if sale_rate > 0 {
            format!("-{sale_rate}%")
        } else {
            String::new()
        },
        final_money: Some(Money {
            amount: format!("{final_amt:.2}"),
            currency: "USD".into(),
        }),
        base_money: (game.min_price > final_cents).then(|| Money {
            amount: format!("{base_amt:.2}"),
            currency: "USD".into(),
        }),
    };
    CatalogProduct {
        id: format!("itch-{}", game.id),
        title: game.title,
        store: DealStore::Itch,
        store_name: None,
        itch_game_id: Some(game.id),
        cover_horizontal: cover,
        price,
        product_type: "game".into(),
        store_link: game.url,
        release_date: (!game.published_at.trim().is_empty()).then_some(game.published_at),
        operating_systems: os,
        drm_label: Some("itch.io · DRM-Free".into()),
        is_free: effective_free,
        ..Default::default()
    }
}

#[cfg(all(feature = "services-discover", feature = "store-itch"))]
impl irori_services_discover::ItchDiscoverPort for ItchDiscoverBridge {
    fn is_signed_in(&self) -> bool {
        self.active_store().is_some()
    }

    fn search_games<'a>(
        &'a self,
        query: &'a str,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<Vec<irori_extras::discounts::CatalogProduct>>>
    {
        Box::pin(async move {
            let Some(store) = self.active_store() else {
                return Ok(Vec::new());
            };
            let games = store.search_catalog(query).await?;
            Ok(games
                .into_iter()
                .map(itch_game_to_catalog_product)
                .collect())
        })
    }

    fn prepare_free_install<'a>(
        &'a self,
        game_id: u64,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<irori_core::GameId>> {
        Box::pin(async move {
            let store = self
                .active_store()
                .ok_or_else(|| anyhow::anyhow!("Sign in to itch.io first"))?;
            store.register_free_game(game_id).await
        })
    }
}

pub(crate) fn save_clip(_backend: &Backend) {
    #[cfg(feature = "services-media-tuning")]
    {
        use irori_services_media_tuning::MediaTuningServiceExt as _;
        _backend.save_clip();
    }
}

pub(crate) fn active_replay_title(_backend: &Backend) -> Option<String> {
    #[cfg(feature = "services-media-tuning")]
    {
        use irori_services_media_tuning::MediaTuningServiceExt as _;
        _backend.replay().map(|r| r.title)
    }
    #[cfg(not(feature = "services-media-tuning"))]
    None
}
