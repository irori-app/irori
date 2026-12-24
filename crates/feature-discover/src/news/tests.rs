use std::collections::{HashMap, HashSet};

use irori_core::{GameId, Runner};
use irori_services_discover::{
    FeedArticle, GameNewsEntry, NewsKind, NewsState, ReleasesSnapshot, SteamNewsItem,
    StoreReleaseItem,
};

use super::gaming_cards::{contains_whole_phrase, pick_bento_articles};
use super::gaming_news::{
    GAMING_INITIAL_PAGE, GAMING_PAGE_STEP, GamingNewsState, filter_articles, next_page_count,
    should_load_more,
};
use super::my_games::{TimeBucket, filter_entries, filter_entries_full, group_rows};
use super::releases::{
    PlatformFilter, ReleasesState, filter_releases, is_collapsed_empty_day_for_test,
    pick_week_highlights, row_major_art_urls,
};
use super::{MAX_NEWS_IMAGE_CACHE, NEWS_IMAGE_CACHE_CAPACITY, image_cache_capacity_for};

fn sample_entry(
    game: &str,
    app_id: u32,
    gid: &str,
    title: &str,
    date: u64,
    kind: NewsKind,
) -> GameNewsEntry {
    GameNewsEntry {
        game_id: GameId::new(Runner::Steam, app_id.to_string()),
        title: game.to_string(),
        store: Runner::Steam,
        via_steam: false,
        app_id,
        is_installed: true,
        item: SteamNewsItem {
            gid: gid.to_string(),
            title: title.to_string(),
            url: format!("https://store.steampowered.com/news/app/{app_id}/view/{gid}"),
            author: "Dev".to_string(),
            contents: "Body".to_string(),
            feedlabel: "Community Announcements".to_string(),
            feedname: "steam_community_announcements".to_string(),
            appid: app_id,
            is_external_url: false,
            tags: Vec::new(),
            date,
            kind,
        },
    }
}

#[test]
fn time_bucket_classifies_today_yesterday_week_and_earlier() {
    let now = 1_760_000_000_u64;
    assert_eq!(
        TimeBucket::from_timestamps(now - 300, now),
        TimeBucket::Today
    );
    assert_eq!(
        TimeBucket::from_timestamps(now - 90_000, now),
        TimeBucket::Yesterday
    );
    assert_eq!(
        TimeBucket::from_timestamps(now - 3 * 86_400, now),
        TimeBucket::ThisWeek
    );
    assert_eq!(
        TimeBucket::from_timestamps(now - 10 * 86_400, now),
        TimeBucket::Earlier
    );
}

#[test]
fn filter_entries_matches_kind_promos_and_case_insensitive_query() {
    let entries = vec![
        sample_entry(
            "Hades II",
            1145350,
            "1",
            "Patch 1.2 Notes",
            1000,
            NewsKind::PatchNotes,
        ),
        sample_entry(
            "Hades II",
            1145350,
            "2",
            "Developer Diary",
            900,
            NewsKind::News,
        ),
        sample_entry(
            "Cyberpunk 2077",
            1091500,
            "3",
            "Hotfix 2.21",
            800,
            NewsKind::PatchNotes,
        ),
        sample_entry(
            "Hades II",
            1145350,
            "4",
            "Steam Autumn Sale 50% Off",
            700,
            NewsKind::Promo,
        ),
    ];

    assert_eq!(filter_entries(&entries, None, false, ""), vec![0, 1, 2, 3]);
    assert_eq!(filter_entries(&entries, None, true, ""), vec![0, 1, 2]);
    assert_eq!(
        filter_entries(&entries, Some(NewsKind::PatchNotes), true, ""),
        vec![0, 2]
    );
    assert_eq!(
        filter_entries(&entries, Some(NewsKind::News), false, "hades"),
        vec![1]
    );
    assert_eq!(filter_entries(&entries, None, false, "hotfix"), vec![2]);
}

#[test]
fn group_rows_collapses_consecutive_hotfixes_and_expands() {
    let now = 1_760_000_000_u64;
    let entries = vec![
        sample_entry(
            "Hades II",
            1145350,
            "g3",
            "Hotfix 3",
            now - 60,
            NewsKind::PatchNotes,
        ),
        sample_entry(
            "Hades II",
            1145350,
            "g2",
            "Hotfix 2",
            now - 120,
            NewsKind::PatchNotes,
        ),
        sample_entry(
            "Hades II",
            1145350,
            "g1",
            "Hotfix 1",
            now - 180,
            NewsKind::PatchNotes,
        ),
        sample_entry(
            "Cyberpunk 2077",
            1091500,
            "c1",
            "Patch 2.2",
            now - 240,
            NewsKind::PatchNotes,
        ),
        sample_entry(
            "Hades II",
            1145350,
            "g0",
            "Older post",
            now - 300,
            NewsKind::News,
        ),
    ];
    let filtered: Vec<usize> = (0..entries.len()).collect();
    let mut expanded = HashSet::new();

    let rows = group_rows(&entries, &filtered, now, &expanded);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].entry_idx, 0);
    assert_eq!(rows[0].collapsed_siblings, vec![1, 2]);
    assert!(!rows[0].expanded);
    assert_eq!(rows[1].entry_idx, 3);
    assert!(rows[1].collapsed_siblings.is_empty());
    // Non-consecutive Hades II post after Cyberpunk stays its own row.
    assert_eq!(rows[2].entry_idx, 4);
    assert!(rows[2].collapsed_siblings.is_empty());

    expanded.insert(rows[0].group_key.clone());
    let rows_expanded = group_rows(&entries, &filtered, now, &expanded);
    assert!(rows_expanded[0].expanded);
}

#[test]
fn filter_articles_matches_source_and_query() {
    let articles = vec![
        FeedArticle {
            id: "1".into(),
            source_id: "rps".into(),
            source_name: "Rock Paper Shotgun".into(),
            title: "Baldur's Gate 3 mod tools".into(),
            summary: "Larian releases official toolkit".into(),
            ..Default::default()
        },
        FeedArticle {
            id: "2".into(),
            source_id: "gamingonlinux".into(),
            source_name: "GamingOnLinux".into(),
            title: "Proton 10 benchmark".into(),
            summary: "Vulkan improvements on SteamOS".into(),
            ..Default::default()
        },
    ];
    assert_eq!(filter_articles(&articles, None, ""), vec![0, 1]);
    assert_eq!(filter_articles(&articles, Some("rps"), ""), vec![0]);
    assert_eq!(filter_articles(&articles, None, "steamos"), vec![1]);
}

#[test]
fn filter_releases_matches_platform_genre_and_query() {
    let items = vec![
        StoreReleaseItem {
            appid: 1,
            name: "Starlight Tactics".into(),
            developer: "Moon Dev".into(),
            windows: true,
            linux: true,
            genres: vec!["Strategy".into(), "Indie".into()],
            ..Default::default()
        },
        StoreReleaseItem {
            appid: 2,
            name: "Neon Drift".into(),
            developer: "Turbo".into(),
            windows: true,
            linux: false,
            genres: vec!["Racing".into()],
            ..Default::default()
        },
    ];
    assert_eq!(
        filter_releases(&items, PlatformFilter::All, None, ""),
        vec![0, 1]
    );
    assert_eq!(
        filter_releases(&items, PlatformFilter::Linux, None, ""),
        vec![0]
    );
    assert_eq!(
        filter_releases(&items, PlatformFilter::All, Some("racing"), ""),
        vec![1]
    );
    assert_eq!(
        filter_releases(&items, PlatformFilter::All, None, "moon"),
        vec![0]
    );
}

#[test]
fn calendar_week_buckets_releases_by_day_and_deduplicates_appids() {
    use chrono::NaiveDate;

    use super::releases::{build_calendar_week, monday_of_week};

    // Wednesday 2026-11-25 -> Monday of week is 2026-11-23.
    let today = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();
    assert_eq!(
        monday_of_week(today),
        NaiveDate::from_ymd_opt(2026, 11, 23).unwrap()
    );

    let mon_ts = NaiveDate::from_ymd_opt(2026, 11, 23)
        .unwrap()
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp() as u64;
    let wed_ts = today.and_hms_opt(17, 0, 0).unwrap().and_utc().timestamp() as u64;
    let next_week_ts = NaiveDate::from_ymd_opt(2026, 12, 2)
        .unwrap()
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp() as u64;

    let a = StoreReleaseItem {
        appid: 100,
        name: "Monday Game".into(),
        release_date: Some(mon_ts),
        ..Default::default()
    };
    let a_dup = a.clone();
    let b = StoreReleaseItem {
        appid: 200,
        name: "Wednesday Game".into(),
        release_date: Some(wed_ts),
        ..Default::default()
    };
    let c = StoreReleaseItem {
        appid: 300,
        name: "Next Week Game".into(),
        release_date: Some(next_week_ts),
        ..Default::default()
    };
    let refs = vec![&a, &a_dup, &b, &c];

    let this_week = build_calendar_week(&refs, today, 0);
    assert_eq!(this_week.len(), 7);
    assert_eq!(this_week[0].items.len(), 1);
    assert_eq!(this_week[0].items[0].appid, 100);
    assert!(!this_week[0].is_today);
    assert!(this_week[2].is_today);
    assert_eq!(this_week[2].items.len(), 1);
    assert_eq!(this_week[2].items[0].appid, 200);

    let next_week = build_calendar_week(&refs, today, 1);
    assert_eq!(next_week[2].items.len(), 1);
    assert_eq!(next_week[2].items[0].appid, 300);
}

#[test]
fn search_days_groups_matches_chronologically_across_weeks_and_deduplicates() {
    use chrono::NaiveDate;

    use super::releases::build_search_days;

    let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    let ts = |y, m, d| {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp() as u64
    };
    let poe2 = StoreReleaseItem {
        appid: 2694490,
        name: "Path of Exile 2".into(),
        release_date: Some(ts(2026, 12, 11)),
        is_full_release: true,
        ..Default::default()
    };
    let dow4 = StoreReleaseItem {
        appid: 2272360,
        name: "Warhammer 40,000: Dawn of War IV".into(),
        release_date: Some(ts(2026, 12, 3)),
        ..Default::default()
    };
    let hunger = StoreReleaseItem {
        appid: 1752080,
        name: "HUNGER".into(),
        release_date: Some(ts(2026, 12, 3)),
        ..Default::default()
    };
    let poe2_dup = poe2.clone();

    let refs = vec![&poe2, &dow4, &hunger, &poe2_dup];
    let days = build_search_days(&refs, today);

    assert_eq!(days.len(), 2);
    assert_eq!(days[0].date, NaiveDate::from_ymd_opt(2026, 12, 3).unwrap());
    assert_eq!(days[0].items.len(), 2);
    assert_eq!(days[0].items[0].appid, 2272360);
    assert_eq!(days[0].items[1].appid, 1752080);

    assert_eq!(days[1].date, NaiveDate::from_ymd_opt(2026, 12, 11).unwrap());
    assert_eq!(days[1].items.len(), 1);
    assert_eq!(days[1].items[0].appid, 2694490);
    assert!(days[1].items[0].is_full_release);
}

#[test]
fn gaming_news_pagination_starts_at_20_and_steps_by_12() {
    let state = GamingNewsState::default();
    assert_eq!(state.visible_count, 20);
    assert_eq!(GAMING_INITIAL_PAGE, 20);
    assert_eq!(GAMING_PAGE_STEP, 12);

    assert_eq!(next_page_count(20, 50), 32);
    assert_eq!(next_page_count(32, 50), 44);
    assert_eq!(next_page_count(44, 50), 50);
    assert_eq!(next_page_count(50, 50), 50);
    assert_eq!(next_page_count(20, 10), 20);
}

#[test]
fn gaming_news_infinite_scroll_only_triggers_near_bottom() {
    // Non-scrollable content never auto-loads.
    assert!(!should_load_more(0.0, 0.0, 144.0));
    // At top of a long list.
    assert!(!should_load_more(0.0, 2000.0, 144.0));
    // Still far from bottom.
    assert!(!should_load_more(-1500.0, 2000.0, 144.0));
    // Within threshold of bottom.
    assert!(should_load_more(-1860.0, 2000.0, 144.0));
    // Exactly at bottom.
    assert!(should_load_more(-2000.0, 2000.0, 144.0));
}

#[test]
fn news_image_cache_capacity_stays_bounded_for_virtualized_grids() {
    assert_eq!(image_cache_capacity_for(4), NEWS_IMAGE_CACHE_CAPACITY);
    assert_eq!(image_cache_capacity_for(8), NEWS_IMAGE_CACHE_CAPACITY);
    assert_eq!(image_cache_capacity_for(12), 28);
    assert_eq!(image_cache_capacity_for(20), 36);
    assert_eq!(image_cache_capacity_for(400), MAX_NEWS_IMAGE_CACHE);
}

#[test]
fn releases_derived_cache_reuses_unchanged_inputs_and_orders_art_row_major() {
    use chrono::NaiveDate;

    let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let ts = |y, m, d| {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp() as u64
    };
    let make = |appid: u32, name: &str, d: u32, linux: bool| StoreReleaseItem {
        appid,
        name: name.into(),
        release_date: Some(ts(2026, 12, d)),
        header_image: Some(format!("https://cdn.example/{appid}.jpg")),
        windows: true,
        linux,
        genres: vec!["Action".into()],
        ..Default::default()
    };

    let snap = ReleasesSnapshot {
        new_this_week: vec![
            make(1, "Tue Top", 1, true),
            make(2, "Tue Second", 1, false),
            make(3, "Tue Third", 1, true),
        ],
        coming_soon: vec![
            make(4, "Thu Top", 3, true),
            make(5, "Thu Second", 3, true),
            make(6, "Fri Top", 4, true),
        ],
        offline: false,
        rate_limited: false,
    };

    let mut state = ReleasesState::default();
    state.apply_snapshot(snap.clone());
    assert_eq!(state.top_genres, vec!["Action"]);

    // First ensure_derived builds once; repeated calls with identical inputs reuse the cache.
    state.ensure_derived(today);
    assert_eq!(state.derived().rebuilds, 1);
    assert_eq!(state.derived().visible_total, 6);

    state.ensure_derived(today);
    assert_eq!(state.derived().rebuilds, 1);

    // Re-applying an identical snapshot (e.g. fresh cache return) does not invalidate derived state.
    state.apply_snapshot(snap);
    state.ensure_derived(today);
    assert_eq!(state.derived().rebuilds, 1);

    // Row-major art order puts every column's top card (Tue 1, Thu 4, Fri 6)
    // before lower rows (Tue 2, Thu 5) and off-screen bottom rows (Tue 3).
    let urls: Vec<&str> = row_major_art_urls(&state.derived().days, &state.combined).collect();
    assert_eq!(
        urls,
        vec![
            "https://cdn.example/1.jpg",
            "https://cdn.example/4.jpg",
            "https://cdn.example/6.jpg",
            "https://cdn.example/2.jpg",
            "https://cdn.example/5.jpg",
            "https://cdn.example/3.jpg",
        ]
    );

    // Changing a filter invalidates and rebuilds once.
    state.platform = PlatformFilter::Linux;
    state.ensure_derived(today);
    assert_eq!(state.derived().rebuilds, 2);
    assert_eq!(state.derived().visible_total, 5);
}

#[test]
fn releases_collapses_empty_non_today_days_only_outside_search() {
    use chrono::NaiveDate;

    let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
    let ts = |y, m, d| {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp() as u64
    };
    let snap = ReleasesSnapshot {
        new_this_week: vec![StoreReleaseItem {
            appid: 10,
            name: "Monday Release".into(),
            release_date: Some(ts(2026, 11, 30)),
            windows: true,
            ..Default::default()
        }],
        coming_soon: Vec::new(),
        offline: false,
        rate_limited: false,
    };

    let mut state = ReleasesState::default();
    state.apply_snapshot(snap);
    state.ensure_derived(today);
    let days = &state.derived().days;
    assert_eq!(days.len(), 7);
    // Monday has a release -> stays expanded.
    assert!(!is_collapsed_empty_day_for_test(&days[0], false));
    // Tuesday is empty and not today -> collapses to compact rail.
    assert!(is_collapsed_empty_day_for_test(&days[1], false));
    // Thursday is today even when empty -> stays expanded.
    assert!(!is_collapsed_empty_day_for_test(&days[3], false));
    // Saturday and Sunday are empty -> collapse to compact rails.
    assert!(is_collapsed_empty_day_for_test(&days[5], false));
    assert!(is_collapsed_empty_day_for_test(&days[6], false));
    // Search mode never collapses columns.
    assert!(!is_collapsed_empty_day_for_test(&days[5], true));
}

#[test]
fn filter_entries_full_respects_unread_state_and_store_filter() {
    let mut epic = sample_entry(
        "20 Minutes Till Dawn",
        1966900,
        "e1",
        "Blessings & Curses",
        2_000,
        NewsKind::PatchNotes,
    );
    epic.store = Runner::Legendary;
    epic.via_steam = true;
    let steam_read = sample_entry(
        "Death Must Die",
        2334730,
        "s1",
        "Patch 1.2 Live!",
        1_900,
        NewsKind::PatchNotes,
    );
    let steam_old = sample_entry("Hades II", 1145350, "s2", "Old", 500, NewsKind::News);
    let entries = vec![epic, steam_read, steam_old];

    let mut state = NewsState {
        last_visited_at: 1_000,
        ..NewsState::default()
    };
    state.mark_update_read("s1");

    assert_eq!(
        filter_entries_full(&entries, None, false, true, None, Some(&state), ""),
        vec![0]
    );
    assert_eq!(
        filter_entries_full(
            &entries,
            None,
            false,
            false,
            Some(Runner::Legendary),
            Some(&state),
            ""
        ),
        vec![0]
    );
}

#[test]
fn press_word_boundary_matching_avoids_false_positives() {
    assert!(contains_whole_phrase(
        "remedy talks about control and its sequel",
        "control"
    ));
    assert!(contains_whole_phrase(
        "control: ultimate edition patch",
        "control"
    ));
    assert!(!contains_whole_phrase(
        "best ps5 controller deals this week",
        "control"
    ));
    assert!(!contains_whole_phrase("trusted indie studios", "rust"));
    assert!(contains_whole_phrase("rust receives naval update", "rust"));
}

#[test]
fn press_bento_prioritizes_library_lead_and_diversifies_side_sources() {
    let now = 1_760_000_000_u64;
    let mk = |id: &str, src: &str, age: u64| FeedArticle {
        id: id.into(),
        source_id: src.into(),
        source_name: src.into(),
        title: format!("Story {id}"),
        published_at: now - age,
        image_url: Some(format!("https://img.example/{id}.jpg")),
        ..Default::default()
    };
    let articles = vec![
        mk("a0", "polygon", 600),
        mk("a1", "polygon", 1200),
        mk("a2", "eurogamer", 1800),
        mk("a3", "rps", 2400),
        mk("a4", "pcgamesn", 3000),
    ];
    let filtered: Vec<usize> = (0..articles.len()).collect();
    let mut matches = HashMap::new();
    matches.insert(
        "a2".to_string(),
        (GameId::new(Runner::Steam, "870780"), "Control".to_string()),
    );

    let (lead, side) = pick_bento_articles(&articles, &filtered, &matches, now).unwrap();
    // Library-matching Eurogamer article becomes the Lead Story.
    assert_eq!(lead, 2);
    // The two stacked stories come from different outlets.
    assert_eq!(side, vec![0, 3]);
}

#[test]
fn releases_week_highlights_picks_major_v1_and_caps_at_three() {
    use chrono::NaiveDate;

    let today = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let ts = |d| {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp() as u64
    };
    let mk = |appid: u32, d: u32, v1: bool, reviews: Option<u32>| StoreReleaseItem {
        appid,
        name: format!("Game {appid}"),
        release_date: Some(ts(d)),
        header_image: Some(format!("https://cdn.example/{appid}.jpg")),
        is_full_release: v1,
        review_count: reviews,
        ..Default::default()
    };
    let snap = ReleasesSnapshot {
        coming_soon: vec![
            mk(1, 14, false, None),
            mk(2, 15, true, Some(4_500)),
            mk(3, 16, false, None),
            mk(4, 17, true, Some(1_200)),
        ],
        new_this_week: Vec::new(),
        offline: false,
        rate_limited: false,
    };
    let mut state = ReleasesState::default();
    state.apply_snapshot(snap);
    state.ensure_derived(today);
    let picks = pick_week_highlights(&state.derived().days, &state.combined);
    let appids: Vec<u32> = picks
        .iter()
        .map(|&(_, idx)| state.combined[idx].appid)
        .collect();
    // Major 1.0 graduations (sorted by review count) lead, then highest-ranked remaining item.
    assert_eq!(appids, vec![2, 4, 1]);
}

mod interaction;

#[test]
fn day_feature_stays_in_scope_and_skips_sparse_or_unillustrated_days() {
    use super::releases::ReleasesState;
    use irori_services_discover::ReleasesSnapshot;
    let monday = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let ts = monday.and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp() as u64;
    let mut state = ReleasesState::default();
    state.apply_snapshot(ReleasesSnapshot {
        coming_soon: (1..=10)
            .map(|appid| StoreReleaseItem {
                appid,
                release_date: Some(
                    ts + 86400
                        * match appid {
                            1 => 0,
                            2..=5 => 1,
                            _ => 2,
                        },
                ),
                header_image: (appid < 6).then(|| "cover".into()),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    state.ensure_derived(monday);
    for offset in 0..3 {
        let date = monday + chrono::Duration::days(offset);
        state.selected_day = Some(date);
        assert_eq!(
            state.featured().map(|(d, _)| d),
            (offset == 1).then_some(date)
        );
    }
}

#[gpui_kit::test]
fn press_reader_mouse_back_and_forward_navigate_article_before_shell(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, Modifiers,
        MouseButton, NavigationDirection, ParentElement as _, Render, Styled as _,
        VisualTestContext, Window, div, point, px, size,
    };
    use irori_services_discover::ArticleContent;

    use super::{NewsSection, NewsSubTab};

    struct PressMouseHarness {
        news: Entity<NewsSection>,
        bubbled_back: usize,
        bubbled_forward: usize,
    }

    impl Render for PressMouseHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .on_mouse_down(
                    MouseButton::Navigate(NavigationDirection::Back),
                    cx.listener(|this, _, _, _| this.bubbled_back += 1),
                )
                .on_mouse_down(
                    MouseButton::Navigate(NavigationDirection::Forward),
                    cx.listener(|this, _, _, _| this.bubbled_forward += 1),
                )
                .child(self.news.clone())
        }
    }

    crate::ui_tests::setup(cx);
    let win = cx.open_window(size(px(1200.), px(760.)), |window, cx| {
        let news = cx.new(|cx| NewsSection::new_offline_for_test(window, cx));
        PressMouseHarness {
            news,
            bubbled_back: 0,
            bubbled_forward: 0,
        }
    });
    let harness = win.entity(cx).expect("harness entity");
    let news = cx.read(|cx| harness.read(cx).news.clone());
    let mut vcx = VisualTestContext::from_window(win.into(), cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    };

    let article = FeedArticle {
        id: "press-nav-1".into(),
        source_id: "polygon".into(),
        source_name: "Polygon".into(),
        title: "Press Mouse Nav Story".into(),
        url: "https://example.invalid/story".into(),
        published_at: 1_760_000_000,
        ..Default::default()
    };
    let content = ArticleContent {
        body_html: "<p>Body</p>".into(),
        image_url: None,
        used_reader_mode: true,
        is_summary: false,
    };
    vcx.update(|_, cx| {
        news.update(cx, |n, cx| {
            n.select_subtab_offline_for_test(NewsSubTab::GamingNews, cx);
            n.seed_gaming_news_for_test(
                vec![article.clone()],
                Some((article.clone(), content)),
                cx,
            );
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("gaming-reader-panel").is_some());

    let center = point(px(600.), px(380.));
    // 1. Mouse Back inside article closes it to Press list without bubbling to shell.
    vcx.simulate_mouse_down(
        center,
        MouseButton::Navigate(NavigationDirection::Back),
        Modifiers::none(),
    );
    draw(&mut vcx);
    assert!(vcx.debug_bounds("gaming-reader-panel").is_none());
    assert_eq!(vcx.update(|_, cx| harness.read(cx).bubbled_back), 0);

    // 2. Mouse Forward from Press list reopens the closed article without bubbling.
    vcx.simulate_mouse_down(
        center,
        MouseButton::Navigate(NavigationDirection::Forward),
        Modifiers::none(),
    );
    draw(&mut vcx);
    assert!(vcx.debug_bounds("gaming-reader-panel").is_some());
    assert_eq!(vcx.update(|_, cx| harness.read(cx).bubbled_forward), 0);

    // 3. Mouse Back closes again; a second Mouse Back on the list bubbles to the shell.
    vcx.simulate_mouse_down(
        center,
        MouseButton::Navigate(NavigationDirection::Back),
        Modifiers::none(),
    );
    draw(&mut vcx);
    assert_eq!(vcx.update(|_, cx| harness.read(cx).bubbled_back), 0);
    vcx.simulate_mouse_down(
        center,
        MouseButton::Navigate(NavigationDirection::Back),
        Modifiers::none(),
    );
    draw(&mut vcx);
    assert_eq!(vcx.update(|_, cx| harness.read(cx).bubbled_back), 1);
}

impl super::NewsSection {
    pub(crate) fn subtab_for_test(&self) -> super::NewsSubTab {
        self.subtab
    }

    pub(crate) fn select_subtab_offline_for_test(
        &mut self,
        target: super::NewsSubTab,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.gaming.bump_load_gen_for_test();
        self.releases.load_gen = self.releases.load_gen.wrapping_add(1);
        self.subtab = target;
        cx.notify();
    }

    pub(crate) fn seed_my_games_for_test(
        &mut self,
        entries: Vec<irori_services_discover::GameNewsEntry>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.my_games.refreshing = false;
        self.my_games.initial_loading = false;
        self.my_games.loaded = true;
        self.my_games.snapshot = irori_services_discover::NewsFeedSnapshot {
            entries,
            last_visited_at: 0,
            offline: false,
            rate_limited: false,
            total_games: 1,
            resolved_apps: 1,
        };
        self.my_games.sync_selection(&self.news_state);
        cx.notify();
    }

    pub(crate) fn seed_gaming_news_for_test(
        &mut self,
        articles: Vec<irori_services_discover::FeedArticle>,
        selected: Option<(
            irori_services_discover::FeedArticle,
            irori_services_discover::ArticleContent,
        )>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.gaming.loaded = true;
        self.gaming.initial_loading = false;
        self.gaming.refreshing = false;
        self.gaming.articles = articles;
        if let Some((article, content)) = selected {
            self.gaming.selected_article = Some(article);
            self.gaming.reader_content = Some(content);
            self.gaming.reader_loading = false;
        } else {
            self.gaming.selected_article = None;
            self.gaming.reader_content = None;
        }
        cx.notify();
    }

    pub(crate) fn seed_releases_for_test(
        &mut self,
        snap: irori_services_discover::ReleasesSnapshot,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.releases.apply_snapshot(snap);
        self.releases.loaded = true;
        self.releases.initial_loading = false;
        self.releases.refreshing = false;
        cx.notify();
    }

    pub(crate) fn open_sources_dialog_for_test(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.open_sources_dialog(window, cx);
    }
}
