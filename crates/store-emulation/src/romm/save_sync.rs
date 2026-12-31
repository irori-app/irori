//! RomM Device Sync Protocol orchestration for [`crate::EmulationStore`].
//!
//! Coordinates idempotent device registration, single-ROM save negotiation,
//! atomic download/upload with MD5 verification, conflict preservation via
//! [`irori_core::SaveConflict`], optional compatible save-state sync, and
//! offline `pending_upload` tracking (zero background polling).

mod helpers;

use anyhow::{Context as _, Result, bail};
use irori_core::{SaveConflict, SyncDirection, util};
use irori_engines::saves::{SaveTarget, SaveTargetKind};
use irori_romm_api::{
    Client, ClientSaveState, DownloadedAsset, RommError, SaveDownloadParams, SaveDownloadedRequest,
    SaveRecord, SaveUploadParams, SyncAction, SyncCompleteRequest, SyncCompleteResponse,
    SyncNegotiateRequest, SyncSessionSummary,
};
use irori_settings_schema::OpContext;

pub(super) fn parse_rfc3339_unix(raw: &str) -> Option<u64> {
    util::parse_rfc3339(raw.trim()).and_then(|t| u64::try_from(t).ok())
}

use crate::EmulationStore;
use crate::romm::save_io::{LocalSavePayload, read_local_save, write_downloaded_save};
use crate::romm::save_state::{DEFAULT_SAVE_SLOT, RommGameSyncRecord};
use crate::romm::sync::map_authenticated_error;

use self::helpers::{SCOPE_HINT, load_game_overrides};

/// Shared context for one negotiated RomM sync session.
struct SyncRunCtx<'a> {
    client: &'a Client,
    device_id: &'a str,
    session_id: u64,
    rom_id: u64,
    slot: &'a str,
    target: &'a SaveTarget,
    ctx: &'a OpContext,
}

/// Summary returned by [`EmulationStore::sync_pending_romm_saves`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommPendingSyncReport {
    pub synced: usize,
    pub conflicts: usize,
    pub failed: usize,
}

impl EmulationStore {
    /// Whether native RomM save sync is currently active (RomM enabled, save
    /// sync toggled on, and credentials loaded).
    pub(crate) fn romm_save_sync_active(&self) -> bool {
        let app = (self.settings)();
        app.romm && app.romm_save_sync && self.romm.is_connected()
    }

    /// Explicitly register (or verify) this machine as a RomM sync device via
    /// `POST /api/devices`.
    #[cfg(test)]
    pub(crate) async fn register_romm_device(&self) -> Result<String> {
        let client = self.romm.build_client()?;
        self.ensure_romm_device(&client).await
    }

    /// Manually flush all games currently marked `pending_upload` from earlier
    /// offline sessions. Zero background polling: invoked only on explicit user
    /// click. Uses `SyncDirection::Upload` so a batch flush can only upload
    /// local changes or report a conflict, never download over local saves
    /// without a `save-snapshots` backup.
    pub async fn sync_pending_romm_saves(&self) -> Result<RommPendingSyncReport> {
        let pending_apps: Vec<String> = {
            let sync = self.romm.save_sync.read();
            sync.games
                .iter()
                .filter(|(_, rec)| rec.pending_upload)
                .map(|(rom_id, _)| crate::romm::app_name_for(*rom_id))
                .collect()
        };
        let mut report = RommPendingSyncReport::default();
        for app_name in pending_apps {
            match self
                .romm_sync_saves(&app_name, SyncDirection::Upload, "", OpContext::detached())
                .await
            {
                Ok(_) => report.synced += 1,
                Err(err) if SaveConflict::of(&err).is_some() => report.conflicts += 1,
                Err(err) => {
                    tracing::warn!("pending RomM save sync failed for {app_name}: {err:#}");
                    report.failed += 1;
                }
            }
        }
        Ok(report)
    }

    /// Resolve the default emulator save file or folder path for a RomM game.
    pub(crate) async fn romm_default_save_path(&self, app_name: &str) -> Result<String> {
        let target = self.resolve_romm_save_target(app_name, None).await?;
        match &target.kind {
            SaveTargetKind::SingleFile { .. } | SaveTargetKind::GameDirectory { .. } => {
                let path = target
                    .primary_path
                    .context("Could not resolve a save path for this emulator")?;
                Ok(path.to_string_lossy().into_owned())
            }
            SaveTargetKind::SharedContainer { reason, .. }
            | SaveTargetKind::Unsupported { reason } => bail!("{reason}"),
        }
    }

    /// Mark a RomM game's local saves as pending upload when a session exits
    /// while offline or when `auto_sync_saves` is enabled without immediate
    /// connectivity. Performs zero network I/O.
    pub(crate) async fn romm_after_exit(&self, app_name: &str, played_secs: u64) -> Result<()> {
        if played_secs == 0 || !self.romm_save_sync_active() {
            return Ok(());
        }
        let Some(entry) = self.entry(app_name) else {
            return Ok(());
        };
        let Some(meta) = entry.romm.as_ref().filter(|m| m.installed) else {
            return Ok(());
        };
        let overrides = load_game_overrides(app_name).await;
        let app = (self.settings)();
        let effective = overrides.apply(&app.game);
        if !effective.auto_sync_saves {
            return Ok(());
        }
        let rom_id = meta.rom_id;
        let changed = {
            let mut state = self.romm.save_sync.write();
            let rec = state.games.entry(rom_id).or_default();
            let mut dirty = false;
            if rec.slot.is_empty() {
                rec.slot = DEFAULT_SAVE_SLOT.to_string();
                dirty = true;
            }
            if !rec.pending_upload {
                rec.pending_upload = true;
                dirty = true;
            }
            dirty
        };
        if changed {
            self.romm.save_save_sync().await?;
        }
        Ok(())
    }

    /// Execute bidirectional RomM save (and optional compatible save-state)
    /// sync for `app_name`.
    pub(crate) async fn romm_sync_saves(
        &self,
        app_name: &str,
        direction: SyncDirection,
        save_path: &str,
        ctx: OpContext,
    ) -> Result<String> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        let meta = entry
            .romm
            .as_ref()
            .context("RomM save sync is only available for RomM library games")?;
        if !meta.installed {
            bail!("Download this RomM game before syncing its saves");
        }
        let rom_id = meta.rom_id;
        let override_path = (!save_path.trim().is_empty())
            .then(|| irori_core::paths::expand_home(save_path.trim()));

        let target = self
            .resolve_romm_save_target(app_name, override_path.as_deref())
            .await?;
        if !target.is_supported() {
            match &target.kind {
                SaveTargetKind::SharedContainer { reason, .. }
                | SaveTargetKind::Unsupported { reason } => bail!("{reason}"),
                _ => bail!("Save sync is not supported for this emulator"),
            }
        }

        let client = self.romm.build_client()?;
        let device_id = self.ensure_romm_device(&client).await?;

        (ctx.step)("Checking local saves");
        let target_for_read = target.clone();
        let local = irori_core::task::spawn_blocking(move || read_local_save(&target_for_read))
            .await
            .context("reading local save stopped")??;

        let prev_record = self
            .romm
            .save_sync
            .read()
            .games
            .get(&rom_id)
            .cloned()
            .unwrap_or_default();
        let slot = prev_record.effective_slot().to_string();

        (ctx.step)("Negotiating saves with RomM");
        let neg = match self
            .negotiate_single_rom(
                &SyncRunCtx {
                    client: &client,
                    device_id: &device_id,
                    session_id: 0,
                    rom_id,
                    slot: &slot,
                    target: &target,
                    ctx: &ctx,
                },
                direction,
                local.as_ref(),
            )
            .await
        {
            Ok(res) => res,
            Err(err) => {
                self.persist_save_sync_best_effort().await;
                return Err(err);
            }
        };

        let active_device_id = self
            .romm
            .save_sync
            .read()
            .device_id
            .clone()
            .unwrap_or(device_id);

        let op = neg
            .operations
            .iter()
            .find(|o| {
                o.rom_id == rom_id
                    && o.slot.as_deref().unwrap_or(DEFAULT_SAVE_SLOT) == slot.as_str()
            })
            .cloned();

        let mut ops_completed: u64 = 0;
        let mut ops_failed: u64 = 0;

        let run_ctx = SyncRunCtx {
            client: &client,
            device_id: &active_device_id,
            session_id: neg.session_id,
            rom_id,
            slot: &slot,
            target: &target,
            ctx: &ctx,
        };

        let summary = match self
            .execute_save_operation(
                &run_ctx,
                direction,
                local.as_ref(),
                &prev_record,
                op.as_ref(),
            )
            .await
        {
            Ok((msg, did_transfer)) => {
                if did_transfer {
                    ops_completed += 1;
                }
                msg
            }
            Err(err) => {
                ops_failed += 1;
                self.finish_sync_session(&client, neg.session_id, ops_completed, ops_failed)
                    .await;
                self.persist_save_sync_best_effort().await;
                return Err(err);
            }
        };

        let mut final_summary = summary;
        if (self.settings)().romm_sync_states && target.states_dir().is_some() {
            match self
                .sync_compatible_states(
                    &client,
                    &active_device_id,
                    rom_id,
                    direction,
                    &target,
                    &ctx,
                )
                .await
            {
                Ok(count) if count > 0 => {
                    ops_completed += count as u64;
                    final_summary = format!("{final_summary} ({count} save states synced)");
                }
                Ok(_) => {}
                Err(err) => {
                    ops_failed += 1;
                    tracing::warn!("RomM save-state sync for {app_name}: {err:#}");
                }
            }
        }

        self.finish_sync_session(&client, neg.session_id, ops_completed, ops_failed)
            .await;
        self.romm.save_sync.write().scope_error = false;
        self.romm.save_save_sync().await?;
        Ok(final_summary)
    }

    async fn persist_save_sync_best_effort(&self) {
        if let Err(err) = self.romm.save_save_sync().await {
            tracing::warn!("persisting RomM save sync state: {err:#}");
        }
    }

    async fn negotiate_single_rom(
        &self,
        run: &SyncRunCtx<'_>,
        direction: SyncDirection,
        local: Option<&LocalSavePayload>,
    ) -> Result<irori_romm_api::SyncNegotiateResponse> {
        // On ForceDownload, omit the local save state and set `restore_unlisted`
        // so RomM returns its latest server save (`save_id` + `server_content_hash`)
        // for this ROM and slot even when the local file is newer or identical.
        let force_download = direction == SyncDirection::ForceDownload;
        let negotiated_local = (!force_download).then_some(local).flatten();
        let req = SyncNegotiateRequest {
            device_id: Some(run.device_id.to_string()),
            saves: negotiated_local
                .map(|loc| {
                    vec![ClientSaveState {
                        rom_id: run.rom_id,
                        file_name: loc.file_name.clone(),
                        slot: Some(run.slot.to_string()),
                        emulator: Some(run.target.emulator_tag.clone()),
                        content_hash: Some(loc.content_hash.clone()),
                        updated_at: util::rfc3339_from_unix(loc.updated_at_unix as i64)
                            .unwrap_or_else(util::now_rfc3339),
                        file_size_bytes: loc.file_size_bytes,
                    }]
                })
                .unwrap_or_default(),
            rom_ids: Some(vec![run.rom_id]),
            restore_unlisted: force_download,
            emulators: Some(vec![run.target.emulator_tag.clone()]),
            cores: run.target.core.clone().map(|c| vec![c]),
        };
        match run.client.negotiate_sync(&req).await {
            Ok(res) => Ok(res),
            Err(RommError::NotFound) => {
                let fresh_id = self.reregister_romm_device(run.client).await?;
                let retry_req = SyncNegotiateRequest {
                    device_id: Some(fresh_id),
                    ..req
                };
                run.client
                    .negotiate_sync(&retry_req)
                    .await
                    .map_err(|e| self.map_save_sync_error(e, run.rom_id, direction))
            }
            Err(err) => Err(self.map_save_sync_error(err, run.rom_id, direction)),
        }
    }

    async fn finish_sync_session(
        &self,
        client: &Client,
        session_id: u64,
        operations_completed: u64,
        operations_failed: u64,
    ) {
        match client
            .complete_sync_session(
                session_id,
                &SyncCompleteRequest {
                    operations_completed,
                    operations_failed,
                },
            )
            .await
        {
            Ok(done) => {
                let done: SyncCompleteResponse = done;
                let summary: &SyncSessionSummary = &done.session;
                tracing::debug!(
                    session_id = summary.id,
                    status = %summary.status,
                    "completed RomM sync session"
                );
            }
            Err(err) => tracing::warn!("completing RomM sync session {session_id}: {err}"),
        }
    }

    async fn execute_save_operation(
        &self,
        run: &SyncRunCtx<'_>,
        direction: SyncDirection,
        local: Option<&LocalSavePayload>,
        prev: &RommGameSyncRecord,
        op: Option<&irori_romm_api::SyncOperation>,
    ) -> Result<(String, bool)> {
        let action = op.map(|o| o.action).unwrap_or(SyncAction::NoOp);
        let server_time = op
            .and_then(|o| o.server_updated_at.as_deref())
            .and_then(parse_rfc3339_unix);
        let local_time = local.map(|l| l.updated_at_unix);
        let hashes_match_server = local.is_some_and(|l| {
            op.and_then(|o| o.server_content_hash.as_deref())
                .is_some_and(|rh| rh.eq_ignore_ascii_case(&l.content_hash))
        });
        let local_diverged = local.is_some_and(|l| {
            !hashes_match_server
                && prev
                    .last_synced_md5
                    .as_deref()
                    .is_none_or(|prev_md5| !prev_md5.eq_ignore_ascii_case(&l.content_hash))
        });

        match (direction, action) {
            (SyncDirection::ForceUpload, _) => {
                let Some(loc) = local else {
                    bail!("No local save file exists to upload to RomM");
                };
                self.do_upload(run, loc, true).await?;
                Ok(("Uploaded local saves to RomM".into(), true))
            }
            (SyncDirection::ForceDownload, _) => {
                let Some(save_id) = op.and_then(|o| o.save_id) else {
                    bail!("RomM has no cloud save to download for this game");
                };
                self.do_download(
                    run,
                    save_id,
                    op.and_then(|o| Some(o.file_name.as_str()).filter(|s| !s.is_empty())),
                    op.and_then(|o| o.server_content_hash.as_deref()),
                )
                .await?;
                Ok(("Downloaded cloud saves from RomM".into(), true))
            }
            (_, SyncAction::Conflict) => Err(SaveConflict {
                local: local_time,
                cloud: server_time,
            }
            .into()),
            (_, SyncAction::Delete) => {
                if local.is_some() {
                    return Err(SaveConflict {
                        local: local_time,
                        cloud: None,
                    }
                    .into());
                }
                self.clear_pending_upload(run.rom_id);
                Ok(("Saves are up to date".into(), false))
            }
            (SyncDirection::Upload, SyncAction::Download) => {
                if hashes_match_server {
                    self.clear_pending_upload(run.rom_id);
                    return Ok(("Saves are up to date".into(), false));
                }
                if local_diverged {
                    return Err(SaveConflict {
                        local: local_time,
                        cloud: server_time,
                    }
                    .into());
                }
                self.clear_pending_upload(run.rom_id);
                Ok(("Server already has a newer save".into(), false))
            }
            (SyncDirection::Download | SyncDirection::Auto, SyncAction::Download) => {
                if hashes_match_server {
                    self.clear_pending_upload(run.rom_id);
                    return Ok(("Saves are up to date".into(), false));
                }
                if local_diverged {
                    return Err(SaveConflict {
                        local: local_time,
                        cloud: server_time,
                    }
                    .into());
                }
                let Some(save_id) = op.and_then(|o| o.save_id) else {
                    return Ok(("Saves are up to date".into(), false));
                };
                self.do_download(
                    run,
                    save_id,
                    op.and_then(|o| Some(o.file_name.as_str()).filter(|s| !s.is_empty())),
                    op.and_then(|o| o.server_content_hash.as_deref()),
                )
                .await?;
                Ok(("Downloaded cloud saves from RomM".into(), true))
            }
            (SyncDirection::Upload | SyncDirection::Auto, SyncAction::Upload) => {
                let Some(loc) = local else {
                    self.clear_pending_upload(run.rom_id);
                    return Ok(("No local saves to upload".into(), false));
                };
                self.do_upload(run, loc, false).await?;
                Ok(("Uploaded saves to RomM".into(), true))
            }
            (SyncDirection::Download, SyncAction::Upload) => {
                if prev.pending_upload
                    && let Some(loc) = local
                {
                    self.do_upload(run, loc, false).await?;
                    return Ok(("Uploaded pending offline saves to RomM".into(), true));
                }
                Ok(("Saves are up to date".into(), false))
            }
            (_, SyncAction::NoOp | SyncAction::Unknown) => {
                self.clear_pending_upload(run.rom_id);
                Ok(("Saves are up to date".into(), false))
            }
        }
    }

    async fn do_upload(
        &self,
        run: &SyncRunCtx<'_>,
        local: &LocalSavePayload,
        overwrite: bool,
    ) -> Result<()> {
        (run.ctx.step)("Uploading saves to RomM");
        let params = SaveUploadParams {
            rom_id: run.rom_id,
            file_name: local.file_name.clone(),
            slot: Some(run.slot.to_string()),
            emulator: Some(run.target.emulator_tag.clone()),
            emulator_version: None,
            core: run.target.core.clone(),
            core_version: None,
            device_id: Some(run.device_id.to_string()),
            content_hash: Some(local.content_hash.clone()),
            session_id: Some(run.session_id),
            overwrite,
            autocleanup: true,
            autocleanup_limit: 10,
        };
        let saved: SaveRecord = match run.client.upload_save(&params, &local.bytes).await {
            Ok(rec) => rec,
            Err(RommError::Conflict { .. }) => {
                return Err(SaveConflict {
                    local: Some(local.updated_at_unix),
                    cloud: None,
                }
                .into());
            }
            Err(err) => {
                return Err(self.map_save_sync_error(err, run.rom_id, SyncDirection::Upload));
            }
        };

        let mut state = self.romm.save_sync.write();
        let rec = state.games.entry(run.rom_id).or_default();
        rec.slot = run.slot.to_string();
        rec.emulator = run.target.emulator_tag.clone();
        rec.core = run.target.core.clone();
        rec.last_save_id = Some(saved.id);
        rec.last_synced_md5 = Some(local.content_hash.clone());
        rec.last_synced_at = saved.updated_at.or_else(|| Some(util::now_rfc3339()));
        rec.last_local_mtime = Some(local.updated_at_unix);
        rec.pending_upload = false;
        Ok(())
    }

    async fn do_download(
        &self,
        run: &SyncRunCtx<'_>,
        save_id: u64,
        op_file_name: Option<&str>,
        expected_md5: Option<&str>,
    ) -> Result<()> {
        (run.ctx.step)("Downloading saves from RomM");
        let asset: DownloadedAsset = run
            .client
            .download_save_content(&SaveDownloadParams {
                save_id,
                device_id: Some(run.device_id.to_string()),
                session_id: Some(run.session_id),
                optimistic: false,
            })
            .await
            .map_err(|e| self.map_save_sync_error(e, run.rom_id, SyncDirection::Download))?;

        let chosen_name = asset
            .file_name
            .clone()
            .or_else(|| op_file_name.map(str::to_string));
        let target_clone = run.target.clone();
        let bytes = asset.bytes;
        let expected = expected_md5.map(str::to_string);
        let written_md5 = irori_core::task::spawn_blocking(move || {
            write_downloaded_save(
                &target_clone,
                &bytes,
                chosen_name.as_deref(),
                expected.as_deref(),
            )
        })
        .await
        .context("writing downloaded RomM save stopped")??;

        if let Err(err) = run
            .client
            .confirm_save_downloaded(
                save_id,
                &SaveDownloadedRequest {
                    device_id: run.device_id.to_string(),
                    content_hash: Some(written_md5.clone()),
                },
            )
            .await
        {
            tracing::warn!("confirming RomM save {save_id} download: {err}");
        }

        let mut state = self.romm.save_sync.write();
        let rec = state.games.entry(run.rom_id).or_default();
        rec.slot = run.slot.to_string();
        rec.emulator = run.target.emulator_tag.clone();
        rec.core = run.target.core.clone();
        rec.last_save_id = Some(save_id);
        rec.last_synced_md5 = Some(written_md5);
        rec.last_synced_at = Some(util::now_rfc3339());
        rec.last_local_mtime = Some(util::unix_now());
        rec.pending_upload = false;
        Ok(())
    }

    fn clear_pending_upload(&self, rom_id: u64) {
        let mut state = self.romm.save_sync.write();
        if let Some(rec) = state.games.get_mut(&rom_id) {
            rec.pending_upload = false;
        }
    }

    fn map_save_sync_error(
        &self,
        err: RommError,
        rom_id: u64,
        direction: SyncDirection,
    ) -> anyhow::Error {
        if matches!(err, RommError::Forbidden) {
            self.romm.save_sync.write().scope_error = true;
            return anyhow::anyhow!("{SCOPE_HINT}");
        }
        if err.is_transient() && matches!(direction, SyncDirection::Upload | SyncDirection::Auto) {
            let mut sync = self.romm.save_sync.write();
            sync.games.entry(rom_id).or_default().pending_upload = true;
        }
        map_authenticated_error(err)
    }
}
