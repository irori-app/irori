use super::*;
use irori_extras::discounts::CatalogPrice;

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
fn filters_related_hides_owned_and_sorts() {
    let products = vec![
        deal(
            "The Witcher 3: Wild Hunt - Hearts of Stone",
            DealStore::Gog,
            "-50%",
            "4.99",
        ),
        deal("Hades", DealStore::Steam, "-70%", "7.49"),
        deal("Unrelated Game", DealStore::Humble, "-90%", "1.99"),
        deal("Witchery", DealStore::Gog, "-10%", "9.00"),
    ];
    let owned: HashSet<String> = ["The Witcher 3: Wild Hunt", "Hades"]
        .into_iter()
        .map(sort_key)
        .collect();
    let gg = HashMap::new();
    let resolved = HashMap::new();
    let hidden: Vec<String> = Vec::new();

    let base = |sort| DealQuery {
        store: None,
        hidden_stores: &hidden,
        shop: ShopFilter::All,
        sort,
        query: "",
        global_search_active: false,
        library_related: false,
        hide_owned: false,
        historical_low_only: false,
        owned: &owned,
        ggdeals_key_saved: false,
        ggdeals: &gg,
        resolved_steam_ids: &resolved,
    };

    // Featured on All stores curates the Top 5 stores (excludes Humble).
    assert_eq!(
        filter_and_sort_deals(&products, &base(DealSort::Featured)),
        vec![0, 1, 3]
    );
    // Explicit Humble filter shows Humble in Featured too.
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                store: Some("humble"),
                ..base(DealSort::Featured)
            },
        ),
        vec![2]
    );
    // Discount puts -90% first.
    assert_eq!(
        filter_and_sort_deals(&products, &base(DealSort::Discount)),
        vec![2, 1, 0, 3]
    );
    // Related + Hide owned keeps only the Witcher 3 DLC!
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                library_related: true,
                hide_owned: true,
                ..base(DealSort::Discount)
            },
        ),
        vec![0]
    );
    // LowestPrice puts $1.99 first.
    assert_eq!(
        filter_and_sort_deals(&products, &base(DealSort::LowestPrice)),
        vec![2, 0, 1, 3]
    );
    // Steam filter finds Hades only.
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                store: Some("steam"),
                ..base(DealSort::Featured)
            },
        ),
        vec![1]
    );
    // Hiding stores (case-insensitively across built-in and CheapShark names) filters All stores.
    let hide_gog = vec!["gog".to_string()];
    assert_eq!(
        filter_and_sort_deals(
            &products,
            &DealQuery {
                hidden_stores: &hide_gog,
                ..base(DealSort::Featured)
            },
        ),
        vec![1]
    );
    let fanatical = deal("Hades II", DealStore::Fanatical, "-25%", "22.49");
    let mut gp = deal("Hogwarts Legacy", DealStore::Other, "-80%", "13.99");
    gp.store_name = Some("Gamesplanet".into());
    let epic = deal("Alan Wake 2", DealStore::Epic, "-50%", "34.99");
    let hide_more = vec!["Fanatical".into(), "gamesplanet".into()];
    assert_eq!(
        filter_and_sort_deals(
            &[fanatical, gp, epic],
            &DealQuery {
                hidden_stores: &hide_more,
                ..base(DealSort::Discount)
            },
        ),
        vec![2]
    );

    let brl_deal = |title: &str, amount: &str| {
        let mut p = deal(title, DealStore::Gog, "-50%", amount);
        p.price.final_money = Some(discounts::Money {
            amount: amount.into(),
            currency: "BRL".into(),
        });
        p.steam_app_id = Some("1091500".into());
        p
    };
    let mut gg_low = HashMap::new();
    gg_low.insert(
        "1091500".into(),
        GgDealsPrice {
            retail: Some("R$ 59,95".into()),
            historical_retail: Some("R$ 59,95".into()),
            retail_cents: Some(5995),
            historical_retail_cents: Some(5995),
            currency: "BRL".into(),
            ..Default::default()
        },
    );
    assert!(!deal_is_at_historical_low(
        &brl_deal("Cyberpunk 2077: Ultimate Edition", "105.99"),
        ShopFilter::Official,
        &resolved,
        &gg_low,
    ));
    assert!(deal_is_at_historical_low(
        &brl_deal("Cyberpunk 2077: Phantom Liberty", "59.95"),
        ShopFilter::Official,
        &resolved,
        &gg_low,
    ));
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
