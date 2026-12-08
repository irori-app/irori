//! The library's three ways to look at games (`iroriUi.libraryLayout`): the
//! cover grid, whose click opens a drawer about the game beside it; the
//! list; and Focus, a column of covers beside the selected game's page.
//! Pure rules over rem sizes and indices, so they can be unit-tested.

use irori_core::settings::{Density, FocusCoverSize, LibraryLayout};

use crate::grid;

/// The views in the order of the header's switch and of Alt+1…3.
pub const LAYOUTS: [LibraryLayout; 3] = [
    LibraryLayout::Grid,
    LibraryLayout::List,
    LibraryLayout::Focus,
];

/// The view after `layout` when cycling through them.
pub fn next_layout(layout: LibraryLayout) -> LibraryLayout {
    let ix = LAYOUTS.iter().position(|l| *l == layout).unwrap_or(0);
    LAYOUTS[(ix + 1) % LAYOUTS.len()]
}

/// Narrowest the grid's drawer gets, in rem.
pub const DRAWER_MIN_REM: f32 = 22.0;
/// Widest the grid's drawer gets, in rem.
pub const DRAWER_MAX_REM: f32 = 40.0;
/// Room the grid keeps beside the drawer, in rem: two small covers.
pub const DRAWER_GRID_MIN_REM: f32 =
    2.0 * grid::EDGE_REM + 2.0 * grid::MIN_TILE_REM + grid::GAP_REM;
/// How far one key press on the drawer's edge moves it, in rem.
pub const DRAWER_STEP_REM: f32 = 2.0;

/// The drawer's width for a `requested` width beside a library `available`
/// rem wide: within [`DRAWER_MIN_REM`] and [`DRAWER_MAX_REM`], and leaving
/// the grid [`DRAWER_GRID_MIN_REM`] while the window allows it. The minimum
/// wins in very narrow windows: a drawer narrower than that is unreadable.
pub fn drawer_width(requested: f32, available: f32) -> f32 {
    let max = DRAWER_MAX_REM
        .min(available - DRAWER_GRID_MIN_REM)
        .max(DRAWER_MIN_REM);
    if requested.is_finite() {
        requested.clamp(DRAWER_MIN_REM, max)
    } else {
        DRAWER_MIN_REM
    }
}

/// Cover width in the Focus view's column at the medium size, in rem.
pub const FOCUS_TILE_REM: f32 = 7.5;

/// Cover width in the Focus view's column at `size`
/// (`libraryFocusCoverSize`), in rem.
pub fn focus_tile_rem(size: FocusCoverSize) -> f32 {
    match size {
        FocusCoverSize::Small => 6.0,
        FocusCoverSize::Medium => FOCUS_TILE_REM,
        FocusCoverSize::Large => 9.5,
    }
}
/// Most covers in a row of the Focus view's column.
const FOCUS_MAX_COLUMNS: usize = 3;
/// Room the game page keeps beside the Focus view's column, in rem: the
/// width at which the page sets its cover beside its content.
pub const FOCUS_PAGE_MIN_REM: f32 = 50.0;

/// Narrowest the Focus sidebar gets in `List` mode, in rem.
pub const FOCUS_LIST_MIN_REM: f32 = 15.0;
/// Default width of the Focus sidebar in `List` mode, in rem.
pub const FOCUS_LIST_DEFAULT_REM: f32 = 19.0;
/// Widest the Focus sidebar gets in `List` mode, in rem.
pub const FOCUS_LIST_MAX_REM: f32 = 28.0;
/// How far one key press on the Focus divider moves a `List` sidebar, in rem.
pub const FOCUS_LIST_STEP_REM: f32 = 1.5;

/// Width of the Focus sidebar in `List` mode for a `requested` width beside
/// a library body `available` rem wide, preserving [`FOCUS_PAGE_MIN_REM`] for
/// the game page whenever the window allows it.
pub fn focus_list_width(requested: f32, available: f32) -> f32 {
    let max = FOCUS_LIST_MAX_REM
        .min(available - FOCUS_PAGE_MIN_REM)
        .max(FOCUS_LIST_MIN_REM);
    if requested.is_finite() {
        requested.clamp(FOCUS_LIST_MIN_REM, max)
    } else {
        FOCUS_LIST_DEFAULT_REM.clamp(FOCUS_LIST_MIN_REM, max)
    }
}

/// Width of the Focus view's column with `columns` covers `tile` rem wide
/// to a row at comfortable spacing, in rem.
pub fn focus_column_rem(columns: usize, tile: f32) -> f32 {
    focus_column_rem_at(columns, tile, Density::Comfortable)
}

/// Width of the Focus view's column with `columns` covers `tile` rem wide
/// to a row at `density`, in rem.
pub fn focus_column_rem_at(columns: usize, tile: f32, density: Density) -> f32 {
    let n = columns.max(1) as f32;
    let gap = grid::GAP_REM * density.spacing_scale();
    2.0 * grid::EDGE_REM + n * tile + (n - 1.0) * gap
}

/// Covers to a row in the Focus view's column for a library `width` rem
/// wide at `density`, while the page keeps [`FOCUS_PAGE_MIN_REM`].
pub fn focus_columns_at(width: f32, tile: f32, density: Density) -> usize {
    (1..=FOCUS_MAX_COLUMNS)
        .rev()
        .find(|n| width - focus_column_rem_at(*n, tile, density) >= FOCUS_PAGE_MIN_REM)
        .unwrap_or(1)
}

/// Covers to a row in the Focus view's column for `requested` (`0` = auto)
/// at `density`.
pub fn focus_columns_for_at(requested: u32, width: f32, tile: f32, density: Density) -> usize {
    let fit = focus_columns_at(width, tile, density);
    match requested {
        0 => fit,
        n => (n as usize).clamp(1, FOCUS_MAX_COLUMNS).min(fit),
    }
}

/// The column count nearest to a column dragged to `width` rem at `density`.
pub fn focus_columns_near_at(width: f32, tile: f32, density: Density) -> usize {
    if !width.is_finite() {
        return 1;
    }
    let gap = grid::GAP_REM * density.spacing_scale();
    let per = tile + gap;
    let n = ((width - 2.0 * grid::EDGE_REM + gap) / per).round();
    (n.max(1.0) as usize).min(FOCUS_MAX_COLUMNS)
}

/// Covers to a row in the Focus view's column for a library `width` rem
/// wide: as many as fit (up to three) while the page keeps
/// [`FOCUS_PAGE_MIN_REM`], and always one.
#[cfg(test)]
pub fn focus_columns(width: f32, tile: f32) -> usize {
    focus_columns_at(width, tile, Density::Comfortable)
}

/// Covers to a row in the Focus view's column for a library `width` rem
/// wide when the user asked for `requested` (`libraryFocusColumns`, 0 for
/// as many as fit): their number while the page beside keeps
/// [`FOCUS_PAGE_MIN_REM`], fewer in a window too narrow for it.
#[cfg(test)]
pub fn focus_columns_for(requested: u32, width: f32, tile: f32) -> usize {
    focus_columns_for_at(requested, width, tile, Density::Comfortable)
}

/// The column count nearest to a column dragged to `width` rem, from one to
/// [`FOCUS_MAX_COLUMNS`], for covers `tile` rem wide.
#[cfg(test)]
pub fn focus_columns_near(width: f32, tile: f32) -> usize {
    focus_columns_near_at(width, tile, Density::Comfortable)
}

/// Whether a library body `width` rem wide holds the Focus view's column
/// of covers `tile` rem wide and the game page beside it
/// (`libraryAutoLayout` shows Focus from there). Measured from the room
/// the page needs, not a fixed breakpoint.
pub fn wide_enough_for_focus(width: f32, tile: f32) -> bool {
    width - focus_column_rem(1, tile) >= FOCUS_PAGE_MIN_REM
}

/// With `libraryAutoLayout`: the view to switch to when the window is
/// `wide` ([`wide_enough_for_focus`]) and was `was_wide` at the last frame
/// (`None` at the first). Only a crossing (or the first frame) switches,
/// and only between the grid and Focus, so a view the user picks holds
/// until the window crosses the line again, and the list stays.
pub fn auto_layout(
    layout: LibraryLayout,
    was_wide: Option<bool>,
    wide: bool,
) -> Option<LibraryLayout> {
    if layout == LibraryLayout::List || was_wide == Some(wide) {
        return None;
    }
    let wanted = if wide {
        LibraryLayout::Focus
    } else {
        LibraryLayout::Grid
    };
    (layout != wanted).then_some(wanted)
}

/// What a click on a game does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// Open the game's page.
    Open,
    /// Select the game: the drawer (grid) or the page beside (Focus) shows it.
    Select,
    /// Pick or unpick it for bulk actions.
    Pick,
    /// Pick every game from the last pick to it.
    Extend,
}

/// What a click with `count` presses does in `layout`. Shift and Ctrl (Cmd
/// on macOS) pick games as before, and so does any click in selection mode.
/// The list opens the page; the grid and Focus select on the first click
/// and open the page on the second.
pub fn click(
    layout: LibraryLayout,
    count: usize,
    shift: bool,
    secondary: bool,
    picking: bool,
) -> Click {
    if shift {
        Click::Extend
    } else if secondary || picking {
        Click::Pick
    } else if layout == LibraryLayout::List || count >= 2 {
        Click::Open
    } else {
        Click::Select
    }
}

/// The index the view selects in a list of `len` games after it changed (a
/// filter, a search, a new view): `found`, the selected game's new place,
/// when it is still shown. Otherwise Focus (`always`) moves to the game now
/// at the selection's old place `last`, or the first, so its page never
/// stands empty; the grid's drawer closes (`None`).
pub fn keep_selection(
    found: Option<usize>,
    last: Option<usize>,
    len: usize,
    always: bool,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match found {
        Some(ix) if ix < len => Some(ix),
        _ if always => Some(last.unwrap_or(0).min(len - 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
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
    fn clicks_select_in_the_grid_and_focus_and_open_in_the_list() {
        use LibraryLayout::*;
        assert_eq!(click(Grid, 1, false, false, false), Click::Select);
        assert_eq!(click(Grid, 2, false, false, false), Click::Open);
        assert_eq!(click(Focus, 1, false, false, false), Click::Select);
        assert_eq!(click(Focus, 2, false, false, false), Click::Open);
        assert_eq!(click(List, 1, false, false, false), Click::Open);
        // Picking for bulk actions wins in every view.
        for layout in LAYOUTS {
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
}
