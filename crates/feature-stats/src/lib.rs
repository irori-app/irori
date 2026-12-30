//! Activity hub (`StatsView`), playtime analytics, backlog tracking,
//! screenshot/journal memories, and Year in Review (`YearReviewView`).

mod i18n;
mod playtime_dialog;
mod stats;
#[cfg(test)]
mod ui_tests;

pub use i18n::CATALOGS;
pub use playtime_dialog::open_playtime_dialog;
pub use stats::StatsView;
pub use stats::year::{YEAR_REVIEW_CONTEXT, YearReviewView};

/// Register the co-located Activity and Year in Review translations and shared
/// `library.` catalog. Idempotent across repeated calls.
pub fn init() {
    i18n::register();
}
