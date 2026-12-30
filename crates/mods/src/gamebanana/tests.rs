use super::*;

#[test]
fn parses_game_match_subfeed_and_mod_detail() {
    let match_json = serde_json::json!({
        "_aRecords": [
            {"_idRow": 123, "_sName": "Hollow Knight: Silksong", "_sIconUrl": "https://images.gamebanana.com/icon.png"},
            {"_idRow": 7569, "_sName": "Hollow Knight", "_sIconUrl": "https://images.gamebanana.com/hk.png"}
        ]
    });
    let game = parse_game_match(&match_json, "Hollow Knight").unwrap();
    assert_eq!(game.id, 7569);

    // Sequel mismatch must NOT falsely match predecessor.
    let sequel_json = serde_json::json!({
        "_aRecords": [
            {"_idRow": 1244, "_sName": "Dead Island"}
        ]
    });
    assert!(parse_game_match(&sequel_json, "Dead Island 2").is_none());

    // Edition suffixes & trademarks normalize cleanly.
    let cands = title_candidates("FINAL FANTASY VII REMAKE INTERGRADE");
    assert!(cands.iter().any(|c| c == "FINAL FANTASY VII REMAKE"));
    let tm_cands = title_candidates("Middle-earth™: Shadow of War™");
    assert_eq!(tm_cands[0], "Middle-earth: Shadow of War");

    let subfeed = serde_json::json!({
        "_aMetadata": {"_nRecordCount": 25, "_bIsComplete": false},
        "_aRecords": [{
            "_idRow": 42001,
            "_sName": "Custom Knight Skin",
            "_sVersion": "1.2.0",
            "_aRootCategory": {"_sName": "Skins"},
            "_sProfileUrl": "https://gamebanana.com/mods/42001",
            "_nViewCount": 9000,
            "_nLikeCount": 420,
            "_tsDateModified": 1700000000,
            "_aSubmitter": {"_sName": "Modder"},
            "_aPreviewMedia": {"_aImages": [{"_sBaseUrl": "https://images.gamebanana.com/img/ss/mods", "_sFile530": "abc.jpg"}]}
        }]
    });
    let page = parse_subfeed(&subfeed, 7569);
    assert_eq!(page.total, 25);
    assert!(page.has_more);
    assert_eq!(page.mods.len(), 1);
    assert_eq!(page.mods[0].summary, "Skins");
    assert_eq!(
        page.mods[0].icon_url.as_deref(),
        Some("https://images.gamebanana.com/img/ss/mods/abc.jpg")
    );

    let detail_json = serde_json::json!({
        "_sName": "Custom Knight Skin",
        "_sVersion": "1.2.0",
        "_sDescription": "Short blurb",
        "_sText": "<h2>Details</h2><p>Full HTML description.</p>",
        "_sLicense": "MIT",
        "_tsDateAdded": 1700000000,
        "_tsDateModified": 1705000000,
        "_aCategory": {"_sName": "Skins"},
        "_aSubmitter": {"_sName": "Modder"},
        "_aPreviewMedia": {
            "_aImages": [
                {"_sBaseUrl": "https://images.gamebanana.com/img/ss/mods", "_sFile800": "one.jpg"},
                {"_sBaseUrl": "https://images.gamebanana.com/img/ss/mods", "_sFile530": "two.jpg"}
            ]
        },
        "_aRequirements": [
            ["CustomKnight", "https://github.com/example/customknight"]
        ],
        "_aFiles": [{
            "_idRow": 9988,
            "_sFile": "skin.zip",
            "_sDownloadUrl": "https://gamebanana.com/dl/9988",
            "_nFilesize": 1048576
        }]
    });
    let detail = parse_mod_detail(&detail_json, 42001).unwrap();
    assert_eq!(detail.files.len(), 1);
    assert_eq!(detail.files[0].id, 9988);
    assert_eq!(detail.category.as_deref(), Some("Skins"));
    assert_eq!(detail.license.as_deref(), Some("MIT"));
    assert_eq!(detail.gallery_urls.len(), 2);
    assert_eq!(detail.requirements.len(), 1);
    assert_eq!(detail.requirements[0].name, "CustomKnight");
    assert!(detail.body_html.contains("Full HTML description."));
    assert_eq!(detail.published_at.as_deref(), Some("2023-11-14"));
    assert_eq!(page.mods[0].category.as_deref(), Some("Skins"));
    assert_eq!(
        page.mods[0].updated_at.as_deref(),
        Some("2023-11-14T22:13:20Z")
    );
}

#[test]
fn gamebanana_parsers_fall_back_past_null_and_zero_fields() {
    let detail_json = serde_json::json!({
        "_sName": "Fallback Mod",
        "_tsDateAdded": 0,
        "_tsDateUpdated": 0,
        "_tsDateModified": 1705000000,
        "_aPreviewMedia": {
            "_aImages": [
                {
                    "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods",
                    "_sFile800": null,
                    "_sFile": "",
                    "_sFile530": "fallback.jpg"
                }
            ]
        }
    });
    let detail = parse_mod_detail(&detail_json, 77).unwrap();
    assert_eq!(detail.published_at, None);
    assert_eq!(detail.updated_at.as_deref(), Some("2024-01-11"));
    assert_eq!(
        detail.gallery_urls,
        vec!["https://images.gamebanana.com/img/ss/mods/fallback.jpg"]
    );

    let subfeed = serde_json::json!({
        "_aRecords": [{
            "_idRow": 77,
            "_sName": "Fallback Mod",
            "_tsDateUpdated": 0,
            "_tsDateModified": 1705000000,
            "_aPreviewMedia": {
                "_aImages": [{
                    "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods",
                    "_sFile530": null,
                    "_sFile220": "thumb.jpg"
                }]
            }
        }]
    });
    let page = parse_subfeed(&subfeed, 1);
    assert_eq!(page.mods.len(), 1);
    assert_eq!(
        page.mods[0].updated_at.as_deref(),
        Some("2024-01-11T19:06:40Z")
    );
    assert_eq!(
        page.mods[0].icon_url.as_deref(),
        Some("https://images.gamebanana.com/img/ss/mods/thumb.jpg")
    );
}

#[test]
fn gamebanana_match_respects_roman_numerals_and_edition_suffixes() {
    let homm_without_4 = serde_json::json!({
        "_aRecords": [
            {"_idRow": 100, "_sName": "Heroes of Might and Magic"},
            {"_idRow": 103, "_sName": "Heroes of Might and Magic III"},
            {"_idRow": 105, "_sName": "Heroes of Might and Magic V"},
            {"_idRow": 199, "_sName": "A Completely Fictional Story About a..."}
        ]
    });
    assert!(parse_game_match(&homm_without_4, "Heroes of Might and Magic IV").is_none());
    assert!(parse_game_match(&homm_without_4, "Heroes of Might and Magic® 4: Complete").is_none());

    let ds_only_2 = serde_json::json!({
        "_aRecords": [
            {"_idRow": 202, "_sName": "Dark Souls II"}
        ]
    });
    assert!(parse_game_match(&ds_only_2, "Dark Souls III").is_none());
    assert_eq!(
        parse_game_match(&ds_only_2, "Dark Souls 2").map(|g| g.id),
        Some(202)
    );

    let homm4 = serde_json::json!({
        "_aRecords": [
            {"_idRow": 104, "_sName": "Heroes of Might & Magic IV"}
        ]
    });
    assert_eq!(
        parse_game_match(&homm4, "Heroes of Might and Magic® 4: Complete").map(|g| g.id),
        Some(104)
    );
}
