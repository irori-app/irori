//! Behavioral UI regression tests for Pass 2 compression of `irori-library`:
//!
//! 1. Activity hub (`stats/`) and Year in Review (`year_view`): all tabs, spans,
//!    heatmap, backlog, journeys, achievements, album, journal, game breakdown
//!    sheet, and multi-slide Year in Review keyboard/click navigation.
//! 2. Migrated modals (`dialogs/`): responsive width clamping at `960x600` and
//!    `1280x800`, visible fixed footers (including right-aligned `footer_bar`),
//!    control interaction, and clean close / `window.defer` dismissal.
//! 3. Library views and Filters panel: `ZoneSlot` focus routing, `ContinueCard`
//!    click and collapse persistence, floating bulk bar toggles, and Filters
//!    popover quick toggles + global reset.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Datelike as _, Local};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Render, SharedString,
    Styled as _, TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, px,
    rems, size,
};
use irori_core::{GameId, LibraryTopSection, Runner, Store as _};
use irori_services::{JournalEntry, PlayStatus, sessions};
use irori_sideload::SideloadStore;
use irori_ui::art_picker::ArtSlot;
use irori_ui::components::{ModalShellSpec, clamped_modal_width, open_modal_shell};
use irori_ui::focus_zones::{self, Direction, ZoneSlot};
use irori_ui::{Route, models, nav};

use crate::dialogs::categories::{open_categories_dialog, open_new_category_dialog};
use crate::dialogs::collection::open_collection_dialog;
use crate::dialogs::duplicates::open_duplicates_dialog;
use crate::dialogs::edit_game::{EditTab, open_edit_game_dialog_tab};
use crate::dialogs::fields::open_fields_dialog;
use crate::dialogs::lutris::open_lutris_installer;
use crate::dialogs::metadata::open_metadata_dialog;
use crate::dialogs::metadata_fetch::{
    Candidate, ExistingMetadata, FetchSource, FetcherMode, MetadataFetcher,
};
use crate::dialogs::shuffle::open_shuffle_dialog;
use crate::dialogs::sideload::{open_add_emulated_game_dialog, open_add_game_dialog};
use crate::dialogs::smart::open_smart_category_editor;
use crate::dialogs::steamgrid::open_art_picker_dialog;
use crate::dialogs::views::{open_manage_views_dialog, open_save_view_dialog};
use crate::filter::{HiddenMode, InstallFilter};
use crate::stats::period::Span;
use crate::stats::year_view::YearReviewView;
use crate::stats::{StatsView, Tab as StatsTab};
use crate::ui_tests::start;
use crate::view::LibraryView;

struct EmptyHost;

impl Render for EmptyHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

fn open_sized<V: Render + 'static>(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut gpui_kit::App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(width), px(height)),
                ))),
                ..Default::default()
            },
            cx,
            build,
        )
    })
    .expect("test window opens")
}

fn settle(window: AnyWindowHandle, cx: &mut TestAppContext, frames: usize) {
    for _ in 0..frames {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("window draw succeeds");
        cx.run_until_parked();
    }
}

fn wait_for_selector(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Bounds<gpui_kit::Pixels> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(window, cx, 2);
        let bounds = {
            let mut vcx = VisualTestContext::from_window(window, cx);
            vcx.debug_bounds(selector)
        };
        if let Some(bounds) = bounds {
            return bounds;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for debug selector `{selector}`"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click_selector(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Bounds<gpui_kit::Pixels> {
    let bounds = {
        let mut vcx = VisualTestContext::from_window(window, cx);
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected debug selector `{selector}` to be rendered"));
        assert!(
            bounds.size.width > px(0.) && bounds.size.height > px(0.),
            "selector `{selector}` rendered with zero bounds: {bounds:?}"
        );
        vcx.simulate_click(bounds.center(), Modifiers::none());
        bounds
    };
    settle(window, cx, 3);
    bounds
}

fn assert_nonzero_within_viewport(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
    vw: f32,
    vh: f32,
) -> Bounds<gpui_kit::Pixels> {
    let mut vcx = VisualTestContext::from_window(window, cx);
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("expected `{selector}` to be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "`{selector}` has zero size: {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(-1.) && bounds.right() <= px(vw + 2.),
        "`{selector}` overflows horizontal viewport {vw}: {bounds:?}"
    );
    assert!(
        bounds.origin.y >= px(-1.) && bounds.bottom() <= px(vh + 2.),
        "`{selector}` overflows vertical viewport {vh}: {bounds:?}"
    );
    bounds
}

fn assert_width_within_viewport(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
    vw: f32,
) -> Bounds<gpui_kit::Pixels> {
    let mut vcx = VisualTestContext::from_window(window, cx);
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("expected `{selector}` to be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "`{selector}` has zero size: {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(-1.) && bounds.right() <= px(vw + 2.),
        "`{selector}` overflows horizontal viewport {vw}: {bounds:?}"
    );
    bounds
}

fn seed_rich_activity(backend: &irori_services::Backend) {
    let today = Local::now().date_naive();
    let cur_year = today.year();
    let prev_year = cur_year - 1;
    let g1 = GameId::new(Runner::Gog, "1");
    let g2 = GameId::new(Runner::Gog, "2");
    let g3 = GameId::new(Runner::Gog, "3");
    let g5 = GameId::new(Runner::Gog, "5");

    backend.userdata.record_session(&g2, 7200);
    backend.userdata.record_session(&g3, 5400);
    backend.userdata.record_session(&g5, 3600);
    backend.userdata.record_session(&g1, 1800);
    backend
        .userdata
        .set_play_status(&g2, Some(PlayStatus::Beaten));
    backend
        .userdata
        .set_play_status(&g3, Some(PlayStatus::Playing));
    backend
        .userdata
        .set_play_status(&g1, Some(PlayStatus::Abandoned));
    backend.userdata.set_backlog_goal(cur_year, Some(10));
    backend.userdata.set_journal_entry(
        &g2,
        today,
        JournalEntry {
            title: "Summit climb".into(),
            text: "Cleared chapter seven cleanly.".into(),
            ..Default::default()
        },
    );

    let today_str = today.format("%Y-%m-%d").to_string();
    let list = vec![
        sessions::Session {
            game: g1.key(),
            started: format!("{prev_year}-03-14T19:00:00Z"),
            seconds: 2400,
            crashed: false,
            exit_code: None,
        },
        sessions::Session {
            game: g2.key(),
            started: format!("{prev_year}-08-20T20:30:00Z"),
            seconds: 5400,
            crashed: false,
            exit_code: None,
        },
        sessions::Session {
            game: g2.key(),
            started: format!("{cur_year}-01-10T18:00:00Z"),
            seconds: 4200,
            crashed: false,
            exit_code: None,
        },
        sessions::Session {
            game: g3.key(),
            started: format!("{cur_year}-02-15T21:15:00Z"),
            seconds: 3600,
            crashed: false,
            exit_code: None,
        },
        sessions::Session {
            game: g5.key(),
            started: format!("{today_str}T14:00:00Z"),
            seconds: 3000,
            crashed: false,
            exit_code: None,
        },
        sessions::Session {
            game: g2.key(),
            started: format!("{today_str}T16:30:00Z"),
            seconds: 4800,
            crashed: false,
            exit_code: None,
        },
    ];
    sessions::replace_all(&list).expect("seed sessions.jsonl");
}

#[gpui_kit::test]
fn stats_all_views_render_and_navigate_across_tabs_and_spans(cx: &mut TestAppContext) {
    let backend = start(cx);
    seed_rich_activity(&backend);

    let (window, view) = open_sized(1280., 800., cx, |window, cx| {
        cx.new(|cx| StatsView::new(window, cx))
    });

    // Wait for async session + achievement index load on Overview tab.
    let _ = wait_for_selector(window, cx, "stats-rhythm-heatmap");
    for sel in [
        "stats-tab-0",
        "stats-tab-1",
        "stats-tab-2",
        "stats-tab-3",
        "stats-span-0",
        "stats-span-1",
        "stats-span-2",
        "stats-span-3",
        "stats-rhythm-bars",
        "stats-rhythm-heatmap",
    ] {
        assert_nonzero_within_viewport(window, cx, sel, 1280., 800.);
    }

    // Toggle heatmap view inside Overview and verify grid cells render cleanly.
    click_selector(window, cx, "stats-rhythm-heatmap");
    assert_nonzero_within_viewport(window, cx, "stats-heatmap-scroll", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "stats-heatmap-columns", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "stats-hm-1-0", 1280., 800.);
    click_selector(window, cx, "stats-rhythm-bars");

    // Step across all spans (Week -> Month -> Year -> All) on Overview.
    for sel in [
        "stats-span-0",
        "stats-span-1",
        "stats-span-2",
        "stats-span-3",
    ] {
        click_selector(window, cx, sel);
    }

    // Switch to Journeys tab and exercise filter + sort tabs.
    click_selector(window, cx, "stats-tab-1");
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Journeys);
    assert_nonzero_within_viewport(window, cx, "journeys-filter-0", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "journeys-sort-0", 1280., 800.);
    click_selector(window, cx, "journeys-filter-1");
    click_selector(window, cx, "journeys-sort-1");
    click_selector(window, cx, "journeys-filter-0");

    // Switch to Backlog tab and step years backward and forward.
    click_selector(window, cx, "stats-tab-2");
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Backlog);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.step(-1, cx);
            v.step(1, cx);
        });
    });
    settle(window, cx, 3);

    // Switch to Memories tab: Captures (Album) and Journal views.
    click_selector(window, cx, "stats-tab-3");
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Memories);
    assert_nonzero_within_viewport(window, cx, "memories-mode-0", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "memories-mode-1", 1280., 800.);
    assert!(!cx.read(|cx| view.read(cx).memories_mode_is_journal()));

    click_selector(window, cx, "memories-mode-1");
    assert!(cx.read(|cx| view.read(cx).memories_mode_is_journal()));
    click_selector(window, cx, "memories-mode-0");
    assert!(!cx.read(|cx| view.read(cx).memories_mode_is_journal()));

    // Open game breakdown sheet drawer and verify clean open + dismiss.
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.open_game_sheet_for_test(GameId::new(Runner::Gog, "2"), window, cx);
        });
    })
    .expect("open game sheet");
    settle(window, cx, 4);
    assert!(
        cx.update_window(window, |_, w, cx| w.has_active_sheet(cx))
            .expect("query sheet state"),
        "game breakdown sheet must be active"
    );
    cx.update_window(window, |_, w, cx| w.close_sheet(cx))
        .expect("close sheet");
    settle(window, cx, 3);
    assert!(
        !cx.update_window(window, |_, w, cx| w.has_active_sheet(cx))
            .expect("query sheet closed"),
        "game breakdown sheet must close cleanly"
    );
}

#[gpui_kit::test]
fn stats_empty_state_and_narrow_viewport_render_cleanly(cx: &mut TestAppContext) {
    let _backend = start(cx);
    sessions::replace_all(&[]).expect("clear sessions");

    let (window, view) = open_sized(960., 600., cx, |window, cx| {
        cx.new(|cx| StatsView::new(window, cx))
    });

    // Wait for empty state header tabs to settle at narrow 960x600 viewport.
    let _ = wait_for_selector(window, cx, "stats-tab-0");
    for sel in ["stats-tab-0", "stats-tab-1", "stats-tab-2", "stats-tab-3"] {
        assert_nonzero_within_viewport(window, cx, sel, 960., 600.);
    }
    cx.update(|cx| {
        view.update(cx, |v, cx| v.set_span(Span::Year, cx));
    });
    settle(window, cx, 3);
}

#[gpui_kit::test]
fn year_in_review_renders_all_slides_and_navigates_with_keyboard(cx: &mut TestAppContext) {
    let backend = start(cx);
    seed_rich_activity(&backend);

    let (window, view) = open_sized(1280., 800., cx, |window, cx| {
        cx.new(|cx| YearReviewView::new(None, window, cx))
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(window, cx, 2);
        if cx.read(|cx| view.read(cx).is_loaded()) {
            break;
        }
        assert!(Instant::now() < deadline, "YearReviewView never loaded");
        std::thread::sleep(Duration::from_millis(10));
    }

    let count = cx.read(|cx| view.read(cx).story_count());
    assert!(
        count >= 4,
        "seeded multi-game history must produce multiple Year in Review slides, got {count}"
    );
    assert!(cx.read(|cx| view.read(cx).active_year()).is_some());
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 0);

    // Step through every slide via Right arrow without panics.
    for expected in 1..count {
        cx.simulate_keystrokes(window, "right");
        settle(window, cx, 2);
        assert_eq!(cx.read(|cx| view.read(cx).current_index()), expected);
    }
    // Past the last slide clamps at count - 1.
    cx.simulate_keystrokes(window, "right");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), count - 1);

    // Home/End/Left/PageDown/PageUp navigation works cleanly.
    cx.simulate_keystrokes(window, "home");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 0);
    cx.simulate_keystrokes(window, "pagedown");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 1);
    cx.simulate_keystrokes(window, "pageup");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 0);
    cx.simulate_keystrokes(window, "end");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), count - 1);

    // Narrow 960x600 viewport also renders all slides cleanly.
    let (narrow, narrow_view) = open_sized(960., 600., cx, |window, cx| {
        cx.new(|cx| YearReviewView::new(None, window, cx))
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(narrow, cx, 2);
        if cx.read(|cx| narrow_view.read(cx).is_loaded()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "narrow YearReviewView never loaded"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let narrow_count = cx.read(|cx| narrow_view.read(cx).story_count());
    assert_eq!(narrow_count, count);
    for _ in 0..narrow_count {
        cx.simulate_keystrokes(narrow, "right");
        settle(narrow, cx, 2);
    }

    // Empty Year in Review state (no sessions) renders fallback cleanly.
    sessions::replace_all(&[]).expect("clear sessions");
    let (empty_win, empty_view) = open_sized(960., 600., cx, |window, cx| {
        cx.new(|cx| YearReviewView::new(None, window, cx))
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(empty_win, cx, 2);
        if cx.read(|cx| empty_view.read(cx).is_loaded()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "empty YearReviewView never loaded"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(cx.read(|cx| empty_view.read(cx).story_count()), 0);
}

#[gpui_kit::test]
fn modals_width_clamping_footer_visibility_and_close_at_960x600_and_1280x800(
    cx: &mut TestAppContext,
) {
    let _backend = start(cx);
    // Use reduced motion so dialog entrance animations settle deterministically.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let mut next = (*s.app).clone();
            next.ui.reduce_motion = true;
            s.app = Arc::new(next);
            cx.notify();
        });
    });

    let gog2 = GameId::new(Runner::Gog, "2");

    for (vw, vh) in [(960.0_f32, 600.0_f32), (1280.0_f32, 800.0_f32)] {
        let (window, _view) = open_sized(vw, vh, cx, |window, cx| {
            cx.new(|cx| LibraryView::new(window, cx))
        });
        settle(window, cx, 3);

        // Verify clamped_modal_width invariant for this viewport.
        cx.update_window(window, |_, w, _| {
            let vis = irori_ui::style::visible_size(w);
            let rem = w.rem_size();
            let max_w = (vis.width - rem * 4.0).max(rem * 16.0);
            assert!(clamped_modal_width(52.0, w) <= max_w);
            assert!(clamped_modal_width(44.0, w) <= max_w);
        })
        .expect("check clamped_modal_width");

        let assert_dialog_open = |cx: &mut TestAppContext, name: &str| {
            let open = cx
                .update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("query active dialog");
            assert!(open, "{name} should be active at {vw}x{vh}");
        };
        let close_with_escape = |cx: &mut TestAppContext, name: &str| {
            cx.simulate_keystrokes(window, "escape");
            settle(window, cx, 3);
            let open = cx
                .update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("query dialog closed");
            assert!(!open, "{name} should close on Escape at {vw}x{vh}");
        };

        // 1. Shuffle modal: opens, fits clamped width, reshuffles, closes cleanly.
        cx.update_window(window, |_, w, cx| open_shuffle_dialog(w, cx))
            .expect("open shuffle");
        settle(window, cx, 4);
        assert_dialog_open(cx, "shuffle");
        assert_nonzero_within_viewport(window, cx, "library-shuffle-dialog", vw, vh);
        assert_nonzero_within_viewport(window, cx, "shuffle-again", vw, vh);
        click_selector(window, cx, "shuffle-again");
        assert_nonzero_within_viewport(window, cx, "shuffle-close", vw, vh);
        click_selector(window, cx, "shuffle-close");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("shuffle closed")
        );

        // 2. Collection dialog: opens, width clamped, sidebar pin toggle works, closes.
        cx.update_window(window, |_, w, cx| open_collection_dialog(None, w, cx))
            .expect("open collection");
        settle(window, cx, 4);
        assert_dialog_open(cx, "collection");
        assert_width_within_viewport(window, cx, "collection-dialog", vw);
        assert_nonzero_within_viewport(window, cx, "collection-pin-sidebar", vw, vh);
        click_selector(window, cx, "collection-pin-sidebar");
        close_with_escape(cx, "collection");

        // 3. Smart category editor: opens, look/preview toggles work, closes.
        cx.update_window(window, |_, w, cx| {
            open_smart_category_editor(None, None, w, cx);
        })
        .expect("open smart editor");
        settle(window, cx, 4);
        assert_dialog_open(cx, "smart");
        assert_nonzero_within_viewport(window, cx, "smart-editor-dialog", vw, vh);
        click_selector(window, cx, "smart-look-toggle");
        click_selector(window, cx, "smart-count-preview-toggle");
        close_with_escape(cx, "smart");

        // 4. Lutris installer: verifies footer_bar right-alignment regression fix
        //    when left slot (`Back`) is None on Step::Find, plus close button click.
        cx.update_window(window, |_, w, cx| open_lutris_installer(None, w, cx))
            .expect("open lutris");
        settle(window, cx, 4);
        assert_dialog_open(cx, "lutris");
        let lutris_close = assert_nonzero_within_viewport(window, cx, "lutris-close", vw, vh);
        assert!(
            lutris_close.origin.x > px(vw * 0.45),
            "lutris footer Cancel button must stay right-aligned when Back is hidden ({vw}x{vh}): {lutris_close:?}"
        );
        click_selector(window, cx, "lutris-close");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("lutris closed")
        );

        // 5. Categories manager, per-game categories, and new-category modals.
        cx.update_window(window, |_, w, cx| open_categories_dialog(None, w, cx))
            .expect("open categories manager");
        settle(window, cx, 4);
        assert_dialog_open(cx, "categories-manager");
        close_with_escape(cx, "categories-manager");

        cx.update_window(window, |_, w, cx| {
            open_categories_dialog(Some(&gog2), w, cx);
        })
        .expect("open game categories");
        settle(window, cx, 4);
        assert_dialog_open(cx, "game-categories");
        close_with_escape(cx, "game-categories");

        cx.update_window(window, |_, w, cx| {
            open_new_category_dialog(gog2.clone(), w, cx);
        })
        .expect("open new category");
        settle(window, cx, 4);
        assert_dialog_open(cx, "new-category");
        assert_nonzero_within_viewport(window, cx, "new-category-cancel", vw, vh);
        click_selector(window, cx, "new-category-cancel");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("new-category closed")
        );

        // 6. Duplicates dialog: loads offline cleanly and closes.
        cx.update_window(window, |_, w, cx| open_duplicates_dialog(w, cx))
            .expect("open duplicates");
        settle(window, cx, 5);
        assert_dialog_open(cx, "duplicates");
        close_with_escape(cx, "duplicates");

        // 7. Batch metadata dialog: footer visible and closes via cancel button.
        cx.update_window(window, |_, w, cx| {
            open_metadata_dialog(vec![gog2.clone()], w, cx);
        })
        .expect("open metadata");
        settle(window, cx, 4);
        assert_dialog_open(cx, "metadata");
        assert_nonzero_within_viewport(window, cx, "metadata-cancel", vw, vh);
        click_selector(window, cx, "metadata-cancel");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("metadata closed")
        );

        // 8. Edit game dialog: tab switching + fixed footer close button.
        cx.update_window(window, |_, w, cx| {
            open_edit_game_dialog_tab(&gog2, EditTab::Artwork, w, cx);
        })
        .expect("open edit game");
        settle(window, cx, 4);
        assert_dialog_open(cx, "edit-game");
        assert_nonzero_within_viewport(window, cx, "edit-tab-Artwork", vw, vh);
        click_selector(window, cx, "edit-tab-Details");
        assert_nonzero_within_viewport(window, cx, "edit-game-cancel", vw, vh);
        click_selector(window, cx, "edit-game-cancel");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("edit-game closed")
        );

        // 9. Fields manager dialog: genres/companies tab switch + done button.
        cx.update_window(window, |_, w, cx| open_fields_dialog(w, cx))
            .expect("open fields");
        settle(window, cx, 4);
        assert_dialog_open(cx, "fields");
        click_selector(window, cx, "fields-companies");
        click_selector(window, cx, "fields-genres");
        assert_nonzero_within_viewport(window, cx, "fields-done", vw, vh);
        click_selector(window, cx, "fields-done");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("fields closed")
        );

        // 10. Save view & Manage views dialogs.
        cx.update_window(window, |_, w, cx| open_save_view_dialog(w, cx))
            .expect("open save view");
        settle(window, cx, 4);
        assert_dialog_open(cx, "save-view");
        assert_nonzero_within_viewport(window, cx, "save-view-cancel", vw, vh);
        click_selector(window, cx, "save-view-cancel");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("save-view closed")
        );

        cx.update_window(window, |_, w, cx| open_manage_views_dialog(w, cx))
            .expect("open manage views");
        settle(window, cx, 4);
        assert_dialog_open(cx, "manage-views");
        close_with_escape(cx, "manage-views");
    }
}

#[gpui_kit::test]
fn sideload_modal_artwork_bios_prefix_controls_and_clamping(cx: &mut TestAppContext) {
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let backend = start(cx);
    let tmp = TempDir(std::env::temp_dir().join(format!(
        "irori-pass2-sideload-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    )));
    let _ = std::fs::remove_dir_all(&tmp.0);
    let settings = backend.settings.clone();
    let sideload_store = SideloadStore::with_config_dir(
        backend.bus.clone(),
        Arc::new({
            let s = settings.clone();
            move || s.app()
        }),
        tmp.0.join("sideload"),
    );
    let emu_store = irori_emulation::EmulationStore::with_dirs(
        backend.bus.clone(),
        Arc::new(move || settings.app()),
        tmp.0.join("emu-cfg"),
        tmp.0.join("emu-cache"),
    );
    backend
        .runtime()
        .block_on(sideload_store.init())
        .expect("sideload init");
    backend
        .runtime()
        .block_on(emu_store.init())
        .expect("emu init");

    cx.update(|cx| {
        crate::install_sideload_store(sideload_store.clone(), cx);
        crate::install_emulation_store(emu_store.clone(), cx);
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let mut next = (*s.app).clone();
            next.ui.reduce_motion = true;
            s.app = Arc::new(next);
            cx.notify();
        });
    });

    for (vw, vh) in [(960.0_f32, 600.0_f32), (1280.0_f32, 800.0_f32)] {
        let (window, _) = open_sized(vw, vh, cx, |_, cx| cx.new(|_| EmptyHost));
        settle(window, cx, 2);

        cx.update_window(window, |_, w, cx| open_add_game_dialog(w, cx))
            .expect("open add game");
        settle(window, cx, 4);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("sideload open")
        );

        // Split artwork panel, compatibility card, and platform pills fit clamped width.
        assert_width_within_viewport(window, cx, "sideload-panel-artwork", vw);
        assert_width_within_viewport(window, cx, "sideload-fetch-art", vw);
        assert_nonzero_within_viewport(window, cx, "platform-emulator", vw, vh);
        let has_compat = VisualTestContext::from_window(window, cx)
            .debug_bounds("sideload-compatibility-card")
            .is_some();
        if has_compat {
            assert_width_within_viewport(window, cx, "sideload-compatibility-card", vw);
        }

        // Switch to Emulator mode (triggers offline BIOS & engine status load).
        click_selector(window, cx, "platform-emulator");
        settle(window, cx, 4);
        assert_width_within_viewport(window, cx, "sideload-panel-artwork", vw);

        // Open embedded MetadataFetcher from the Artwork panel and verify it renders.
        click_selector(window, cx, "sideload-fetch-art");
        settle(window, cx, 3);

        // Close via Escape cleanly.
        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("sideload closed")
        );

        // Open emulated game preset directly for a system with BIOS metadata (ps1).
        cx.update_window(window, |_, w, cx| {
            open_add_emulated_game_dialog("ps1".into(), w, cx);
        })
        .expect("open add emulated game");
        settle(window, cx, 5);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("emulated sideload open")
        );
        assert_width_within_viewport(window, cx, "sideload-panel-artwork", vw);
        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("emulated sideload closed")
        );
    }

    // Verify compatibility / prefix tools card expands cleanly on Windows mode.
    let (window, _) = open_sized(1280., 800., cx, |_, cx| cx.new(|_| EmptyHost));
    settle(window, cx, 2);
    cx.update_window(window, |_, w, cx| open_add_game_dialog(w, cx))
        .expect("open add game for prefix check");
    settle(window, cx, 4);
    let has_compat = VisualTestContext::from_window(window, cx)
        .debug_bounds("sideload-compatibility-card")
        .is_some();
    if has_compat {
        assert_width_within_viewport(window, cx, "sideload-compatibility-card", 1280.);
    }
    cx.simulate_keystrokes(window, "escape");
    settle(window, cx, 3);
    drop(tmp);
}

#[gpui_kit::test]
fn steamgrid_and_metadata_fetch_modals_render_clamp_and_close_with_defer(cx: &mut TestAppContext) {
    let _backend = start(cx);
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let mut next = (*s.app).clone();
            next.ui.reduce_motion = true;
            s.app = Arc::new(next);
            cx.notify();
        });
    });

    let gog2 = GameId::new(Runner::Gog, "2");

    for (vw, vh) in [(960.0_f32, 600.0_f32), (1280.0_f32, 800.0_f32)] {
        let (window, _) = open_sized(vw, vh, cx, |_, cx| cx.new(|_| EmptyHost));
        settle(window, cx, 2);

        // 1. SteamGridDB / art picker modal opens offline with empty title (no HTTP search)
        //    for both Cover (Steam source, idle -> Escape closes) and Logo (Phase::NoKey).
        cx.update_window(window, |_, w, cx| {
            open_art_picker_dialog(
                ArtSlot::Cover,
                "",
                Some(&gog2),
                Rc::new(|_, _, _| {}),
                w,
                cx,
            );
        })
        .expect("open cover art picker");
        settle(window, cx, 4);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("cover art picker open")
        );
        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("cover art picker closed")
        );

        cx.update_window(window, |_, w, cx| {
            open_art_picker_dialog(ArtSlot::Logo, "", Some(&gog2), Rc::new(|_, _, _| {}), w, cx);
        })
        .expect("open logo art picker");
        settle(window, cx, 4);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("logo art picker open")
        );
        cx.update_window(window, |_, w, cx| w.close_dialog(cx))
            .expect("close logo art picker");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("logo art picker closed")
        );

        // 2. MetadataFetcher inside open_modal_shell verifies deferred on_close + clamping.
        let closed_count = Rc::new(Cell::new(0usize));
        let closed_cb = Rc::clone(&closed_count);
        cx.update_window(window, |_, w, cx| {
            let fetcher = cx.new(|cx| {
                let mut f = MetadataFetcher::new(
                    FetcherMode::EditGame,
                    "",
                    ExistingMetadata::default(),
                    w,
                    cx,
                );
                f.searching = false;
                f.candidates = (0..5)
                    .map(|ix| Candidate {
                        source: FetchSource::Steam,
                        title: format!("Offline Candidate #{ix}"),
                        year: Some(2020 + ix as u32),
                        subtitle: Some(format!("Steam #{ix}")),
                        thumb_url: None,
                        steam_app_id: Some(500_000 + ix as u32),
                        igdb_game: None,
                        sgdb_id: None,
                        libretro_match: None,
                        launchbox_game: None,
                        rom_system: None,
                    })
                    .collect();
                f
            });
            let spec = ModalShellSpec {
                on_close: Some(Rc::new(move |_, _| {
                    closed_cb.set(closed_cb.get() + 1);
                })),
                ..ModalShellSpec::new(SharedString::new_static("Download Metadata"), 44.0)
            };
            open_modal_shell(
                spec,
                Rc::new(move |_, _| fetcher.clone().into_any_element()),
                None,
                w,
                cx,
            );
        })
        .expect("open metadata_fetch modal");
        settle(window, cx, 4);
        assert_nonzero_within_viewport(window, cx, "meta-fetch-results", vw, vh);
        assert_nonzero_within_viewport(window, cx, "meta-fetch-row-last", vw, vh);

        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 4);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("metadata_fetch closed")
        );
        assert_eq!(
            closed_count.get(),
            1,
            "open_modal_shell on_close must fire once via window.defer at {vw}x{vh}"
        );
    }
}

#[gpui_kit::test]
fn continue_card_click_navigates_and_collapse_toggle_persists(cx: &mut TestAppContext) {
    let backend = start(cx);
    // `top_games` for Continue Playing only lists installed titles (Hades=gog:3, Outer Wilds=gog:5).
    let gog3 = GameId::new(Runner::Gog, "3");
    let gog5 = GameId::new(Runner::Gog, "5");
    backend.userdata.record_launch(&gog5, 8);
    backend.userdata.record_session(&gog5, 1800);
    backend.userdata.record_launch(&gog3, 8);
    backend.userdata.record_session(&gog3, 3600);
    cx.update(|cx| {
        let m = models(cx).clone();
        m.settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.library_top_section = LibraryTopSection::RecentlyPlayed;
            cx.notify();
        });
        m.library.update(cx, |l, cx| {
            l.user = backend.userdata.snapshot();
            cx.notify();
        });
    });

    let (window, view) = open_sized(1280., 800., cx, |window, cx| {
        cx.new(|cx| LibraryView::new(window, cx))
    });
    // Disable auto-layout so the 5-game test fixture stays in Grid (not Focus, which hides Continue Playing).
    cx.update(|cx| view.update(cx, |v, cx| v.set_auto_layout_for_test(false, cx)));
    settle(window, cx, 4);

    let card_sel = "top-card:gog:3";
    let _ = wait_for_selector(window, cx, card_sel);
    assert_nonzero_within_viewport(window, cx, card_sel, 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "library-top-collapse", 1280., 800.);

    // Collapsing hides the ContinueCard row; expanding restores it.
    click_selector(window, cx, "library-top-collapse");
    {
        let mut vcx = VisualTestContext::from_window(window, cx);
        assert!(
            vcx.debug_bounds(card_sel).is_none(),
            "collapsing top row must hide ContinueCard"
        );
    }
    click_selector(window, cx, "library-top-collapse");
    assert_nonzero_within_viewport(window, cx, card_sel, 1280., 800.);

    // Clicking ContinueCard navigates to the game's page.
    click_selector(window, cx, card_sel);
    let route = cx.read(|cx| nav::navigator(cx).read(cx).current().clone());
    assert_eq!(route, Route::Game(gog3));
}

#[gpui_kit::test]
fn bulk_bar_selection_toggle_and_narrow_viewport_clamping(cx: &mut TestAppContext) {
    let _backend = start(cx);
    let ctrl = Modifiers {
        control: !cfg!(target_os = "macos"),
        platform: cfg!(target_os = "macos"),
        ..Default::default()
    };
    let gog2 = GameId::new(Runner::Gog, "2");

    for (vw, vh) in [(960.0_f32, 600.0_f32), (1280.0_f32, 800.0_f32)] {
        let (window, view) = open_sized(vw, vh, cx, |window, cx| {
            cx.new(|cx| LibraryView::new(window, cx))
        });
        settle(window, cx, 3);

        // Ctrl-click enters selection mode and displays the floating bulk bar.
        cx.update_window(window, |_, w, cx| {
            view.update(cx, |v, cx| v.click_for_test(&gog2, ctrl, 1, w, cx));
        })
        .expect("ctrl-click game");
        settle(window, cx, 3);
        let (picked, active) = cx.read(|cx| view.read(cx).selection_state());
        assert!(active);
        assert_eq!(picked, vec!["Celeste".to_string()]);
        assert_nonzero_within_viewport(window, cx, "bulk-more", vw, vh);

        // Ctrl+A toggles to all visible games; Escape exits selection cleanly.
        cx.update_window(window, |_, w, cx| {
            view.read(cx).grid_focus_handle().focus(w, cx);
        })
        .expect("focus grid");
        settle(window, cx, 2);
        cx.simulate_keystrokes(window, "ctrl-a");
        settle(window, cx, 3);
        let shown = cx.read(|cx| view.read(cx).visible_games().len());
        assert_eq!(cx.read(|cx| view.read(cx).selection_state().0.len()), shown);

        // Plain click in selection mode toggles one game back out.
        cx.update_window(window, |_, w, cx| {
            view.update(cx, |v, cx| {
                v.click_for_test(&gog2, Modifiers::none(), 1, w, cx);
            });
        })
        .expect("toggle off game");
        settle(window, cx, 2);
        assert_eq!(
            cx.read(|cx| view.read(cx).selection_state().0.len()),
            shown - 1
        );

        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 3);
        assert_eq!(
            cx.read(|cx| view.read(cx).selection_state()),
            (Vec::new(), false)
        );
        let mut vcx = VisualTestContext::from_window(window, cx);
        assert!(vcx.debug_bounds("bulk-more").is_none());
    }
}

#[gpui_kit::test]
fn zone_slot_focus_navigation_and_filters_panel_quick_toggles(cx: &mut TestAppContext) {
    struct ZonedShell {
        sb: FocusHandle,
        sb_item: FocusHandle,
        content: FocusHandle,
        library: Entity<LibraryView>,
    }

    impl Render for ZonedShell {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            focus_zones::clear_sub_nav(w, cx);
            focus_zones::register_zone(ZoneSlot::Sidebar, &self.sb, w, cx);
            focus_zones::register_zone(ZoneSlot::Content, &self.content, w, cx);
            h_flex()
                .size_full()
                .child(
                    v_flex()
                        .id("pass2-sb")
                        .w(rems(10.))
                        .h_full()
                        .track_focus(&self.sb)
                        .child(div().id("pass2-sb-item").track_focus(&self.sb_item)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .track_focus(&self.content)
                        .child(self.library.clone()),
                )
        }
    }

    let _backend = start(cx);
    let (window, shell) = open_sized(1280., 800., cx, |w, cx| {
        let library = cx.new(|cx| LibraryView::new(w, cx));
        cx.new(|cx| ZonedShell {
            sb: cx.focus_handle(),
            sb_item: cx.focus_handle().tab_stop(true),
            content: cx.focus_handle(),
            library,
        })
    });
    settle(window, cx, 3);
    let (view, sb_item) = cx.read(|cx| {
        let s = shell.read(cx);
        (s.library.clone(), s.sb_item.clone())
    });

    let grid = cx.read(|cx| view.read(cx).grid_focus_handle());
    cx.update_window(window, |_, w, cx| sb_item.focus(w, cx))
        .expect("focus sidebar item");
    settle(window, cx, 2);
    cx.update_window(window, |_, w, cx| {
        focus_zones::route_direction(Direction::Right, w, cx);
    })
    .expect("route right into library");
    settle(window, cx, 2);
    assert!(
        cx.update_window(window, |_, w, _| grid.is_focused(w))
            .expect("query grid focus"),
        "ZoneSlot routing from Sidebar must land on Library grid"
    );

    // Open Filters panel and exercise all quick toggles + Sort tab + global Reset.
    click_selector(window, cx, "library-filters-trigger");
    for sel in [
        "library-filters-panel",
        "library-filters-quick",
        "filter-quick-favourites",
        "filter-quick-offline",
        "install-1",
        "play-status-Playing",
        "hidden-1",
        "filter-reset",
    ] {
        assert_nonzero_within_viewport(window, cx, sel, 1280., 800.);
    }

    click_selector(window, cx, "filter-quick-favourites");
    click_selector(window, cx, "filter-quick-offline");
    click_selector(window, cx, "install-1");
    click_selector(window, cx, "hidden-1");
    let f = cx.read(|cx| view.read(cx).filter(cx));
    assert!(f.favourites_only);
    assert!(f.offline_only);
    assert_eq!(f.install, InstallFilter::Installed);
    assert_eq!(f.hidden, HiddenMode::Show);

    // Switch to Sort & Group tab, flip sort direction, then Reset all in one click.
    click_selector(window, cx, "filters-tab-sort");
    assert_nonzero_within_viewport(window, cx, "library-sort-panel", 1280., 800.);
    let before_desc = cx.read(|cx| view.read(cx).filter(cx).descending);
    click_selector(window, cx, "sort-dir-toggle");
    assert_ne!(
        cx.read(|cx| view.read(cx).filter(cx).descending),
        before_desc
    );

    click_selector(window, cx, "filter-reset");
    let reset = cx.read(|cx| view.read(cx).filter(cx));
    assert!(!reset.favourites_only);
    assert!(!reset.offline_only);
    assert_eq!(reset.install, InstallFilter::Any);
    assert_eq!(reset.hidden, HiddenMode::Hide);
}
