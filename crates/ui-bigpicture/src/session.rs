//! Persistent Big Picture session state across `Route::BigPicture` visits.
//!
//! Leaving Big Picture (for example to open a desktop setup screen) drops the
//! `BigPictureView` entity. Keeping the active tab,
//! grid selection, Library filter, and open game page in a GPUI global lets
//! returning to Big Picture resume right where the user left off.

use gpui_kit::{App, Entity, Global, SharedString, component::input::InputState};
use irori_core::{GameId, GameInfo};
use std::sync::Arc;

use crate::grid::FocusGrid;
use crate::model::LibraryFilter;
use crate::types::{HomeFocus, Tab};

/// Active screen inside an open Game Page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PageView {
    #[default]
    Hero,
    Options,
}

/// Active tab inside [`PageView::Hero`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeroTab {
    #[default]
    Overview,
    Achievements,
    News,
    Details,
}

impl HeroTab {
    pub fn id(self) -> &'static str {
        match self {
            Self::Overview => "bp-page-tab-overview",
            Self::Achievements => "bp-page-tab-achievements",
            Self::News => "bp-page-tab-news",
            Self::Details => "bp-page-tab-details",
        }
    }

    pub fn label(self) -> gpui_kit::SharedString {
        use irori_ui::i18n::t;
        match self {
            Self::Overview => t("bigpicture.page.tab.overview"),
            Self::Achievements => t("bigpicture.page.tab.achievements"),
            Self::News => t("bigpicture.page.tab.news"),
            Self::Details => t("bigpicture.page.tab.details"),
        }
    }
}

/// Interactive focus zone on [`PageView::Hero`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeroZone {
    #[default]
    ActionBar,
    TabBar,
    TabContent,
    Screenshots,
    AchievementsCard,
    About,
    Related,
}

/// Focus side inside [`PageView::Options`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OptionsFocus {
    Rail,
    #[default]
    Content,
}

/// Focus side inside [`HeroTab::Achievements`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AchFocus {
    #[default]
    Grid,
    Rail,
}

/// Where the Library tab's focus is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LibraryFocus {
    Chips(usize),
    #[default]
    Grid,
}

/// The Library tab's state: filter, the games it yields (derived when the
/// library, user data or filter change), focus, keyboard search and controller
/// on-screen keyboard.
pub struct LibraryTab {
    pub index_started: bool,
    pub index_ready: bool,
    pub filter: LibraryFilter,
    pub games: Vec<Arc<GameInfo>>,
    pub key: Option<(u64, usize, usize, LibraryFilter)>,
    pub focus: LibraryFocus,
    pub ix: usize,
    pub search: Entity<InputState>,
    pub searching: bool,
    pub osk: Option<crate::osk::OskState>,
}

impl LibraryTab {
    pub fn new(search: Entity<InputState>) -> Self {
        Self {
            index_started: false,
            index_ready: false,
            filter: LibraryFilter::default(),
            games: Vec::new(),
            key: None,
            focus: LibraryFocus::Grid,
            ix: 0,
            search,
            searching: false,
            osk: None,
        }
    }
}

/// Identity survives insertions, new shelf order and catalog refreshes while
/// one tab is not materialized. Indices remain a fallback for removed games.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub home: Option<(SharedString, GameId)>,
    pub library: Option<GameId>,
    pub focus: LibraryFocus,
    pub page: PageView,
    pub hero: HeroZone,
    pub hero_tab: HeroTab,
}

/// Snapshot of Big Picture's navigation state kept in memory across route
/// switches within the same application session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BigPictureSession {
    pub tab: Tab,
    pub grid: FocusGrid,
    pub home_focus: HomeFocus,
    pub library_filter: LibraryFilter,
    pub library_ix: usize,
    pub selected: Selection,
    pub page_id: Option<GameId>,
    pub show_log: bool,
}

impl Global for BigPictureSession {}

/// Read the last saved session state, if any.
pub fn load(cx: &App) -> Option<BigPictureSession> {
    cx.try_global::<BigPictureSession>().cloned()
}

/// Store the current Big Picture navigation state.
pub fn save(session: BigPictureSession, cx: &mut App) {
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
                selected: Selection::default(),
                page_id: Some(GameId::new(Runner::Gog, "cp2077")),
                show_log: true,
            };
            save(saved.clone(), cx);
            assert_eq!(load(cx), Some(saved));
        });
    }
}
