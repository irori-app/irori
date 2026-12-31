use super::*;
use anyhow::bail;
use irori_core::InstallPlatform;

fn game(
    runner: Runner,
    app: &str,
    title: &str,
    installed: bool,
    installable: bool,
) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        is_installed: installed,
        installable,
        platforms: vec![InstallPlatform::Linux],
        ..Default::default()
    })
}

#[test]
fn owned_library_index_filters_dlc_and_prefers_exact_store_match() {
    let mut dlc = (*game(Runner::Steam, "100", "Celeste", true, true)).clone();
    dlc.is_dlc = true;
    let games = vec![
        Arc::new(dlc),
        game(Runner::Steam, "504230", "Celeste", false, true),
        game(Runner::Itch, "900", "Celeste", true, true),
        game(Runner::Legendary, "epic-hades", "Hades", false, true),
    ];
    let idx = OwnedLibraryIndex::from_games(&games);

    let itch_prod = CatalogProduct {
        id: "itch-900".into(),
        title: "Celeste".into(),
        store: DealStore::Itch,
        itch_game_id: Some(900),
        ..Default::default()
    };
    let m = idx.match_product(&itch_prod, None).unwrap();
    assert_eq!(m.runner, Runner::Itch);
    assert!(m.is_installed);

    let steam_prod = CatalogProduct {
        id: "steam-504230".into(),
        title: "Celeste".into(),
        store: DealStore::Steam,
        steam_app_id: Some("504230".into()),
        ..Default::default()
    };
    let m = idx.match_product(&steam_prod, None).unwrap();
    assert_eq!(m.runner, Runner::Steam);
    assert!(!m.is_installed);

    let free_hades = FreeGame {
        id: "epic-free-1".into(),
        title: "Hades".into(),
        store: FreeStore::Epic,
        image_url: None,
        claim_url: "https://store.epicgames.com/p/hades".into(),
        original_price: None,
        ends_at: None,
        upcoming: false,
        steam_app_id: None,
        from_gamerpower: false,
    };
    let m = idx.match_free_game(&free_hades).unwrap();
    assert_eq!(m.runner, Runner::Legendary);
}

#[test]
fn resolves_actions_for_owned_free_itch_and_paid_offers() {
    let installed = OwnedGameMatch {
        id: GameId::new(Runner::Itch, "900"),
        runner: Runner::Itch,
        title: "Celeste".into(),
        is_installed: true,
        installable: true,
    };
    let uninstalled = OwnedGameMatch {
        is_installed: false,
        ..installed.clone()
    };
    let browser_only = OwnedGameMatch {
        is_installed: false,
        installable: false,
        ..installed.clone()
    };
    let free_itch = CatalogProduct {
        id: "itch-900".into(),
        title: "Celeste Classic".into(),
        store: DealStore::Itch,
        itch_game_id: Some(900),
        is_free: true,
        store_link: "https://maddy.itch.io/celeste".into(),
        operating_systems: vec!["linux".into()],
        ..Default::default()
    };

    assert_eq!(
        resolve_deal_action(&free_itch, Some(&installed), true, true),
        DealAction::Stop(installed.id.clone())
    );
    assert_eq!(
        resolve_deal_action(&free_itch, Some(&installed), true, false),
        DealAction::Play(installed.id.clone())
    );
    assert_eq!(
        resolve_deal_action(&free_itch, Some(&uninstalled), true, false),
        DealAction::InstallOwned(uninstalled.id.clone())
    );
    assert_eq!(
        resolve_deal_action(&free_itch, Some(&browser_only), true, false),
        DealAction::OpenInLibrary(browser_only.id.clone())
    );
    assert_eq!(
        resolve_deal_action(&free_itch, None, true, false),
        DealAction::InstallFreeItch {
            game_id: 900,
            title: "Celeste Classic".into(),
            fallback_url: "https://maddy.itch.io/celeste".into(),
        }
    );
    assert_eq!(
        resolve_deal_action(&free_itch, None, false, false),
        DealAction::OpenInBrowser {
            url: "https://maddy.itch.io/celeste".into(),
            is_free: true,
        }
    );
    let paid_itch = CatalogProduct {
        is_free: false,
        price: CatalogPrice {
            r#final: "$9.99".into(),
            final_money: Some(Money {
                amount: "9.99".into(),
                currency: "USD".into(),
            }),
            ..Default::default()
        },
        ..free_itch
    };
    assert_eq!(
        resolve_deal_action(&paid_itch, None, true, false),
        DealAction::OpenInBrowser {
            url: "https://maddy.itch.io/celeste".into(),
            is_free: false,
        }
    );
}

#[tokio::test]
async fn merges_multi_store_results_and_reports_partial_failures() {
    let cached = vec![CatalogProduct {
        id: "itad-hades-epic".into(),
        title: "Hades".into(),
        store: DealStore::Epic,
        store_link: "https://itad.link/hades".into(),
        ..Default::default()
    }];
    let free = vec![FreeGame {
        id: "gp-1".into(),
        title: "Hades Prototype".into(),
        store: FreeStore::Itch,
        image_url: None,
        claim_url: "https://dev.itch.io/hades-proto".into(),
        original_price: None,
        ends_at: None,
        upcoming: false,
        steam_app_id: None,
        from_gamerpower: false,
    }];
    let lib = vec![game(Runner::Itch, "777", "Hades Clone", false, true)];

    let (results, failed) = search_deals_global_with(
        "Hades",
        &cached,
        &free,
        &lib,
        SearchSources {
            steam: async {
                Ok(vec![CatalogProduct {
                    id: "steam-1145360".into(),
                    title: "Hades".into(),
                    store: DealStore::Steam,
                    steam_app_id: Some("1145360".into()),
                    ..Default::default()
                }])
            },
            gog: async { bail!("GOG 500") },
            itch_rss: async {
                Ok(vec![CatalogProduct {
                    id: "itch-rss-hades".into(),
                    title: "Hades Prototype".into(),
                    store: DealStore::Itch,
                    is_free: true,
                    operating_systems: vec!["linux".into()],
                    ..Default::default()
                }])
            },
            itch_auth: async {
                Some(Ok(vec![CatalogProduct {
                    id: "itch-auth-55".into(),
                    title: "Hades Prototype".into(),
                    store: DealStore::Itch,
                    itch_game_id: Some(55),
                    is_free: true,
                    ..Default::default()
                }]))
            },
            itad: async { Some(Err(anyhow::anyhow!("ITAD 503"))) },
        },
    )
    .await;

    assert_eq!(failed, vec!["IsThereAnyDeal", "GOG"]);
    assert!(results.iter().any(|p| p.store == DealStore::Epic));
    assert!(results.iter().any(|p| p.store == DealStore::Steam));
    let proto = results
        .iter()
        .find(|p| p.title == "Hades Prototype")
        .unwrap();
    assert_eq!(proto.itch_game_id, Some(55));
    assert_eq!(proto.operating_systems, vec!["linux"]);
    assert!(
        results
            .iter()
            .any(|p| p.title == "Hades Clone" && p.itch_game_id == Some(777))
    );
}
