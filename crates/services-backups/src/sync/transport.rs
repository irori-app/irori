//! Sync transport lookup and credential persistence (Folder, WebDAV, rclone,
//! Google Drive).

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use irori_core::Paths;
use irori_settings_schema::SyncMode;

use crate::Svc;

use super::target::{Target, WebDavLogin};
use super::{RcloneInfo, rclone};

fn login_file() -> PathBuf {
    Paths::get().config.join("sync").join("webdav.json")
}

impl Svc {
    /// The saved WebDAV user name, if any. Reads a secret: call it off the
    /// UI thread.
    pub fn webdav_username(&self) -> Option<String> {
        irori_secrets::load::<WebDavLogin>(&login_file())
            .map(|l| l.username)
            .filter(|u| !u.is_empty())
    }

    /// Keep the WebDAV login, or forget it with `None`.
    pub fn set_webdav_login(&self, login: Option<WebDavLogin>) -> Result<()> {
        match login {
            Some(login) => irori_secrets::write_json(&login_file(), &login)
                .context("The WebDAV login couldn’t be saved"),
            None => match std::fs::remove_file(login_file()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
        }
    }

    /// The rclone to run: the program chosen in settings, else the one
    /// installed. `None` when there is none.
    pub async fn rclone(&self) -> Option<rclone::Rclone> {
        let chosen = self.settings.app().sync.rclone_path.clone();
        rclone::Rclone::locate(&chosen).await
    }

    /// The installed rclone's program and version, and its remotes; `None`
    /// when rclone isn't found.
    pub async fn rclone_info(&self) -> Option<RcloneInfo> {
        let rclone = self.rclone().await?;
        let version = rclone
            .version()
            .await
            .inspect_err(|e| tracing::info!("asking rclone its version: {e:#}"))
            .ok();
        let remotes = match rclone.remotes().await {
            Ok(remotes) => Ok(remotes),
            Err(e) => Err(format!("{e:#}")),
        };
        Some(RcloneInfo {
            program: rclone.display(),
            version,
            remotes,
        })
    }

    pub(super) async fn sync_target(&self) -> Result<Option<Target>> {
        let prefs = self.settings.app().sync.clone();
        // Every sync and cloud copy starts here; rclone is a program of its
        // own, which the shared clients' resolver can't hold back.
        if !matches!(prefs.mode, SyncMode::Off | SyncMode::Folder) {
            self.ensure_online()?;
        }
        if prefs.mode == SyncMode::Rclone {
            let remote = prefs.rclone_remote.trim().to_string();
            if !rclone::is_remote(&remote) {
                bail!("Choose an rclone remote");
            }
            let rclone = self.rclone().await.context(
                "rclone isn’t installed. Install it, or choose its program in Settings → Backup.",
            )?;
            return Ok(Some(Target::Rclone { rclone, remote }));
        }
        let b = self.clone();
        self.spawn_blocking(move || b.blocking_sync_target())
            .await?
    }

    fn blocking_sync_target(&self) -> Result<Option<Target>> {
        let prefs = self.settings.app().sync.clone();
        Ok(match prefs.mode {
            SyncMode::Off | SyncMode::Rclone => None,
            SyncMode::Folder => Some(Target::Folder(irori_core::paths::expand_home(
                prefs.folder.trim(),
            ))),
            SyncMode::Webdav => {
                let url = prefs.webdav_url.trim().to_string();
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    bail!("Enter the address of a WebDAV folder");
                }
                let login = irori_secrets::read_json::<WebDavLogin>(&login_file())
                    .context("The WebDAV login couldn’t be opened")?
                    .unwrap_or_default();
                Some(Target::WebDav { url, login })
            }
            SyncMode::GoogleDrive => Some(self.build_gdrive_target()?),
        })
    }
}
