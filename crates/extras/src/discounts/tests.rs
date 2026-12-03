use std::collections::HashMap;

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
    assert_eq!(eu.gg_deals_slug, "eu");
    assert_eq!(resolve_region("PT", None).code, "EU");
    assert_eq!(resolve_region("fr", None).code, "EU");
    let eu_cat = CatalogLocale::from(eu);
    assert_eq!(eu_cat.country_code, "NL");
    assert_eq!(eu_cat.currency_code, "EUR");
    assert_eq!(eu_cat.locale, "en-US");
    assert_eq!(gg_deals_browse_url(eu), "https://gg.deals/eu/deals/");
    assert_eq!(resolve_region("unknown", None).code, "US");
    let br = resolve_region("BR", None);
    let br_cat = CatalogLocale::from(br);
    assert_eq!(br_cat.country_code, "BR");
    assert_eq!(br_cat.currency_code, "BRL");
    assert_eq!(br_cat.locale, "en-US");
    assert_eq!(gg_deals_browse_url(br), "https://gg.deals/br/deals/");
    assert_eq!(
        gg_deals_search_url("Shadow of Mordor", br),
        "https://gg.deals/br/games/?title=Shadow%20of%20Mordor"
    );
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
fn curates_gmg_and_ranks_humble_featured() {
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
    let mut gmg = vec![
        make("g1", "Tiny Jigsaws", DealStore::Gmg, "1.00", "2.99", "-67%"),
        make(
            "g2",
            "Disco Elysium - The Final Cut",
            DealStore::Gmg,
            "10.00",
            "39.99",
            "-75%",
        ),
        make("g3", "God of War", DealStore::Gmg, "20.00", "49.99", "-60%"),
    ];
    let mut idx = HashMap::new();
    idx.insert(
        irori_core::sort_key("Disco Elysium - The Final Cut"),
        search::CuratedEntry {
            score: 520.0,
            steam_app_id: Some("632470".into()),
        },
    );
    idx.insert(
        irori_core::sort_key("God of War"),
        search::CuratedEntry {
            score: 490.0,
            steam_app_id: Some("1593500".into()),
        },
    );
    curate_gmg_deals(&mut gmg, &idx);
    assert_eq!(gmg[0].id, "g2");
    assert_eq!(gmg[0].steam_app_id.as_deref(), Some("632470"));
    assert_eq!(gmg[1].id, "g3");
    assert_eq!(gmg[1].steam_app_id.as_deref(), Some("1593500"));
    assert_eq!(gmg[2].id, "g1");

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
    rank_humble_featured(&mut humble);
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
         "promotions":{"promotionalOffers":[{"promotionalOffers":[{"endDate":"2026-12-03T16:00:00Z","discountSetting":{"discountPercentage":0}}]}]}},
        {"id":"e2","title":"Next Week","keyImages":[],
         "productSlug":"next-week",
         "price":{"totalPrice":{"discountPrice":1999,"originalPrice":1999,"fmtPrice":{"originalPrice":"$19.99"}}},
         "promotions":{"upcomingPromotionalOffers":[{"promotionalOffers":[{"startDate":"2026-12-03T16:00:00Z","discountSetting":{"discountPercentage":0}}]}]}}
    ]}}}}"#;
    let epic_list = parse_epic_free_games(epic.as_bytes()).unwrap();
    assert_eq!(epic_list.len(), 2);
    assert!(!epic_list[0].upcoming);
    assert_eq!(
        epic_list[0].claim_url,
        "https://store.epicgames.com/en-US/p/free-now"
    );
    assert!(epic_list[1].upcoming);

    let gp = r#"[{"id": 42, "title": "Some Indie (Steam) Giveaway", "worth": "$9.99",
        "image": "https://gp/img.jpg", "platforms": "PC, Steam", "end_date": "2026-12-01 23:59:00",
        "open_giveaway_url": "https://store.steampowered.com/app/12345/Indie/", "status": "Active"}]"#;
    let gp_list = parse_gamerpower_free_games(gp.as_bytes()).unwrap();
    assert_eq!(gp_list.len(), 1);
    assert_eq!(gp_list[0].store, FreeStore::Steam);
    assert_eq!(gp_list[0].steam_app_id.as_deref(), Some("12345"));
    assert!(gp_list[0].from_gamerpower);
}

#[test]
fn parses_cheapshark_and_ggdeals() {
    let mut stores = HashMap::new();
    stores.insert("15".into(), "Fanatical".into());
    stores.insert("25".into(), "Epic Games Store".into());
    stores.insert("27".into(), "Gamesplanet".into());
    stores.insert("13".into(), "Uplay".into());
    let cs = r#"[
        {"title":"Shadow of Mordor","dealID":"abc123","storeID":"15","salePrice":"3.99","normalPrice":"19.99","savings":"80.04","steamAppID":"241930","dealRating":"9.4"},
        {"title":"Alan Wake 2","dealID":"def456","storeID":"25","salePrice":"24.99","normalPrice":"49.99","savings":"50.00","steamAppID":null,"dealRating":"9.1"},
        {"title":"Hogwarts Legacy","dealID":"ghi789","storeID":"27","salePrice":"13.99","normalPrice":"59.99","savings":"76.68","steamAppID":"990080","dealRating":"8.8"},
        {"title":"Anno 1800","dealID":"jkl012","storeID":"13","salePrice":"5.99","normalPrice":"59.99","savings":"90.00","steamAppID":"916440","dealRating":"9.0"}
    ]"#;
    let deals = parse_cheapshark_deals(cs.as_bytes(), &stores).unwrap();
    assert_eq!(deals.len(), 4);
    assert_eq!(deals[0].store, DealStore::Fanatical);
    assert_eq!(deals[0].store_name, None);
    assert_eq!(deals[0].steam_app_id.as_deref(), Some("241930"));
    assert_eq!(deals[0].price.r#final, "$3.99");
    assert_eq!(deals[1].store, DealStore::Epic);
    assert_eq!(deals[2].store, DealStore::Other);
    assert_eq!(deals[2].store_name.as_deref(), Some("Gamesplanet"));
    assert_eq!(deals[3].store, DealStore::Other);
    assert_eq!(deals[3].store_name.as_deref(), Some("Ubisoft Store"));

    let gg = r#"{"success": true, "data": {
        "241930": {"url": "https://gg.deals/game/shadow/",
            "prices": {"currentRetail": "17.99", "currentKeyshops": "11.50", "historicalRetail": "8.99", "currency": "BRL"}},
        "999999": [],
        "888888": {"url": "https://gg.deals/game/other/", "prices": []},
        "777777": {"url": "https://gg.deals/game/no-cur/", "prices": {"currentRetail": 10, "currency": null}}
    }}"#;
    let map = parse_ggdeals_prices(gg.as_bytes(), "BRL").unwrap();
    assert_eq!(map.len(), 2);
    let p = &map["241930"];
    assert_eq!(p.retail.as_deref(), Some("R$ 17,99"));
    assert_eq!(p.keyshop.as_deref(), Some("R$ 11,50"));
    assert_eq!(p.historical_retail.as_deref(), Some("R$ 8,99"));
    assert_eq!(p.retail_cents, Some(1799));
    assert_eq!(p.keyshop_cents, Some(1150));
    assert_eq!(p.historical_retail_cents, Some(899));
    assert_eq!(map["777777"].retail.as_deref(), Some("R$ 10,00"));
    assert_eq!(map["777777"].currency, "BRL");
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
