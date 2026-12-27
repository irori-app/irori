use super::*;

#[test]
fn layouts_cycle_in_the_switch_order() {
    assert_eq!(next_layout(LibraryLayout::Grid), LibraryLayout::List);
    assert_eq!(next_layout(LibraryLayout::List), LibraryLayout::Focus);
    assert_eq!(next_layout(LibraryLayout::Focus), LibraryLayout::Grid);
}

#[test]
fn focus_list_width_clamps_and_leaves_room_for_game_page() {
    assert_eq!(focus_list_width(20.0, 90.0), 20.0);
    assert_eq!(focus_list_width(5.0, 90.0), FOCUS_LIST_MIN_REM);
    assert_eq!(focus_list_width(40.0, 90.0), FOCUS_LIST_MAX_REM);
    assert_eq!(focus_list_width(24.0, 70.0), 20.0);
    assert_eq!(focus_list_width(f32::NAN, 90.0), FOCUS_LIST_DEFAULT_REM);
}

#[test]
fn focus_cover_column_scales_gap_with_density() {
    let t = FOCUS_TILE_REM;
    let compact = focus_column_rem_at(3, t, Density::Compact);
    let comfy = focus_column_rem_at(3, t, Density::Comfortable);
    let spacious = focus_column_rem_at(3, t, Density::Spacious);
    assert!(compact < comfy && comfy < spacious);
}

#[test]
fn the_focus_column_keeps_the_asked_count_while_the_page_fits() {
    let (wide, t) = (200.0, FOCUS_TILE_REM);
    assert_eq!(focus_columns_for(0, wide, t), 3);
    assert_eq!(focus_columns_for(1, wide, t), 1);
    assert_eq!(focus_columns_for(2, wide, t), 2);
    assert_eq!(focus_columns_for(9, wide, t), 3);
    // Too narrow for two beside the page: one, whatever was asked.
    let narrow = focus_column_rem(1, t) + FOCUS_PAGE_MIN_REM + 1.0;
    assert_eq!(focus_columns_for(3, narrow, t), 1);
    assert_eq!(focus_columns_for(0, narrow, t), 1);
}

#[test]
fn the_view_follows_the_window_across_the_line_only() {
    use LibraryLayout::*;
    let t = FOCUS_TILE_REM;
    let line = focus_column_rem(1, t) + FOCUS_PAGE_MIN_REM;
    assert!(wide_enough_for_focus(line, t) && !wide_enough_for_focus(line - 0.5, t));
    // Larger covers need a wider window.
    let large = focus_tile_rem(FocusCoverSize::Large);
    assert!(!wide_enough_for_focus(line, large));
    // The first frame puts the view on its side of the line.
    assert_eq!(auto_layout(Grid, None, true), Some(Focus));
    assert_eq!(auto_layout(Focus, None, false), Some(Grid));
    assert_eq!(auto_layout(Focus, None, true), None);
    // Crossing switches; staying on one side leaves the user's pick.
    assert_eq!(auto_layout(Focus, Some(true), false), Some(Grid));
    assert_eq!(auto_layout(Grid, Some(false), true), Some(Focus));
    assert_eq!(auto_layout(Grid, Some(true), true), None);
    assert_eq!(auto_layout(Focus, Some(false), false), None);
    // The list is never switched.
    assert_eq!(auto_layout(List, Some(false), true), None);
    assert_eq!(auto_layout(List, None, true), None);
}

#[test]
fn a_dragged_column_snaps_to_the_nearest_count() {
    for size in [
        FocusCoverSize::Small,
        FocusCoverSize::Medium,
        FocusCoverSize::Large,
    ] {
        let t = focus_tile_rem(size);
        for n in 1..=3 {
            assert_eq!(focus_columns_near(focus_column_rem(n, t), t), n);
            assert_eq!(focus_columns_near(focus_column_rem(n, t) + 2.0, t), n);
        }
        assert_eq!(focus_columns_near(0.0, t), 1);
        assert_eq!(focus_columns_near(500.0, t), 3);
        assert_eq!(focus_columns_near(f32::NAN, t), 1);
    }
}

#[test]
fn the_drawer_stays_within_its_limits() {
    // A roomy window: the request is kept within the bounds.
    assert_eq!(drawer_width(26.0, 100.0), 26.0);
    assert_eq!(drawer_width(10.0, 100.0), DRAWER_MIN_REM);
    assert_eq!(drawer_width(80.0, 100.0), DRAWER_MAX_REM);
    // A narrower window keeps room for the grid first.
    let available = DRAWER_GRID_MIN_REM + 30.0;
    assert_eq!(drawer_width(38.0, available), 30.0);
    // Too narrow for both: the drawer keeps its minimum.
    assert_eq!(drawer_width(30.0, 30.0), DRAWER_MIN_REM);
    assert_eq!(drawer_width(f32::NAN, 100.0), DRAWER_MIN_REM);
}

#[test]
fn the_focus_column_gives_way_to_the_page() {
    let t = FOCUS_TILE_REM;
    assert_eq!(focus_column_rem(1, t), 10.5);
    assert_eq!(focus_column_rem(3, t), 3.0 + 22.5 + 2.5);
    // A wide library (a 1920 px window at 16 px rem, less the sidebar).
    assert_eq!(focus_columns(104.0, t), 3);
    // A 1440 px window: two covers keep the page beside them.
    assert_eq!(focus_columns(74.0, t), 2);
    assert_eq!(
        focus_columns(FOCUS_PAGE_MIN_REM + focus_column_rem(2, t), t),
        2
    );
    assert_eq!(focus_columns(40.0, t), 1);
    assert_eq!(focus_columns(0.0, t), 1);
    // Larger covers leave room for fewer beside the page.
    let large = focus_tile_rem(FocusCoverSize::Large);
    assert!(focus_column_rem(2, large) > focus_column_rem(2, t));
    assert_eq!(focus_columns(72.0, t), 2);
    assert_eq!(focus_columns(72.0, large), 1);
    assert_eq!(
        focus_columns(90.0, focus_tile_rem(FocusCoverSize::Small)),
        3
    );
}

#[test]
fn clicks_select_on_single_and_open_on_double_in_every_layout() {
    for layout in LAYOUTS {
        assert_eq!(click(layout, 1, false, false, false), Click::Select);
        assert_eq!(click(layout, 2, false, false, false), Click::Open);
        // Picking for bulk actions wins in every view.
        assert_eq!(click(layout, 1, true, false, false), Click::Extend);
        assert_eq!(click(layout, 1, false, true, false), Click::Pick);
        assert_eq!(click(layout, 2, false, false, true), Click::Pick);
    }
}

#[test]
fn the_selection_follows_the_list() {
    // Still shown: it stays, wherever it moved.
    assert_eq!(keep_selection(Some(4), Some(1), 10, false), Some(4));
    assert_eq!(keep_selection(Some(4), Some(1), 10, true), Some(4));
    // Gone: the drawer closes, Focus takes the game now in its place.
    assert_eq!(keep_selection(None, Some(3), 10, false), None);
    assert_eq!(keep_selection(None, Some(3), 10, true), Some(3));
    assert_eq!(keep_selection(None, Some(12), 10, true), Some(9));
    assert_eq!(keep_selection(None, None, 10, true), Some(0));
    // Nothing shown, nothing selected.
    assert_eq!(keep_selection(None, Some(3), 0, true), None);
    assert_eq!(keep_selection(Some(0), None, 0, true), None);
}

#[test]
fn popular_aspect_ratios_and_scales_keep_valid_library_geometry() {
    const SIDEBAR_REM: f32 = 15.0;
    let viewports = [
        // Narrow minimum window and half-screen tiling
        (960.0_f32, 600.0_f32),
        (960.0, 1080.0),
        // 16:10 portable (Steam Deck) and laptop
        (1280.0, 800.0),
        (1440.0, 900.0),
        // 16:9 standard desktop and 4K
        (1920.0, 1080.0),
        (3840.0, 2160.0),
        // 21:9 ultrawide
        (2560.0, 1080.0),
        (3440.0, 1440.0),
        // 32:9 super-ultrawide
        (5120.0, 1440.0),
    ];

    for (w_px, h_px) in viewports {
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            let rem_px = 16.0 * scale;
            let body_w = (w_px / rem_px - SIDEBAR_REM).max(16.0);
            let _body_h = (h_px / rem_px).max(12.0);

            let drawer = drawer_width(28.0, body_w);
            assert!(drawer.is_finite());
            assert!(
                (DRAWER_MIN_REM..=DRAWER_MAX_REM).contains(&drawer),
                "{w_px}x{h_px}@{scale}: drawer={drawer}"
            );
            if body_w >= DRAWER_MIN_REM + DRAWER_GRID_MIN_REM {
                assert!(
                    body_w - drawer >= DRAWER_GRID_MIN_REM - 0.01,
                    "{w_px}x{h_px}@{scale}: body_w={body_w}, drawer={drawer}"
                );
            }

            for size in [
                FocusCoverSize::Small,
                FocusCoverSize::Medium,
                FocusCoverSize::Large,
            ] {
                let tile = focus_tile_rem(size);
                let cols = focus_columns_for(0, body_w, tile);
                assert!(
                    (1..=FOCUS_MAX_COLUMNS).contains(&cols),
                    "{w_px}x{h_px}@{scale} ({size:?}): cols={cols}"
                );
                if cols > 1 {
                    assert!(
                        body_w - focus_column_rem(cols, tile) >= FOCUS_PAGE_MIN_REM - 0.01,
                        "{w_px}x{h_px}@{scale} ({size:?}): body_w={body_w}, cols={cols}"
                    );
                }
            }
        }
    }

    // At 100% scale: narrow/half-screen windows switch Focus -> Grid, while
    // 16:9, 21:9, and 32:9 fit Focus comfortably and reach 3 columns on wide screens.
    let narrow_body_w = 960.0_f32 / 16.0 - SIDEBAR_REM;
    assert!(!wide_enough_for_focus(narrow_body_w, FOCUS_TILE_REM));
    assert_eq!(
        auto_layout(LibraryLayout::Focus, None, false),
        Some(LibraryLayout::Grid)
    );
    for wide_px in [1920.0_f32, 2560.0, 3440.0, 5120.0] {
        let body_w = wide_px / 16.0 - SIDEBAR_REM;
        assert!(wide_enough_for_focus(body_w, FOCUS_TILE_REM));
        assert_eq!(focus_columns_for(0, body_w, FOCUS_TILE_REM), 3);
    }
}
