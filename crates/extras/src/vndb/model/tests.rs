use super::*;

const ANSWER: &str = r#"{"more": true, "results": [{
    "id": "v17",
    "title": "Ever17 -the out of infinity-",
    "alttitle": "Ever17 -the out of infinity-",
    "titles": [
        {"title": "Ever17 -the out of infinity-", "latin": null},
        {"title": "エバー17", "latin": "Ever Seventeen"}
    ],
    "aliases": ["E17", "Ever Seventeen"],
    "released": "2002-08-29",
    "description": "Takeshi visits [url=https://example.com/lemu]LeMU[/url].\n\n[spoiler]Coco is [b]not[/b] who she seems.[/spoiler]\n\n[From [url=https://example.com]the publisher[/url]]",
    "developers": [{"id": "p8", "name": "KID"}, {"id": "p9", "name": " "}, {"id": "p8", "name": "KID"}],
    "image": {"url": "https://t.vndb.org/cv/57/102657.jpg", "thumbnail": "https://t.vndb.org/cv.t/57/102657.jpg", "sexual": 0, "violence": 0},
    "screenshots": [
        {"url": "https://t.vndb.org/sf/1.jpg", "thumbnail": "https://t.vndb.org/st/1.jpg", "sexual": 0.0, "violence": 1.0},
        {"url": "https://t.vndb.org/sf/2.jpg", "thumbnail": "https://t.vndb.org/st/2.jpg", "sexual": 0.4, "violence": 0},
        {"url": "https://t.vndb.org/sf/3.jpg", "thumbnail": "https://t.vndb.org/st/3.jpg", "sexual": 0, "violence": 1.6},
        {"url": "https://t.vndb.org/sf/4.jpg", "thumbnail": "https://t.vndb.org/st/4.jpg"},
        {"url": "http://t.vndb.org/sf/5.jpg", "sexual": 0, "violence": 0},
        {"url": "https://evil.example/vndb.org/6.jpg", "sexual": 0, "violence": 0}
    ],
    "aNewerField": 1
}, {"id": ""}]}"#;

#[test]
fn parses_an_answer() {
    let novels = parse_answer(ANSWER.as_bytes()).unwrap();
    assert_eq!(novels.len(), 1);
    let n = &novels[0];
    assert_eq!(n.id, "v17");
    assert_eq!(n.number(), Some(17));
    assert_eq!(n.url(), "https://vndb.org/v17");
    assert_eq!(n.other_titles, ["エバー17", "Ever Seventeen", "E17"]);
    assert_eq!(n.release_year(), Some(2002));
    assert_eq!(n.developers, ["KID"]);
    assert_eq!(
        n.description.as_deref(),
        Some("Takeshi visits LeMU.\n\n[From the publisher]")
    );
    assert_eq!(
        n.cover.as_ref().map(|c| c.thumbnail.as_str()),
        Some("https://t.vndb.org/cv.t/57/102657.jpg")
    );
    let json = serde_json::to_value(n).unwrap();
    assert_eq!(serde_json::from_value::<VndbNovel>(json).unwrap(), *n);
}

#[test]
fn shows_only_images_flagged_safe() {
    let n = &parse_answer(ANSWER.as_bytes()).unwrap()[0];
    let urls: Vec<&str> = n.screenshots.iter().map(|s| s.url.as_str()).collect();
    // Sexual above 0, violence above 1, unrated, plain HTTP and other
    // hosts are all left out.
    assert_eq!(urls, ["https://t.vndb.org/sf/1.jpg"]);
    let flagged = parse_answer(
        br#"{"results": [{"id": "v2", "title": "X",
            "image": {"url": "https://t.vndb.org/cv/1.jpg", "sexual": 2, "violence": 0}}]}"#,
    )
    .unwrap();
    assert_eq!(flagged[0].cover, None);
}

#[test]
fn reads_dates_only_with_a_year() {
    let date = |d: &str| release_date(Some(d.to_string()));
    assert_eq!(date("2004").as_deref(), Some("2004"));
    assert_eq!(date("2004-05").as_deref(), Some("2004-05"));
    assert_eq!(date("TBA"), None);
    assert_eq!(date("unknown"), None);
}

#[test]
fn turns_markup_into_plain_text() {
    assert_eq!(plain_text("[b]Bold[/b] and [i]it[/i]"), "Bold and it");
    assert_eq!(
        plain_text("Before.\n\n[spoiler]Hidden [url=x]link[/url].[/spoiler]\n\nAfter."),
        "Before.\n\nAfter."
    );
    assert_eq!(
        plain_text("A [note] stays [ and so"),
        "A [note] stays [ and so"
    );
    assert_eq!(plain_text("[SPOILER]all[/SPOILER]"), "");
    assert_eq!(plain_text("Unclosed [spoiler]secret"), "Unclosed");
    assert_eq!(plain_text("[quote]Said[/quote]\n\n\n"), "Said");
}

#[test]
fn reads_novel_ids() {
    assert_eq!(novel_id("v17").as_deref(), Some("v17"));
    assert_eq!(novel_id(" V0042 ").as_deref(), Some("v42"));
    assert_eq!(novel_id("17").as_deref(), Some("v17"));
    assert_eq!(novel_id("v"), None);
    assert_eq!(novel_id("v0"), None);
    assert_eq!(novel_id("r17"), None);
    assert_eq!(novel_id("none"), None);
    assert_eq!(novel_query("v17")["filters"], json!(["id", "=", "v17"]));
    assert_eq!(
        search_query(" Ever17 ")["filters"],
        json!(["search", "=", "Ever17"])
    );
}

#[test]
fn matches_titles_and_other_names_only() {
    let novel = |id: &str, title: &str, others: &[&str], date: Option<&str>| VndbNovel {
        id: id.into(),
        title: title.into(),
        other_titles: others.iter().map(|s| s.to_string()).collect(),
        release_date: date.map(str::to_string),
        ..Default::default()
    };
    let found = [
        novel(
            "v1",
            "Ever17 -the out of infinity-",
            &["エバー17"],
            Some("2002"),
        ),
        novel("v2", "Ever17", &[], Some("2011-06-30")),
        novel("v3", "Ever17 -the out of infinity- Premium", &[], None),
        novel("v4", "Saya no Uta", &["沙耶の唄", "The Song of Saya"], None),
    ];
    assert_eq!(
        best_match(&found, "Ever17: The Out of Infinity", None)
            .unwrap()
            .id,
        "v1"
    );
    assert_eq!(best_match(&found, "エバー17", None).unwrap().id, "v1");
    assert_eq!(
        best_match(&found, "The Song of Saya", None).unwrap().id,
        "v4"
    );
    assert_eq!(best_match(&found, "Ever17", Some(2011)).unwrap().id, "v2");
    assert_eq!(best_match(&found, "Ever 18", None), None);
    assert_eq!(best_match(&found, "™", None), None);
}

#[test]
fn psp_filename_matches_vndb_title_without_confusing_the_base_game() {
    let found = ["Fate/EXTRA", "Fate/EXTRA CCC"].map(|title| VndbNovel {
        title: title.into(),
        ..Default::default()
    });
    assert_eq!(best_match(&found, "Fate-Extra CCC", None), found.last());
}

#[test]
fn fills_only_what_others_left_empty() {
    let novel = VndbNovel {
        id: "v1".into(),
        description: Some("From VNDB".into()),
        release_date: Some("2002-08-29".into()),
        developers: vec!["KID".into()],
        screenshots: vec![VndbImage {
            url: "https://t.vndb.org/sf/1.jpg".into(),
            thumbnail: String::new(),
        }],
        ..Default::default()
    };
    let mut store = ExtraInfo {
        description: Some("The store's own".into()),
        details_from: Some("IGDB".into()),
        ..Default::default()
    };
    assert!(fill_extra(&mut store, &novel));
    assert_eq!(store.description.as_deref(), Some("The store's own"));
    assert_eq!(store.release_date.as_deref(), Some("2002-08-29"));
    assert_eq!(store.developers, ["KID"]);
    assert_eq!(store.screenshots, ["https://t.vndb.org/sf/1.jpg"]);
    assert_eq!(store.details_from.as_deref(), Some("IGDB, VNDB"));

    let mut full = store.clone();
    full.details_from = None;
    assert!(!fill_extra(&mut full, &novel));
    assert_eq!(full.details_from, None);
}
