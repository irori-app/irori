//! Exercise the embedded toolbar and real click handlers with offline fixtures.
use chrono::Duration;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px, size};
use irori_core::{GameId, Runner};
use irori_services_discover::{FeedArticle, NewsKind, ReleasesSnapshot, StoreReleaseItem};

use super::sample_entry;
use crate::news::{NewsSection, NewsSubTab, releases::monday_of_week};
use crate::ui_tests::{draw, open_root_window};

fn click(vcx: &mut VisualTestContext, name: &'static str) {
    let bounds = vcx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("missing {name}"));
    vcx.simulate_click(bounds.center(), Modifiers::none());
    draw(vcx);
}

fn check_menu(vcx: &mut VisualTestContext, name: &'static str) {
    let menu_open = |vcx: &mut VisualTestContext| {
        vcx.update(|window, _| {
            window
                .context_stack()
                .iter()
                .any(|ctx| ctx.contains("PopupMenu"))
        })
    };
    click(vcx, name);
    assert!(menu_open(vcx), "{name} failed to open");
    vcx.simulate_keystrokes("escape");
    draw(vcx);
    assert!(!menu_open(vcx), "{name} still open");
}

fn game_news(
    cx: &mut TestAppContext,
    w: f32,
    h: f32,
) -> (VisualTestContext, gpui_kit::Entity<NewsSection>) {
    open_root_window(cx, w, h, |window, cx| {
        let mut view = NewsSection::new_offline_for_test(window, cx);
        view.embedded = true;
        view
    })
}

#[gpui_kit::test]
fn updates_compact_back_and_unread_selection(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _guard = crate::ui_tests::write_settings_lock();
    let (mut vcx, view) = game_news(cx, 640., 640.);
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.news_state.last_visited_at = 1;
            news.seed_my_games_for_test(
                vec![
                    sample_entry("Orbit", 1, "first", "New routes", 100, NewsKind::News),
                    sample_entry("Seaside", 2, "second", "Fixes", 90, NewsKind::PatchNotes),
                ],
                cx,
            );
        })
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("news-feed-rail").is_some());
    assert!(vcx.debug_bounds("news-my-games-hero").is_none());
    click(&mut vcx, "news-unread-toggle");
    click(&mut vcx, "news-row-second");
    assert!(vcx.debug_bounds("news-my-games-hero").is_some());
    check_menu(&mut vcx, "news-reader-more");
    assert!(vcx.debug_bounds("news-my-games-hero").is_some());
    vcx.update(|_, cx| {
        let news = view.read(cx);
        assert_eq!(news.my_games.selected_gid.as_deref(), Some("second"));
        assert!(!news.news_state.is_update_unread(90, "second"));
        assert!(news.my_games.cached_filtered.contains(&1));
    });
    click(&mut vcx, "updates-back");
    assert!(vcx.debug_bounds("news-row-first").is_some());
    assert!(vcx.debug_bounds("news-row-second").is_none());
}

#[gpui_kit::test]
fn press_library_filter_and_sources(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 960., 600.);
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.select_subtab_offline_for_test(NewsSubTab::GamingNews, cx);
            let articles = (0..8)
                .map(|i| FeedArticle {
                    id: i.to_string(),
                    title: format!("Article {i}"),
                    source_name: "Magazine".into(),
                    summary: "An article with no cover".into(),
                    ..Default::default()
                })
                .collect();
            news.seed_gaming_news_for_test(articles, None, cx);
            news.gaming.library_matches.insert(
                "2".into(),
                (GameId::new(Runner::Steam, "42"), "Orbit".into()),
            );
        })
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("gaming-press-bento").is_some());
    check_menu(&mut vcx, "gaming-more-sources");
    check_menu(&mut vcx, "press-sort");
    check_menu(&mut vcx, "press-card-more");
    click(&mut vcx, "gaming-library-only");
    assert!(vcx.update(|_, cx| view.read(cx).gaming.library_only));
    assert!(vcx.debug_bounds("gaming-press-bento").is_none());
    assert!(vcx.debug_bounds("gaming-first-grid-row").is_some());
    click(&mut vcx, "gaming-source-pill-0");
    assert!(!vcx.update(|_, cx| view.read(cx).gaming.library_only));
    click(&mut vcx, "gaming-sources-btn");
    assert!(vcx.debug_bounds("gaming-add-custom").is_some());
    click(&mut vcx, "gaming-sources-close");
    assert!(vcx.debug_bounds("gaming-sources-panel").is_none());
    click(&mut vcx, "gaming-sources-btn");
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("gaming-sources-panel").is_none());
    assert!(vcx.debug_bounds("gaming-press-bento").is_some());
}

#[gpui_kit::test]
fn releases_search_ignores_selected_day_and_recovers_calendar(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 1280., 800.);
    let monday = monday_of_week(chrono::Local::now().date_naive());
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.select_subtab_offline_for_test(NewsSubTab::Releases, cx);
            let items = [(1, "Orbit", 0), (2, "Seaside", 8)]
                .into_iter()
                .map(|(appid, name, offset)| StoreReleaseItem {
                    appid,
                    name: name.into(),
                    linux: true,
                    genres: vec!["Strategy".into()],
                    release_date: Some(
                        (monday + Duration::days(offset))
                            .and_hms_opt(12, 0, 0)
                            .unwrap()
                            .and_utc()
                            .timestamp() as u64,
                    ),
                    ..Default::default()
                })
                .collect();
            news.seed_releases_for_test(
                ReleasesSnapshot {
                    coming_soon: items,
                    ..Default::default()
                },
                cx,
            );
        })
    });
    draw(&mut vcx);
    check_menu(&mut vcx, "releases-platform");
    check_menu(&mut vcx, "releases-genre-dropdown");
    click(&mut vcx, "releases-day-pill-0");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).releases.selected_day),
        Some(monday)
    );
    for (query, expected) in [("seaside", "release-cap-2"), ("", "releases-day-strip")] {
        vcx.update(|_, cx| {
            view.update(cx, |news, cx| {
                news.releases.query = query.into();
                cx.notify();
            })
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds(expected).is_some(), "{expected}");
        assert!(vcx.update(|_, cx| view.read(cx).releases.selected_day.is_none()));
    }
    click(&mut vcx, "releases-next-week");
    assert_eq!(vcx.update(|_, cx| view.read(cx).releases.week_offset), 1);
    click(&mut vcx, "releases-prev-week");
    assert_eq!(vcx.update(|_, cx| view.read(cx).releases.week_offset), 0);
}

#[gpui_kit::test]
fn updates_keep_controls_in_view_and_bound_prose(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 960., 600.);
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.seed_my_games_for_test(
                vec![sample_entry(
                    &"A long game title ".repeat(9),
                    1,
                    "update",
                    "Patch notes",
                    100,
                    NewsKind::PatchNotes,
                )],
                cx,
            );
        })
    });
    draw(&mut vcx);
    for name in ["news-scope-dropdown", "news-more-menu", "news-reader-more"] {
        check_menu(&mut vcx, name);
    }
    for (w, h) in [
        (960., 600.),
        (1280., 800.),
        (1920., 1080.),
        (2560., 1080.),
        (5120., 1440.),
    ] {
        vcx.simulate_resize(size(px(w), px(h)));
        draw(&mut vcx);
        for key in [
            "news-reader-more",
            "news-header-refresh",
            "news-more-menu",
            "news-reader-open-original",
            "news-feed-rail",
        ] {
            let rect = vcx
                .debug_bounds(key)
                .unwrap_or_else(|| panic!("missing {key} at {w}"));
            assert!(
                rect.left() >= px(-1.) && rect.right() <= px(w + 1.) && rect.top() < px(h),
                "{key} at {w}: {rect:?}"
            );
        }
        let rail = vcx.debug_bounds("news-feed-rail").unwrap();
        let hero = vcx.debug_bounds("news-my-games-hero").unwrap();
        let refresh = vcx.debug_bounds("news-header-refresh").unwrap();
        assert!(
            refresh.right() <= rail.right() + px(1.),
            "{w}: {refresh:?} {rail:?}"
        );
        assert!(
            hero.left() >= rail.right() - px(1.),
            "{w}: {hero:?} {rail:?}"
        );
        let col = vcx.debug_bounds("news-my-games-reader-column").unwrap();
        assert!(col.size.width <= px(901.), "{w}: {col:?}");
    }
}

#[gpui_kit::test]
fn mark_matching_read_changes_only_the_active_results(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let _guard = crate::ui_tests::write_settings_lock();
    let (mut vcx, view) = game_news(cx, 1280., 800.);
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.news_state.last_visited_at = 1;
            news.my_games.query = "orbit".into();
            news.seed_my_games_for_test(
                vec![
                    sample_entry("Orbit", 1, "matching", "Notes", 100, NewsKind::News),
                    sample_entry("Forest", 2, "outside", "Notes", 99, NewsKind::News),
                ],
                cx,
            );
        })
    });
    draw(&mut vcx);
    click(&mut vcx, "news-mark-all-read");
    vcx.update(|_, cx| {
        let state = &view.read(cx).news_state;
        assert!(!state.is_update_unread(100, "matching"));
        assert!(state.is_update_unread(99, "outside"));
    });
    assert!(vcx.debug_bounds("news-mark-all-read").is_none());
}

#[gpui_kit::test]
fn press_and_calendar_keep_actions_in_view(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 960., 600.);
    let monday = monday_of_week(chrono::Local::now().date_naive());
    let timestamp = monday.and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp() as u64;
    for tab in [NewsSubTab::GamingNews, NewsSubTab::Releases] {
        vcx.update(|_, cx| {
            view.update(cx, |news, cx| {
                news.select_subtab_offline_for_test(tab, cx);
                if tab == NewsSubTab::GamingNews {
                    news.seed_gaming_news_for_test(
                        (0..12)
                            .map(|i| FeedArticle {
                                id: i.to_string(),
                                title: "Very long title ".repeat(12),
                                source_name: "Source".repeat(15),
                                summary: "A story without artwork. ".repeat(10),
                                ..Default::default()
                            })
                            .collect(),
                        None,
                        cx,
                    );
                } else {
                    news.seed_releases_for_test(
                        ReleasesSnapshot {
                            coming_soon: (1..=9)
                                .map(|appid| StoreReleaseItem {
                                    appid,
                                    name: "Game with a long name ".repeat(6),
                                    linux: true,
                                    windows: true,
                                    macos: true,
                                    release_date: Some(timestamp),
                                    store_url: format!(
                                        "https://store.steampowered.com/app/{appid}/"
                                    ),
                                    genres: vec!["Adventure".into()],
                                    demo_appid: Some(19),
                                    ..Default::default()
                                })
                                .collect(),
                            ..Default::default()
                        },
                        cx,
                    );
                }
            })
        });
        for (w, h) in [
            (800., 540.),
            (960., 600.),
            (1280., 800.),
            (1920., 1080.),
            (2560., 1080.),
            (3440., 1440.),
            (5120., 1440.),
        ] {
            vcx.simulate_resize(size(px(w), px(h)));
            draw(&mut vcx);
            let keys: &[&str] = if tab == NewsSubTab::GamingNews {
                &[
                    "gaming-sources-btn",
                    "news-header-refresh",
                    "gaming-lead-story",
                    "gaming-press-bento",
                ]
            } else {
                &[
                    "releases-day-strip",
                    "releases-platform",
                    "releases-genre-dropdown",
                    "news-header-refresh",
                    "releases-highlights",
                ]
            };
            for &key in keys {
                let rect = vcx
                    .debug_bounds(key)
                    .unwrap_or_else(|| panic!("missing {key} at {w}"));
                assert!(
                    rect.left() >= px(-1.)
                        && rect.right() <= px(w + 1.)
                        && rect.top() < px(h)
                        && rect.size.width > px(0.),
                    "{key} at {w}: {rect:?}"
                );
            }
            if tab == NewsSubTab::GamingNews && w >= 1280. {
                click(&mut vcx, "gaming-sources-btn");
                let panel = vcx.debug_bounds("gaming-sources-panel").unwrap();
                let feed = vcx.debug_bounds("gaming-list-viewport").unwrap();
                assert!(
                    feed.right() <= panel.left() + px(1.) && panel.right() <= px(w + 1.),
                    "drawer overlaps cards at {w}"
                );
                click(&mut vcx, "gaming-sources-close");
            }
        }
    }
}

#[gpui_kit::test]
fn release_art_requests_start_near_the_viewport(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 1280., 800.);
    let date = monday_of_week(chrono::Local::now().date_naive())
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp() as u64;
    let items = (1..=100)
        .map(|appid| StoreReleaseItem {
            appid,
            name: format!("Release {appid}"),
            release_date: Some(date),
            ..Default::default()
        })
        .collect();
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.select_subtab_offline_for_test(NewsSubTab::Releases, cx);
            news.seed_releases_for_test(
                ReleasesSnapshot {
                    coming_soon: items,
                    ..Default::default()
                },
                cx,
            );
            news.releases
                .ensure_derived(chrono::Local::now().date_naive());
            news.releases.prime_first_row(4);
            assert_eq!(news.releases.visible_art.len(), 4);
            news.releases.visible_art.clear();
        })
    });
    draw(&mut vcx);
    draw(&mut vcx);
    let visible = vcx.update(|_, cx| view.read(cx).releases.visible_art.len());

    assert!(visible > 0 && visible < 30, "{visible}");
}

#[gpui_kit::test]
fn press_reader_focus_bounds_and_preferences(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 1280., 800.);
    let a = FeedArticle {
        id: "press1".into(),
        title: "Press story".into(),
        source_name: "Editor".into(),
        ..Default::default()
    };
    let content = irori_services_discover::ArticleContent {
        body_html: "<h2>Opening</h2><p>Story</p><h2>Details</h2><p>Text</p>".into(),
        image_url: None,
        used_reader_mode: true,
        is_summary: false,
    };
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.select_subtab_offline_for_test(NewsSubTab::GamingNews, cx);
            news.seed_gaming_news_for_test(vec![a.clone()], Some((a, content)), cx);
        })
    });
    for w in [800., 1280., 2560., 5120.] {
        vcx.simulate_resize(size(px(w), px(800.)));
        draw(&mut vcx);
        let panel = vcx.debug_bounds("gaming-reader-panel").unwrap();
        let column = vcx.debug_bounds("gaming-reader-column").unwrap();
        assert!(panel.size.width > px(w * 0.85));
        assert!(column.size.width <= px(901.));
    }
    click(&mut vcx, "press-focus");
    vcx.update(|_, cx| {
        view.update(cx, |news, _| {
            assert!(news.gaming.focus_mode);
            std::sync::Arc::make_mut(&mut news.gaming.prefs).latest = true;
            news.gaming.clear_cached_state();
            assert!(news.gaming.prefs.latest);
        })
    });
}

#[gpui_kit::test]
fn press_gallery_opens_original_and_closes_on_escape(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 1280., 800.);
    let paths = irori_core::Paths::get();
    let dir = paths.images_dir().join("thumbs");
    std::fs::create_dir_all(&dir).unwrap();
    let mut body_html = String::from("<p>Gallery</p>");
    for i in 0..2 {
        let url = format!("https://media.invalid/offline-{i}.jpg");
        let digest = irori_core::paths::art_digest(&url);
        let image = image::RgbImage::from_pixel(256, 144, image::Rgb([35, 60, 100]));
        let original = paths.art_original(&url);
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        image
            .save_with_format(original, image::ImageFormat::Jpeg)
            .unwrap();
        for width in [960, 1920] {
            image
                .save(dir.join(format!("{digest}-{width}.jpg")))
                .unwrap();
        }
        body_html.push_str(&format!(r#"<img src="{url}">"#));
    }
    let a = FeedArticle {
        id: "photo".into(),
        title: "Images".into(),
        source_name: "Fixture".into(),
        ..Default::default()
    };
    let content = irori_services_discover::ArticleContent {
        body_html,
        image_url: None,
        used_reader_mode: true,
        is_summary: false,
    };
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.select_subtab_offline_for_test(NewsSubTab::GamingNews, cx);
            news.seed_gaming_news_for_test(vec![a.clone()], Some((a, content)), cx);
        })
    });
    // `ArtStore::get` resolves cached thumbnails asynchronously on a background
    // thread (zero UI-thread disk I/O); poll briefly until the gallery renders.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        draw(&mut vcx);
        if vcx.debug_bounds("news-gallery-0").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for news-gallery-0 after async ArtStore load"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(&mut vcx, "news-gallery-0");
    assert!(vcx.debug_bounds("news-viewer").is_some());
    vcx.simulate_resize(size(px(2047.95), px(981.95)));
    let frame = vcx.update(|window, cx| {
        window.set_client_inset(px(20.));
        window.set_scale_factor(1.25);
        window.draw(cx).clear(cx);
        irori_ui::style::visible_bounds(window)
    });
    let viewer = vcx.debug_bounds("news-viewer").unwrap();
    assert_eq!(viewer.origin, frame.origin);
    assert!(viewer.bottom() <= frame.bottom() && viewer.right() <= frame.right());
    vcx.simulate_keystrokes("right");
    draw(&mut vcx);
    let before = vcx.debug_bounds("viewer-active").unwrap();
    click(&mut vcx, "viewer-zoom-in");
    draw(&mut vcx);
    let after = vcx.debug_bounds("viewer-active").unwrap();
    assert!(after.size.width > before.size.width, "{before:?} {after:?}");
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("news-viewer").is_none());
}

#[gpui_kit::test]
fn press_index_tracks_scroll_and_stays_in_view(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 1440., 800.);
    let a = FeedArticle {
        id: "scroll-test".into(),
        title: "Guide".into(),
        ..Default::default()
    };
    let content = irori_services_discover::ArticleContent {
        body_html: (0..16)
            .map(|n| {
                format!(
                    "<h2>Section {n}</h2>{}",
                    "<p>Body text for scrolling.</p>".repeat(30)
                )
            })
            .collect(),
        image_url: None,
        used_reader_mode: true,
        is_summary: false,
    };
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.select_subtab_offline_for_test(NewsSubTab::GamingNews, cx);
            news.seed_gaming_news_for_test(vec![a.clone()], Some((a, content)), cx);
        })
    });
    draw(&mut vcx);
    let (scroll, mut anchors) = vcx.update(|_, cx| {
        let news = view.read(cx);
        let anchors = news
            .gaming
            .heading_offsets
            .borrow()
            .clone()
            .into_iter()
            .collect::<Vec<_>>();
        (news.gaming_reader_scroll.clone(), anchors)
    });
    anchors.sort_by_key(|(idx, _)| *idx);
    assert_eq!(anchors.len(), 16);
    for i in [1, 14, 1] {
        let (idx, top) = anchors[i];
        scroll.set_offset(gpui_kit::point(px(0.), -top));
        draw(&mut vcx);
        let card = vcx.debug_bounds("news-toc").unwrap();
        assert!(
            (card.top() - scroll.bounds().top() - px(16.)).abs() < px(3.),
            "{card:?} vs {:?}",
            scroll.bounds()
        );
        assert_eq!(
            vcx.update(|_, cx| view.read(cx).gaming.active_heading),
            Some(idx)
        );
        let row = vcx
            .debug_bounds(if i == 14 {
                "news-toc-item-14"
            } else {
                "news-toc-item-1"
            })
            .unwrap();
        assert!(
            row.top() >= card.top() && row.bottom() <= card.bottom(),
            "{row:?} outside {card:?}"
        );
    }
    click(&mut vcx, "news-toc-item-2");
    assert!((-scroll.offset().y - anchors[2].1 + px(16.)).abs() < px(3.));
    scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("news-toc").unwrap().top() > scroll.bounds().top() + px(40.));
}

#[gpui_kit::test]
fn earlier_posts_expand_and_collapse(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, view) = game_news(cx, 1440., 800.);
    vcx.update(|_, cx| {
        view.update(cx, |news, cx| {
            news.seed_my_games_for_test(
                vec![
                    sample_entry("Orbit", 1, "recent", "Patch 2", 100, NewsKind::PatchNotes),
                    sample_entry("Orbit", 1, "previous", "Patch 1", 90, NewsKind::PatchNotes),
                ],
                cx,
            );
        })
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("news-row-previous").is_none());
    click(&mut vcx, "news-earlier-toggle");
    assert!(vcx.debug_bounds("news-row-previous").is_some());
    click(&mut vcx, "news-earlier-toggle");
    assert!(vcx.debug_bounds("news-row-previous").is_none());
}
