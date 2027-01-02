use std::sync::Arc;

use super::*;
use irori_core::{GameInfo, Runner};
use irori_extras::discounts::{CatalogPrice, DEALS_REGIONS};
use irori_extras::wiki::ProtonDbTier;
use irori_services_discover::deals_wishlist::WishlistEntry;

fn owned_from_titles(titles: &[&str]) -> OwnedLibraryIndex {
    let games: Vec<Arc<GameInfo>> = titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            Arc::new(GameInfo {
                runner: Some(Runner::Steam),
                app_name: format!("app-{i}"),
                title: (*title).into(),
                installable: true,
                ..Default::default()
            })
        })
        .collect();
    OwnedLibraryIndex::from_games(&games)
}

fn deal(title: &str, store: DealStore, discount: &str, final_amt: &str) -> CatalogProduct {
    CatalogProduct {
        id: format!("{title}-{}", store_label(store, None)),
        title: title.into(),
        store,
        price: CatalogPrice {
            discount: discount.into(),
            final_money: Some(discounts::Money {
                amount: final_amt.into(),
                currency: "USD".into(),
            }),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn filters_scope_tabs_price_caps_dlc_and_sorts() {
    let mut dlc = deal(
        "The Witcher 3: Wild Hunt - Hearts of Stone",
        DealStore::Gog,
        "-50%",
        "4.99",
    );
    dlc.is_dlc = true;
    let mut hades = deal("Hades", DealStore::Steam, "-70%", "7.49");
    hades.steam_app_id = Some("1145360".into());
    hades.is_historical_low = true;
    hades.steam_review_pct = Some(98);
    hades.steam_review_count = Some(240_000);
    let mut humble = deal("Unrelated Game", DealStore::Humble, "-90%", "1.99");
    humble.steam_app_id = Some("999999".into());
    humble.steam_review_pct = Some(100);
    humble.steam_review_count = Some(3);
    let pricey = deal("Witchery", DealStore::Gog, "-10%", "29.00");

    let products = vec![dlc, hades, humble, pricey];
    let owned = owned_from_titles(&["Hades"]);
    let resolved = HashMap::new();
    let protondb: HashMap<String, ProtonDbTier> = [
        ("1145360".into(), ProtonDbTier::Platinum),
        ("999999".into(), ProtonDbTier::Silver),
    ]
    .into_iter()
    .collect();
    let hidden: Vec<String> = Vec::new();
    let selected_empty: HashSet<String> = HashSet::new();
    let wishlist: Vec<WishlistEntry> = Vec::new();
    let us = discounts::resolve_region("US", None);

    assert_eq!(DealSort::default(), DealSort::Featured);

    let base = |sort| DealQuery {
        scope_tab: DealsScopeTab::Sales,
        selected_stores: &selected_empty,
        hidden_stores: &hidden,
        sort,
        query: "",
        global_search_active: false,
        hide_owned: false,
        base_only: false,
        historical_lows_only: false,
        proton_only: false,
        max_price_major: None,
        region: us,
        owned: &owned,
        wishlist: &wishlist,
        resolved_steam_ids: &resolved,
        protondb: &protondb,
    };

    // Discount puts -90% first.
    assert_eq!(
        filter_and_sort_deals(&products, &base(DealSort::Discount)),
        vec![2, 1, 0, 3]
    );
    // Base games only hides the DLC.
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                base_only: true,
                ..base(DealSort::Discount)
            },
        ),
        vec![2, 1, 3]
    );
    // Multi-store selection keeps matching stores only.
    let multi: HashSet<String> = ["steam".into(), "gog".into()].into_iter().collect();
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                selected_stores: &multi,
                base_only: true,
                ..base(DealSort::Featured)
            },
        ),
        vec![1, 3]
    );
    // Historical lows filter keeps only Hades.
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                historical_lows_only: true,
                ..base(DealSort::Discount)
            },
        ),
        vec![1]
    );
    // Price cap Under $10 drops the $29.00 item.
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                max_price_major: Some(10),
                ..base(DealSort::LowestPrice)
            },
        ),
        vec![2, 0, 1]
    );
    // HighestPrice puts the $29.00 item first.
    assert_eq!(
        filter_and_sort_deals(&products, &base(DealSort::HighestPrice)),
        vec![3, 1, 0, 2]
    );
    // TopRated uses Bayesian score: Hades (98%, 240k reviews) beats 100% with 3 reviews.
    assert_eq!(
        filter_and_sort_deals(&products, &base(DealSort::TopRated)),
        vec![1, 2, 0, 3]
    );
    // Hide owned drops Hades.
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                hide_owned: true,
                base_only: true,
                ..base(DealSort::Discount)
            },
        ),
        vec![2, 3]
    );
    // ProtonDB Gold+ keeps Platinum (Hades) and drops Silver / unknown games.
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                proton_only: true,
                ..base(DealSort::Featured)
            },
        ),
        vec![1]
    );
}

#[test]
fn detects_divergent_currency_and_interleaves() {
    let br = discounts::resolve_region("BR", None);
    let humble = deal("X", DealStore::Humble, "-50%", "5.00");
    assert_eq!(has_divergent_currency(&humble, br).as_deref(), Some("USD"));

    let interleaved = interleave_featured(vec![
        vec![
            deal("S1", DealStore::Steam, "-10%", "1"),
            deal("S2", DealStore::Steam, "-10%", "1"),
        ],
        vec![deal("G1", DealStore::Gog, "-10%", "1")],
    ]);
    assert_eq!(
        interleaved
            .iter()
            .map(|p| p.title.as_str())
            .collect::<Vec<_>>(),
        vec!["S1", "G1", "S2"]
    );
}

#[test]
fn region_dropdown_maps_legacy_eurozone_codes() {
    let eu_row = DEALS_REGIONS.iter().position(|r| r.code == "EU").unwrap() + 1;
    assert_eq!(region_selected_index("").row, 0);
    assert_eq!(region_selected_index("EU").row, eu_row);
    assert_eq!(region_selected_index("DE").row, eu_row);
    assert_eq!(region_selected_index("unknown").row, 0);
}

#[test]
fn detects_historical_low_matches_safely() {
    assert!(is_at_historical_low(Some(1999), Some(1999)));
    assert!(is_at_historical_low(Some(2000), Some(1999)));
    assert!(!is_at_historical_low(Some(2499), Some(1999)));
    assert!(!is_at_historical_low(Some(289), Some(0)));
    assert!(!is_at_historical_low(None, Some(1999)));
}

#[test]
fn price_slider_steps_scale_proportionally_per_currency() {
    let br = discounts::resolve_region("BR", None);
    let us = discounts::resolve_region("US", None);
    let jp = discounts::resolve_region("JP", None);

    assert_eq!(price_step_to_major(0, br), None);
    assert_eq!(price_step_to_major(5, br), Some(50));
    assert_eq!(price_step_to_major(PRICE_SLIDER_STEPS, br), Some(300));

    assert_eq!(price_step_to_major(0, us), None);
    assert_eq!(price_step_to_major(5, us), Some(10));
    assert_eq!(price_step_to_major(PRICE_SLIDER_STEPS, us), Some(60));

    assert_eq!(price_step_to_major(5, jp), Some(1500));
    assert_eq!(price_step_to_major(PRICE_SLIDER_STEPS, jp), Some(9000));
}

#[test]
fn is_deal_owned_matches_normalized_library_titles() {
    let owned = owned_from_titles(&["The Witcher 3: Wild Hunt", "Hades"]);

    assert!(is_deal_owned(
        &deal("Hades", DealStore::Steam, "-50%", "12.49"),
        &owned,
        None,
    ));
    assert!(is_deal_owned(
        &deal("the witcher 3: wild hunt", DealStore::Gog, "-80%", "7.99"),
        &owned,
        None,
    ));
    assert!(!is_deal_owned(
        &deal("Hades II", DealStore::Steam, "-20%", "23.99"),
        &owned,
        None,
    ));
    assert!(!is_deal_owned(
        &deal("Celeste", DealStore::Epic, "-75%", "4.99"),
        &owned,
        None,
    ));
}

#[test]
fn canonical_stores_include_itch_and_counts_hidden_owned_search_matches() {
    assert!(
        CANONICAL_DEAL_STORES
            .iter()
            .any(|&(k, l)| k == "itch" && l == "itch.io")
    );
    assert_eq!(deal_store_key(DealStore::Itch, None), "itch");
    assert_eq!(store_short_label(DealStore::Itch, None), "itch.io");

    let owned = owned_from_titles(&["Celeste"]);
    let products = vec![
        deal("Celeste", DealStore::Itch, "", "0.00"),
        deal("Hollow Knight", DealStore::Steam, "-50%", "7.49"),
    ];
    let hidden = Vec::new();
    let selected = HashSet::new();
    let wishlist = Vec::new();
    let resolved = HashMap::new();
    let protondb = HashMap::new();
    let us = discounts::resolve_region("US", None);

    let q = DealQuery {
        scope_tab: DealsScopeTab::Sales,
        selected_stores: &selected,
        hidden_stores: &hidden,
        sort: DealSort::Featured,
        query: "Celeste",
        global_search_active: true,
        hide_owned: true,
        base_only: true,
        historical_lows_only: false,
        proton_only: false,
        max_price_major: None,
        region: us,
        owned: &owned,
        wishlist: &wishlist,
        resolved_steam_ids: &resolved,
        protondb: &protondb,
    };
    assert_eq!(count_hidden_owned_matches(&products, &q), 1);
}
