//! Cloud save resolution, snapshots, and post-session uploads.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;
use irori_core::{GameId, GameInfo, Notice, NoticeLevel, SaveConflict, StatusKind, SyncDirection};
use serde_json::Value;

use crate::Backend;

use super::SAVE_SYNC_TIMEOUT;
use super::move_install::holds_files;

impl Backend {
    /// Resolve the save folder (settings, else the store default) and sync.
    pub async fn sync_saves(&self, id: &GameId, direction: SyncDirection) -> Result<String> {
        let _guard = self.statuses.guard(id, StatusKind::SyncingSaves);
        let saves = self.save_locations(id).await?;
        let store = self.store(id.runner).context("store not available")?;
        self.snapshot_saves(id, &saves, direction).await;
        let ctx = self.op_context(id, CancellationToken::new());
        store.sync_saves(&id.app_name, direction, &saves, ctx).await
    }

    /// Snapshot the saves before a sync that could replace them: every
    /// direction but a plain upload, which leaves this computer's saves as
    /// they are. A snapshot that can't be taken never stops the sync.
    pub(super) async fn snapshot_saves(&self, id: &GameId, saves: &str, direction: SyncDirection) {
        let reason = match direction {
            SyncDirection::Upload => return,
            SyncDirection::Download => "download",
            SyncDirection::Auto => "auto",
            SyncDirection::ForceDownload => "force-download",
            SyncDirection::ForceUpload => "force-upload",
        };
        let keep = self.settings.app().save_snapshots;
        let (id, saves) = (id.clone(), saves.to_string());
        let taken = self
            .spawn_blocking(move || {
                crate::save_snapshots::take(&id, &saves, reason, keep)
                    .with_context(|| format!("snapshot of {id}'s saves"))
            })
            .await;
        match taken {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!("{e:#}"),
            Err(e) => tracing::warn!("snapshot of saves: {e}"),
        }
    }

    /// The snapshots of a game's saves, newest first. Reads the disk.
    pub async fn save_snapshots(&self, id: &GameId) -> Vec<crate::save_snapshots::SaveSnapshot> {
        let id = id.clone();
        self.spawn_blocking(move || crate::save_snapshots::list(&id))
            .await
            .unwrap_or_default()
    }

    /// Put a snapshot of a game's saves back (see `save_snapshots`). Not
    /// while the game runs, which would write over them again.
    pub async fn restore_save_snapshot(&self, id: &GameId, snapshot: &str) -> Result<u64> {
        if self.running_games().contains(id) {
            bail!("Close the game before restoring its saves");
        }
        let keep = self.settings.app().save_snapshots;
        let (id, snapshot) = (id.clone(), snapshot.to_string());
        self.spawn_blocking(move || crate::save_snapshots::restore(&id, &snapshot, keep))
            .await?
    }

    /// Whether a forced upload of `id`'s saves would delete cloud saves: a
    /// save folder holds no files, and Epic and GOG then take the cloud
    /// copy away instead of replacing it. For the confirmation, which must
    /// say so. Resolves the default save folder like a sync.
    pub async fn forced_upload_deletes_cloud_saves(&self, id: &GameId) -> Result<bool> {
        self.save_locations(id).await?;
        let settings = self.settings.game(id);
        let dirs: Vec<PathBuf> = if settings.gog_saves.is_empty() {
            vec![irori_core::paths::expand_home(settings.saves_path.trim())]
        } else {
            settings
                .gog_saves
                .iter()
                .map(|l| irori_core::paths::expand_home(l.location.trim()))
                .collect()
        };
        Ok(irori_core::task::spawn_blocking(move || dirs.iter().any(|d| !holds_files(d))).await?)
    }

    /// Sync like [`Self::sync_saves`], given up after [`SAVE_SYNC_TIMEOUT`].
    /// `stop` (a cancelled launch) stops it too.
    pub(super) async fn sync_saves_limited(
        &self,
        id: &GameId,
        store: &irori_core::DynStore,
        direction: SyncDirection,
        saves: &str,
        stop: &CancellationToken,
    ) -> Result<String> {
        // A child, so giving up here never cancels the launch that waits.
        let cancel = stop.child_token();
        let ctx = self.op_context(id, cancel.clone());
        let sync = store.sync_saves(&id.app_name, direction, saves, ctx);
        match tokio::time::timeout(SAVE_SYNC_TIMEOUT, sync).await {
            Ok(result) => result,
            Err(_) => {
                cancel.cancel();
                bail!(
                    "The cloud didn't answer within {} minutes",
                    SAVE_SYNC_TIMEOUT.as_secs() / 60
                )
            }
        }
    }

    /// Upload the saves after a session, within [`SAVE_SYNC_TIMEOUT`]; a
    /// conflict or a failed upload is told with a notice, as the saves only
    /// reach the cloud when the user acts.
    pub(super) async fn upload_after_session(&self, id: &GameId, game: &GameInfo) {
        let Some(store) = self.store(id.runner) else {
            return;
        };
        if !store.supports_cloud_saves() || !game.cloud_save_enabled {
            return;
        }
        let _guard = self.statuses.guard(id, StatusKind::SyncingSaves);
        let saves = match self.save_locations(id).await {
            Ok(saves) => saves,
            Err(e) => {
                tracing::warn!("post-exit save sync of {id}: {e:#}");
                return;
            }
        };
        let Err(e) = self
            .sync_saves_limited(
                id,
                &store,
                SyncDirection::Upload,
                &saves,
                &CancellationToken::new(),
            )
            .await
        else {
            return;
        };
        tracing::warn!("post-exit save sync of {id}: {e:#}");
        let message = if SaveConflict::of(&e).is_some() {
            "shell.notice.saves_conflict_message"
        } else {
            "shell.notice.saves_upload_failed_message"
        };
        self.bus.notice(
            Notice::new(
                NoticeLevel::Warning,
                format!("Saves of {} weren't uploaded", game.title),
            )
            .message(format!("{e:#}"))
            .keys(
                "shell.notice.saves_conflict",
                Some(message),
                &[("title", &game.title)],
            )
            .game(id.clone()),
        );
    }

    /// The game's save locations as its store takes them: the save folder
    /// (the settings', else the store's default, which is then kept), or
    /// GOG's named locations as `name=path` lines.
    pub(super) async fn save_locations(&self, id: &GameId) -> Result<String> {
        let game = self.installed_game(id)?;
        let store = self.store(id.runner).context("store not available")?;
        if !store.supports_cloud_saves() || !game.cloud_save_enabled {
            bail!("{} has no cloud saves", game.title);
        }
        self.forget_stale_save_path(id);
        let mut settings = self.settings.game(id);
        if settings.saves_path.is_empty() && settings.gog_saves.is_empty() {
            let app = self.settings.app();
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            let path = store.default_save_path(&id.app_name, Some(&prefix)).await?;
            self.settings
                .set_game_value(id, "savesPath", Some(Value::String(path.clone())));
            self.note_save_path_found(id);
            settings.saves_path = path;
        }
        Ok(if settings.gog_saves.is_empty() {
            settings.saves_path.clone()
        } else {
            settings
                .gog_saves
                .iter()
                .map(|l| format!("{}={}", l.name, l.location))
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// The prefix the game's saves would be in now, and whether Proton lays
    /// it out. Only works out paths; touches no files.
    pub(super) fn save_prefix(&self, id: &GameId) -> Option<(String, bool)> {
        let game = self.game(id)?;
        let settings = self.settings.game(id);
        let app = self.settings.app();
        let prefix = irori_runtime::prefix_path(&app, &settings, &game);
        let wine = if settings.wine_version.is_set() {
            &settings.wine_version
        } else {
            &app.game.wine_version
        };
        Some((
            prefix.to_string_lossy().into_owned(),
            wine.kind == irori_core::WineKind::Proton,
        ))
    }

    /// Record that the game's `savesPath` is the store's default Irori just
    /// worked out for its current prefix, so a later change of prefix or
    /// Wine build works it out again instead of syncing the old prefix's
    /// folder. Settings only; call after writing `savesPath`.
    pub fn note_save_path_found(&self, id: &GameId) {
        let Some((prefix, proton)) = self.save_prefix(id) else {
            return;
        };
        let settings = self.settings.game(id);
        let found = irori_core::SavesPathFound {
            prefix,
            proton,
            path: settings.saves_path,
            gog_saves: settings.gog_saves,
        };
        self.settings
            .set_game_value(id, "iroriSavesPathFound", serde_json::to_value(found).ok());
    }

    /// Forget a `savesPath` Irori worked out for a prefix the game no longer
    /// uses (the user picked another prefix, or switched between Wine and
    /// Proton), so the next sync or the cloud-saves sheet finds the folder
    /// in the current one. A folder the user chose or typed is kept.
    /// Returns whether one was forgotten. Settings only.
    pub fn forget_stale_save_path(&self, id: &GameId) -> bool {
        let settings = self.settings.game(id);
        let Some(found) = settings.saves_path_found.as_ref() else {
            return false;
        };
        let Some((prefix, proton)) = self.save_prefix(id) else {
            return false;
        };
        if !found.is_stale(&settings.saves_path, &settings.gog_saves, &prefix, proton) {
            if !found.is_current(&settings.saves_path, &settings.gog_saves) {
                // Typed over since: the folders are the user's now.
                self.settings
                    .set_game_value(id, "iroriSavesPathFound", None);
            }
            return false;
        }
        tracing::info!("{id}: the prefix changed, so its save folder is found again");
        self.settings.set_game_value(id, "savesPath", None);
        self.settings.set_game_value(id, "gogSaves", None);
        self.settings
            .set_game_value(id, "iroriSavesPathFound", None);
        true
    }
}
