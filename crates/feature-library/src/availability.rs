//! Which installed games have their files missing (an unmounted drive, a
//! deleted folder). Checked in the background once per library revision for
//! every installed game at once, instead of one check per visible tile.

use std::collections::HashSet;
use std::sync::Arc;

use irori_core::GameId;
use irori_services::LibrarySnapshot;

/// Results of the last availability check.
#[derive(Debug, Default)]
pub struct Availability {
    /// Library revision `missing` was computed for.
    revision: u64,
    missing: Arc<HashSet<GameId>>,
    /// Revision a running check was started for.
    pending: Option<u64>,
}

impl Availability {
    /// Installed games whose files were not found. A new `Arc` is published
    /// only when the set changes.
    pub fn missing(&self) -> &Arc<HashSet<GameId>> {
        &self.missing
    }

    /// Whether a check for `revision` should start; marks it as running.
    pub fn start(&mut self, revision: u64) -> bool {
        if self.revision == revision || self.pending == Some(revision) {
            return false;
        }
        self.pending = Some(revision);
        true
    }

    /// Record the result of a check. Results for an older revision than the
    /// current one are dropped. Returns whether the missing set changed.
    pub fn finish(&mut self, revision: u64, missing: HashSet<GameId>) -> bool {
        if self.pending == Some(revision) {
            self.pending = None;
        }
        if revision < self.revision {
            return false;
        }
        self.revision = revision;
        if *self.missing == missing {
            return false;
        }
        self.missing = Arc::new(missing);
        true
    }
}

/// Games worth checking: installed, with an install folder, not a web app and
/// not managed by another launcher.
pub fn candidates(library: &LibrarySnapshot) -> Vec<GameId> {
    library
        .games
        .iter()
        .filter(|g| {
            g.is_installed
                && g.browser_url.is_none()
                && g.third_party_managed_app.is_none()
                && g.install_path().is_some()
        })
        .map(|g| g.id())
        .collect()
}

#[cfg(test)]
#[path = "availability_tests.rs"]
mod tests;
