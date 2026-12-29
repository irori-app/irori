//! Accessors for the game page UI tests.
use super::{GamePage, InfoTab, Pixels};

impl GamePage {
    /// Bottom edge of the "More actions" button last measured during prepaint.
    pub(crate) fn more_anchor_bottom(&self) -> Option<Pixels> {
        self.more_anchor_bottom.get()
    }

    pub(crate) fn active_tab(&self) -> InfoTab {
        self.tab
    }
}
