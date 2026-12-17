//! Unified Steam/GOG/Local wishlist mutations, price alert persistence, and
//! wishlist sync bar for [`DealsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use irori_extras::discounts::{CatalogProduct, DealStore, DealsRegion};
use irori_services::deals_wishlist::{
    PriceAlert, WishlistEntry, WishlistSource, wishlist_key_for_product, wishlist_matches_product,
};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::common::notify_info;

use super::DealsSection;

impl DealsSection {
    pub(super) fn wishlist_entry_for(
        &self,
        p: &CatalogProduct,
        resolved_steam_id: Option<&str>,
        cx: &App,
    ) -> Option<WishlistEntry> {
        let c = self.cache.read(cx);
        c.wishlist
            .iter()
            .find(|w| wishlist_matches_product(w, p, resolved_steam_id))
            .cloned()
    }

    pub(super) fn toggle_alert_editor(
        &mut self,
        existing: Option<&PriceAlert>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_alert = !self.editing_alert;
        if self.editing_alert {
            let val = existing
                .and_then(|a| a.target_cents)
                .map(|c| format!("{:.2}", c as f64 / 100.0))
                .unwrap_or_default();
            self.alert_on_low = existing.is_none_or(|a| a.alert_on_historical_low);
            self.alert_input
                .update(cx, |inp, cx| inp.set_value(val, window, cx));
        }
        cx.notify();
    }

    pub(super) fn toggle_wishlist_entry(
        &mut self,
        entry: WishlistEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = entry.title.clone();
        let b = backend(cx);
        let target = self.cache.clone();
        match b.toggle_deals_wishlist(entry) {
            Ok(added) => {
                let updated = b.deals_wishlist();
                target.update(cx, |c, cx| {
                    c.wishlist = updated;
                    c.recompute_displayable_wishlist_counts();
                    cx.notify();
                });
                let msg = if added {
                    t_args("manage.deals.wishlist.added", &[("title", &title)])
                } else {
                    t_args("manage.deals.wishlist.removed", &[("title", &title)])
                };
                notify_info(msg, window, cx);
                self.refilter(cx);
            }
            Err(e) => tracing::warn!("toggling deals wishlist: {e:#}"),
        }
    }

    pub(super) fn save_price_alert(
        &mut self,
        p: &CatalogProduct,
        resolved_steam_id: Option<&str>,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw = self.alert_input.read(cx).value().replace(',', ".");
        let target_cents = raw
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| (v * 100.0).round() as u64);
        let alert = PriceAlert {
            target_cents,
            currency: region.currency_code.to_string(),
            alert_on_historical_low: self.alert_on_low,
            last_notified_cents: None,
            last_notified_at: None,
        };
        let entry = WishlistEntry {
            key: wishlist_key_for_product(p, resolved_steam_id),
            title: p.title.clone(),
            steam_app_id: p
                .steam_app_id
                .clone()
                .or_else(|| resolved_steam_id.map(str::to_string)),
            gog_id: (p.store == DealStore::Gog
                && !p.id.starts_with("itad-")
                && !p.id.starts_with("cs-"))
            .then(|| p.id.clone()),
            itad_id: p.itad_id.clone(),
            image_url: p
                .cover_horizontal
                .clone()
                .or_else(|| p.cover_vertical.clone()),
            source: WishlistSource::Local,
            added_at: String::new(),
            alert: None,
        };
        let b = backend(cx);
        if let Err(e) = b.set_deals_price_alert(entry, alert) {
            tracing::warn!("saving deals price alert: {e:#}");
            return;
        }
        let updated = b.deals_wishlist();
        self.cache.update(cx, |c, cx| {
            c.wishlist = updated;
            c.recompute_displayable_wishlist_counts();
            cx.notify();
        });
        self.editing_alert = false;
        notify_info(t("manage.deals.alert.saved"), window, cx);
        self.refilter(cx);
    }

    pub(super) fn remove_price_alert(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        if let Err(e) = b.remove_deals_price_alert(key) {
            tracing::warn!("removing deals price alert: {e:#}");
            return;
        }
        let updated = b.deals_wishlist();
        self.cache.update(cx, |c, cx| {
            c.wishlist = updated;
            c.recompute_displayable_wishlist_counts();
            cx.notify();
        });
        self.editing_alert = false;
        notify_info(t("manage.deals.alert.removed"), window, cx);
    }

    pub(super) fn render_wishlist_sync_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let cache = self.cache.clone();
        let (_, steam_n, gog_n, local_n) = self.cache.read(cx).displayable_wishlist_counts;
        let summary: SharedString = {
            let mut parts = Vec::new();
            if steam_n > 0 {
                parts.push(format!("Steam · {steam_n}"));
            }
            if gog_n > 0 {
                parts.push(format!("GOG · {gog_n}"));
            }
            if local_n > 0 {
                parts.push(format!("Local · {local_n}"));
            }
            if parts.is_empty() {
                t("manage.deals.wishlist.sources")
            } else {
                parts.join("   ").into()
            }
        };
        h_flex()
            .w_full()
            .px_1()
            .py_0p5()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(muted).child(summary))
            .child(
                Button::new("deals-wishlist-sync")
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.deals.wishlist.sync"))
                    .on_click(move |_, window, cx| {
                        let b = backend(cx);
                        let target = cache.clone();
                        let task = irori_ui::run(cx, async move {
                            let rep = b.sync_deals_wishlist().await?;
                            Ok((rep, b.deals_wishlist()))
                        });
                        window
                            .spawn(cx, async move |cx| {
                                if let Ok((rep, list)) = task.await {
                                    let _ = cx.update(|window, cx| {
                                        target.update(cx, |c, cx| {
                                            c.wishlist = list;
                                            c.wishlist_synced = true;
                                            c.recompute_displayable_wishlist_counts();
                                            cx.notify();
                                        });
                                        if rep.steam_private_or_empty {
                                            notify_info(
                                                t("manage.deals.wishlist.steam_private_hint"),
                                                window,
                                                cx,
                                            );
                                        } else {
                                            notify_info(
                                                t("manage.deals.wishlist.synced"),
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                }
                            })
                            .detach();
                    }),
            )
            .into_any_element()
    }
}
