use irori_extras::libretro_thumbs::ThumbMatch;
use irori_extras::web_images::WebImage;

use super::web_fallback::{WebSlot, build_web_query, filter_web_images};
use super::{FetchSource, FetchedArt};

fn web_img(url: &str, width: u32, height: u32) -> WebImage {
    WebImage {
        image_url: url.into(),
        thumb_url: format!("{url}.thumb"),
        width,
        height,
    }
}

#[test]
fn web_query_appends_system_name_once_and_uses_slot_suffix() {
    assert_eq!(
        build_web_query("Pokemon Yellow", Some("Game Boy"), WebSlot::Cover),
        "\"Pokemon Yellow Game Boy\" game cover"
    );
    assert_eq!(
        build_web_query("Pokemon Yellow Game Boy", Some("Game Boy"), WebSlot::Cover),
        "\"Pokemon Yellow Game Boy\" game cover"
    );
    assert_eq!(
        build_web_query("Pokemon Yellow", Some("Game Boy"), WebSlot::Banner),
        "\"Pokemon Yellow Game Boy\" wallpaper"
    );
    assert_eq!(
        build_web_query("Pokemon Yellow", Some("Game Boy"), WebSlot::Icon),
        "\"Pokemon Yellow Game Boy\" game icon"
    );
    assert_eq!(build_web_query("   ", Some("Game Boy"), WebSlot::Cover), "");
}

#[test]
fn web_filter_rejects_tiny_and_bad_aspect_images_and_ranks_best_first() {
    let cover_candidates = vec![
        web_img("https://x/tiny.png", 100, 120),
        web_img("https://x/strip.png", 1200, 200),
        web_img("https://x/wide.png", 800, 450),
        web_img("https://x/box.png", 600, 900),
        web_img("https://x/unknown.png", 0, 0),
    ];
    let covers = filter_web_images(cover_candidates, WebSlot::Cover, 10);
    let urls: Vec<&str> = covers.iter().map(|i| i.image_url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://x/box.png",
            "https://x/wide.png",
            "https://x/unknown.png"
        ]
    );

    let banner_candidates = vec![
        web_img("https://x/small.png", 200, 100),
        web_img("https://x/portrait.png", 600, 900),
        web_img("https://x/square.png", 500, 500),
        web_img("https://x/hero.png", 1920, 620),
    ];
    let banners = filter_web_images(banner_candidates, WebSlot::Banner, 10);
    let urls: Vec<&str> = banners.iter().map(|i| i.image_url.as_str()).collect();
    assert_eq!(urls, ["https://x/hero.png", "https://x/square.png"]);

    let icon_candidates = vec![
        web_img("https://x/tiny_icon.png", 32, 32),
        web_img("https://x/too_wide.png", 600, 200),
        web_img("https://x/rect_icon.png", 256, 180),
        web_img("https://x/sq_icon.png", 512, 512),
    ];
    let icons = filter_web_images(icon_candidates, WebSlot::Icon, 10);
    let urls: Vec<&str> = icons.iter().map(|i| i.image_url.as_str()).collect();
    assert_eq!(urls, ["https://x/sq_icon.png", "https://x/rect_icon.png"]);
}

#[test]
fn available_sources_prioritize_emulation_sources_when_emulated() {
    assert_eq!(
        super::search::available_sources_for(true, false, false, false, false, false),
        [FetchSource::All, FetchSource::Libretro, FetchSource::Steam]
    );
    assert_eq!(
        super::search::available_sources_for(true, true, true, true, true, true),
        [
            FetchSource::All,
            FetchSource::Libretro,
            FetchSource::LaunchBox,
            FetchSource::GameDb,
            FetchSource::SteamGridDb,
            FetchSource::Igdb,
            FetchSource::Lutris,
            FetchSource::Steam,
        ]
    );
    assert_eq!(
        super::search::available_sources_for(false, true, true, false, true, true),
        [
            FetchSource::All,
            FetchSource::Steam,
            FetchSource::GameDb,
            FetchSource::LaunchBox,
            FetchSource::Lutris,
            FetchSource::SteamGridDb,
        ]
    );
}

#[test]
fn libretro_bundle_maps_boxart_snap_logo_and_fills_missing_from_sgdb() {
    let m = ThumbMatch {
        stem: "Pokemon - Yellow Version (USA, Europe)".into(),
        display_title: "Pokemon - Yellow Version".into(),
        region: Some("USA, Europe".into()),
        boxart_url: Some("https://raw.githubusercontent.com/box.png".into()),
        banner_url: Some("https://raw.githubusercontent.com/snap.png".into()),
        logo_url: Some("https://raw.githubusercontent.com/logo.png".into()),
    };
    let sgdb: [Option<FetchedArt>; 6] = [
        Some(FetchedArt::new(
            "https://sgdb/cover.png".into(),
            "SteamGridDB",
        )),
        None,
        None,
        Some(FetchedArt::new(
            "https://sgdb/hero.png".into(),
            "SteamGridDB",
        )),
        None,
        Some(FetchedArt::new(
            "https://sgdb/icon.png".into(),
            "SteamGridDB",
        )),
    ];
    let bundle = super::search::build_libretro_bundle(
        Some(m),
        "Pokemon Yellow".into(),
        Some("GB · USA, Europe".into()),
        Some("gb".into()),
        sgdb,
    );
    assert_eq!(bundle.title, "Pokemon - Yellow Version");
    assert_eq!(bundle.rom_system.as_deref(), Some("gb"));
    assert_eq!(
        bundle.art[0]
            .as_ref()
            .map(|a| (a.url.as_str(), a.source.as_ref())),
        Some(("https://raw.githubusercontent.com/box.png", "Libretro"))
    );
    assert_eq!(
        bundle.art[3]
            .as_ref()
            .map(|a| (a.url.as_str(), a.source.as_ref())),
        Some(("https://raw.githubusercontent.com/snap.png", "Libretro"))
    );
    assert_eq!(
        bundle.art[4]
            .as_ref()
            .map(|a| (a.url.as_str(), a.source.as_ref())),
        Some(("https://raw.githubusercontent.com/logo.png", "Libretro"))
    );
    // Missing icon slot is filled from SteamGridDB while keeping Libretro cover/banner.
    assert_eq!(
        bundle.art[5]
            .as_ref()
            .map(|a| (a.url.as_str(), a.source.as_ref())),
        Some(("https://sgdb/icon.png", "SteamGridDB"))
    );
}

#[gpui_kit::test]
fn metadata_fetcher_candidate_list_scrolls_to_last_result_and_fits_short_list(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, ScrollDelta,
        ScrollWheelEvent, VisualTestContext, Window, WindowBounds, WindowOptions, div, point, px,
        size,
    };

    use super::{Candidate, ExistingMetadata, FetcherMode, MetadataFetcher};

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn make_candidates(count: usize) -> Vec<Candidate> {
        (0..count)
            .map(|ix| Candidate {
                ready: None,
                source: FetchSource::Steam,
                title: format!("Forza Horizon Candidate #{ix}"),
                year: Some(2020 + (ix % 6) as u32),
                subtitle: Some(format!("Steam #{}", 100_000 + ix)),
                thumb_url: None,
                steam_app_id: Some(100_000 + ix as u32),
                gamedb_id: None,
                gamedb_game: None,
                igdb_game: None,
                lutris_game: None,
                sgdb_id: None,
                libretro_match: None,
                launchbox_game: None,
                rom_system: None,
            })
            .collect()
    }

    fn draw(vcx: &mut VisualTestContext) {
        vcx.update(|window, cx| {
            window.set_rem_size(px(16.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    }

    let _backend = crate::ui_tests::start(cx);
    let open_fetcher = |cx: &mut gpui_kit::TestAppContext, count: usize| -> VisualTestContext {
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1100.), px(760.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                let host = cx.new(|_| Host);
                cx.new(|cx| Root::new(host, window, cx))
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            let fetcher = cx.new(|cx| {
                let mut f = MetadataFetcher::new(
                    FetcherMode::EditGame,
                    "",
                    ExistingMetadata::default(),
                    window,
                    cx,
                );
                f.candidates = make_candidates(count);
                f.searching = false;
                f
            });
            window.open_dialog(cx, move |dialog, _, _| {
                dialog
                    .title("Download Metadata")
                    .w(px(736.))
                    .child(fetcher.clone())
            });
        });
        draw(&mut vcx);
        vcx
    };

    // Long list (issue #720): capped at 18.5rem and scrolls down to the last row.
    let mut vcx = open_fetcher(cx, 15);
    let vp_before = vcx
        .debug_bounds("meta-fetch-results")
        .expect("results viewport must render");
    let last_before = vcx
        .debug_bounds("meta-fetch-row-last")
        .expect("last candidate row must render");
    assert!(
        vp_before.size.height <= px(18.5 * 16.) + px(2.),
        "viewport must respect max_h(18.5rem): {vp_before:?}"
    );
    assert!(
        last_before.bottom() > vp_before.bottom(),
        "15 candidates must overflow viewport before scrolling: {last_before:?} vs {vp_before:?}"
    );

    for _ in 0..30 {
        let vp = vcx.debug_bounds("meta-fetch-results").unwrap();
        vcx.simulate_event(ScrollWheelEvent {
            position: vp.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
            ..Default::default()
        });
        draw(&mut vcx);
    }
    let vp_after = vcx.debug_bounds("meta-fetch-results").unwrap();
    let last_after = vcx.debug_bounds("meta-fetch-row-last").unwrap();
    assert!(
        last_after.bottom() <= vp_after.bottom() + px(2.) && last_after.top() >= vp_after.top(),
        "scrolling must bring the last candidate fully into view: {last_after:?} vs {vp_after:?}"
    );

    // Short list: fits its 2 rows without expanding to the 18.5rem cap.
    let mut short_vcx = open_fetcher(cx, 2);
    let short_vp = short_vcx
        .debug_bounds("meta-fetch-results")
        .expect("short results viewport must render");
    let short_last = short_vcx
        .debug_bounds("meta-fetch-row-last")
        .expect("second candidate row must render");
    assert!(
        short_vp.size.height < px(18.5 * 16.) - px(40.),
        "short list must not stretch to max_h: {short_vp:?}"
    );
    assert!(
        (short_vp.bottom() - short_last.bottom()).abs() <= px(4.),
        "short list viewport must end right below the last row: {short_vp:?} vs {short_last:?}"
    );
}

#[gpui_kit::test]
fn init_checks_selects_only_missing_fields_and_falls_back_when_all_filled(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds, WindowOptions,
        div, px, size,
    };

    use super::{ExistingMetadata, FetchedArt, FetcherMode, MetadataFetcher, ResolvedBundle};

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let _backend = crate::ui_tests::start(cx);
    let opts = || WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let bundle = ResolvedBundle {
        title: "Celeste".into(),
        developer: Some("Maddy Makes Games".into()),
        description: Some("Climb the mountain.".into()),
        art: [
            Some(FetchedArt::new("https://img/cover.jpg".into(), "GameDB")),
            None,
            None,
            Some(FetchedArt::new("https://img/bg.jpg".into(), "GameDB")),
            None,
            None,
        ],
        ..Default::default()
    };

    // Partially filled: only missing fields/art are pre-checked.
    let partial = ExistingMetadata {
        has_title: true,
        has_developer: true,
        has_description: false,
        has_art: [true, false, false, false, false, false],
        ..Default::default()
    };
    let (_, partial_fetcher) = cx
        .update(|cx| {
            gpui_kit::open_window(opts(), cx, |w, cx| {
                let entity = cx.new(|cx| {
                    let mut f = MetadataFetcher::new(FetcherMode::EditGame, "", partial, w, cx);
                    f.init_checks(&bundle);
                    f
                });
                let _root = cx.new(|cx| Root::new(cx.new(|_| Host), w, cx));
                entity
            })
        })
        .unwrap();
    cx.read(|cx| {
        let f = partial_fetcher.read(cx);
        assert!(!f.field_checks.title);
        assert!(!f.field_checks.developer);
        assert!(f.field_checks.description);
        assert!(!f.art_checks[0]);
        assert!(f.art_checks[3]);
    });

    // Fully filled: falls back to checking every available field/art so Fix match is ready.
    let full = ExistingMetadata {
        has_title: true,
        has_developer: true,
        has_description: true,
        has_art: [true, true, true, true, true, true],
        ..Default::default()
    };
    let (_, full_fetcher) = cx
        .update(|cx| {
            gpui_kit::open_window(opts(), cx, |w, cx| {
                let entity = cx.new(|cx| {
                    let mut f = MetadataFetcher::new(FetcherMode::EditGame, "", full, w, cx);
                    f.init_checks(&bundle);
                    f
                });
                let _root = cx.new(|cx| Root::new(cx.new(|_| Host), w, cx));
                entity
            })
        })
        .unwrap();
    cx.read(|cx| {
        let f = full_fetcher.read(cx);
        assert!(f.field_checks.title);
        assert!(f.field_checks.developer);
        assert!(f.field_checks.description);
        assert!(f.art_checks[0]);
        assert!(f.art_checks[3]);
    });
}

#[test]
fn merge_secondary_bundle_fills_only_empty_slots_and_counts_match() {
    crate::i18n::register();
    let mut primary = super::ResolvedBundle {
        title: "Tibia".into(),
        year: Some(1997),
        developer: Some("CipSoft".into()),
        source_label: "GameDB".into(),
        art: [
            Some(FetchedArt::new("https://gamedb/cover.jpg".into(), "GameDB")),
            None,
            None,
            None,
            None,
            None,
        ],
        ..Default::default()
    };
    let secondary = super::ResolvedBundle {
        title: "Tibia".into(),
        developer: Some("Other Studio".into()),
        publisher: Some("CipSoft".into()),
        genres: vec!["RPG".into()],
        source_label: "Lutris".into(),
        art: [
            Some(FetchedArt::new("https://lutris/cover.jpg".into(), "Lutris")),
            None,
            None,
            Some(FetchedArt::new("https://lutris/bg.jpg".into(), "Lutris")),
            None,
            Some(FetchedArt::new("https://lutris/icon.png".into(), "Lutris")),
        ],
        ..Default::default()
    };
    super::search::merge_secondary_bundle(&mut primary, secondary);
    assert_eq!(primary.developer.as_deref(), Some("CipSoft"));
    assert_eq!(primary.publisher.as_deref(), Some("CipSoft"));
    assert_eq!(primary.genres, vec!["RPG"]);
    assert_eq!(
        primary.art[0].as_ref().map(|a| a.url.as_str()),
        Some("https://gamedb/cover.jpg")
    );
    assert_eq!(
        primary.art[3].as_ref().map(|a| a.url.as_str()),
        Some("https://lutris/bg.jpg")
    );
    assert_eq!(
        primary.art[5].as_ref().map(|a| a.url.as_str()),
        Some("https://lutris/icon.png")
    );

    let meta = super::FetchedMetadata {
        developer: primary.developer,
        publisher: primary.publisher,
        genres: Some(primary.genres),
        art: primary.art.map(|a| a.map(|f| f.url)),
        ..Default::default()
    };
    assert_eq!(meta.art_count(), 3);
    assert_eq!(meta.detail_count(), 3);
    let counts = crate::dialogs::sideload::auto_match::format_counts(3, 3);
    assert!(counts.contains("3 images") && counts.contains("3 details"));
}

#[test]
fn gamedb_to_bundle_maps_full_metadata_and_artwork() {
    let g = irori_extras::gamedb::GameDbGame {
        id: 1029,
        name: "The Legend of Zelda: Ocarina of Time".into(),
        summary: Some("Classic action-adventure on N64 and Switch.".into()),
        developers: vec!["Nintendo EAD".into()],
        publishers: vec!["Nintendo".into()],
        genres: vec!["Adventure".into(), "Role-playing (RPG)".into()],
        release_date: Some("1998-11-21".into()),
        series: Some("The Legend of Zelda".into()),
        themes: vec!["Action".into(), "Fantasy".into()],
        cover: Some("co_zelda".into()),
        artworks: vec!["ar_zelda".into()],
        screenshots: vec!["sc_zelda".into()],
        ..Default::default()
    };
    let bundle = super::resolve::gamedb_to_bundle(g, Some("n64".into()));
    assert_eq!(bundle.title, "The Legend of Zelda: Ocarina of Time");
    assert_eq!(bundle.year, Some(1998));
    assert_eq!(bundle.developer.as_deref(), Some("Nintendo EAD"));
    assert_eq!(bundle.publisher.as_deref(), Some("Nintendo"));
    assert_eq!(bundle.series.as_deref(), Some("The Legend of Zelda"));
    assert_eq!(bundle.themes, ["Action", "Fantasy"]);
    assert_eq!(bundle.genres, ["Adventure", "Role-playing (RPG)"]);
    assert_eq!(
        bundle.description.as_deref(),
        Some("Classic action-adventure on N64 and Switch.")
    );
    assert_eq!(bundle.gamedb_id, Some(1029));
    assert_eq!(bundle.rom_system.as_deref(), Some("n64"));
    assert!(
        bundle.art[0]
            .as_ref()
            .is_some_and(|a| a.url.contains("co_zelda"))
    );
    assert!(
        bundle.art[3]
            .as_ref()
            .is_some_and(|a| a.url.contains("ar_zelda"))
    );
    assert_eq!(bundle.screenshots.len(), 1);
}

#[gpui_kit::test]
fn with_prefetched_candidates_populates_immediately_without_searching(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds, WindowOptions,
        div, px, size,
    };

    use super::{Candidate, ExistingMetadata, FetcherMode, MetadataFetcher};

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let _backend = crate::ui_tests::start(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let prefetched = vec![Candidate {
        source: FetchSource::GameDb,
        title: "Tibia".into(),
        year: Some(1997),
        gamedb_id: Some(42),
        ..Default::default()
    }];
    let (_, fetcher) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                let entity = cx.new(|cx| {
                    MetadataFetcher::with_prefetched_candidates(
                        FetcherMode::Sideload,
                        "Tibia",
                        ExistingMetadata::default(),
                        prefetched,
                        w,
                        cx,
                    )
                });
                let _root = cx.new(|cx| Root::new(cx.new(|_| Host), w, cx));
                entity
            })
        })
        .unwrap();
    cx.read(|cx| {
        let f = fetcher.read(cx);
        assert!(!f.searching);
        assert!(f.searched_once);
        assert_eq!(f.last_searched_query, "Tibia");
        assert_eq!(f.candidates.len(), 1);
        assert_eq!(f.candidates[0].title, "Tibia");
    });
}
