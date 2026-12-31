//! On-demand Ludusavi installation and save-folder lookup helpers layered on
//! top of [`crate::ludusavi`].

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, cmd_spec::CancellationToken};
use irori_ludusavi::client::Ludusavi;
use irori_ludusavi::preview::common_save_dir;
use once_cell::sync::Lazy;

use crate::{SavesDone, Svc};

/// Serialize on-demand Ludusavi installs so rapid clicks (e.g. toggling
/// automatic backup right after triggering a manual backup) never download two
/// copies concurrently.
static INSTALL_LOCK: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));

impl Svc {
    /// Return the available Ludusavi binary, downloading and installing the
    /// official managed build first when missing and supported on this host.
    ///
    /// `on_installing` is called right before a download starts so the UI can
    /// surface a non-blocking progress toast.
    pub async fn ensure_ludusavi(
        &self,
        cancel: CancellationToken,
        on_installing: impl FnOnce() + Send,
    ) -> Result<(Ludusavi, bool)> {
        if let Some(found) = self.ludusavi().await {
            return Ok((found, false));
        }
        let _guard = INSTALL_LOCK.lock().await;
        if let Some(found) = self.ludusavi().await {
            return Ok((found, false));
        }
        if self.is_isolated() || !crate::ludusavi::can_install() {
            bail!(
                "Ludusavi isn’t installed. Install it, or choose its program in Settings → Saves."
            );
        }
        on_installing();
        self.install_ludusavi(cancel).await?;
        let found = self
            .ludusavi()
            .await
            .context("Ludusavi finished installing, but Irori couldn’t locate its executable.")?;
        Ok((found, true))
    }

    /// Back up `id`'s saves now, automatically installing Ludusavi first when
    /// it isn't installed yet.
    pub async fn back_up_saves_or_install(
        &self,
        id: &GameId,
        on_installing: impl FnOnce() + Send,
    ) -> Result<SavesDone> {
        let _ = self
            .ensure_ludusavi(CancellationToken::new(), on_installing)
            .await?;
        self.back_up_saves(id).await
    }

    /// Locate the on-disk save folder for `id`:
    /// 1. Configured cloud-save folder (`savesPath` / `gogSaves`), if present.
    /// 2. Ludusavi dry-run preview (`backup --preview`), auto-installing
    ///    Ludusavi when missing.
    /// 3. Store-reported default cloud-save path, if it exists on disk.
    pub async fn find_save_folder(
        &self,
        id: &GameId,
        on_installing: impl FnOnce() + Send,
    ) -> Result<Option<PathBuf>> {
        let game = self.game(id).context("The game is not in the library")?;
        self.forget_stale_save_path(id);
        let settings = self.settings.game(id);

        if let Some(dir) = existing_configured_save_dir(&settings) {
            return Ok(Some(dir));
        }

        let (ludusavi, _) = self
            .ensure_ludusavi(CancellationToken::new(), on_installing)
            .await?;
        if let Some(title) = self.ludusavi_title(id).await? {
            let prefix = self.ludusavi_wine_prefix(&game);
            let op = ludusavi
                .preview_backup(&title, prefix.as_deref(), CancellationToken::new())
                .await?;
            if let Some(dir) = common_save_dir(&op.files).filter(|p| p.is_dir()) {
                return Ok(Some(dir));
            }
        }

        if let Some(store) = self.store(&id.runner)
            && store.supports_cloud_saves()
            && game.cloud_save_enabled
        {
            let app = self.settings.app();
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            if let Ok(raw) = store.default_save_path(&id.app_name, Some(&prefix)).await {
                let candidate = irori_core::paths::expand_home(raw.trim());
                if candidate.is_dir() {
                    return Ok(Some(candidate));
                }
            }
        }

        Ok(None)
    }
}

fn existing_configured_save_dir(settings: &irori_settings_schema::GameSettings) -> Option<PathBuf> {
    if !settings.saves_path.trim().is_empty() {
        let p = irori_core::paths::expand_home(settings.saves_path.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    for loc in &settings.gog_saves {
        if !loc.location.trim().is_empty() {
            let p = irori_core::paths::expand_home(loc.location.trim());
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}
