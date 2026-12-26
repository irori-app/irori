//! Activity hub (`StatsView`), playtime analytics, backlog tracking,
//! screenshot/journal memories, and Year in Review (`YearReviewView`).

use std::sync::Once;

use irori_ui::i18n::{Catalogs, WORKSPACE_CATALOGS};

mod playtime_dialog;
mod stats;
#[cfg(test)]
mod ui_tests;

pub use playtime_dialog::open_playtime_dialog;
pub use stats::StatsView;
pub use stats::year_view::{YEAR_REVIEW_CONTEXT, YearReviewView};

/// Scoped `library.` catalog reused by the Activity and Year in Review views.
pub static CATALOGS: Catalogs = WORKSPACE_CATALOGS.scoped("library.");

/// Register the `library.` translations used by Activity and Year in Review.
/// Idempotent across repeated calls.
pub fn init() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| irori_ui::i18n::register(CATALOGS));
}
