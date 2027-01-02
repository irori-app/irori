//! Geometry of the cover grid and keyboard movement within it. Pure
//! functions over logical pixels and rem sizes so they can be unit-tested.

use std::ops::Range;

use irori_settings_schema::settings::{
    CoverCaption, CoverShape, Density, ListColumns, ListRowSize,
};

/// One entry of the virtual list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Top,
    /// Room for the toolbar under the top row (see `toolbar.rs`).
    Toolbar,
    Heading,
    /// The heading of `the corresponding group`.
    GroupHeading(usize),
    ListHeader,
    /// The games at `start..end` of the shown list.
    GridRow {
        start: usize,
        end: usize,
    },
    ListRow(usize),
    /// One compact single-column row inside Focus `List` mode.
    FocusListRow(usize),
}

/// Gap between tiles, in rem.
pub const GAP_REM: f32 = 1.25;
/// Room under the cover for the title and status lines, in rem.
pub const CAPTION_REM: f32 = 2.75;
/// Room under the cover for the title alone, in rem.
pub const TITLE_ONLY_REM: f32 = 1.75;

/// Room under each cover for what `caption` writes there, in rem.
fn caption_rem(caption: CoverCaption) -> f32 {
    match caption {
        CoverCaption::Full => CAPTION_REM,
        CoverCaption::Title => TITLE_ONLY_REM,
        CoverCaption::Hover | CoverCaption::None => 0.0,
    }
}

/// Maximum number of top-section cards shown in one row on wide displays.
pub const TOP_CARD_MAX_VISIBLE: usize = 4;
/// Cap on a multi-card top-section banner's height, in rem.
pub const TOP_CARD_MAX_HEIGHT_REM: f32 = 11.0;
/// Height of a single full-width top-section banner on desktop viewports, in rem.
pub const TOP_CARD_SINGLE_HEIGHT_REM: f32 = 11.5;
/// Floor on a top-section card's height on narrow windows, in rem.
pub const TOP_CARD_MIN_HEIGHT_REM: f32 = 9.0;
/// Ultra-compact height of the top section's collapsible eyebrow row, in rem.
pub const TOP_EYEBROW_REM: f32 = 1.75;
/// Minimum horizontal room for 4, 3, and 2 top-section cards, in rem.
const TOP_CARD_4_MIN_REM: f32 = 59.0;
const TOP_CARD_3_MIN_REM: f32 = 38.75;
const TOP_CARD_2_MIN_REM: f32 = 24.0;

/// Width of each visible "Continue playing" card and the row's shared card
/// height (in rem) across `available_rem` horizontal room.
pub fn top_card_widths(count: usize, available_rem: f32) -> (Vec<f32>, f32) {
    top_card_widths_for(count, available_rem, true)
}

/// Width of each visible top-section banner and the row's shared height (in rem).
///
/// The row fills `available_rem` exactly without horizontal overflow or clipped
/// edge cards, capping at [`TOP_CARD_MAX_VISIBLE`] (4) cards on wide screens
/// and stepping down to 3, 2, or 1 card as the viewport narrows. When
/// `featured_first` is true (`Continue playing`), the first card receives a
/// soft featured proportion (`1.35fr` at 4 cards); when false (`Favorites`),
/// multi-card rows distribute widths equally.
pub fn top_card_widths_for(
    count: usize,
    available_rem: f32,
    featured_first: bool,
) -> (Vec<f32>, f32) {
    if count == 0 {
        return (Vec::new(), 0.0);
    }
    let available = available_rem.max(TOP_CARD_MIN_HEIGHT_REM);
    let max_visible = if available >= TOP_CARD_4_MIN_REM {
        TOP_CARD_MAX_VISIBLE
    } else if available >= TOP_CARD_3_MIN_REM {
        3
    } else if available >= TOP_CARD_2_MIN_REM {
        2
    } else {
        1
    };
    let visible = count.min(max_visible);
    if visible == 1 {
        let h =
            (available * (9.0 / 16.0)).clamp(TOP_CARD_MIN_HEIGHT_REM, TOP_CARD_SINGLE_HEIGHT_REM);
        return (vec![available], h);
    }
    let gaps = GAP_REM * (visible - 1) as f32;
    let usable = (available - gaps).max(visible as f32);
    let hero_weight = if !featured_first {
        1.0
    } else {
        match visible {
            4 => 1.35,
            3 => 1.3,
            2 if available >= TOP_CARD_3_MIN_REM => 1.5,
            _ => 1.0,
        }
    };
    let total_weight = hero_weight + (visible - 1) as f32;
    let first = usable * (hero_weight / total_weight);
    let rest = (usable - first) / (visible - 1) as f32;
    let mut widths = Vec::with_capacity(visible);
    widths.push(first);
    widths.resize(visible, rest);
    let h = (available * 0.106).clamp(TOP_CARD_MIN_HEIGHT_REM, TOP_CARD_MAX_HEIGHT_REM);
    (widths, h)
}
/// Space above each row so a focused tile's ring is not clipped, in rem.
pub const ROW_INSET_REM: f32 = 0.25;
/// Horizontal content inset of the scroll region, in rem.
pub const EDGE_REM: f32 = 1.5;
/// Height of one list-layout row, in rem.
pub const LIST_ROW_REM: f32 = 2.5;
/// Height of a section heading row, in rem.
pub const HEADING_REM: f32 = 2.75;
/// Cover aspect ratio (height / width).
pub const COVER_RATIO: f32 = 1.5;
/// Tile width bounds for the size slider, in rem.
pub const MIN_TILE_REM: f32 = 7.0;
pub const MAX_TILE_REM: f32 = 16.0;

/// Indices into [`LIST_COLUMNS`] and the visibility array returned by
/// [`list_columns_for`].
pub const COL_STORE: usize = 0;
pub const COL_SIZE: usize = 1;
pub const COL_PLAYTIME: usize = 2;
pub const COL_LAST_PLAYED: usize = 3;
pub const COL_STATUS: usize = 4;
pub const COL_COMPAT: usize = 5;
pub const COL_SCORE: usize = 6;
pub const COL_ACTIONS: usize = 7;

/// List column widths, in rem (store, size, playtime, last played, status,
/// compat, score, actions).
pub const LIST_COLUMNS: [f32; 8] = [5.75, 5.25, 7.25, 7.5, 6.5, 6.75, 4.5, 7.25];
pub fn list_thumb_shape(size: ListRowSize) -> CoverShape {
    match size {
        ListRowSize::Compact => CoverShape::Square,
        ListRowSize::Medium => CoverShape::Banner,
        ListRowSize::Large => CoverShape::Portrait,
    }
}

/// Width of a list row's thumbnail, in rem.
pub const LIST_THUMB_REM: f32 = 1.94;
/// Gap between list cells (`gap_4`), in rem.
pub const LIST_GAP_REM: f32 = 1.0;
/// Narrowest the title column gets before a data column is dropped, in rem.
const LIST_TITLE_MIN_REM: f32 = 11.0;
/// Data columns in the order narrow lists drop them: size, compat, score,
/// store, playtime, last played. Status (if enabled) and the actions always stay.
const LIST_DROP_ORDER: [usize; 6] = [
    COL_SIZE,
    COL_COMPAT,
    COL_SCORE,
    COL_STORE,
    COL_PLAYTIME,
    COL_LAST_PLAYED,
];

/// Keep roughly 39% for the title on wide windows. Actions stay compact.
pub fn list_widths(available: f32, shown: [bool; 8]) -> [f32; 8] {
    let mut widths = LIST_COLUMNS;
    let mut used = 0.;
    let mut flexible = 0;
    for (i, visible) in shown.iter().enumerate() {
        if *visible {
            used += widths[i] + LIST_GAP_REM;
            if i != COL_ACTIONS {
                flexible += 1;
            }
        }
    }
    let extra = (available * 0.61 - used).max(0.) / flexible.max(1) as f32;
    for (i, w) in widths.iter_mut().enumerate() {
        if shown[i] && i != COL_ACTIONS {
            *w += extra;
        }
    }
    widths
}

pub fn list_row_rem(size: ListRowSize, density: Density) -> f32 {
    let base = match size {
        ListRowSize::Compact => LIST_ROW_REM,
        ListRowSize::Medium => 3.6,
        ListRowSize::Large => 4.9,
    };
    base * density.row_scale()
}

/// Width of a list row's thumbnail for `size`, in rem.
pub fn list_thumb_rem(size: ListRowSize) -> f32 {
    match size {
        ListRowSize::Compact => LIST_THUMB_REM,
        ListRowSize::Medium => 4.5,
        ListRowSize::Large => 2.85,
    }
}

/// Width of a list row's thumbnail for `size` and `density`, in rem. Scales
/// down alongside compact row heights so a 2:3 cover never overflows its row.
pub fn list_thumb_rem_at(size: ListRowSize, density: Density) -> f32 {
    list_thumb_rem(size) * density.row_scale().min(1.0)
}

/// Which of [`LIST_COLUMNS`] fit in `available_rem` beside the thumbnail and a
/// readable title, keeping only columns enabled in `chosen`, sized for a list
/// row thumbnail of `row_size`.
pub fn list_columns_for(
    available_rem: f32,
    chosen: ListColumns,
    row_size: ListRowSize,
) -> [bool; 8] {
    let thumb = list_thumb_rem(row_size);
    let needed = |shown: &[bool; 8]| {
        let columns: f32 = LIST_COLUMNS
            .iter()
            .zip(shown)
            .filter(|(_, shown)| **shown)
            .map(|(w, _)| w + LIST_GAP_REM)
            .sum();
        thumb + LIST_GAP_REM + LIST_TITLE_MIN_REM + columns
    };
    let mut shown = [
        chosen.store,
        chosen.size,
        chosen.playtime,
        chosen.last_played,
        chosen.status,
        chosen.compat,
        chosen.score,
        true,
    ];
    for column in LIST_DROP_ORDER {
        if needed(&shown) <= available_rem {
            break;
        }
        shown[column] = false;
    }
    shown
}

/// Height of one compact 3-line list row in Focus `List` mode at `density`, in rem.
/// Keeps a 4.35 rem floor so Compact density still fits all three lines cleanly.
pub fn focus_list_row_rem(density: Density) -> f32 {
    (4.65 * density.row_scale()).max(4.35)
}

/// Resolved layout of the grid for one viewport width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridMetrics {
    pub columns: usize,
    /// Tile width in rem: the preferred size stretched so tiles fill the row.
    pub tile_rem: f32,
    /// Height of one grid row in rem (inset, cover, caption and gap).
    pub row_rem: f32,
    /// Gap between tiles, in rem.
    pub gap_rem: f32,
    /// Height of one list-layout row, in rem.
    pub list_row_rem: f32,
    /// Height of one Focus compact-list row, in rem.
    pub focus_list_row_rem: f32,
}

/// Fit tiles of at least `preferred_rem` into `available_rem` with `GAP_REM`
/// between them, then widen them to fill the row exactly. Tiles never grow
/// past one and a half times the preferred width (very narrow windows with a
/// single column).
pub fn grid_metrics(available_rem: f32, preferred_rem: f32) -> GridMetrics {
    grid_metrics_at(available_rem, preferred_rem, Density::Comfortable)
}

/// [`grid_metrics`] at a density: covers, gaps and list rows scaled by it.
pub fn grid_metrics_at(available_rem: f32, preferred_rem: f32, density: Density) -> GridMetrics {
    grid_metrics_for(available_rem, preferred_rem, density, CoverCaption::Full)
}

/// [`grid_metrics_at`] with `caption` under each cover.
pub fn grid_metrics_for(
    available_rem: f32,
    preferred_rem: f32,
    density: Density,
    caption: CoverCaption,
) -> GridMetrics {
    grid_metrics_shaped(
        available_rem,
        preferred_rem,
        density,
        caption,
        CoverShape::Portrait,
    )
}

/// [`grid_metrics_for`] with covers of `shape` (`coverShape`): the cover
/// size `preferred_rem` is a box's width, which squares and banners widen
/// by [`CoverShape::width_scale`], and rows are as tall as the shape.
pub fn grid_metrics_shaped(
    available_rem: f32,
    preferred_rem: f32,
    density: Density,
    caption: CoverCaption,
    shape: CoverShape,
) -> GridMetrics {
    let preferred = preferred_rem.clamp(MIN_TILE_REM, MAX_TILE_REM)
        * density.cover_scale()
        * shape.width_scale();
    let gap = GAP_REM * density.spacing_scale();
    let available = available_rem.max(preferred);
    let columns = (((available + gap) / (preferred + gap)).floor() as usize).max(1);
    let fill = (available - gap * (columns as f32 - 1.0)) / columns as f32;
    let tile_rem = fill.min(preferred * 1.5).max(preferred.min(available));
    GridMetrics {
        columns,
        tile_rem,
        row_rem: ROW_INSET_REM + tile_rem * shape.ratio() + caption_rem(caption) + gap,
        gap_rem: gap,
        list_row_rem: LIST_ROW_REM * density.row_scale(),
        focus_list_row_rem: focus_list_row_rem(density),
    }
}

/// The Focus view's column at comfortable spacing.
pub fn focus_metrics(available_rem: f32, tile_rem: f32, caption: CoverCaption) -> GridMetrics {
    focus_metrics_at(available_rem, tile_rem, Density::Comfortable, caption)
}

/// The Focus view's column: covers `tile_rem` wide with spacing scaled by
/// `density`, as many to a row as `available_rem` holds.
pub fn focus_metrics_at(
    available_rem: f32,
    tile_rem: f32,
    density: Density,
    caption: CoverCaption,
) -> GridMetrics {
    let gap = GAP_REM * density.spacing_scale();
    let columns = (((available_rem + gap) / (tile_rem + gap) + 1e-4).floor() as usize).max(1);
    GridMetrics {
        columns,
        tile_rem,
        row_rem: ROW_INSET_REM + tile_rem * COVER_RATIO + caption_rem(caption) + gap,
        gap_rem: gap,
        list_row_rem: LIST_ROW_REM * density.row_scale(),
        focus_list_row_rem: focus_list_row_rem(density),
    }
}

/// Width and height in rem of each cover drawn whole in a row of cells
/// `tile_rem` wide and [`COVER_RATIO`] tall, from each picture's height over
/// width (`None` while unknown: the whole cell). Each picture fits inside its
/// own cell at its natural aspect ratio without shrinking neighboring covers
/// in the same row, keeping column edges aligned across rows.
pub fn whole_sizes(aspects: &[Option<f32>], tile_rem: f32) -> Vec<(f32, f32)> {
    let cell_h = tile_rem * COVER_RATIO;
    aspects
        .iter()
        .map(|a| match a.filter(|r| r.is_finite() && *r > 0.0) {
            None => (tile_rem, cell_h),
            Some(ratio) if ratio > COVER_RATIO => (cell_h / ratio, cell_h),
            Some(ratio) => (tile_rem, tile_rem * ratio),
        })
        .collect()
}

/// Screens of covers the library keeps decoded: the one shown plus one
/// adjacent screen, so scrolling back a little never reloads art.
const SCREENS_CACHED: usize = 2;
/// Fewest decoded images the library keeps, for tiny windows.
pub const MIN_CACHED_IMAGES: usize = 24;
/// Hard ceiling on decoded covers retained in the library's image cache so 4K
/// / ultrawide viewports with small tiles do not retain hundreds of textures.
pub const MAX_CACHED_IMAGES: usize = 64;

/// Decoded images the library's image cache should hold for a viewport
/// `viewport_rem` tall showing rows `row_rem` tall of `per_row` images, plus
/// `extra` images outside the rows (the top section). Each cover costs its
/// pixels twice, in memory and in the GPU atlas, so this follows what fits on
/// screen while staying bounded by [`MAX_CACHED_IMAGES`].
pub fn cached_images(per_row: usize, row_rem: f32, viewport_rem: f32, extra: usize) -> usize {
    let rows = (viewport_rem / row_rem.max(1.0)).ceil() as usize + 1;
    (per_row.max(1) * rows * SCREENS_CACHED + extra).clamp(MIN_CACHED_IMAGES, MAX_CACHED_IMAGES)
}

/// Rows needed for `count` tiles.
pub fn row_count(count: usize, columns: usize) -> usize {
    count.div_ceil(columns.max(1))
}

/// A keyboard movement in the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    /// Start of the library.
    First,
    /// End of the library.
    Last,
    /// One page of `rows` rows up.
    PageUp(usize),
    /// One page of `rows` rows down.
    PageDown(usize),
}

/// Index focused after a movement in a list split into `sections`
/// (consecutive ranges, each starting on a new row; `[0..len]` for one
/// list). With nothing focused yet, any movement focuses the first game.
/// Up/Down keep the column, cross into the next or previous section, and land
/// on a row's last game when it is shorter; Left/Right run through the
/// sections as one list.
pub fn move_in_sections(
    current: Option<usize>,
    sections: &[Range<usize>],
    columns: usize,
    step: Move,
) -> Option<usize> {
    let len = sections.last()?.end;
    if len == 0 {
        return None;
    }
    let columns = columns.max(1);
    let last = len - 1;
    let Some(ix) = current.map(|i| i.min(last)) else {
        return Some(if step == Move::Last { last } else { 0 });
    };
    Some(match step {
        Move::Left => ix.saturating_sub(1),
        Move::Right => (ix + 1).min(last),
        Move::Up => row_step(ix, sections, columns, false),
        Move::Down => row_step(ix, sections, columns, true),
        Move::First => 0,
        Move::Last => last,
        Move::PageUp(rows) => {
            (0..rows.max(1)).fold(ix, |ix, _| row_step(ix, sections, columns, false))
        }
        Move::PageDown(rows) => {
            (0..rows.max(1)).fold(ix, |ix, _| row_step(ix, sections, columns, true))
        }
    })
}

/// Whether `ix` sits on the leftmost (`right == false`) or rightmost
/// (`right == true`) column of its row inside `sections`.
///
/// Used by desktop 2D controller navigation so pressing `Left` on column 0 of
/// any row returns to the sidebar (instead of wrapping to the previous row) and
/// pressing `Right` at the end of a row enters a side panel or stops cleanly.
pub fn at_column_edge(ix: usize, sections: &[Range<usize>], columns: usize, right: bool) -> bool {
    let Some(section) = sections.iter().find(|r| r.contains(&ix)) else {
        return false;
    };
    let columns = columns.max(1);
    let col = (ix - section.start) % columns;
    if right {
        col + 1 == columns || ix + 1 == section.end
    } else {
        col == 0
    }
}

/// The game one row below (or above) `ix` in the same column, clamped to a
/// shorter row; `ix` itself at the end of the list.
fn row_step(ix: usize, sections: &[Range<usize>], columns: usize, down: bool) -> usize {
    let Some(s) = sections.iter().position(|r| r.contains(&ix)) else {
        return ix;
    };
    let section = &sections[s];
    let row_start = |range: &Range<usize>, row: usize| range.start + row * columns;
    let row = (ix - section.start) / columns;
    let column = (ix - section.start) % columns;
    let target =
        |range: &Range<usize>, row: usize| (row_start(range, row) + column).min(range.end - 1);
    if down {
        if row + 1 < row_count(section.len(), columns) {
            target(section, row + 1)
        } else {
            sections[s + 1..]
                .iter()
                .find(|r| !r.is_empty())
                .map_or(ix, |next| target(next, 0))
        }
    } else if row > 0 {
        target(section, row - 1)
    } else {
        sections[..s]
            .iter()
            .rev()
            .find(|r| !r.is_empty())
            .map_or(ix, |prev| target(prev, row_count(prev.len(), columns) - 1))
    }
}

use irori_settings_schema::{FocusCoverSize, IconStyle};
// Desktop is 18 logical pixels per rem at the default interface scale.
pub fn icon_side(size: FocusCoverSize) -> f32 {
    match size {
        FocusCoverSize::Small => 64. / 18.,
        FocusCoverSize::Medium => 80. / 18.,
        FocusCoverSize::Large => 96. / 18.,
    }
}
pub fn icon_metrics(available: f32, style: IconStyle, density: Density) -> GridMetrics {
    let tile_rem = icon_side(style.size);
    let gap_rem = GAP_REM * density.spacing_scale();
    let columns = (((available + gap_rem) / (tile_rem + gap_rem) + 1e-4).floor() as usize).max(1);
    let caption = if style.hide_titles { 0. } else { 1.35 };
    GridMetrics {
        columns,
        tile_rem,
        gap_rem,
        row_rem: ROW_INSET_REM + tile_rem + caption + gap_rem * 0.55,
        list_row_rem: LIST_ROW_REM * density.row_scale(),
        focus_list_row_rem: focus_list_row_rem(density),
    }
}
