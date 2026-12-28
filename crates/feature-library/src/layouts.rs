//! The library's three ways to look at games (`iroriUi.libraryLayout`): the
//! cover grid, whose click opens a drawer about the game beside it; the
//! list; and Focus, a column of covers beside the selected game's page.
//! Pure rules over rem sizes and indices, so they can be unit-tested.

use irori_settings_schema::settings::{Density, FocusCoverSize, LibraryLayout};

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
/// Every view selects on the first click and opens the game page on the second.
pub fn click(
    _layout: LibraryLayout,
    count: usize,
    shift: bool,
    secondary: bool,
    picking: bool,
) -> Click {
    if shift {
        Click::Extend
    } else if secondary || picking {
        Click::Pick
    } else if count >= 2 {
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
mod tests;
