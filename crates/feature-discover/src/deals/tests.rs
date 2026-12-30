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

fn lib_game(runner: Runner, app_name: &str, title: &str, is_installed: bool) -> GameInfo {
    GameInfo {
        runner: Some(runner),
        app_name: app_name.into(),
        title: title.into(),
        is_installed,
        ..Default::default()
    }
}

#[test]
fn collect_owned_games_resolves_store_labels_deduplicates_copies_and_picks_primary_id() {
    irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
    crate::i18n::register();
    irori_ui::i18n::set_language("en");

    // Grouped multi-store entry (default copy Steam, secondary copies GOG + Epic).
    let hades_steam = lib_game(Runner::Steam, "1145360", "Hades", true);
    let hades_copies = [
        GameId::new(Runner::Steam, "1145360"),
        GameId::new(Runner::Gog, "hades-gog"),
        GameId::new(Runner::Legendary, "Crab"),
    ];

    // Ungrouped multi-copy collision: uninstalled Sideload before installed GOG,
    // plus a duplicate GOG entry that must be deduplicated.
    let celeste_manual = lib_game(Runner::Sideload, "manual-celeste", "Celeste", false);
    let celeste_gog_1 = lib_game(Runner::Gog, "celeste-1", "Celeste", true);
    let celeste_gog_2 = lib_game(Runner::Gog, "celeste-2", "Celeste", true);

    // Renamed Steam game with alt_titles + numeric Steam AppID, plus a DLC record to ignore.
    let mut re2 = lib_game(
        Runner::Steam,
        "883710",
        "RESIDENT EVIL 2 / BIOHAZARD RE:2",
        false,
    );
    re2.alt_titles = vec!["Resident Evil 2 (2019)".into()];
    let mut dlc = lib_game(Runner::Gog, "hades-ost", "Hades Original Soundtrack", false);
    dlc.is_dlc = true;

    let owned = collect_owned_games([
        (&hades_steam, hades_copies.as_slice()),
        (&celeste_manual, &[]),
        (&celeste_gog_1, &[]),
        (&celeste_gog_2, &[]),
        (&re2, &[]),
        (&dlc, &[]),
    ]);

    // 1. Grouped multi-store entry keeps primary GameId and lists all unique stores.
    let hades_deal = deal("Hades", DealStore::Fanatical, "-60%", "9.99");
    let hades_match = owned
        .match_deal(&hades_deal, None)
        .expect("Hades matches owned");
    assert_eq!(hades_match.game_id, GameId::new(Runner::Steam, "1145360"));
    assert_eq!(
        hades_match.runners,
        vec![Runner::Steam, Runner::Gog, Runner::Legendary]
    );
    assert_eq!(
        owned_tooltip_label(hades_match).as_ref(),
        "In library · Steam, GOG, Epic Games"
    );

    // 2. Installed store copy beats uninstalled sideload copy as primary GameId,
    //    places its runner first, deduplicates the second GOG record, and translates Sideload.
    let celeste_deal = deal("the celeste", DealStore::Steam, "-75%", "4.99");
    let celeste_match = owned
        .match_deal(&celeste_deal, None)
        .expect("Celeste matches normalized title");
    assert_eq!(celeste_match.game_id, GameId::new(Runner::Gog, "celeste-1"));
    assert_eq!(celeste_match.runners, vec![Runner::Gog, Runner::Sideload]);
    assert_eq!(
        owned_tooltip_label(celeste_match).as_ref(),
        "In library · GOG, Added manually"
    );
    assert_eq!(
        owned_stores_label(&[Runner::Emulation, Runner::Launchers, Runner::Emulation]),
        "Emulated, Other launchers"
    );
    assert_eq!(
        owned_tooltip_label(&OwnedGameMatch {
            game_id: GameId::new(Runner::Steam, "1"),
            runners: Vec::new(),
        })
        .as_ref(),
        "In library"
    );

    // 3. Steam AppID and alt_titles resolve renamed or differently-titled deals,
    //    while DLC deals never falsely match the base game's Steam AppID.
    let mut re2_deal = deal("Resident Evil 2", DealStore::Gmg, "-75%", "9.99");
    re2_deal.steam_app_id = Some("883710".into());
    let re2_match = owned
        .match_deal(&re2_deal, None)
        .expect("matches by Steam AppID");
    assert_eq!(re2_match.game_id, GameId::new(Runner::Steam, "883710"));
    assert_eq!(
        owned_tooltip_label(re2_match).as_ref(),
        "In library · Steam"
    );

    let re2_alt_deal = deal("Resident Evil 2 (2019)", DealStore::Gog, "-75%", "9.99");
    assert_eq!(owned.match_deal(&re2_alt_deal, None), Some(re2_match));

    let mut re2_dlc_deal = deal(
        "Resident Evil 2 - Costume Pack",
        DealStore::Steam,
        "-50%",
        "1.99",
    );
    re2_dlc_deal.steam_app_id = Some("883710".into());
    re2_dlc_deal.is_dlc = true;
    assert_eq!(owned.match_deal(&re2_dlc_deal, Some("883710")), None);

    // 4. DLC library records are excluded.
    assert_eq!(
        owned.match_deal(
            &deal(
                "Hades Original Soundtrack",
                DealStore::Steam,
                "-50%",
                "4.99"
            ),
            None,
        ),
        None
    );
}

#[gpui_kit::test]
fn owned_badge_sits_top_left_clears_wishlist_button_and_navigates_to_game(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::ui_tests::{draw, open_root_window, setup, write_settings_lock};
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{Modifiers, px};
    use irori_services_discover::DiscoverServiceExt as _;
    use std::sync::Arc;

    setup(cx);
    let _guard = write_settings_lock();

    let hades_id = GameId::new(Runner::Steam, "1145360");
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.deals_hide_owned = false;
            s.deals_hidden_stores.clear();
        });
        let mut hades_deal = deal("Hades", DealStore::Steam, "-60%", "9.99");
        hades_deal.id = "owned-hades".into();
        hades_deal.steam_app_id = Some("1145360".into());
        hades_deal.is_historical_low = true;
        hades_deal.price.r#final = "$9.99".into();
        seed_deals_cache_for_test(Vec::new(), vec![hades_deal], cx);
    });

    let (mut vcx, _view) = open_root_window(cx, 1280., 800., DealsSection::new);
    vcx.update(|_, cx| {
        let grouped = irori_services::copies::group(
            vec![
                Arc::new(lib_game(Runner::Steam, "1145360", "Hades", true)),
                Arc::new(lib_game(Runner::Gog, "hades-gog", "Hades", false)),
            ],
            &irori_services::UserData::default(),
            true,
            &[],
        );
        let snap = Arc::new(irori_services::LibrarySnapshot::new(
            1,
            grouped,
            HashMap::new(),
        ));
        let library = irori_ui::models(cx).library.clone();
        library.update(cx, |lib, cx| {
            lib.snapshot = snap;
            cx.notify();
        });
    });
    draw(&mut vcx);

    let card_bounds = vcx
        .debug_bounds("deal-grid-art-owned-hades")
        .expect("deal card renders");
    let owned_bounds = vcx
        .debug_bounds("deal-owned-owned-hades")
        .expect("owned badge renders");
    let wish_bounds = vcx
        .debug_bounds("deal-wish-owned-hades")
        .expect("wishlist button renders");

    // Owned badge sits in the top-left quadrant while wishlist button sits bottom-right,
    // with zero geometric overlap.
    assert!(!owned_bounds.intersects(&wish_bounds));
    assert!(owned_bounds.center().x < card_bounds.center().x);
    assert!(owned_bounds.center().y < card_bounds.center().y);
    assert!(wish_bounds.center().x > card_bounds.center().x);

    // Clicking the wishlist heart button works unobstructed (adds to wishlist without navigating).
    vcx.simulate_click(wish_bounds.center(), Modifiers::none());
    draw(&mut vcx);
    assert_eq!(
        vcx.update(|_, cx| irori_ui::backend(cx).deals_wishlist().len()),
        1,
        "wishlist heart click must toggle wishlist unobstructed by owned badge"
    );
    assert_eq!(
        vcx.update(|_, cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Library
    );

    // Switch to the Wishlist tab and verify owned badge and wishlist source pill sit side-by-side
    // in the top-left container without overlapping each other or the wishlist button.
    let wish_tab = vcx
        .debug_bounds("deals-tab-wishlist")
        .expect("wishlist tab renders");
    vcx.simulate_click(wish_tab.center(), Modifiers::none());
    draw(&mut vcx);

    let owned_wl = vcx
        .debug_bounds("deal-owned-owned-hades")
        .expect("owned badge renders on wishlist tab");
    let src_wl = vcx
        .debug_bounds("deal-wish-src-owned-hades")
        .expect("wishlist source pill renders beside owned badge");
    let wish_wl = vcx
        .debug_bounds("deal-wish-owned-hades")
        .expect("wishlist heart renders on wishlist tab");
    assert!(!owned_wl.intersects(&src_wl));
    assert!(owned_wl.right() <= src_wl.left() + px(1.));
    assert!(!owned_wl.intersects(&wish_wl));
    assert!(!src_wl.intersects(&wish_wl));

    // Clicking the owned badge navigates straight to the game's library page
    // without opening the price comparison modal.
    vcx.simulate_click(owned_wl.center(), Modifiers::none());
    draw(&mut vcx);
    assert!(
        !vcx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking owned badge must stop propagation and not open comparison modal"
    );
    assert_eq!(
        vcx.update(|_, cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Game(hades_id)
    );
    vcx.simulate_click(wish_wl.center(), Modifiers::none());
}
