use super::*;

#[test]
fn gog_catalog_product() {
    let json = r#"{"pages": 3, "products": [{"id": "1207658924", "slug": "x", "title": "Witcher",
        "coverHorizontal": "https://a/h.jpg", "price": {"final": "$4.99", "base": "$9.99", "discount": "-50%",
        "finalMoney": {"amount": "4.99", "currency": "USD", "discount": "5.00"},
        "baseMoney": {"amount": "9.99", "currency": "USD"}}, "productType": "game",
        "storeLink": "https://www.gog.com/en/game/x", "developers": ["CDPR"], "operatingSystems": ["windows"],
        "genres": [{"name": "RPG", "slug": "rpg"}], "reviewsRating": 45, "ratings": [{"name": "PEGI", "ageRating": "18"}]},
        {"id": 5, "title": "N", "price": {"final": "$1", "base": "$1", "discount": null}}]}"#;
    let page: CatalogPage = serde_json::from_str(json).unwrap();
    assert_eq!(page.pages, 3);
    let p = &page.products[0];
    assert_eq!(p.store, DealStore::Gog);
    assert_eq!(p.price.discount, "-50%");
    assert_eq!(p.price.final_money.as_ref().unwrap().amount, "4.99");
    assert_eq!(p.ratings[0].age_rating, "18");
    assert_eq!(page.products[1].id, "5");
    assert_eq!(page.products[1].price.discount, "");
}

#[test]
fn catalog_url_params() {
    let url = gog_catalog_url(&CatalogLocale::default(), 2, true, None, PAGE_LIMIT);
    assert!(url.ends_with(
        "limit=48&order=desc%3Atrending&productType=in%3Agame%2Cpack%2Cdlc&page=2&countryCode=US&locale=en-US&currencyCode=USD&discounted=eq%3Atrue&hideOwned=true"
    ));
}

#[test]
fn resolves_regions_and_builds_urls() {
    assert_eq!(resolve_region("BR", Some("en-US")).code, "BR");
    assert_eq!(resolve_region("", Some("pt_BR.UTF-8")).code, "BR");
    let eu = resolve_region("auto", Some("de-DE"));
    assert_eq!(eu.code, "EU");
    assert_eq!(eu.store_country, "NL");
    assert_eq!(eu.currency_code, "EUR");
    assert_eq!(eu.price_caps, [10, 20]);
    assert_eq!(resolve_region("PT", None).code, "EU");
    assert_eq!(resolve_region("fr", None).code, "EU");
    let eu_cat = CatalogLocale::from(eu);
    assert_eq!(eu_cat.country_code, "NL");
    assert_eq!(eu_cat.currency_code, "EUR");
    assert_eq!(eu_cat.locale, "en-US");
    assert_eq!(resolve_region("unknown", None).code, "US");
    let br = resolve_region("BR", None);
    let br_cat = CatalogLocale::from(br);
    assert_eq!(br_cat.country_code, "BR");
    assert_eq!(br_cat.currency_code, "BRL");
    assert_eq!(br_cat.locale, "en-US");
    assert_eq!(br.price_caps, [50, 100]);
    assert_eq!(
        protondb_app_url("241930"),
        "https://www.protondb.com/app/241930"
    );
}

#[test]
fn parses_steam_featured_and_search() {
    let featured = r#"{
        "specials": {"items": [
            {"id": 241930, "name": "Middle-earth: Shadow of Mordor", "discounted": true, "discount_percent": 80,
             "original_price": 8999, "final_price": 1799, "currency": "BRL",
             "header_image": "https://cdn/241930/header.jpg", "windows_available": true, "linux_available": true},
            {"id": 999, "name": "Full Price", "discounted": false, "discount_percent": 0, "final_price": 1000}
        ]},
        "top_sellers": {"items": [
            {"id": 241930, "name": "Middle-earth: Shadow of Mordor", "discounted": true, "discount_percent": 80,
             "original_price": 8999, "final_price": 1799, "currency": "BRL"},
            {"id": 1145360, "name": "Hades", "discounted": true, "discount_percent": 60,
             "original_price": 7399, "final_price": 2959, "currency": "BRL"},
            {"id": 888, "name": "Unreduced Hit", "discounted": false, "discount_percent": 0, "final_price": 19900}
        ]}
    }"#;
    let deals = parse_steam_featured(featured.as_bytes(), "BRL").unwrap();
    assert_eq!(deals.len(), 2);
    assert_eq!(deals[0].store, DealStore::Steam);
    assert_eq!(deals[0].steam_app_id.as_deref(), Some("241930"));
    assert_eq!(deals[0].price.discount, "-80%");
    assert_eq!(deals[0].price.r#final, "R$ 17,99");
    assert_eq!(deals[0].operating_systems, ["windows", "linux"]);
    assert_eq!(deals[1].title, "Hades");
    assert_eq!(deals[1].price.discount, "-60%");

    let search = r#"{"items": [
        {"id": 241930, "name": "Middle-earth: Shadow of Mordor", "price": {"currency": "BRL", "initial": 8999, "final": 1799}}
    ]}"#;
    let found = parse_steam_search(search.as_bytes(), "BRL").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].price.discount, "-80%");
    assert_eq!(found[0].price.r#final, "R$ 17,99");

    let query_json = r#"{"response": {"store_items": [
        {"appid": 1174180, "name": "Red Dead Redemption 2",
         "best_purchase_option": {"final_price_in_cents": "7497", "original_price_in_cents": "29990", "discount_pct": 75},
         "assets": {"asset_url_format": "steam/apps/1174180/${FILENAME}?t=123", "header": "header.jpg"},
         "platforms": {"windows": true, "mac": false, "steamos_linux": true}},
        {"appid": 730, "name": "Counter-Strike 2",
         "best_purchase_option": {"final_price_in_cents": "0", "original_price_in_cents": "0", "discount_pct": 0}}
    ]}}"#;
    let query_deals = parse_steam_query_discounts(query_json.as_bytes(), "BRL").unwrap();
    assert_eq!(query_deals.len(), 1);
    assert_eq!(query_deals[0].steam_app_id.as_deref(), Some("1174180"));
    assert_eq!(query_deals[0].price.r#final, "R$ 74,97");
    assert_eq!(query_deals[0].price.base, "R$ 299,90");
    assert_eq!(query_deals[0].price.discount, "-75%");
    assert_eq!(
        query_deals[0].cover_horizontal.as_deref(),
        Some(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/1174180/header.jpg?t=123"
        )
    );
    assert_eq!(query_deals[0].operating_systems, ["windows", "linux"]);
}

#[test]
fn ranks_fallback_featured_deals() {
    let make = |id: &str, title: &str, store: DealStore, cur: &str, base: &str, disc: &str| {
        CatalogProduct {
            id: id.into(),
            title: title.into(),
            store,
            price: CatalogPrice {
                r#final: format!("${cur}"),
                base: format!("${base}"),
                discount: disc.into(),
                final_money: Some(Money {
                    amount: cur.into(),
                    currency: "USD".into(),
                }),
                base_money: Some(Money {
                    amount: base.into(),
                    currency: "USD".into(),
                }),
            },
            ..Default::default()
        }
    };
    let mut humble = vec![
        make(
            "h1",
            "Cheap Shovelware",
            DealStore::Humble,
            "0.51",
            "3.99",
            "-87%",
        ),
        make(
            "h2",
            "Full Priced RPG",
            DealStore::Humble,
            "14.99",
            "59.99",
            "-75%",
        ),
        make(
            "h3",
            "Mid Indie",
            DealStore::Humble,
            "9.99",
            "19.99",
            "-50%",
        ),
    ];
    rank_featured(&mut humble);
    assert_eq!(humble[0].id, "h2");
    assert_eq!(humble[1].id, "h3");
    assert_eq!(humble[2].id, "h1");
}

#[test]
fn parses_epic_and_gamerpower_freebies() {
    let epic = r#"{"data":{"Catalog":{"searchStore":{"elements":[
        {"id":"e1","title":"Free Now","keyImages":[{"type":"OfferImageWide","url":"https://e/1.jpg"}],
         "catalogNs":{"mappings":[{"pageSlug":"free-now"}]},
         "price":{"totalPrice":{"discountPrice":0,"originalPrice":1999,"fmtPrice":{"originalPrice":"$19.99"}}},
         "promotions":{"promotionalOffers":[{"promotionalOffers":[{"startDate":"2026-12-01T16:00:00Z","endDate":"2026-12-17T16:00:00Z","discountSetting":{"discountPercentage":0}}]}]}},
        {"id":"e-mystery","title":"Skull and Bones Deluxe Edition","keyImages":[{"type":"OfferImageWide","url":"https://e/sb.jpg"}],
         "productSlug":"skull-and-bones--deluxe-edition",
         "price":{"totalPrice":{"discountPrice":0,"originalPrice":0,"fmtPrice":{"originalPrice":"0"}}},
         "promotions":{"promotionalOffers":[{"promotionalOffers":[{"startDate":"2026-12-10T16:00:00Z","endDate":"2026-12-17T16:00:00Z","discountSetting":{"discountPercentage":0}}]}]}},
        {"id":"e2","title":"Mystery Game 2 - Holiday Sale 2026","keyImages":[],
         "productSlug":"[]",
         "price":{"totalPrice":{"discountPrice":0,"originalPrice":0,"fmtPrice":{"originalPrice":"0"}}},
         "promotions":{"upcomingPromotionalOffers":[{"promotionalOffers":[{"startDate":"2026-12-17T16:00:00Z","discountSetting":{"discountPercentage":0}}]}]}}
    ]}}}}"#;
    let now = time::OffsetDateTime::parse(
        "2026-12-14T18:00:00Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    let epic_list = parse_epic_free_games_at(epic.as_bytes(), now).unwrap();
    assert_eq!(epic_list.len(), 2);
    assert!(!epic_list[0].upcoming);
    assert_eq!(
        epic_list[0].claim_url,
        "https://store.epicgames.com/en-US/p/free-now"
    );
    assert_eq!(epic_list[1].title, "Skull and Bones Deluxe Edition");
    assert!(!epic_list[1].upcoming);
    assert_eq!(
        epic_list[1].claim_url,
        "https://store.epicgames.com/en-US/p/skull-and-bones--deluxe-edition"
    );

    let gp = r#"[{"id": 42, "title": "Will Glow the Wisp (itchio) Giveaway", "worth": "$2.99",
        "image": "https://gp/img.jpg", "platforms": "PC, Itch.io", "end_date": "2027-01-05 23:59:00",
        "open_giveaway_url": "https://dev.itch.io/will-glow", "status": "Active"}]"#;
    let gp_list = parse_gamerpower_free_games(gp.as_bytes()).unwrap();
    assert_eq!(gp_list.len(), 1);
    assert_eq!(gp_list[0].title, "Will Glow the Wisp");
    assert_eq!(gp_list[0].store, FreeStore::Itch);
    assert!(gp_list[0].from_gamerpower);
}

#[test]
fn dedupes_free_games_ignoring_punctuation_and_preserving_art() {
    let direct = FreeGame {
        id: "epic-sb".into(),
        title: "Skull and Bones Deluxe Edition".into(),
        store: FreeStore::Epic,
        image_url: Some("https://cdn1.epicgames.com/sb.jpg".into()),
        claim_url: "https://store.epicgames.com/en-US/p/skull-and-bones--deluxe-edition".into(),
        original_price: None,
        ends_at: None,
        upcoming: false,
        steam_app_id: None,
        from_gamerpower: false,
    };
    let itad_dup = FreeGame {
        id: "itad-ga-1".into(),
        title: "Skull and Bones: Deluxe Edition free on EGS".into(),
        store: FreeStore::Epic,
        image_url: None,
        claim_url: "https://store.epicgames.com/p/skull-and-bones--deluxe-edition".into(),
        original_price: None,
        ends_at: Some("2026-12-17T16:00:00Z".into()),
        upcoming: false,
        steam_app_id: None,
        from_gamerpower: false,
    };
    let merged = dedupe_free_games(vec![direct, itad_dup]);
    assert_eq!(merged.len(), 1);
    assert_eq!(
        merged[0].image_url.as_deref(),
        Some("https://cdn1.epicgames.com/sb.jpg")
    );
    assert_eq!(merged[0].ends_at.as_deref(), Some("2026-12-17T16:00:00Z"));
}

#[test]
fn gmg_feed_normalization() {
    let feed: Feed = serde_json::from_str(r#"{"Items": [
        {"CatalogItemId": "Mega Sudoku - PC", "Name": "Mega Sudoku", "Url": "https://gmg/x",
         "ImageUrl": "https://img", "CurrentPrice": "2.40", "OriginalPrice": "7.99", "Currency": "USD", "Text1": "steam"},
        {"CatalogItemId": "Mega Sudoku - PC", "Name": "Dup", "Url": "u", "CurrentPrice": "1", "OriginalPrice": "2"},
        {"Id": 7, "Name": "Full price", "Url": "u", "CurrentPrice": "5", "OriginalPrice": "5"},
        {"Id": 8, "Name": "No url", "CurrentPrice": "1", "OriginalPrice": "5"},
        {"Id": 9, "Name": "Big", "Url": "u", "CurrentPrice": "1500", "OriginalPrice": 3000, "Currency": "KRW"},
        {"CatalogItemId": "Thing - Xbox One", "Name": "X", "Url": "u", "CurrentPrice": "1", "OriginalPrice": "4", "Currency": "TRL"}
    ]}"#).unwrap();
    let deals = normalize_feed(feed, DealStore::Gmg);
    assert_eq!(deals.len(), 2);
    assert_eq!(deals[0].id, "gmg-Mega Sudoku - PC");
    assert_eq!(deals[0].price.discount, "-70%");
    assert_eq!(deals[1].price.r#final, "₩1,500");
}

#[test]
fn humble_feed_normalization() {
    let feed: Feed = serde_json::from_str(
        r#"{"Items": [
        {"CatalogItemId": "blackbook_storefront", "Name": "Black Book", "Url": "u",
         "CurrentPrice": "7.49", "OriginalPrice": "24.99", "Text1": "steam"}]}"#,
    )
    .unwrap();
    let deals = normalize_feed(feed, DealStore::Humble);
    assert_eq!(deals[0].id, "humble-blackbook_storefront");
    assert_eq!(deals[0].store, DealStore::Humble);
    assert_eq!(deals[0].price.discount, "-70%");
}

#[test]
fn money_formatting() {
    assert_eq!(format_money(1234567.5, "USD"), "$1,234,567.50");
    assert_eq!(format_money(1234.5, "BRL"), "R$ 1.234,50");
    assert_eq!(format_money(4.99, "BRL"), "R$ 4,99");
    assert_eq!(format_money(0.5, "EUR"), "€0.50");
    assert_eq!(format_money(999.0, "GBP"), "£999.00");
    assert_eq!(format_money(3.0, "XYZ"), "XYZ 3.00");
}

#[test]
fn steam_search_suggestions_keeps_hashed_headers_and_types() {
    let body = br#"{
        "response": {
            "store_items": [
                {
                    "appid": 3717340,
                    "type": 0,
                    "name": "Yakuza Kiwami 2",
                    "assets": {
                        "asset_url_format": "steam/apps/3717340/${FILENAME}?t=1",
                        "header": "894621031b664c828e8114c42934a098e38d182b/header.jpg"
                    },
                    "best_purchase_option": {
                        "final_price_in_cents": "909",
                        "original_price_in_cents": "9090",
                        "discount_pct": 90
                    }
                },
                {
                    "appid": 3948220,
                    "type": 1,
                    "name": "Yakuza Kiwami 3 Demo",
                    "best_purchase_option": { "final_price_in_cents": "0", "discount_pct": 0 }
                },
                {
                    "appid": 379590,
                    "type": 4,
                    "name": "Mission Collection 1-3",
                    "assets": {
                        "asset_url_format": "steam/apps/379590/${FILENAME}?t=2",
                        "header": "header.jpg"
                    },
                    "best_purchase_option": {
                        "final_price_in_cents": "214",
                        "original_price_in_cents": "429",
                        "discount_pct": 50
                    }
                },
                {
                    "appid": 1234560,
                    "type": 11,
                    "name": "Original Soundtrack",
                    "best_purchase_option": {
                        "final_price_in_cents": "999",
                        "original_price_in_cents": "999",
                        "discount_pct": 0
                    }
                }
            ]
        }
    }"#;
    let items = search::parse_steam_search_suggestions(body, "BRL").unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].title, "Yakuza Kiwami 2");
    assert!(!items[0].is_dlc);
    assert_eq!(items[0].product_type, "game");
    assert_eq!(
        items[0].cover_horizontal.as_deref(),
        Some(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/3717340/894621031b664c828e8114c42934a098e38d182b/header.jpg?t=1"
        )
    );
    assert_eq!(items[1].title, "Mission Collection 1-3");
    assert!(items[1].is_dlc);
    assert_eq!(items[1].product_type, "dlc");
    assert_eq!(items[2].title, "Original Soundtrack");
    assert!(!items[2].is_dlc);
    assert_eq!(items[2].product_type, "game");
}

#[test]
fn full_price_itad_offers_clear_discount_and_never_trigger_historical_low() {
    let feed = ItadDealsFeed {
        schema: 1,
        region: "US".into(),
        currency: "USD".into(),
        updated_at: "2026-12-14T18:00:00Z".into(),
        deals: vec![ItadDealEntry {
            id: "uuid-hades".into(),
            slug: "hades".into(),
            title: "Hades".into(),
            is_dlc: false,
            steam_app_id: Some("1145360".into()),
            steam_review_pct: Some(98),
            steam_review_count: Some(240_000),
            image_url: None,
            offers: vec![ItadOffer {
                shop_id: 61,
                store_key: "steam".into(),
                shop_name: "Steam".into(),
                price_cents: 2499,
                base_cents: 2499,
                cut: 0,
                currency: "USD".into(),
                voucher: None,
                drm: Some("Steam · Direct".into()),
                url: "https://store.steampowered.com/app/1145360/".into(),
                is_historical_low: true,
                historical_low_cents: Some(2499),
            }],
        }],
    };

    let products = itad_deals_to_catalog(&feed);
    assert_eq!(products.len(), 1);
    assert_eq!(products[0].store, DealStore::Steam);
    assert!(products[0].price.discount.is_empty());
    assert!(products[0].price.base.is_empty());
    assert!(products[0].price.base_money.is_none());
    assert_eq!(products[0].price.r#final, "$24.99");
    assert!(!products[0].is_historical_low);
    assert_eq!(itad::OFFICIAL_SHOP_IDS_CSV.split(',').count(), 14);
}
