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
