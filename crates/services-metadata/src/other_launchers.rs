//! The folders other launchers (Lutris, Bottles, Faugus Launcher) keep
//! games, prefixes and Wine builds in, read from their own data (only read)
//! into `irori_core_io::fs_guard::OtherLaunchers`, so no deletion of Irori's
//! (uninstall, prefix removal, storage cleanup) reaches them, imported or
//! not.

use irori_core_io::fs_guard::OtherLaunchers;

use crate::MetadataService;

impl MetadataService {
    /// Read the other launchers' folders again.
    pub async fn note_other_launchers(&self) {
        let paths = self.settings.app().launcher_paths.clone();
        let done = irori_core::task::spawn_blocking(move || {
            for (launcher, folders) in irori_extras::wine_launchers::found_folders_with(&paths) {
                OtherLaunchers::set_found(launcher, folders)?;
            }
            anyhow::Ok(())
        })
        .await;
        match done {
            Ok(Err(e)) => tracing::warn!("recording other launchers' folders: {e:#}"),
            Err(e) => tracing::warn!("reading other launchers' folders stopped: {e}"),
            Ok(Ok(())) => {}
        }
    }
}
