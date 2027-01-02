//! On-demand Ludusavi installation and save-folder lookup helpers layered on
//! top of [`crate::ludusavi`].

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Notice, NoticeLevel, cmd_spec::CancellationToken};
use irori_ludusavi::client::Ludusavi;
use irori_ludusavi::custom::{CustomConfig, validate_custom_save_folder};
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
        if !crate::ludusavi::can_install() {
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
    /// 1. Valid existing custom Ludusavi save folders (`iroriLudusaviSavePaths`)
    ///    or configured cloud-save folder (`savesPath` / `gogSaves`).
    /// 2. Ludusavi dry-run preview (`backup --preview`, including custom folders),
    ///    auto-installing Ludusavi when missing.
    /// 3. Store-reported default cloud-save path, if it exists on disk.
    pub async fn find_save_folder(
        &self,
        id: &GameId,
        on_installing: impl FnOnce() + Send,
    ) -> Result<Option<PathBuf>> {
        let game = self.game(id).context("The game is not in the library")?;
        self.forget_stale_save_path(id);
        let settings = self.settings.game(id);
        let settings_for_check = settings.clone();
        let home = dirs::home_dir();
        if let Some(dir) = self
            .spawn_blocking(move || {
                existing_configured_save_dir(&settings_for_check, home.as_deref())
            })
            .await
            .ok()
            .flatten()
        {
            return Ok(Some(dir));
        }

        let (ludusavi, _) = self
            .ensure_ludusavi(CancellationToken::new(), on_installing)
            .await?;
        if let Some((title, using_custom_title)) = self.ludusavi_title_resolved(id).await? {
            let prefix = self.ludusavi_wine_prefix(&game);
            let custom_cfg = self
                .prepare_custom_backup_config(id, &ludusavi, &title, using_custom_title)
                .await?;
            let custom = custom_cfg.as_ref().map(|(cfg, shared)| CustomConfig {
                dir: cfg.dir(),
                shared,
            });
            let op = ludusavi
                .preview_backup_with_config(
                    &title,
                    prefix.as_deref(),
                    custom,
                    CancellationToken::new(),
                )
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

    /// Back up `id`'s saves every `every` while its session lasts
    /// (`iroriLudusaviInterval`), one backup at a time, until `stop`.
    pub(crate) async fn back_up_while_playing(
        &self,
        id: GameId,
        title: String,
        every: std::time::Duration,
        stop: CancellationToken,
    ) {
        let mut told = false;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(every) => {}
            }
            match self.back_up_saves_inner(&id).await {
                Ok(done) if done.failed == 0 => tracing::info!(
                    "Ludusavi backed up {} files ({} bytes) of {id} while playing",
                    done.files,
                    done.bytes
                ),
                result => {
                    let error = match result {
                        Ok(done) => format!(
                            "{} files couldn’t be copied; the app log lists them.",
                            done.failed
                        ),
                        Err(e) => format!("{e:#}"),
                    };
                    tracing::warn!("Ludusavi backup of {id} while playing: {error}");
                    if !told {
                        told = true;
                        self.bus.notice(
                            Notice::new(
                                NoticeLevel::Warning,
                                format!("Saves of {title} weren’t fully backed up"),
                            )
                            .message(error)
                            .keys(
                                "shell.notice.ludusavi_backup_failed",
                                None,
                                &[("title", &title)],
                            )
                            .game(id.clone()),
                        );
                    }
                }
            }
        }
    }
}

/// The time between backups while playing, never under a minute.
pub(crate) fn backup_interval(minutes: u32) -> std::time::Duration {
    std::time::Duration::from_secs(u64::from(minutes.max(1)) * 60)
}

fn existing_configured_save_dir(
    settings: &irori_settings_schema::GameSettings,
    home: Option<&std::path::Path>,
) -> Option<PathBuf> {
    for raw in &settings.ludusavi_save_paths {
        if let Ok(p) = validate_custom_save_folder(raw, home, None, true) {
            return Some(p);
        }
    }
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
