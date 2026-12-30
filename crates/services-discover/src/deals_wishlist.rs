//! Unified Deals Wishlist (Local Irori + synced Steam & GOG wishlists) and
//! local Price Alerts persisted in `<config>/deals-wishlist.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::Result;
use irori_core::{Event, Notice, NoticeLevel, Paths, Runner, sort_key};
use irori_core_io::json_store;
use irori_extras::discounts::{CatalogProduct, DealStore, DealsRegion, steam_user_wishlist};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::Svc;

/// Where a wishlist entry originated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WishlistSource {
    #[default]
    Local,
    Steam,
    Gog,
}

/// Optional target-price / historical-low notification rule attached to a
/// wishlisted deal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PriceAlert {
    /// Target price in currency minor units (cents), e.g. `8500` for `R$ 85,00`.
    pub target_cents: Option<u64>,
    /// ISO currency code the target price was entered in (`BRL`, `USD`, ...).
    pub currency: String,
    /// Also notify when the game matches or beats its official historical low.
    pub alert_on_historical_low: bool,
    /// Last notified price in cents (prevents duplicate notifications for the same deal).
    pub last_notified_cents: Option<u64>,
    /// RFC 3339 timestamp of the last triggered notification.
    pub last_notified_at: Option<String>,
}

impl Default for PriceAlert {
    fn default() -> Self {
        Self {
            target_cents: None,
            currency: "USD".into(),
            alert_on_historical_low: true,
            last_notified_cents: None,
            last_notified_at: None,
        }
    }
}

/// One wishlisted game with optional price alert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WishlistEntry {
    pub key: String,
    pub title: String,
    pub steam_app_id: Option<String>,
    pub gog_id: Option<String>,
    pub itad_id: Option<String>,
    pub image_url: Option<String>,
    pub source: WishlistSource,
    pub added_at: String,
    pub alert: Option<PriceAlert>,
}

impl Default for WishlistEntry {
    fn default() -> Self {
        Self {
            key: String::new(),
            title: String::new(),
            steam_app_id: None,
            gog_id: None,
            itad_id: None,
            image_url: None,
            source: WishlistSource::Local,
            added_at: String::new(),
            alert: None,
        }
    }
}

/// Summary returned after syncing connected Steam & GOG wishlists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WishlistSyncReport {
    pub steam_count: usize,
    pub gog_count: usize,
    pub steam_connected: bool,
    pub gog_connected: bool,
    pub steam_private_or_empty: bool,
}

/// Alert fired when a live deal satisfies a saved [`PriceAlert`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggeredPriceAlert {
    pub key: String,
    pub title: String,
    pub current_price: String,
    pub current_cents: u64,
    pub currency: String,
    pub is_historical_low: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct DealsWishlistFile {
    entries: BTreeMap<String, WishlistEntry>,
    /// Remote IDs (`steam:<id>` / `gog:<id>`) explicitly removed by the user so
    /// background sync does not re-add them unexpectedly.
    dismissed: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct DealsWishlistState {
    store: Mutex<Option<DealsWishlistFile>>,
}

fn wishlist_file() -> PathBuf {
    Paths::get().config.join("deals-wishlist.json")
}

fn now_rfc3339() -> String {
    irori_core::util::now_rfc3339()
}

/// Canonical wishlist key for a [`CatalogProduct`].
pub fn wishlist_key_for_product(p: &CatalogProduct, resolved_steam_id: Option<&str>) -> String {
    if let Some(sid) = p
        .steam_app_id
        .as_deref()
        .or(resolved_steam_id)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("steam:{sid}");
    }
    if p.store == DealStore::Gog && !p.id.trim().is_empty() {
        return format!("gog:{}", p.id.trim());
    }
    if let Some(itad) = p
        .itad_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("itad:{itad}");
    }
    format!("title:{}", sort_key(&p.title))
}

/// Whether `entry` matches `product` by Steam AppID, GOG product ID, ITAD UUID,
/// or normalized title.
pub fn wishlist_matches_product(
    entry: &WishlistEntry,
    p: &CatalogProduct,
    resolved_steam_id: Option<&str>,
) -> bool {
    let eff_steam = p
        .steam_app_id
        .as_deref()
        .or(resolved_steam_id)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let (Some(a), Some(b)) = (entry.steam_app_id.as_deref(), eff_steam)
        && a == b
    {
        return true;
    }
    if p.store == DealStore::Gog
        && let Some(gog_id) = entry.gog_id.as_deref()
        && gog_id == p.id.trim()
    {
        return true;
    }
    if let (Some(a), Some(b)) = (entry.itad_id.as_deref(), p.itad_id.as_deref())
        && !a.is_empty()
        && a == b
    {
        return true;
    }
    !entry.title.trim().is_empty() && sort_key(&entry.title) == sort_key(&p.title)
}

fn product_cents_in_currency(p: &CatalogProduct, expected_currency: &str) -> Option<u64> {
    let m = p.price.final_money.as_ref()?;
    if !m.currency.trim().eq_ignore_ascii_case(expected_currency) {
        return None;
    }
    let amt = m.amount.trim().parse::<f64>().ok()?;
    (amt.is_finite() && amt >= 0.0).then(|| (amt * 100.0).round() as u64)
}

fn evaluate_file_alerts(
    file: &mut DealsWishlistFile,
    products: &[CatalogProduct],
    region: &DealsRegion,
    now_str: &str,
) -> Vec<TriggeredPriceAlert> {
    let mut fired = Vec::new();
    for entry in file.entries.values_mut() {
        let Some(target_currency) = entry.alert.as_ref().map(|a| {
            if a.currency.trim().is_empty() {
                region.currency_code.to_string()
            } else {
                a.currency.clone()
            }
        }) else {
            continue;
        };
        let mut best: Option<(&CatalogProduct, u64)> = None;
        for p in products {
            if !wishlist_matches_product(entry, p, None) {
                continue;
            }
            let Some(cents) = product_cents_in_currency(p, &target_currency) else {
                continue;
            };
            if best.is_none_or(|(_, prev)| cents < prev) {
                best = Some((p, cents));
            }
        }
        let Some((deal, cur_cents)) = best else {
            continue;
        };
        let Some(alert) = entry.alert.as_mut() else {
            continue;
        };
        let hit_target = alert.target_cents.is_some_and(|t| cur_cents <= t);
        let hit_low = alert.alert_on_historical_low && deal.is_historical_low;
        if !hit_target && !hit_low {
            continue;
        }
        // Idempotent: do not re-fire unless the price dropped even further.
        if alert
            .last_notified_cents
            .is_some_and(|prev| cur_cents >= prev)
        {
            continue;
        }
        alert.last_notified_cents = Some(cur_cents);
        alert.last_notified_at = Some(now_str.to_string());
        let title = if entry.title.trim().is_empty() {
            deal.title.clone()
        } else {
            entry.title.clone()
        };
        fired.push(TriggeredPriceAlert {
            key: entry.key.clone(),
            title,
            current_price: deal.price.r#final.clone(),
            current_cents: cur_cents,
            currency: target_currency.to_uppercase(),
            is_historical_low: deal.is_historical_low,
        });
    }
    fired
}

impl Svc<'_> {
    fn deals_wishlist_state(&self) -> std::sync::Arc<DealsWishlistState> {
        self.get_or_init_extension(DealsWishlistState::default)
    }

    fn with_deals_wishlist<R>(&self, f: impl FnOnce(&mut DealsWishlistFile) -> R) -> R {
        let state = self.deals_wishlist_state();
        let mut guard = state.store.lock();
        if guard.is_none() {
            let loaded: DealsWishlistFile = json_store::read_or_default(&wishlist_file());
            *guard = Some(loaded);
        }
        f(guard.get_or_insert_with(DealsWishlistFile::default))
    }

    fn save_deals_wishlist_snapshot(&self, snapshot: DealsWishlistFile) -> Result<()> {
        json_store::write(&wishlist_file(), &snapshot)
    }

    /// Return all saved wishlist entries (local + synced Steam/GOG).
    pub fn deals_wishlist(&self) -> Vec<WishlistEntry> {
        self.with_deals_wishlist(|f| f.entries.values().cloned().collect())
    }

    /// Add or remove a deal from the unified wishlist. Returns `true` if now
    /// present, `false` if removed.
    pub fn toggle_deals_wishlist(&self, mut entry: WishlistEntry) -> Result<bool> {
        if entry.key.trim().is_empty() {
            entry.key = format!("title:{}", sort_key(&entry.title));
        }
        let (present, snapshot) = self.with_deals_wishlist(|f| {
            let existing_key = f
                .entries
                .values()
                .find(|e| {
                    e.key == entry.key
                        || (e.steam_app_id.is_some() && e.steam_app_id == entry.steam_app_id)
                        || (e.gog_id.is_some() && e.gog_id == entry.gog_id)
                        || (!e.title.is_empty() && sort_key(&e.title) == sort_key(&entry.title))
                })
                .map(|e| e.key.clone());

            let present = if let Some(k) = existing_key {
                if let Some(removed) = f.entries.remove(&k)
                    && removed.source != WishlistSource::Local
                {
                    f.dismissed.insert(k);
                }
                false
            } else {
                f.dismissed.remove(&entry.key);
                if entry.added_at.is_empty() {
                    entry.added_at = now_rfc3339();
                }
                f.entries.insert(entry.key.clone(), entry);
                true
            };
            (present, f.clone())
        });
        self.save_deals_wishlist_snapshot(snapshot)?;
        Ok(present)
    }

    /// Attach or update a [`PriceAlert`] on an entry (auto-adding it to the
    /// wishlist if it was not saved yet).
    pub fn set_deals_price_alert(&self, mut entry: WishlistEntry, alert: PriceAlert) -> Result<()> {
        if entry.key.trim().is_empty() {
            entry.key = format!("title:{}", sort_key(&entry.title));
        }
        let snapshot = self.with_deals_wishlist(|f| {
            let target_key = f
                .entries
                .values()
                .find(|e| {
                    e.key == entry.key
                        || (e.steam_app_id.is_some() && e.steam_app_id == entry.steam_app_id)
                        || (e.gog_id.is_some() && e.gog_id == entry.gog_id)
                })
                .map(|e| e.key.clone())
                .unwrap_or_else(|| entry.key.clone());

            f.dismissed.remove(&target_key);
            if let Some(existing) = f.entries.get_mut(&target_key) {
                if existing.title.is_empty() {
                    existing.title = entry.title;
                }
                if existing.image_url.is_none() {
                    existing.image_url = entry.image_url;
                }
                if existing.itad_id.is_none() {
                    existing.itad_id = entry.itad_id;
                }
                existing.alert = Some(alert);
            } else {
                entry.key = target_key.clone();
                if entry.added_at.is_empty() {
                    entry.added_at = now_rfc3339();
                }
                entry.alert = Some(alert);
                f.entries.insert(target_key, entry);
            }
            f.clone()
        });
        self.save_deals_wishlist_snapshot(snapshot)
    }

    /// Clear the [`PriceAlert`] from a wishlist entry while keeping the entry.
    pub fn remove_deals_price_alert(&self, key: &str) -> Result<()> {
        let snapshot = self.with_deals_wishlist(|f| {
            if let Some(e) = f.entries.get_mut(key) {
                e.alert = None;
            }
            f.clone()
        });
        self.save_deals_wishlist_snapshot(snapshot)
    }

    /// Sync wishlists from connected Steam and GOG accounts into the unified
    /// wishlist without overwriting existing local entries or price alerts.
    pub async fn sync_deals_wishlist(&self) -> Result<WishlistSyncReport> {
        let steam_id = self
            .store(&Runner::Steam)
            .and_then(|s| s.user())
            .and_then(|u| u.account_id.parse::<u64>().ok());
        let gog_store = self.store(&Runner::Gog).filter(|s| s.user().is_some());

        let steam_fut = async {
            match steam_id {
                Some(id) => steam_user_wishlist(id).await.unwrap_or_default(),
                None => Vec::new(),
            }
        };
        let gog_fut = async {
            match gog_store {
                Some(ref s) => s.wishlist_ids().await.unwrap_or_default(),
                None => Vec::new(),
            }
        };
        let (steam_ids, gog_ids) = futures::join!(steam_fut, gog_fut);

        let report = WishlistSyncReport {
            steam_count: steam_ids.len(),
            gog_count: gog_ids.len(),
            steam_connected: steam_id.is_some(),
            gog_connected: gog_store.is_some(),
            steam_private_or_empty: steam_id.is_some() && steam_ids.is_empty(),
        };

        let now = now_rfc3339();
        let (changed, snapshot) = self.with_deals_wishlist(|f| {
            let mut changed = false;
            for sid in steam_ids {
                let key = format!("steam:{sid}");
                if f.dismissed.contains(&key) || f.entries.contains_key(&key) {
                    continue;
                }
                if f.entries
                    .values()
                    .any(|e| e.steam_app_id.as_deref() == Some(sid.as_str()))
                {
                    continue;
                }
                f.entries.insert(
                    key.clone(),
                    WishlistEntry {
                        key,
                        title: String::new(),
                        steam_app_id: Some(sid),
                        gog_id: None,
                        itad_id: None,
                        image_url: None,
                        source: WishlistSource::Steam,
                        added_at: now.clone(),
                        alert: None,
                    },
                );
                changed = true;
            }
            for gid in gog_ids {
                let key = format!("gog:{gid}");
                if f.dismissed.contains(&key) || f.entries.contains_key(&key) {
                    continue;
                }
                if f.entries
                    .values()
                    .any(|e| e.gog_id.as_deref() == Some(gid.as_str()))
                {
                    continue;
                }
                f.entries.insert(
                    key.clone(),
                    WishlistEntry {
                        key,
                        title: String::new(),
                        steam_app_id: None,
                        gog_id: Some(gid),
                        itad_id: None,
                        image_url: None,
                        source: WishlistSource::Gog,
                        added_at: now.clone(),
                        alert: None,
                    },
                );
                changed = true;
            }
            (changed, f.clone())
        });

        if changed {
            let b = self.0.clone();
            let _ = self
                .spawn_blocking(move || Svc(&b).save_deals_wishlist_snapshot(snapshot))
                .await;
        }
        Ok(report)
    }

    /// Fast check for whether any wishlist entry currently has a saved
    /// [`PriceAlert`], used by the background price-alert loop to do zero
    /// network I/O when no alerts exist.
    pub fn has_active_price_alerts(&self) -> bool {
        self.with_deals_wishlist(|f| f.entries.values().any(|e| e.alert.is_some()))
    }

    /// Steam app IDs of wishlist entries that currently carry a [`PriceAlert`].
    pub fn price_alert_steam_ids(&self) -> Vec<String> {
        self.with_deals_wishlist(|f| {
            f.entries
                .values()
                .filter(|e| e.alert.is_some())
                .filter_map(|e| e.steam_app_id.clone())
                .collect()
        })
    }

    /// Fill missing `title` and `image_url` metadata on saved wishlist entries
    /// (for example synced Steam wishlist IDs) from hydrated [`CatalogProduct`]s.
    pub fn fill_wishlist_metadata(&self, products: &[CatalogProduct]) {
        let snapshot = self.with_deals_wishlist(|f| {
            let mut changed = false;
            for entry in f.entries.values_mut() {
                let needs_title = entry.title.trim().is_empty();
                let needs_img = entry.image_url.is_none();
                if !needs_title && !needs_img {
                    continue;
                }
                if let Some(p) = products
                    .iter()
                    .find(|p| wishlist_matches_product(entry, p, None))
                {
                    if needs_title && !p.title.trim().is_empty() {
                        entry.title = p.title.clone();
                        changed = true;
                    }
                    if needs_img
                        && let Some(img) = p.cover_horizontal.as_ref().or(p.cover_vertical.as_ref())
                    {
                        entry.image_url = Some(img.clone());
                        changed = true;
                    }
                }
            }
            changed.then(|| f.clone())
        });
        if let Some(snap) = snapshot
            && let Err(e) = self.save_deals_wishlist_snapshot(snap)
        {
            tracing::debug!("saving hydrated wishlist metadata: {e:#}");
        }
    }

    /// Evaluate saved [`PriceAlert`]s against a freshly loaded deals catalog,
    /// persisting `last_notified_cents` and emitting a notice for new hits.
    pub fn evaluate_deals_alerts(
        &self,
        products: &[CatalogProduct],
        region: &DealsRegion,
    ) -> Vec<TriggeredPriceAlert> {
        let now = now_rfc3339();
        let (fired, snapshot) = self.with_deals_wishlist(|f| {
            let fired = evaluate_file_alerts(f, products, region, &now);
            let snap = (!fired.is_empty()).then(|| f.clone());
            (fired, snap)
        });
        if let Some(snap) = snapshot {
            if let Err(e) = self.save_deals_wishlist_snapshot(snap) {
                tracing::debug!("saving triggered price alerts: {e:#}");
            }
            for hit in &fired {
                let msg_key = if hit.is_historical_low {
                    "shell.notice.deals_price_alert_low"
                } else {
                    "shell.notice.deals_price_alert_target"
                };
                self.bus.emit(Event::Notice(
                    Notice::new(
                        NoticeLevel::Success,
                        format!("{} ({})", hit.title, hit.current_price),
                    )
                    .message(if hit.is_historical_low {
                        "Reached a new historical low on your Deals wishlist."
                    } else {
                        "Dropped to your target price alert."
                    })
                    .keys(
                        "shell.notice.deals_price_alert_title",
                        Some(msg_key),
                        &[
                            ("title", &hit.title),
                            ("price", &hit.current_price),
                            ("key", &hit.key),
                        ],
                    ),
                ));
            }
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use irori_extras::discounts::{CatalogPrice, Money, find_region};

    use super::*;

    fn sample_deal(cents: u64, currency: &str, is_low: bool) -> CatalogProduct {
        CatalogProduct {
            id: "itad-cp-gog".into(),
            title: "Cyberpunk 2077".into(),
            store: DealStore::Gog,
            steam_app_id: Some("1091500".into()),
            price: CatalogPrice {
                r#final: format!("R$ {:.2}", cents as f64 / 100.0),
                base: "R$ 249.90".into(),
                discount: "-60%".into(),
                final_money: Some(Money {
                    amount: format!("{:.2}", cents as f64 / 100.0),
                    currency: currency.into(),
                }),
                base_money: None,
            },
            is_historical_low: is_low,
            ..Default::default()
        }
    }

    #[test]
    fn evaluates_price_alert_idempotently_and_respects_currency() {
        let br = find_region("BR").expect("BR region");
        let mut file = DealsWishlistFile::default();
        file.entries.insert(
            "steam:1091500".into(),
            WishlistEntry {
                key: "steam:1091500".into(),
                title: "Cyberpunk 2077".into(),
                steam_app_id: Some("1091500".into()),
                alert: Some(PriceAlert {
                    target_cents: Some(10000),
                    currency: "BRL".into(),
                    alert_on_historical_low: false,
                    last_notified_cents: None,
                    last_notified_at: None,
                }),
                ..Default::default()
            },
        );

        // Above target -> no alert.
        let high = [sample_deal(12990, "BRL", false)];
        assert!(evaluate_file_alerts(&mut file, &high, br, "2026-12-14T18:00:00Z").is_empty());

        // Wrong currency -> ignored even if numeric amount looks lower.
        let usd = [sample_deal(1999, "USD", true)];
        assert!(evaluate_file_alerts(&mut file, &usd, br, "2026-12-14T18:00:00Z").is_empty());

        // At/below target -> fires once.
        let hit = [sample_deal(9990, "BRL", true)];
        let fired = evaluate_file_alerts(&mut file, &hit, br, "2026-12-14T18:00:00Z");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].current_cents, 9990);

        // Same price again -> suppressed (idempotent).
        assert!(evaluate_file_alerts(&mut file, &hit, br, "2026-12-14T20:00:00Z").is_empty());

        // Even lower price -> fires again.
        let lower = [sample_deal(7990, "BRL", true)];
        let fired2 = evaluate_file_alerts(&mut file, &lower, br, "2026-12-14T22:00:00Z");
        assert_eq!(fired2.len(), 1);
        assert_eq!(fired2[0].current_cents, 7990);
    }
}
