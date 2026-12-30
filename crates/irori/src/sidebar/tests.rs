//! Unit and GPUI window tests for the sidebar: route collapsing, collapsed
//! pinned collections and recent games, and drag-and-drop collection pinning.

use std::time::{Duration, Instant};

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, px, rems, size,
};
use irori_core::{GameId, Runner};
use irori_services::{CategoryLook, CategoryRef, Match, Rule, SmartCategory};
use irori_ui::models::models;
use irori_ui::nav::{Route, navigator};

use super::{
    COLLAPSED_REM, RecentGames, SavedViewsNav, WIDTH_REM, can_drop_to_pin, drop_game_overlay,
    drop_tab_overlay, on_drop_game_to_pin, on_drop_tab_to_pin, route_has_inner_nav,
};
use crate::shell::title_bar_tests;

#[test]
fn routes_with_inner_nav_collapse_outer_sidebar() {
    assert!(route_has_inner_nav(&Route::Settings("general".into())));
    assert!(route_has_inner_nav(&Route::GameSettings(
        GameId::new(Runner::Steam, "620"),
        "launch".into(),
    )));
    assert!(route_has_inner_nav(&Route::WineManager));
    assert!(route_has_inner_nav(&Route::Emulators));
    assert!(!route_has_inner_nav(&Route::Stores));
    assert!(!route_has_inner_nav(&Route::Library));
    assert!(!route_has_inner_nav(&Route::Stats));
    assert!(!route_has_inner_nav(&Route::Downloads));
}

#[cfg(feature = "feature-stats")]
#[test]
fn collapsed_stats_shortcut_matches_go_stats_binding() {
    let expected = if cfg!(target_os = "macos") {
        "⌘6"
    } else {
        "Ctrl+6"
    };
    assert_eq!(
        super::route_shortcut(&Route::Stats),
        Some(expected),
        "Route::Stats tooltip shortcut must match Ctrl+6 / ⌘6 in actions.rs"
    );
}

struct SidebarHarness {
    collapsed: bool,
    saved_views: Entity<SavedViewsNav>,
    recent: Entity<RecentGames>,
    library: Option<Entity<irori_library::LibraryView>>,
}

impl Render for SidebarHarness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.collapsed;
        let has_pinned_views = !self.saved_views.read(cx).is_empty();
        self.saved_views
            .update(cx, |v, _| v.set_collapsed(collapsed));
        self.recent
            .update(cx, |r, _| r.set_layout(collapsed, has_pinned_views));
        h_flex()
            .size_full()
            .child(
                v_flex()
                    .id("main-sidebar")
                    .debug_selector(|| "main-sidebar".into())
                    .group("main-sidebar")
                    .relative()
                    .h_full()
                    .w(rems(if collapsed { COLLAPSED_REM } else { WIDTH_REM }))
                    .flex_shrink_0()
                    .px_2p5()
                    .py_3()
                    .gap_1()
                    .can_drop(can_drop_to_pin)
                    .on_drop(on_drop_tab_to_pin)
                    .on_drop(on_drop_game_to_pin)
                    .child(
                        gpui_kit::div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                v_flex()
                                    .id("sidebar-scroll")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .child(self.saved_views.clone())
                                    .child(
                                        v_flex()
                                            .relative()
                                            .flex_1()
                                            .min_h(rems(3.5))
                                            .child(self.recent.clone())
                                            .child(drop_game_overlay(collapsed, cx)),
                                    ),
                            )
                            .child(drop_tab_overlay(collapsed, cx)),
                    ),
            )
            .children(self.library.clone())
    }
}

fn wait_until(deadline: Instant, msg: &str, mut cond: impl FnMut() -> bool) {
    while !cond() {
        assert!(Instant::now() < deadline, "{msg}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn reset_sidebar_test_state(backend: &irori_services::Backend, cx: &mut TestAppContext) {
    backend.userdata.update(None, |u| {
        u.categories.clear();
        u.category_looks.clear();
        u.smart_categories.clear();
        u.pinned_games.clear();
        u.favourites.clear();
        u.recent.clear();
        u.recent_dismissed.clear();
    });
    cx.update(|cx| {
        irori_library::saved_views(cx).update(cx, |m, cx| {
            m.update(
                |v| {
                    v.pinned_presets.clear();
                    v.pinned_sidebar_order.clear();
                    v.tab_order.clear();
                    v.hidden_tabs.clear();
                    v.active_tab = None;
                },
                cx,
            );
        });
    });
}

#[gpui_kit::test]
fn collapsed_sidebar_renders_pinned_collections_and_recent_games(cx: &mut TestAppContext) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let game_id = title_bar_tests::add_titled_game(cx, &backend, &store, "Collapsed Rail Game");
    let game_key = game_id.key();

    backend.userdata.create_category("Manual Pin");
    backend.userdata.set_category_look(
        &CategoryRef::Manual("Manual Pin".into()),
        CategoryLook {
            pinned: true,
            colour: Some("blue".into()),
            icon: Some("flame".into()),
            ..Default::default()
        },
    );
    let mut smart = SmartCategory::new(
        "Smart Pin",
        Match::All,
        vec![Rule::Installed { installed: true }],
        vec![],
    );
    smart.look.pinned = true;
    backend
        .userdata
        .save_smart_category(Some("collapsed-smart-pin"), smart);
    backend.userdata.update(Some(&game_id), |u| {
        u.recent = vec![game_key.clone()];
    });
    backend
        .settings
        .update_app(|s| s.ui.sidebar_recent_games = true);

    cx.update(|cx| {
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });

    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(480.), px(640.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    cx.new(|_| SidebarHarness {
                        collapsed: true,
                        saved_views,
                        recent,
                        library: None,
                    })
                },
            )
        })
        .expect("collapsed sidebar window opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    let recent_sel: &'static str = Box::leak(format!("recent:{game_key}").into_boxed_str());
    let (sidebar_bounds, manual_bounds, smart_bounds, recent_bounds) = {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        (
            vcx.debug_bounds("main-sidebar").expect("sidebar bounds"),
            vcx.debug_bounds("pinned-category:Manual Pin")
                .expect("pinned manual collection visible in collapsed sidebar"),
            vcx.debug_bounds("pinned-smart-category:collapsed-smart-pin")
                .expect("pinned smart collection visible in collapsed sidebar"),
            vcx.debug_bounds(recent_sel)
                .expect("recent game thumbnail visible in collapsed sidebar"),
        )
    };
    assert!(manual_bounds.right() <= sidebar_bounds.right() + px(1.));
    assert!(smart_bounds.right() <= sidebar_bounds.right() + px(1.));
    assert!(recent_bounds.right() <= sidebar_bounds.right() + px(1.));
    assert!(manual_bounds.top() < recent_bounds.top());

    // Clicking the recent thumbnail navigates to the game page.
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.simulate_click(recent_bounds.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
    }
    cx.update(|cx| {
        assert_eq!(*navigator(cx).read(cx).current(), Route::Game(game_id));
    });

    // Hiding recent games in settings hides them in the collapsed sidebar too.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            std::sync::Arc::make_mut(&mut s.app).ui.sidebar_recent_games = false;
            cx.notify();
        });
    });
    redraw(cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds(recent_sel).is_none());
        assert!(vcx.debug_bounds("pinned-category:Manual Pin").is_some());
    }
}

#[gpui_kit::test]
fn dragging_collection_tab_onto_sidebar_pins_it_in_expanded_and_collapsed_modes(
    cx: &mut TestAppContext,
) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let _ = title_bar_tests::add_titled_game(cx, &backend, &store, "Drag Target Game");

    let smart_a = backend.userdata.save_smart_category(
        Some("drag-smart-a"),
        SmartCategory::new(
            "Drag Smart A",
            Match::All,
            vec![Rule::Installed { installed: true }],
            vec![],
        ),
    );
    let smart_b = backend.userdata.save_smart_category(
        Some("drag-smart-b"),
        SmartCategory::new(
            "Drag Smart B",
            Match::All,
            vec![Rule::Installed { installed: true }],
            vec![],
        ),
    );
    backend.settings.update_app(|s| {
        s.ui.library_quick_controls = true;
    });

    cx.update(|cx| {
        irori_library::init(cx);
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });

    let (handle, harness) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    let library = cx.new(|cx| irori_library::LibraryView::new(window, cx));
                    cx.new(|_| SidebarHarness {
                        collapsed: false,
                        saved_views,
                        recent,
                        library: Some(library),
                    })
                },
            )
        })
        .expect("drag harness window opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    let drag_to_sidebar = |tab_selector: &'static str, cx: &mut TestAppContext| {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let tab = vcx
            .debug_bounds(tab_selector)
            .unwrap_or_else(|| panic!("tab {tab_selector} should be visible"));
        let rail = vcx
            .debug_bounds("main-sidebar")
            .expect("sidebar should be visible");
        let start = tab.center();
        let end = rail.center();
        let mods = gpui_kit::Modifiers::default();
        vcx.simulate_mouse_down(start, MouseButton::Left, mods);
        vcx.simulate_mouse_move(
            gpui_kit::point(start.x - px(12.), start.y),
            Some(MouseButton::Left),
            mods,
        );
        vcx.simulate_mouse_move(end, Some(MouseButton::Left), mods);
        vcx.simulate_mouse_up(end, MouseButton::Left, mods);
        vcx.run_until_parked();
    };

    // Dragging a built-in preset tab (`Installed`) onto the sidebar pins it too.
    drag_to_sidebar("chip-installed", cx);
    redraw(cx);
    cx.update(|cx| {
        assert!(irori_library::is_sidebar_pinned(
            &irori_library::SidebarPin::Installed,
            cx
        ));
    });
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("pinned-preset:installed").is_some());
    }

    // Dragging an unpinned smart collection onto the expanded sidebar pins it.
    drag_to_sidebar("collection-tab:drag-smart-a", cx);
    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dropping collection on expanded sidebar should persist pinned = true",
        || {
            backend
                .userdata
                .snapshot()
                .category_look(&CategoryRef::Smart(smart_a.clone()))
                .pinned
        },
    );

    // Collapse the sidebar and drag both a preset (`All`) and a collection onto it.
    cx.update(|cx| {
        harness.update(cx, |h, cx| {
            h.collapsed = true;
            cx.notify();
        });
    });
    redraw(cx);

    drag_to_sidebar("chip-all", cx);
    redraw(cx);
    cx.update(|cx| {
        assert!(irori_library::is_sidebar_pinned(
            &irori_library::SidebarPin::All,
            cx
        ));
    });
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("pinned-preset:all").is_some());
    }

    drag_to_sidebar("collection-tab:drag-smart-b", cx);
    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dropping collection on collapsed sidebar should persist pinned = true",
        || {
            backend
                .userdata
                .snapshot()
                .category_look(&CategoryRef::Smart(smart_b.clone()))
                .pinned
        },
    );
}

#[gpui_kit::test]
fn dragging_game_card_onto_sidebar_pins_it_and_survives_hiding_recent(cx: &mut TestAppContext) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let game_id = title_bar_tests::add_titled_game(cx, &backend, &store, "Pinned Card Game");
    let game_key = game_id.key();
    backend.settings.update_app(|s| {
        s.ui.library_layout = irori_settings_schema::settings::LibraryLayout::Grid;
        s.ui.sidebar_recent_games = false;
    });

    cx.update(|cx| {
        irori_library::init(cx);
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });

    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    let library = cx.new(|cx| irori_library::LibraryView::new(window, cx));
                    cx.new(|_| SidebarHarness {
                        collapsed: true,
                        saved_views,
                        recent,
                        library: Some(library),
                    })
                },
            )
        })
        .expect("game drag harness opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    let tile_sel: &'static str = Box::leak(format!("tile:{game_key}").into_boxed_str());
    let sidebar_sel: &'static str = Box::leak(format!("recent:{game_key}").into_boxed_str());
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let tile = vcx.debug_bounds(tile_sel).expect("game tile visible");
        let rail = vcx.debug_bounds("main-sidebar").expect("sidebar visible");
        let start = tile.center();
        let end = rail.center();
        let mods = gpui_kit::Modifiers::default();
        vcx.simulate_mouse_down(start, MouseButton::Left, mods);
        vcx.simulate_mouse_move(
            gpui_kit::point(start.x - px(16.), start.y),
            Some(MouseButton::Left),
            mods,
        );
        vcx.simulate_mouse_move(end, Some(MouseButton::Left), mods);
        vcx.simulate_mouse_up(end, MouseButton::Left, mods);
        vcx.run_until_parked();
    }

    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dropping game tile onto collapsed sidebar should persist pinned_games",
        || backend.userdata.snapshot().pinned_games.contains(&game_key),
    );

    cx.update(|cx| {
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });
    redraw(cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(
            vcx.debug_bounds(sidebar_sel).is_some(),
            "pinned game remains visible in collapsed sidebar even when Recent is hidden"
        );
    }
}

#[gpui_kit::test]
fn dragging_game_card_onto_collection_tab_and_pinned_sidebar_collection_adds_game(
    cx: &mut TestAppContext,
) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let game_id = title_bar_tests::add_titled_game(cx, &backend, &store, "Collection Drop Game");
    let game_key = game_id.key();

    backend.userdata.create_category("Pinned Manual Drop");
    backend.userdata.set_category_look(
        &CategoryRef::Manual("Pinned Manual Drop".into()),
        CategoryLook {
            pinned: true,
            ..Default::default()
        },
    );
    let smart_id = backend.userdata.save_smart_category(
        Some("drop-smart-target"),
        SmartCategory::new(
            "Drop Smart Target",
            Match::All,
            vec![Rule::Favourite {}],
            vec![],
        ),
    );
    backend.settings.update_app(|s| {
        s.ui.library_layout = irori_settings_schema::settings::LibraryLayout::Grid;
        s.ui.library_quick_controls = true;
    });

    cx.update(|cx| {
        irori_library::init(cx);
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });

    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    let library = cx.new(|cx| irori_library::LibraryView::new(window, cx));
                    cx.new(|_| SidebarHarness {
                        collapsed: false,
                        saved_views,
                        recent,
                        library: Some(library),
                    })
                },
            )
        })
        .expect("collection drop harness opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    let tile_sel: &'static str = Box::leak(format!("tile:{game_key}").into_boxed_str());
    let drag_game_to = |target_sel: &'static str, cx: &mut TestAppContext| {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let tile = vcx.debug_bounds(tile_sel).expect("game tile visible");
        let target = vcx
            .debug_bounds(target_sel)
            .unwrap_or_else(|| panic!("target {target_sel} should be visible"));
        let start = tile.center();
        let end = target.center();
        let mods = gpui_kit::Modifiers::default();
        vcx.simulate_mouse_down(start, MouseButton::Left, mods);
        vcx.simulate_mouse_move(
            gpui_kit::point(start.x - px(16.), start.y),
            Some(MouseButton::Left),
            mods,
        );
        vcx.simulate_mouse_move(end, Some(MouseButton::Left), mods);
        vcx.simulate_mouse_up(end, MouseButton::Left, mods);
        vcx.run_until_parked();
    };

    // Drop game onto a pinned manual collection row in the sidebar: adds to collection, does NOT pin game.
    drag_game_to("pinned-category:Pinned Manual Drop", cx);
    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dropping game onto pinned sidebar collection should add game to that collection",
        || {
            backend
                .userdata
                .snapshot()
                .categories
                .get("Pinned Manual Drop")
                .is_some_and(|set| set.contains(&game_key))
        },
    );
    assert!(
        !backend.userdata.snapshot().pinned_games.contains(&game_key),
        "dropping onto a pinned collection must not also pin the game to the sidebar"
    );

    // Drop game onto a smart collection tab in the Library tab strip.
    drag_game_to("collection-tab:drop-smart-target", cx);
    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dropping game onto smart collection tab should include game in smart collection",
        || {
            backend
                .userdata
                .snapshot()
                .smart_categories
                .get(&smart_id)
                .is_some_and(|c| c.included_games.contains(&game_key))
        },
    );

    // Drop game onto the Favorites preset tab in the Library tab strip.
    drag_game_to("chip-favourites", cx);
    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dropping game onto Favorites tab should mark game as favourite",
        || backend.userdata.snapshot().favourites.contains(&game_key),
    );
}

#[gpui_kit::test]
fn dragged_game_pill_tracks_cursor_and_drops_onto_manual_tab_with_continue_row(
    cx: &mut TestAppContext,
) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let game_id = title_bar_tests::add_titled_game(cx, &backend, &store, "Offset Check Game");
    let game_key = game_id.key();

    // Put the game in recent so the top "Continue playing" row mounts (`toolbar_in_list == true`).
    backend.userdata.update(Some(&game_id), |u| {
        u.recent = vec![game_key.clone()];
    });
    backend.userdata.create_category("Manual Drop Tab");
    backend.settings.update_app(|s| {
        s.ui.library_layout = irori_settings_schema::settings::LibraryLayout::Grid;
        s.ui.library_quick_controls = true;
    });

    cx.update(|cx| {
        irori_library::init(cx);
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });

    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    let library = cx.new(|cx| irori_library::LibraryView::new(window, cx));
                    cx.new(|_| SidebarHarness {
                        collapsed: false,
                        saved_views,
                        recent,
                        library: Some(library),
                    })
                },
            )
        })
        .expect("drag offset harness opens");

    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .expect("draw");

    let tile_sel: &'static str = Box::leak(format!("tile:{game_key}").into_boxed_str());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let tile = vcx.debug_bounds(tile_sel).expect("game tile visible");
    let manual_tab = vcx
        .debug_bounds("manual-collection-tab:Manual Drop Tab")
        .expect("manual collection tab visible when Continue playing row is shown");

    // Grab near the bottom-right of the tile so cursor_offset is large (~150x200px).
    let grab = gpui_kit::point(tile.right() - px(12.), tile.bottom() - px(12.));
    let mid = gpui_kit::point(grab.x + px(30.), grab.y - px(20.));
    let mods = gpui_kit::Modifiers::default();
    vcx.simulate_mouse_down(grab, MouseButton::Left, mods);
    vcx.simulate_mouse_move(mid, Some(MouseButton::Left), mods);
    let _ = vcx.refresh();
    let pill = vcx
        .debug_bounds("dragged-game-pill")
        .expect("dragged game pill rendered during active drag");
    let dx = (pill.origin.x - (mid.x + px(12.))).abs();
    let dy = (pill.origin.y - (mid.y - px(12.))).abs();
    assert!(
        dx <= px(2.) && dy <= px(2.),
        "dragged pill origin {:?} should sit at cursor {:?} + (12, -12), got delta ({dx:?}, {dy:?})",
        pill.origin,
        mid
    );

    // Finish the drag onto the manual collection tab in the floating list toolbar.
    let target = manual_tab.center();
    vcx.simulate_mouse_move(target, Some(MouseButton::Left), mods);
    vcx.simulate_mouse_up(target, MouseButton::Left, mods);
    vcx.run_until_parked();
    drop(vcx);

    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dropping game onto manual collection tab with Continue playing visible should add game",
        || {
            backend
                .userdata
                .snapshot()
                .categories
                .get("Manual Drop Tab")
                .is_some_and(|set| set.contains(&game_key))
        },
    );
}

#[gpui_kit::test]
fn dragging_pinned_sidebar_items_reorders_presets_and_collections_in_both_modes(
    cx: &mut TestAppContext,
) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let _ = title_bar_tests::add_titled_game(cx, &backend, &store, "Reorder Pin Game");

    backend.userdata.create_category("Alpha Pin");
    backend.userdata.set_category_look(
        &CategoryRef::Manual("Alpha Pin".into()),
        CategoryLook {
            pinned: true,
            ..Default::default()
        },
    );
    let mut smart = SmartCategory::new(
        "Beta Smart",
        Match::All,
        vec![Rule::Installed { installed: true }],
        vec![],
    );
    smart.look = CategoryLook {
        pinned: true,
        ..Default::default()
    };
    let smart_id = backend
        .userdata
        .save_smart_category(Some("reorder-smart-beta"), smart);

    cx.update(|cx| {
        irori_library::init(cx);
        irori_library::set_sidebar_pinned(&irori_library::SidebarPin::Installed, true, cx);
        irori_library::set_sidebar_pinned(&irori_library::SidebarPin::Favorites, true, cx);
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });

    let (handle, harness) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    cx.new(|_| SidebarHarness {
                        collapsed: false,
                        saved_views,
                        recent,
                        library: None,
                    })
                },
            )
        })
        .expect("pin reorder harness opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    let smart_sel: &'static str =
        Box::leak(format!("pinned-smart-category:{smart_id}").into_boxed_str());
    let drag_between = |from_sel: &'static str, to_sel: &'static str, cx: &mut TestAppContext| {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let from = vcx
            .debug_bounds(from_sel)
            .unwrap_or_else(|| panic!("source {from_sel} visible"));
        let to = vcx
            .debug_bounds(to_sel)
            .unwrap_or_else(|| panic!("target {to_sel} visible"));
        let start = from.center();
        let end = to.center();
        let mods = gpui_kit::Modifiers::default();
        vcx.simulate_mouse_down(start, MouseButton::Left, mods);
        vcx.simulate_mouse_move(
            gpui_kit::point(start.x, start.y - px(10.)),
            Some(MouseButton::Left),
            mods,
        );
        vcx.simulate_mouse_move(end, Some(MouseButton::Left), mods);
        vcx.simulate_mouse_up(end, MouseButton::Left, mods);
        vcx.run_until_parked();
    };
    let y_of = |sel: &'static str, cx: &mut TestAppContext| {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} visible"))
            .origin
            .y
    };

    // Default order: Installed < Favorites < Alpha Pin < Beta Smart.
    assert!(y_of("pinned-preset:installed", cx) < y_of("pinned-preset:favorites", cx));
    assert!(y_of("pinned-preset:favorites", cx) < y_of("pinned-category:Alpha Pin", cx));
    assert!(y_of("pinned-category:Alpha Pin", cx) < y_of(smart_sel, cx));

    // Drag Beta Smart onto Installed in expanded mode -> Beta Smart moves to the top.
    drag_between(smart_sel, "pinned-preset:installed", cx);
    redraw(cx);
    assert!(
        y_of(smart_sel, cx) < y_of("pinned-preset:installed", cx),
        "dragging smart collection onto Installed should place it first"
    );

    // Collapse the sidebar and drag Alpha Pin onto Beta Smart -> Alpha Pin moves to the top.
    cx.update(|cx| {
        harness.update(cx, |h, cx| {
            h.collapsed = true;
            cx.notify();
        });
    });
    redraw(cx);
    drag_between("pinned-category:Alpha Pin", smart_sel, cx);
    redraw(cx);
    assert!(
        y_of("pinned-category:Alpha Pin", cx) < y_of(smart_sel, cx),
        "dragging manual collection to top in collapsed mode should update order"
    );
}

#[gpui_kit::test]
fn dragging_pinned_games_in_sidebar_reorders_them_and_ignores_recent_rows(cx: &mut TestAppContext) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let game_a = title_bar_tests::add_titled_game(cx, &backend, &store, "Pinned Alpha");
    let game_b = title_bar_tests::add_titled_game(cx, &backend, &store, "Pinned Beta");
    let game_c = title_bar_tests::add_titled_game(cx, &backend, &store, "Pinned Gamma");
    let game_d = title_bar_tests::add_titled_game(cx, &backend, &store, "Recent Delta");
    let (ka, kb, kc, kd) = (game_a.key(), game_b.key(), game_c.key(), game_d.key());

    backend.settings.update_app(|s| {
        s.ui.sidebar_recent_games = true;
    });
    backend.userdata.update(None, |u| {
        u.pinned_games = vec![ka.clone(), kb.clone(), kc.clone()];
        u.recent = vec![kd.clone()];
    });

    let sync_user = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let user = backend.userdata.snapshot();
            let lib = models(cx).library.clone();
            lib.update(cx, |m, cx| {
                m.user = user;
                cx.notify();
            });
        });
    };
    sync_user(cx);

    let (handle, harness) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(720.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    cx.new(|_| SidebarHarness {
                        collapsed: false,
                        saved_views,
                        recent,
                        library: None,
                    })
                },
            )
        })
        .expect("pinned games reorder harness opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    let sel_a: &'static str = Box::leak(format!("recent:{ka}").into_boxed_str());
    let sel_b: &'static str = Box::leak(format!("recent:{kb}").into_boxed_str());
    let sel_c: &'static str = Box::leak(format!("recent:{kc}").into_boxed_str());
    let sel_d: &'static str = Box::leak(format!("recent:{kd}").into_boxed_str());

    let drag_between = |from_sel: &'static str, to_sel: &'static str, cx: &mut TestAppContext| {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let from = vcx
            .debug_bounds(from_sel)
            .unwrap_or_else(|| panic!("source {from_sel} visible"));
        let to = vcx
            .debug_bounds(to_sel)
            .unwrap_or_else(|| panic!("target {to_sel} visible"));
        let start = from.center();
        let end = to.center();
        let mods = gpui_kit::Modifiers::default();
        vcx.simulate_mouse_down(start, MouseButton::Left, mods);
        vcx.simulate_mouse_move(
            gpui_kit::point(start.x, start.y - px(10.)),
            Some(MouseButton::Left),
            mods,
        );
        vcx.simulate_mouse_move(end, Some(MouseButton::Left), mods);
        vcx.simulate_mouse_up(end, MouseButton::Left, mods);
        vcx.run_until_parked();
    };
    let y_of = |sel: &'static str, cx: &mut TestAppContext| {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} visible"))
            .origin
            .y
    };

    assert!(y_of(sel_a, cx) < y_of(sel_b, cx));
    assert!(y_of(sel_b, cx) < y_of(sel_c, cx));
    assert!(y_of(sel_c, cx) < y_of(sel_d, cx));

    // Drag Pin C onto Pin A in expanded mode -> [C, A, B].
    drag_between(sel_c, sel_a, cx);
    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dragging Pin C onto Pin A should persist [C, A, B]",
        || backend.userdata.snapshot().pinned_games == vec![kc.clone(), ka.clone(), kb.clone()],
    );
    sync_user(cx);
    redraw(cx);
    assert!(y_of(sel_c, cx) < y_of(sel_a, cx));
    assert!(y_of(sel_a, cx) < y_of(sel_b, cx));

    // Dragging Pin C onto unpinned Recent D must be ignored.
    drag_between(sel_c, sel_d, cx);
    cx.run_until_parked();
    assert_eq!(
        backend.userdata.snapshot().pinned_games,
        vec![kc.clone(), ka.clone(), kb.clone()]
    );

    // Collapse the sidebar and drag Pin B onto Pin C -> [B, C, A].
    cx.update(|cx| {
        harness.update(cx, |h, cx| {
            h.collapsed = true;
            cx.notify();
        });
    });
    redraw(cx);
    drag_between(sel_b, sel_c, cx);
    wait_until(
        Instant::now() + Duration::from_secs(5),
        "dragging Pin B onto Pin C in collapsed mode should persist [B, C, A]",
        || backend.userdata.snapshot().pinned_games == vec![kb.clone(), kc.clone(), ka.clone()],
    );
    sync_user(cx);
    redraw(cx);
    assert!(y_of(sel_b, cx) < y_of(sel_c, cx));
    assert!(y_of(sel_c, cx) < y_of(sel_a, cx));
}

struct StubAddonView(&'static str);

impl Render for StubAddonView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let sel = self.0;
        gpui_kit::div()
            .id(sel)
            .debug_selector(move || sel.into())
            .size_full()
    }
}

#[gpui_kit::test]
fn shell_mounts_capped_addon_sidebar_pages_and_conditional_trial_bar(cx: &mut TestAppContext) {
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let _tour_lock = title_bar_tests::lock_tour_test();
    let (_backend, _store) = title_bar_tests::start(cx);
    let show_trial = Arc::new(AtomicBool::new(false));
    let show_trial_hook = show_trial.clone();

    cx.update(|cx| {
        irori_manage::init(cx);
        irori_downloads::init(cx);
        irori_onboarding::init(cx);
        irori_settings::init(cx);
        irori_library::init(cx);
        #[cfg(feature = "feature-stats")]
        irori_stats::init();
        let mut hooks = cx
            .try_global::<irori_ui::hooks::Hooks>()
            .cloned()
            .unwrap_or_default();
        hooks.addons.sidebar_pages = Some(Arc::new(|_| {
            (0..8)
                .map(|i| irori_ui::hooks::AddonSidebarEntry {
                    ext_id: format!("ext-{i}"),
                    title: format!("Addon {i}").into(),
                    render_page: Rc::new(move |_, cx| {
                        let sel: &'static str =
                            Box::leak(format!("stub-addon-page-{i}").into_boxed_str());
                        cx.new(|_| StubAddonView(sel)).into()
                    }),
                })
                .collect()
        }));
        hooks.addons.trial_bar_view = Some(Arc::new(move |_, cx| {
            show_trial_hook
                .load(Ordering::Relaxed)
                .then(|| cx.new(|_| StubAddonView("stub-trial-bar")).into())
        }));
        irori_ui::hooks::install(hooks, cx);
        super::clear_active_addon_page(cx);
        navigator(cx).update(cx, |n, cx| n.replace(Route::Library, cx));
    });

    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| crate::shell::AppShell::new(window, cx)),
            )
        })
        .expect("shell window opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    // 1. Sidebar caps declarative pages at MAX_ADDON_SIDEBAR_PAGES (6) and mounts no TrialBar when inactive.
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        for i in 0..super::MAX_ADDON_SIDEBAR_PAGES {
            let sel: &'static str = Box::leak(format!("nav-addon-ext-{i}").into_boxed_str());
            assert!(
                vcx.debug_bounds(sel).is_some(),
                "expected {sel} within cap {}",
                super::MAX_ADDON_SIDEBAR_PAGES
            );
        }
        assert!(
            vcx.debug_bounds("nav-addon-ext-6").is_none(),
            "entries beyond MAX_ADDON_SIDEBAR_PAGES must be capped"
        );
        assert!(vcx.debug_bounds("stub-trial-bar").is_none());

        // 2. Clicking an addon sidebar page activates and renders it.
        let btn = vcx
            .debug_bounds("nav-addon-ext-1")
            .expect("nav-addon-ext-1 bounds");
        vcx.simulate_click(btn.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
    }
    redraw(cx);
    assert_eq!(cx.read(super::active_addon_page).as_deref(), Some("ext-1"));
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("stub-addon-page-1").is_some());
    }

    // 3. Enabling TrialBar hook mounts the floating TrialBar overlay.
    show_trial.store(true, Ordering::Relaxed);
    redraw(cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("stub-trial-bar").is_some());
    }

    // 4. Core navigation clears the active addon page.
    cx.update(|cx| irori_ui::nav::navigate(Route::Downloads, cx));
    redraw(cx);
    assert!(cx.read(super::active_addon_page).is_none());
}

#[gpui_kit::test]
fn sidebar_game_art_modes_switch_cover_icon_and_none_across_expanded_and_collapsed(
    cx: &mut TestAppContext,
) {
    use irori_settings_schema::SidebarGameArt;

    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    reset_sidebar_test_state(&backend, cx);
    let game_id = title_bar_tests::add_titled_game(cx, &backend, &store, "Sidebar Art Mode Game");
    let game_key = game_id.key();

    backend.userdata.update(Some(&game_id), |u| {
        u.pinned_games = vec![game_key.clone()];
        u.recent = vec![game_key.clone()];
    });
    backend.settings.update_app(|s| {
        s.ui.sidebar_recent_games = true;
        s.ui.sidebar_game_art = SidebarGameArt::Cover;
    });

    cx.update(|cx| {
        let user = backend.userdata.snapshot();
        let lib = models(cx).library.clone();
        lib.update(cx, |m, cx| {
            m.user = user;
            cx.notify();
        });
    });

    let (handle, harness) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(480.), px(640.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    let saved_views = cx.new(SavedViewsNav::new);
                    let recent = cx.new(RecentGames::new);
                    cx.new(|_| SidebarHarness {
                        collapsed: false,
                        saved_views,
                        recent,
                        library: None,
                    })
                },
            )
        })
        .expect("sidebar art window opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    let set_mode = |mode: SidebarGameArt, collapsed: bool, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let settings = models(cx).settings.clone();
            settings.update(cx, |s, cx| {
                std::sync::Arc::make_mut(&mut s.app).ui.sidebar_game_art = mode;
                cx.notify();
            });
            harness.update(cx, |h, cx| {
                h.collapsed = collapsed;
                cx.notify();
            });
        });
        redraw(cx);
    };

    let row_sel: &'static str = Box::leak(format!("recent:{game_key}").into_boxed_str());
    let thumb_sel: &'static str = Box::leak(format!("recent-thumb:{game_key}").into_boxed_str());

    // 1. Cover (expanded): portrait thumbnail (height > width).
    set_mode(SidebarGameArt::Cover, false, cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let thumb = vcx
            .debug_bounds(thumb_sel)
            .expect("cover thumbnail visible when expanded");
        assert!(
            thumb.size.height > thumb.size.width + px(2.),
            "Cover mode thumbnail should be portrait, got {:?}",
            thumb.size
        );
    }

    // 2. Icon (expanded): square thumbnail (width == height).
    set_mode(SidebarGameArt::Icon, false, cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let thumb = vcx
            .debug_bounds(thumb_sel)
            .expect("icon thumbnail visible when expanded");
        assert!(
            (thumb.size.width - thumb.size.height).abs() <= px(1.),
            "Icon mode thumbnail should be square, got {:?}",
            thumb.size
        );
    }

    // 3. None (expanded): row stays visible, thumbnail is omitted.
    set_mode(SidebarGameArt::None, false, cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(
            vcx.debug_bounds(row_sel).is_some(),
            "row stays visible in None mode"
        );
        assert!(
            vcx.debug_bounds(thumb_sel).is_none(),
            "thumbnail must be omitted when expanded in None mode"
        );
    }

    // 4. None (collapsed): compact square fallback thumbnail stays visible so rail is never blank.
    set_mode(SidebarGameArt::None, true, cx);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let thumb = vcx
            .debug_bounds(thumb_sel)
            .expect("collapsed None mode keeps square icon/fallback thumbnail");
        assert!(
            (thumb.size.width - thumb.size.height).abs() <= px(1.),
            "collapsed None mode fallback should be square, got {:?}",
            thumb.size
        );
    }
}
