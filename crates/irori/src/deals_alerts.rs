//! Lightweight background price-alert checker for the Deals wishlist.
//!
//! Runs once shortly after startup and then every 2 hours via an async timer
//! (no polling loop). When no price alerts are saved in `deals-wishlist.json`,
//! it performs zero network requests and allocates nothing. When alerts exist,
//! it reads only the regional `deals-<region>.v1.json` feed plus Steam
//! `appdetails` for any alerted Steam game outside the static feed, evaluates
//! hits via [`Backend::evaluate_deals_alerts`] (which emits `Event::Notice` for
//! both in-app toasts and native OS desktop notifications), and immediately
//! drops all temporary buffers.

use std::time::Duration;

use irori_extras::discounts::{
    CatalogProduct, hydrate_steam_wishlist_apps, itad_deals_feed, itad_deals_to_catalog,
    resolve_region,
};
use irori_services::Backend;
use irori_services_discover::DiscoverServiceExt as _;

const INITIAL_DELAY: Duration = Duration::from_secs(20);
const CHECK_INTERVAL: Duration = Duration::from_secs(2 * 60 * 60);

pub(crate) fn start(backend: Backend) {
    let b = backend.clone();
    backend.spawn(async move {
        tokio::time::sleep(INITIAL_DELAY).await;
        let mut ticker = tokio::time::interval(CHECK_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            check_once(&b).await;
        }
    });
}

async fn check_once(backend: &Backend) {
    if backend.working_offline() || !backend.is_online() {
        return;
    }
    let app = backend.settings.app();
    if !app.deals || !backend.has_active_price_alerts() {
        return;
    }
    let region = resolve_region(&app.deals_region, irori_ui::age_rating::system_locale());
    let mut products: Vec<CatalogProduct> = match itad_deals_feed(region).await {
        Ok(feed) => itad_deals_to_catalog(&feed),
        Err(e) => {
            tracing::debug!(
                "background price alerts: ITAD feed unavailable ({}): {e:#}",
                region.code
            );
            Vec::new()
        }
    };

    // Hydrate alerted Steam games missing from the top-N ITAD snapshot.
    let alerted_steam = backend.price_alert_steam_ids();
    let missing_steam: Vec<String> = alerted_steam
        .into_iter()
        .filter(|sid| {
            !products
                .iter()
                .any(|p| p.steam_app_id.as_deref() == Some(sid.as_str()))
        })
        .collect();
    if !missing_steam.is_empty() {
        let hydrated = hydrate_steam_wishlist_apps(&missing_steam, region).await;
        products.extend(hydrated);
    }

    if !products.is_empty() {
        let _ = backend.evaluate_deals_alerts(&products, region);
    }
}
