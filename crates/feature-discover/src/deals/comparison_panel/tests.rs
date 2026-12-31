use super::super::comparison_chart::nearest_month;
use super::*;
use crate::ui_tests::{draw, open_root_window};
use gpui_kit::{Modifiers, TestAppContext, point, px};
use irori_extras::discounts::PriceHistoryPoint;

#[gpui_kit::test]
fn deals_chart_mouse_tracks_period_and_resets_on_exit(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _guard = crate::ui_tests::write_settings_lock();
    cx.update(|cx| {
        let product = CatalogProduct {
            id: "chart-game".into(),
            title: "Test".into(),
            steam_app_id: Some("123".into()),
            store: irori_extras::discounts::DealStore::Steam,
            price: irori_extras::discounts::CatalogPrice {
                r#final: "$12".into(),
                base: "$24".into(),
                discount: "-50%".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        super::super::seed_deals_cache_for_test(vec![], vec![product], cx);
        super::super::cache(cx).update(cx, |cache, _| {
            cache.history.insert(
                "steam:123".into(),
                ["Jan", "Feb", "Mar"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, m)| PriceHistoryPoint {
                        month: m.into(),
                        year: 2026,
                        price_cents: 1200 + i as u64 * 125,
                    })
                    .collect(),
            );
        });
    });
    let (mut vcx, _view) = open_root_window(cx, 1440., 900., DealsSection::new);
    let tile = vcx.debug_bounds("deal-grid-art-chart-game").unwrap();
    vcx.simulate_click(tile.center(), Modifiers::none());
    draw(&mut vcx);
    let bounds = vcx.debug_bounds("deals-chart").unwrap();
    vcx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    draw(&mut vcx);
    assert!(vcx.debug_bounds("chart-sample-Feb-2026-1325").is_some());
    vcx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
    draw(&mut vcx);
    assert!(vcx.debug_bounds("chart-sample-Feb-2026-1325").is_none());
}

#[test]
fn deals_chart_snaps_to_actual_samples_including_padded_edges() {
    for (x, expected) in [
        (0., 0),
        (5., 0),
        (9.9, 0),
        (10., 1),
        (65., 6),
        (115., 11),
        (120., 11),
    ] {
        assert_eq!(nearest_month(x, 120., 12), Some(expected));
    }
    assert_eq!(nearest_month(10., 20., 1), None);
    assert_eq!(nearest_month(10., 8., 12), None);
}

#[gpui_kit::test]
fn comparison_panel_opt_in_toggles_full_price_stores_under_regular_price_header(
    cx: &mut TestAppContext,
) {
    use irori_extras::discounts::{CatalogPrice, DealStore, Money};

    crate::ui_tests::setup(cx);
    let _guard = crate::ui_tests::write_settings_lock();

    let make =
        |id: &str, store: DealStore, disc: &str, fin: &str, base: &str, url: &str| CatalogProduct {
            id: id.into(),
            title: "Hades".into(),
            steam_app_id: Some("1145360".into()),
            store,
            store_link: url.into(),
            price: CatalogPrice {
                r#final: format!("${fin}"),
                base: if base.is_empty() {
                    String::new()
                } else {
                    format!("${base}")
                },
                discount: disc.into(),
                final_money: Some(Money {
                    amount: fin.into(),
                    currency: "USD".into(),
                }),
                base_money: (!base.is_empty()).then(|| Money {
                    amount: base.into(),
                    currency: "USD".into(),
                }),
            },
            ..Default::default()
        };

    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.deals_hidden_stores.clear();
            s.deals_hide_owned = false;
        });
        super::super::seed_deals_cache_for_test(
            vec![],
            vec![
                make(
                    "itad-hades-gmg",
                    DealStore::Gmg,
                    "-50%",
                    "12.49",
                    "24.99",
                    "https://www.greenmangaming.com/games/hades/",
                ),
                make(
                    "itad-hades-gog",
                    DealStore::Gog,
                    "-20%",
                    "19.99",
                    "24.99",
                    "https://www.gog.com/en/game/hades",
                ),
                make(
                    "itad-hades-steam",
                    DealStore::Steam,
                    "",
                    "24.99",
                    "",
                    "https://store.steampowered.com/app/1145360/",
                ),
            ],
            cx,
        );
    });

    let (mut vcx, view) = open_root_window(cx, 960., 600., DealsSection::new);
    // All 14 fixed official stores are always present in available_stores.
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).cached.available_stores.len()),
        14
    );

    let tile = vcx
        .debug_bounds("deal-grid-art-itad-hades-gmg")
        .expect("deal card renders");
    vcx.simulate_click(tile.center(), Modifiers::none());
    draw(&mut vcx);

    // Default (include_full_price == false): discounted alt + toggle visible, full-price hidden.
    assert!(vcx.debug_bounds("deals-alt-discount-0").is_some());
    assert!(vcx.debug_bounds("deals-panel-full-price-sw").is_some());
    assert!(vcx.debug_bounds("deals-regular-price-header").is_none());
    assert!(vcx.debug_bounds("deals-full-price-offer-0").is_none());

    // Toggle full-price stores ON live inside the Comparison modal.
    let sw = vcx
        .debug_bounds("deals-panel-full-price-sw")
        .expect("inline full-price switch renders");
    vcx.simulate_click(sw.center(), Modifiers::none());
    draw(&mut vcx);

    assert!(vcx.debug_bounds("deals-regular-price-header").is_some());
    let steam_row = vcx
        .debug_bounds("deals-full-price-offer-0")
        .expect("full-price Steam row renders under Regular price header");
    assert!(steam_row.right() <= px(962.));
    vcx.simulate_click(steam_row.center(), Modifiers::none());
    draw(&mut vcx);
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.steampowered.com/app/1145360/")
    );
}

#[gpui_kit::test]
fn narrow_comparison_modal_stacks_full_price_offers_vertically_on_desktop(cx: &mut TestAppContext) {
    use irori_extras::discounts::{CatalogPrice, DealStore, Money};

    crate::ui_tests::setup(cx);
    let _guard = crate::ui_tests::write_settings_lock();

    let make = |id: &str, store: DealStore, disc: &str, fin: &str, url: &str| CatalogProduct {
        id: id.into(),
        title: "Celeste".into(),
        steam_app_id: Some("504230".into()),
        store,
        store_link: url.into(),
        price: CatalogPrice {
            r#final: format!("${fin}"),
            discount: disc.into(),
            final_money: Some(Money {
                amount: fin.into(),
                currency: "USD".into(),
            }),
            ..Default::default()
        },
        ..Default::default()
    };

    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.deals_hidden_stores.clear();
            s.deals_hide_owned = false;
        });
        super::super::seed_deals_cache_for_test(
            vec![],
            vec![
                make(
                    "itad-celeste-gmg",
                    DealStore::Gmg,
                    "-50%",
                    "9.99",
                    "https://www.greenmangaming.com/games/celeste/",
                ),
                make(
                    "itad-celeste-steam",
                    DealStore::Steam,
                    "",
                    "19.99",
                    "https://store.steampowered.com/app/504230/",
                ),
            ],
            cx,
        );
    });

    // Desktop window >= 50rem wide, but modal opens at 32rem because only 1 discounted offer exists.
    let (mut vcx, _view) = open_root_window(cx, 1440., 900., DealsSection::new);
    let tile = vcx
        .debug_bounds("deal-grid-art-itad-celeste-gmg")
        .expect("deal card renders");
    vcx.simulate_click(tile.center(), Modifiers::none());
    draw(&mut vcx);

    let sw = vcx
        .debug_bounds("deals-panel-full-price-sw")
        .expect("inline full-price switch renders in 32rem modal");
    vcx.simulate_click(sw.center(), Modifiers::none());
    draw(&mut vcx);

    let buy_bounds = vcx
        .debug_bounds("deals-buy-best")
        .expect("best offer buy button renders");
    let steam_row = vcx
        .debug_bounds("deals-full-price-offer-0")
        .expect("full-price Steam row renders");
    assert!(
        steam_row.top() >= buy_bounds.bottom(),
        "32rem modal must stack full-price stores vertically below summary: buy={buy_bounds:?}, steam={steam_row:?}"
    );
}
