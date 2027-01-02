use super::*;
use irori_core::sort_key;
use irori_extras::discounts::{CatalogPrice, DEALS_REGIONS};
use irori_extras::wiki::ProtonDbTier;
use irori_services_discover::deals_wishlist::WishlistEntry;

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
    let owned: HashSet<String> = ["Hades"].into_iter().map(sort_key).collect();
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
        include_full_price: false,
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
    let owned: HashSet<String> = ["The Witcher 3: Wild Hunt", "Hades"]
        .into_iter()
        .map(sort_key)
        .collect();

    assert!(is_deal_owned(
        &deal("Hades", DealStore::Steam, "-50%", "12.49"),
        &owned
    ));
    assert!(is_deal_owned(
        &deal("the witcher 3: wild hunt", DealStore::Gog, "-80%", "7.99"),
        &owned
    ));
    assert!(!is_deal_owned(
        &deal("Hades II", DealStore::Steam, "-20%", "23.99"),
        &owned
    ));
    assert!(!is_deal_owned(
        &deal("Celeste", DealStore::Epic, "-75%", "4.99"),
        &owned
    ));
}

#[test]
fn full_price_opt_in_filtering_preserves_comparison_and_sorts_by_primary_offer() {
    let us = discounts::resolve_region("US", None);
    let mut gmg_hades = deal("Hades", DealStore::Gmg, "-50%", "12.49");
    gmg_hades.id = "itad-hades-gmg".into();
    gmg_hades.steam_app_id = Some("1145360".into());
    gmg_hades.is_historical_low = true;

    let mut steam_hades = deal("Hades", DealStore::Steam, "", "24.99");
    steam_hades.id = "itad-hades-steam".into();
    steam_hades.steam_app_id = Some("1145360".into());

    let mut gog_hades = deal("Hades", DealStore::Gog, "-20%", "19.99");
    gog_hades.id = "itad-hades-gog".into();
    gog_hades.steam_app_id = Some("1145360".into());

    let mut steam_only_full = deal("Never Discounted", DealStore::Steam, "", "59.99");
    steam_only_full.id = "itad-full-steam".into();
    steam_only_full.steam_app_id = Some("999000".into());

    let mut steam_celeste = deal("Celeste", DealStore::Steam, "-25%", "14.99");
    steam_celeste.id = "itad-celeste-steam".into();
    steam_celeste.steam_app_id = Some("504230".into());

    let mut epic_celeste = deal("Celeste", DealStore::Epic, "", "19.99");
    epic_celeste.id = "itad-celeste-epic".into();
    epic_celeste.steam_app_id = Some("504230".into());

    let products = vec![
        gmg_hades,
        steam_hades,
        gog_hades,
        steam_only_full,
        steam_celeste,
        epic_celeste,
    ];
    let owned = HashSet::new();
    let resolved = HashMap::new();
    let protondb = HashMap::new();
    let wishlist = Vec::new();
    let hidden = Vec::new();
    let selected_empty = HashSet::new();
    let steam_only: HashSet<String> = ["steam".into()].into_iter().collect();

    // Default (include_full_price = false): filtering to Steam excludes full-price Steam Hades.
    let default_steam = filter_and_sort_deals(
        &products,
        &DealQuery {
            scope_tab: DealsScopeTab::Sales,
            selected_stores: &steam_only,
            hidden_stores: &hidden,
            sort: DealSort::Featured,
            query: "",
            global_search_active: false,
            hide_owned: false,
            base_only: false,
            historical_lows_only: false,
            include_full_price: false,
            proton_only: false,
            max_price_major: None,
            region: us,
            owned: &owned,
            wishlist: &wishlist,
            resolved_steam_ids: &resolved,
            protondb: &protondb,
        },
    );
    assert_eq!(default_steam, vec![4]); // only discounted Steam Celeste

    // Opt-in (include_full_price = true): retain_games_with_discount drops Never Discounted,
    // while Steam filter keeps discounted Steam Celeste first and full-price Steam Hades second.
    let mut opt_in_steam = filter_and_sort_deals(
        &products,
        &DealQuery {
            scope_tab: DealsScopeTab::Sales,
            selected_stores: &steam_only,
            hidden_stores: &hidden,
            sort: DealSort::Featured,
            query: "",
            global_search_active: false,
            hide_owned: false,
            base_only: false,
            historical_lows_only: false,
            include_full_price: true,
            proton_only: false,
            max_price_major: None,
            region: us,
            owned: &owned,
            wishlist: &wishlist,
            resolved_steam_ids: &resolved,
            protondb: &protondb,
        },
    );
    retain_games_with_discount(&products, &mut opt_in_steam, &resolved);
    let (mut deduped_steam, alt_steam) = dedupe_cross_store(
        &products,
        &opt_in_steam,
        &resolved,
        &steam_only,
        &hidden,
        us,
    );
    sort_deduped_deals(
        &products,
        &mut deduped_steam,
        &alt_steam,
        DealSort::Featured,
        DealsScopeTab::Sales,
        true,
    );
    assert_eq!(
        deduped_steam
            .iter()
            .map(|&i| products[i].id.as_str())
            .collect::<Vec<_>>(),
        vec!["itad-celeste-steam", "itad-hades-steam"]
    );

    // Price cap ($15) keeps Hades via GMG $12.49 while preserving GOG (-20%) and full-price Steam in alt_offers,
    // and respects hidden_stores (hiding GOG drops GOG from alt_offers while keeping Steam).
    let hidden_gog = vec!["gog".to_string()];
    let capped_raw = filter_and_sort_deals(
        &products,
        &DealQuery {
            scope_tab: DealsScopeTab::Sales,
            selected_stores: &selected_empty,
            hidden_stores: &hidden_gog,
            sort: DealSort::HighestPrice,
            query: "",
            global_search_active: false,
            hide_owned: false,
            base_only: false,
            historical_lows_only: false,
            include_full_price: false,
            proton_only: false,
            max_price_major: Some(15),
            region: us,
            owned: &owned,
            wishlist: &wishlist,
            resolved_steam_ids: &resolved,
            protondb: &protondb,
        },
    );
    let (mut deduped_cap, alt_cap) = dedupe_cross_store(
        &products,
        &capped_raw,
        &resolved,
        &selected_empty,
        &hidden_gog,
        us,
    );
    sort_deduped_deals(
        &products,
        &mut deduped_cap,
        &alt_cap,
        DealSort::HighestPrice,
        DealsScopeTab::Sales,
        false,
    );
    // HighestPrice ranks Celeste ($14.99) ahead of Hades ($12.49) despite Hades' $24.99 Steam full price.
    assert_eq!(
        deduped_cap
            .iter()
            .map(|&i| products[i].id.as_str())
            .collect::<Vec<_>>(),
        vec!["itad-celeste-steam", "itad-hades-gmg"]
    );
    let hades_alts = alt_cap.get("itad-hades-gmg").expect("Hades offers");
    assert_eq!(
        hades_alts
            .iter()
            .map(|o| deal_store_key(o.store, o.store_name.as_deref()))
            .collect::<Vec<_>>(),
        vec!["gmg", "steam"]
    );

    // Price-less test stub is never mistaken for a full-price offer.
    let stub = CatalogProduct {
        id: "stub".into(),
        title: "Stub".into(),
        store: DealStore::Steam,
        ..Default::default()
    };
    assert!(!is_full_price_offer(&stub));
    assert!(is_full_price_offer(&products[1]));
    assert!(!is_full_price_offer(&products[0]));
    assert_eq!(OFFICIAL_DEAL_STORES.len(), 14);
    assert_eq!(
        deal_store_key(DealStore::Other, Some("Gamers Gate")),
        "gamersgate"
    );
    assert_eq!(
        deal_store_key(DealStore::Other, Some("Indie Gala")),
        "indiegala"
    );
}
