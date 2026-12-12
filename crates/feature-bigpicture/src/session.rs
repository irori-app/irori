//! Persistent Big Picture session state across `Route::BigPicture` visits.
//!
//! Leaving Big Picture (for example to open a desktop setup screen) drops the
//! [`BigPictureView`](crate::BigPictureView) entity. Keeping the active tab,
//! grid selection, Library filter, and open game page in a GPUI global lets
//! returning to Big Picture resume right where the user left off.

use gpui_kit::{App, Global};
use irori_core::GameId;

use crate::grid::FocusGrid;
use crate::model::LibraryFilter;
use crate::view::{HomeFocus, Tab};

/// Snapshot of Big Picture's navigation state kept in memory across route
/// switches within the same application session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BigPictureSession {
    pub tab: Tab,
    pub grid: FocusGrid,
    pub home_focus: HomeFocus,
    pub library_filter: LibraryFilter,
    pub library_ix: usize,
    pub page_id: Option<GameId>,
    pub show_log: bool,
}

impl Global for BigPictureSession {}

/// Read the last saved session state, if any.
pub(crate) fn load(cx: &App) -> Option<BigPictureSession> {
    cx.try_global::<BigPictureSession>().cloned()
}

/// Store the current Big Picture navigation state.
pub(crate) fn save(session: BigPictureSession, cx: &mut App) {
    cx.set_global(session);
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use irori_core::{GameId, Runner};

    use super::*;
    use crate::model::{Show, Sort, StatusFilter};

    #[gpui_kit::test]
    fn session_round_trips_navigation_state(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert!(load(cx).is_none());
            let mut grid = FocusGrid::default();
            grid.set(1, 2, &[4, 5]);
            let saved = BigPictureSession {
                tab: Tab::Library,
                grid,
                home_focus: HomeFocus::ShelfBar,
                library_filter: LibraryFilter {
                    show: Show::Favourites,
                    sort: Sort::MostPlayed,
                    status: StatusFilter::Installed,
                    query: "cyber".into(),
                },
                library_ix: 3,
                page_id: Some(GameId::new(Runner::Gog, "cp2077")),
                show_log: true,
            };
            save(saved.clone(), cx);
            assert_eq!(load(cx), Some(saved));
        });
    }
}
