use super::*;

#[test]
fn cached_images_cover_two_screens_with_upper_cap() {
    // 7 columns of 21.3rem rows in a 48.75rem viewport: 4 partial rows on screen, 2 screens = 56.
    assert_eq!(cached_images(7, 21.3, 48.75, 0), 56);
    // Tiny tiles on a 4K screen hit the hard upper ceiling instead of growing unbounded.
    let m = grid_metrics(1920.0 / 16.0 * 2.0 - 3.0, MIN_TILE_REM);
    assert_eq!(
        cached_images(m.columns, m.row_rem, 2160.0 / 16.0, 0),
        MAX_CACHED_IMAGES
    );
    // Top-section art comes on top (clamped at MAX_CACHED_IMAGES), and tiny windows keep a floor.
    assert_eq!(cached_images(4, 21.3, 48.75, 10), 42);
    assert_eq!(cached_images(7, 21.3, 48.75, 10), MAX_CACHED_IMAGES);
    assert_eq!(cached_images(1, 3.75, 1.0, 0), MIN_CACHED_IMAGES);
}

#[test]
fn rows_leave_room_for_the_caption_shown() {
    let full = grid_metrics_for(60.0, 11.0, Density::Comfortable, CoverCaption::Full);
    let title = grid_metrics_for(60.0, 11.0, Density::Comfortable, CoverCaption::Title);
    let hover = grid_metrics_for(60.0, 11.0, Density::Comfortable, CoverCaption::Hover);
    let none = grid_metrics_for(60.0, 11.0, Density::Comfortable, CoverCaption::None);
    assert_eq!(full, grid_metrics(60.0, 11.0));
    assert_eq!(hover, none);
    assert!((full.row_rem - title.row_rem - (CAPTION_REM - TITLE_ONLY_REM)).abs() < 1e-4);
    assert!((full.row_rem - none.row_rem - CAPTION_REM).abs() < 1e-4);
    assert_eq!((full.columns, full.tile_rem), (none.columns, none.tile_rem));
}

#[test]
fn rows_follow_the_cover_shape() {
    let at =
        |shape| grid_metrics_shaped(60.0, 11.0, Density::Comfortable, CoverCaption::None, shape);
    let (boxes, squares, banners) = (
        at(CoverShape::Portrait),
        at(CoverShape::Square),
        at(CoverShape::Banner),
    );
    assert_eq!(
        boxes,
        grid_metrics_for(60.0, 11.0, Density::Comfortable, CoverCaption::None)
    );
    // Wider covers, fewer to a row, and rows as tall as the shape.
    assert!(squares.columns <= boxes.columns && banners.columns < boxes.columns);
    assert!(banners.tile_rem > boxes.tile_rem);
    for m in [boxes, squares, banners] {
        let cover = m.row_rem - ROW_INSET_REM - m.gap_rem;
        assert!(cover > 0.0);
    }
    let cover = |m: GridMetrics| m.row_rem - ROW_INSET_REM - m.gap_rem;
    assert!((cover(squares) - squares.tile_rem).abs() < 1e-4);
    assert!((cover(banners) - banners.tile_rem * 9.0 / 16.0).abs() < 1e-4);
}

#[test]
fn focus_covers_keep_their_own_size() {
    // Smaller than the grid slider allows, and exactly as wide as asked.
    for tile in [6.0, 7.5, 9.5] {
        let two = 2.0 * tile + GAP_REM;
        let m = focus_metrics(two, tile, CoverCaption::Full);
        assert_eq!((m.columns, m.tile_rem), (2, tile));
        assert_eq!(
            focus_metrics(two - 0.5, tile, CoverCaption::Full).columns,
            1
        );
    }
    // The medium size lays out as the column always did.
    let old = grid_metrics_for(16.25, 7.5, Density::Comfortable, CoverCaption::Title);
    assert_eq!(focus_metrics(16.25, 7.5, CoverCaption::Title), old);
}

#[test]
fn metrics_fill_the_row() {
    // 58rem fits 4 tiles of 11rem with 1.25rem gaps, not 5 (5*11 + 4*1.25 = 60).
    let compact = grid_metrics_at(58.0, 11.0, Density::Compact);
    let spacious = grid_metrics_at(58.0, 11.0, Density::Spacious);
    assert!(compact.columns > grid_metrics(58.0, 11.0).columns);
    assert!(spacious.columns <= grid_metrics(58.0, 11.0).columns);
    assert!(compact.gap_rem < GAP_REM && spacious.gap_rem > GAP_REM);
    assert!(compact.list_row_rem < LIST_ROW_REM && spacious.list_row_rem > LIST_ROW_REM);
    let m = grid_metrics(58.0, 11.0);
    assert_eq!(m.columns, 4);
    let used = m.tile_rem * 4.0 + GAP_REM * 3.0;
    assert!((used - 58.0).abs() < 0.01, "{used}");
    assert!(m.tile_rem >= 11.0);
    assert!((m.row_rem - (ROW_INSET_REM + m.tile_rem * 1.5 + CAPTION_REM + GAP_REM)).abs() < 1e-4);

    // Narrower than one tile: one column, tile keeps the preferred width.
    let m = grid_metrics(5.0, 11.0);
    assert_eq!(m.columns, 1);
    assert_eq!(m.tile_rem, 11.0);

    // Preferred width is clamped to the slider range.
    let m = grid_metrics(100.0, 2.0);
    assert!(m.tile_rem >= MIN_TILE_REM);
}

#[test]
fn whole_covers_keep_their_shape_without_shrinking_neighbors() {
    let close = |a: (f32, f32), b: (f32, f32)| {
        assert!(
            (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4,
            "{a:?} {b:?}"
        );
    };
    // A 2:3 box fills its cell; unknown art keeps the whole cell.
    let sizes = whole_sizes(&[Some(1.5), None], 10.0);
    close(sizes[0], (10.0, 15.0));
    close(sizes[1], (10.0, 15.0));
    // A shorter box (1.4 or 1.25) keeps full column width without shrinking a 2:3 neighbor.
    let sizes = whole_sizes(&[Some(1.5), Some(1.4), Some(1.25)], 10.0);
    close(sizes[0], (10.0, 15.0));
    close(sizes[1], (10.0, 14.0));
    close(sizes[2], (10.0, 12.5));
    // Square and wide art keep their own height, full width.
    let sizes = whole_sizes(&[Some(1.0), Some(0.5), Some(1.4)], 10.0);
    close(sizes[0], (10.0, 10.0));
    close(sizes[1], (10.0, 5.0));
    close(sizes[2], (10.0, 14.0));
    // Taller than the cell: as high as it, narrower.
    let sizes = whole_sizes(&[Some(2.0)], 10.0);
    close(sizes[0], (7.5, 15.0));
    // Nothing grows past its cell.
    for (w, h) in whole_sizes(&[Some(1.3), Some(1.7), Some(0.2), Some(f32::NAN)], 8.0) {
        assert!(w <= 8.0 + 1e-4 && h <= 12.0 + 1e-4);
    }
}

#[test]
fn rows() {
    assert_eq!(row_count(0, 4), 0);
    assert_eq!(row_count(4, 4), 1);
    assert_eq!(row_count(5, 4), 2);
    assert_eq!(row_count(5, 0), 5);
}

#[test]
fn keyboard_movement() {
    // 10 games in 4 columns:
    //  0 1 2 3
    //  4 5 6 7
    //  8 9
    let whole = 0..10;
    let mv = |c, s| move_in_sections(c, std::slice::from_ref(&whole), 4, s);
    assert_eq!(mv(None, Move::Down), Some(0));
    assert_eq!(mv(None, Move::Last), Some(9));
    assert_eq!(mv(Some(0), Move::Left), Some(0));
    assert_eq!(mv(Some(3), Move::Right), Some(4));
    assert_eq!(mv(Some(9), Move::Right), Some(9));
    assert_eq!(mv(Some(5), Move::Up), Some(1));
    assert_eq!(mv(Some(1), Move::Up), Some(1));
    assert_eq!(mv(Some(5), Move::Down), Some(9));
    // From the second row's end, down lands on the last game of the partial row.
    assert_eq!(mv(Some(7), Move::Down), Some(9));
    assert_eq!(mv(Some(9), Move::Down), Some(9));
    assert_eq!(mv(Some(6), Move::First), Some(0));
    assert_eq!(mv(Some(6), Move::PageDown(5)), Some(9));
    assert_eq!(mv(Some(6), Move::PageUp(1)), Some(2));
    let empty = 0..0;
    assert_eq!(
        move_in_sections(Some(3), std::slice::from_ref(&empty), 4, Move::Down),
        None
    );
    // A stale index beyond the list is clamped first.
    assert_eq!(mv(Some(42), Move::Left), Some(8));
}

#[test]
fn keyboard_movement_across_sections() {
    // Three sections in 3 columns:
    //  0 1 2      (Playing)
    //  3
    //  4 5        (Plan to play)
    //  6 7 8      (Not played)
    //  9 10 11
    let sections = [0..4, 4..6, 6..12];
    let mv = |c, s| move_in_sections(Some(c), &sections, 3, s);
    // Down keeps the column, landing on a shorter row's last game.
    assert_eq!(mv(1, Move::Down), Some(3));
    assert_eq!(mv(2, Move::Down), Some(3));
    // From a section's last row into the next section's first row.
    assert_eq!(mv(3, Move::Down), Some(4));
    assert_eq!(mv(2, Move::Up), Some(2));
    assert_eq!(mv(5, Move::Down), Some(7));
    assert_eq!(mv(11, Move::Down), Some(11));
    // Up into the previous section's last row, clamped to its length.
    assert_eq!(mv(8, Move::Up), Some(5));
    assert_eq!(mv(5, Move::Up), Some(3));
    assert_eq!(mv(4, Move::Up), Some(3));
    assert_eq!(mv(10, Move::Up), Some(7));
    // Left and Right run through the sections.
    assert_eq!(mv(3, Move::Right), Some(4));
    assert_eq!(mv(6, Move::Left), Some(5));
    // Pages count rows across sections.
    assert_eq!(mv(0, Move::PageDown(3)), Some(6));
    assert_eq!(mv(9, Move::PageUp(2)), Some(4));
    assert_eq!(mv(9, Move::PageUp(10)), Some(0));
    assert_eq!(mv(4, Move::Last), Some(11));
    assert_eq!(move_in_sections(None, &sections, 3, Move::Down), Some(0));
    assert_eq!(move_in_sections(Some(1), &[], 3, Move::Down), None);
    // One column (the list layout) is a plain list.
    assert_eq!(move_in_sections(Some(3), &sections, 1, Move::Down), Some(4));
    assert_eq!(move_in_sections(Some(4), &sections, 1, Move::Up), Some(3));
}

#[test]
fn column_edge_detection_respects_rows_and_sections() {
    let sections = [0..4, 4..6];
    let left: Vec<_> = (0..6)
        .map(|i| at_column_edge(i, &sections, 3, false))
        .collect();
    let right: Vec<_> = (0..6)
        .map(|i| at_column_edge(i, &sections, 3, true))
        .collect();
    assert_eq!(left, [true, false, false, true, true, false]);
    assert_eq!(right, [false, false, true, true, false, true]);
    assert!(
        (0..6).all(
            |i| at_column_edge(i, &sections, 1, false) && at_column_edge(i, &sections, 1, true)
        )
    );
}

#[test]
fn narrow_lists_drop_columns_in_order() {
    let cols = |w, chosen| list_columns_for(w, chosen, ListRowSize::Medium);
    let all = ListColumns {
        store: true,
        size: true,
        playtime: true,
        last_played: true,
        status: true,
        compat: true,
        score: true,
    };
    assert_eq!(cols(96.0, all), [true; 8]);
    // All 7 data columns + actions fit at 1080p (even at 1.25x scale and Large rows).
    assert_eq!(list_columns_for(78.0, all, ListRowSize::Large), [true; 8]);
    // Drops size, then compat, then score, then store, then playtime, then last played.
    assert_eq!(
        cols(70.0, all),
        [true, false, true, true, true, true, true, true]
    );
    assert_eq!(
        cols(62.0, all),
        [true, false, true, true, true, false, true, true]
    );
    assert_eq!(
        cols(56.0, all),
        [true, false, true, true, true, false, false, true]
    );
    assert_eq!(
        cols(49.0, all),
        [false, false, true, true, true, false, false, true]
    );
    assert_eq!(
        cols(42.0, all),
        [false, false, false, true, true, false, false, true]
    );
    assert_eq!(
        cols(20.0, all),
        [false, false, false, false, true, false, false, true]
    );
    // Respects disabled columns even on wide windows, including status.
    let default = ListColumns::default();
    assert_eq!(
        cols(96.0, default),
        [
            true,
            false,
            true,
            true,
            true,
            cfg!(target_os = "linux"),
            false,
            true
        ]
    );
    let minimal = ListColumns {
        store: false,
        size: true,
        playtime: false,
        last_played: false,
        status: false,
        compat: true,
        score: true,
    };
    assert_eq!(
        cols(96.0, minimal),
        [false, true, false, false, false, true, true, true]
    );
}

#[test]
fn list_row_size_scales_row_height_and_thumbnail() {
    let compact_row = list_row_rem(ListRowSize::Compact, Density::Comfortable);
    let medium_row = list_row_rem(ListRowSize::Medium, Density::Comfortable);
    let large_row = list_row_rem(ListRowSize::Large, Density::Comfortable);
    assert!((compact_row - 2.5).abs() < 1e-4);
    assert!((medium_row - 3.6).abs() < 1e-4);
    assert!((large_row - 4.9).abs() < 1e-4);
    assert!(
        list_row_rem(ListRowSize::Large, Density::Compact)
            < list_row_rem(ListRowSize::Large, Density::Comfortable)
    );
    assert!((list_thumb_rem(ListRowSize::Compact) - 1.94).abs() < 1e-4);
    assert!((list_thumb_rem(ListRowSize::Medium) - 4.5).abs() < 1e-4);
    assert!((list_thumb_rem(ListRowSize::Large) - 2.85).abs() < 1e-4);
    // Every (ListRowSize, Density) combination leaves vertical room for
    // each thumbnail so covers never clip outside their row.
    for size in [
        ListRowSize::Compact,
        ListRowSize::Medium,
        ListRowSize::Large,
    ] {
        for density in [Density::Compact, Density::Comfortable, Density::Spacious] {
            let row = list_row_rem(size, density);
            let thumb_h = list_thumb_rem_at(size, density) * list_thumb_shape(size).ratio();
            assert!(
                thumb_h + 0.25 <= row,
                "thumb height {thumb_h} overflows row height {row} for ({size:?}, {density:?})"
            );
        }
    }
    // Focus 3-line list rows keep a floor tall enough for Compact density and still
    // scale smoothly from Compact to Comfortable to Spacious.
    let focus_compact = focus_list_row_rem(Density::Compact);
    let focus_comfy = focus_list_row_rem(Density::Comfortable);
    let focus_spacious = focus_list_row_rem(Density::Spacious);
    assert!(focus_compact >= 4.35);
    assert!(focus_compact < focus_comfy && focus_comfy < focus_spacious);
}

#[test]
fn top_card_widths_scale_dynamically_by_count_and_viewport() {
    assert_eq!(top_card_widths(0, 60.0), (vec![], 0.0));

    // 1 game: fills full width, using the dedicated single-card height.
    let (w1, h1) = top_card_widths(1, 60.0);
    assert_eq!(w1, vec![60.0]);
    assert!((h1 - TOP_CARD_SINGLE_HEIGHT_REM).abs() < 1e-4);

    // 2 games on medium/wide viewports: 60% / 40% of usable width.
    let (w2, h2) = top_card_widths(2, 61.25);
    assert_eq!(w2.len(), 2);
    assert!((w2[0] - 36.0).abs() < 1e-4);
    assert!((w2[1] - 24.0).abs() < 1e-4);
    assert!((TOP_CARD_MIN_HEIGHT_REM..=TOP_CARD_MAX_HEIGHT_REM).contains(&h2));

    // 2 games on narrow viewports split evenly so neither card is cramped.
    let (w2_narrow, _) = top_card_widths(2, 30.0);
    assert_eq!(w2_narrow.len(), 2);
    assert!((w2_narrow[0] - w2_narrow[1]).abs() < 1e-4);
    assert!((w2_narrow[0] + w2_narrow[1] + GAP_REM - 30.0).abs() < 1e-4);

    // 3 games: 1.3fr / 1fr / 1fr filling the row exactly.
    let (w3, h3) = top_card_widths(3, 62.5);
    assert_eq!(w3.len(), 3);
    let used3: f32 = w3.iter().sum::<f32>() + 2.0 * GAP_REM;
    assert!((used3 - 62.5).abs() < 1e-3);
    assert!((w3[0] / w3[1] - 1.3).abs() < 1e-4);
    assert!((w3[1] - w3[2]).abs() < 1e-4);
    assert!((TOP_CARD_MIN_HEIGHT_REM..=TOP_CARD_MAX_HEIGHT_REM).contains(&h3));

    // 8 recent games cap at 4 on wide/ultrawide and step down on narrower
    // screens, always filling available_rem with zero overflow.
    for (available, expected_count, expected_ratio) in [
        (199.0, 4, 1.35),
        (144.0, 4, 1.35),
        (104.0, 4, 1.35),
        (69.0, 4, 1.35),
        (45.0, 3, 1.3),
        (30.0, 2, 1.0),
        (20.0, 1, 1.0),
    ] {
        let (w, h) = top_card_widths(8, available);
        assert_eq!(w.len(), expected_count, "available={available}");
        let used: f32 = w.iter().sum::<f32>() + GAP_REM * (expected_count - 1) as f32;
        assert!(
            (used - available).abs() < 1e-3,
            "available={available} used={used}"
        );
        if expected_count > 1 {
            assert!((w[0] / w[1] - expected_ratio).abs() < 1e-4);
            assert!(w[1..].iter().all(|&x| (x - w[1]).abs() < 1e-4));
            assert!((TOP_CARD_MIN_HEIGHT_REM..=TOP_CARD_MAX_HEIGHT_REM).contains(&h));
        } else {
            assert!((TOP_CARD_MIN_HEIGHT_REM..=TOP_CARD_SINGLE_HEIGHT_REM).contains(&h));
        }
    }

    // Favorites banners (`featured_first = false`) split evenly across up to 4
    // cards while filling the full row width.
    let (fav_w, fav_h) = top_card_widths_for(4, 104.0, false);
    assert_eq!(fav_w.len(), 4);
    assert!(fav_w.iter().all(|&x| (x - fav_w[0]).abs() < 1e-4));
    let fav_used: f32 = fav_w.iter().sum::<f32>() + 3.0 * GAP_REM;
    assert!((fav_used - 104.0).abs() < 1e-3);
    assert!((TOP_CARD_MIN_HEIGHT_REM..=TOP_CARD_MAX_HEIGHT_REM).contains(&fav_h));

    // Ultrawide height is capped instead of growing indefinitely.
    let (_, h_wide) = top_card_widths(8, 199.0);
    assert!((h_wide - TOP_CARD_MAX_HEIGHT_REM).abs() < 1e-4);
}

#[test]
fn ultrawide_list_uses_spare_space_without_expanding_the_action_buttons() {
    let shown = list_columns_for(176., ListColumns::default(), ListRowSize::Medium);
    let widths = list_widths(176., shown);
    assert_eq!(widths[COL_ACTIONS], LIST_COLUMNS[COL_ACTIONS]);
    let used: f32 = widths
        .iter()
        .zip(shown)
        .filter(|(_, visible)| *visible)
        .map(|(width, _)| width + LIST_GAP_REM)
        .sum();
    assert!((used / 176. - 0.61).abs() < 0.001);
    assert_eq!(list_widths(32., shown), LIST_COLUMNS);
}

#[test]
fn square_icon_rows_fit_every_size_and_density() {
    use irori_settings_schema::{FocusCoverSize as Size, IconStyle};
    for density in [Density::Compact, Density::Comfortable, Density::Spacious] {
        for (size, expected) in [(Size::Small, 64.), (Size::Medium, 80.), (Size::Large, 96.)] {
            let tile = icon_side(size);
            assert!((tile * 18. - expected).abs() < 0.001);
            for n in 1..=3 {
                let w = crate::layouts::focus_column_rem_at(n, tile, density) - EDGE_REM * 2.;
                let m = icon_metrics(
                    w,
                    IconStyle {
                        size,
                        hide_titles: true,
                    },
                    density,
                );
                let labels = icon_metrics(
                    w,
                    IconStyle {
                        size,
                        hide_titles: false,
                    },
                    density,
                );
                assert_eq!((m.columns, labels.columns), (n, n));
                assert!(m.row_rem > tile && m.row_rem < tile * 1.5);
                assert!((labels.row_rem - m.row_rem - 1.35).abs() < 0.001);
            }
        }
    }
}

#[test]
fn icon_navigation_reflows_from_selected_game() {
    let groups = [0..89, 89..1000];
    for w in [960., 1280., 1366., 1920., 2560.] {
        for rem in [18., 24.] {
            let m = icon_metrics(w / rem - 12., Default::default(), Density::Comfortable);
            assert_eq!(
                move_in_sections(Some(92), &groups, m.columns, Move::Down),
                Some(92 + m.columns)
            );
            assert_eq!(
                row_count(10_000, m.columns),
                10_000_usize.div_ceil(m.columns)
            );
        }
    }
}
