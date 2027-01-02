//! Persistence for the post-update GitHub star prompt stored in
//! `state/app-update.json`.

use irori_core_io::json_store;

use super::AppUpdater;

impl AppUpdater {
    /// Whether the user has already clicked the GitHub star prompt on an update toast.
    pub fn github_star_clicked(&self) -> bool {
        self.saved.read().github_star_clicked
    }

    /// Remember that the user clicked the GitHub star button so future update
    /// toasts stop asking.
    pub fn mark_github_star_clicked(&self) {
        let mut saved = self.saved.read().clone();
        if saved.github_star_clicked {
            return;
        }
        saved.github_star_clicked = true;
        if let Err(e) = json_store::write(&self.file, &saved) {
            tracing::warn!("saving the update state: {e:#}");
        }
        *self.saved.write() = saved;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AppUpdater, InstallKind, RELEASES_API};

    #[test]
    fn github_star_click_persists_across_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app-update.json");
        let first = AppUpdater::with(
            RELEASES_API,
            file.clone(),
            "1.6.7",
            InstallKind::Manual,
            false,
        );
        assert!(!first.github_star_clicked());
        first.mark_github_star_clicked();
        assert!(first.github_star_clicked());

        let reloaded = AppUpdater::with(RELEASES_API, file, "1.6.8", InstallKind::Manual, false);
        assert!(reloaded.github_star_clicked());
    }
}
