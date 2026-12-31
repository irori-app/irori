//! Save-state sync, device registration, and emulator target resolution
//! helpers for [`super`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Paths, Runner, SyncDirection};
use irori_core_io::json_store;
use irori_engines::cheevos::Roots;
use irori_engines::saves::{ResolveSaveInput, SaveTarget};
use irori_romm_api::{
    Client, DeviceCreateRequest, DeviceResponse, MAX_SAVE_BYTES, RommError, StateRecord,
    StateUploadParams, md5_file,
};
use irori_settings_schema::{GameSettingsOverrides, OpContext};

use crate::romm::save_io::{file_mtime_unix, safe_state_destination, write_atomic_state};
use crate::romm::save_state::SyncedStateRecord;
use crate::romm::sync::map_authenticated_error;
use crate::{EmulationStore, RomEntry};

use super::parse_rfc3339_unix;

pub(super) const SCOPE_HINT: &str = "RomM denied access (HTTP 403). Your RomM API token needs devices.read, devices.write, assets.read, and assets.write scopes for save sync.";

struct LocalStateFile {
    name: String,
    path: PathBuf,
    hash: String,
    mtime: u64,
}

struct StateSyncCtx<'a> {
    client: &'a Client,
    device_id: &'a str,
    rom_id: u64,
    direction: SyncDirection,
    target: &'a SaveTarget,
    states_dir: &'a Path,
}

impl EmulationStore {
    pub(super) async fn sync_compatible_states(
        &self,
        client: &Client,
        device_id: &str,
        rom_id: u64,
        direction: SyncDirection,
        target: &SaveTarget,
        ctx: &OpContext,
    ) -> Result<usize> {
        let Some(states_dir) = target.states_dir().map(Path::to_path_buf) else {
            return Ok(0);
        };
        (ctx.step)("Syncing compatible save states");
        let remote_states = match client.list_states(rom_id).await {
            Ok(list) => list,
            Err(RommError::Forbidden) => {
                self.romm.save_sync.write().scope_error = true;
                bail!("{SCOPE_HINT}");
            }
            Err(err) => return Err(map_authenticated_error(err)),
        };
        let compatible_remote: Vec<StateRecord> = remote_states
            .into_iter()
            .filter(|st| target.is_state_compatible(st.emulator.as_deref(), st.core.as_deref()))
            .collect();

        let target_clone = target.clone();
        let local_files =
            irori_core::task::spawn_blocking(move || scan_local_states(&target_clone))
                .await
                .context("scanning local save states stopped")?;

        let state_ctx = StateSyncCtx {
            client,
            device_id,
            rom_id,
            direction,
            target,
            states_dir: &states_dir,
        };
        let mut transferred = 0usize;
        let mut downloaded_names = HashSet::new();
        let mut skipped_conflict_names = HashSet::new();

        if matches!(
            direction,
            SyncDirection::Download | SyncDirection::Auto | SyncDirection::ForceDownload
        ) {
            transferred += self
                .download_compatible_states(
                    &state_ctx,
                    &compatible_remote,
                    &local_files,
                    &mut downloaded_names,
                    &mut skipped_conflict_names,
                )
                .await?;
        }

        if matches!(
            direction,
            SyncDirection::Upload | SyncDirection::Auto | SyncDirection::ForceUpload
        ) {
            transferred += self
                .upload_compatible_states(
                    &state_ctx,
                    &compatible_remote,
                    &local_files,
                    &downloaded_names,
                    &skipped_conflict_names,
                )
                .await?;
        }

        Ok(transferred)
    }

    async fn download_compatible_states(
        &self,
        s: &StateSyncCtx<'_>,
        compatible_remote: &[StateRecord],
        local_files: &[LocalStateFile],
        downloaded_names: &mut HashSet<String>,
        skipped_conflict_names: &mut HashSet<String>,
    ) -> Result<usize> {
        let mut count = 0usize;
        for remote in compatible_remote {
            let dest = match safe_state_destination(s.target, &remote.file_name) {
                Ok(p) => p,
                Err(err) => {
                    tracing::debug!("skipping remote state {}: {err:#}", remote.id);
                    continue;
                }
            };
            let key = dest
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&remote.file_name)
                .to_string();
            let local_match = local_files.iter().find(|f| f.name == key);
            let hashes_equal = local_match.is_some_and(|loc| {
                remote
                    .content_hash
                    .as_deref()
                    .is_some_and(|rh| rh.eq_ignore_ascii_case(&loc.hash))
            });
            if hashes_equal {
                continue;
            }
            let remote_time = remote
                .updated_at
                .as_deref()
                .and_then(parse_rfc3339_unix)
                .unwrap_or(0);
            if let Some(loc) = local_match
                && s.direction != SyncDirection::ForceDownload
            {
                if loc.mtime >= remote_time {
                    continue;
                }
                let prev_hash = self.recorded_state_hash(s.rom_id, &key);
                let local_diverged = prev_hash
                    .as_deref()
                    .is_none_or(|prev| !prev.eq_ignore_ascii_case(&loc.hash));
                if local_diverged {
                    tracing::warn!(
                        "skipping remote RomM save state {key} for rom {}: local state changed since last sync",
                        s.rom_id
                    );
                    skipped_conflict_names.insert(key);
                    continue;
                }
            }
            let downloaded = s.client.download_state_content(remote.id).await?;
            let dir_clone = s.states_dir.to_path_buf();
            let dest_clone = dest.clone();
            let exp = remote.content_hash.clone();
            let written_md5 = irori_core::task::spawn_blocking(move || {
                backup_existing_state(&dir_clone, &dest_clone)?;
                write_atomic_state(&dir_clone, &dest_clone, &downloaded.bytes, exp.as_deref())
            })
            .await
            .context("writing downloaded save state stopped")??;
            self.record_synced_state(
                s.rom_id,
                key.clone(),
                SyncedStateRecord {
                    state_id: remote.id,
                    content_hash: written_md5,
                    emulator: s.target.emulator_tag.clone(),
                    core: s.target.core.clone(),
                    updated_at: remote.updated_at.clone(),
                },
            );
            downloaded_names.insert(key);
            count += 1;
        }
        Ok(count)
    }

    async fn upload_compatible_states(
        &self,
        s: &StateSyncCtx<'_>,
        compatible_remote: &[StateRecord],
        local_files: &[LocalStateFile],
        downloaded_names: &HashSet<String>,
        skipped_conflict_names: &HashSet<String>,
    ) -> Result<usize> {
        let mut count = 0usize;
        for loc in local_files {
            if downloaded_names.contains(&loc.name) || skipped_conflict_names.contains(&loc.name) {
                continue;
            }
            let already_remote = compatible_remote.iter().any(|r| {
                r.content_hash
                    .as_deref()
                    .is_some_and(|rh| rh.eq_ignore_ascii_case(&loc.hash))
            });
            if already_remote && s.direction != SyncDirection::ForceUpload {
                continue;
            }
            let remote_newer_conflict = s.direction != SyncDirection::ForceUpload
                && compatible_remote.iter().any(|r| {
                    safe_state_destination(s.target, &r.file_name)
                        .ok()
                        .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
                        .is_some_and(|resolved| resolved == loc.name)
                        && r.updated_at
                            .as_deref()
                            .and_then(parse_rfc3339_unix)
                            .is_some_and(|rt| rt > loc.mtime)
                });
            if remote_newer_conflict {
                tracing::warn!(
                    "skipping upload of RomM save state {} for rom {}: remote state is newer",
                    loc.name,
                    s.rom_id
                );
                continue;
            }
            let path_clone = loc.path.clone();
            let bytes = irori_core::task::spawn_blocking(move || std::fs::read(&path_clone))
                .await
                .context("reading save state stopped")??;
            let uploaded = s
                .client
                .upload_state(
                    &StateUploadParams {
                        rom_id: s.rom_id,
                        file_name: loc.name.clone(),
                        emulator: Some(s.target.emulator_tag.clone()),
                        emulator_version: None,
                        core: s.target.core.clone(),
                        core_version: None,
                        device_id: Some(s.device_id.to_string()),
                    },
                    &bytes,
                )
                .await?;
            self.record_synced_state(
                s.rom_id,
                loc.name.clone(),
                SyncedStateRecord {
                    state_id: uploaded.id,
                    content_hash: loc.hash.clone(),
                    emulator: s.target.emulator_tag.clone(),
                    core: s.target.core.clone(),
                    updated_at: uploaded.updated_at,
                },
            );
            count += 1;
        }
        Ok(count)
    }

    fn recorded_state_hash(&self, rom_id: u64, key: &str) -> Option<String> {
        self.romm
            .save_sync
            .read()
            .games
            .get(&rom_id)
            .and_then(|g| g.synced_states.get(key))
            .map(|s| s.content_hash.clone())
    }

    fn record_synced_state(&self, rom_id: u64, key: String, rec: SyncedStateRecord) {
        let mut state = self.romm.save_sync.write();
        state
            .games
            .entry(rom_id)
            .or_default()
            .synced_states
            .insert(key, rec);
    }

    pub(super) async fn ensure_romm_device(&self, client: &Client) -> Result<String> {
        let server_url = client.server_url().as_str().to_string();
        if let Some(id) = {
            let sync = self.romm.save_sync.read();
            (sync.server_url == server_url)
                .then(|| sync.device_id.clone())
                .flatten()
                .filter(|s| !s.trim().is_empty())
        } {
            return Ok(id);
        }
        self.reregister_romm_device(client).await
    }

    pub(super) async fn reregister_romm_device(&self, client: &Client) -> Result<String> {
        let server_url = client.server_url().as_str().to_string();
        let host = hostname_string().await;
        let device_name = if let Some(h) = host.as_deref().filter(|s| !s.is_empty()) {
            format!("Irori ({h})")
        } else {
            format!("Irori ({})", std::env::consts::OS)
        };
        let req = DeviceCreateRequest::for_irori(
            device_name.clone(),
            std::env::consts::OS,
            env!("CARGO_PKG_VERSION"),
            host,
        );
        let resp: DeviceResponse = match client.register_device(&req).await {
            Ok(r) => r,
            Err(RommError::Forbidden) => {
                self.romm.save_sync.write().scope_error = true;
                if let Err(save_err) = self.romm.save_save_sync().await {
                    tracing::warn!("saving RomM scope error state: {save_err:#}");
                }
                bail!("{SCOPE_HINT}");
            }
            Err(err) => return Err(map_authenticated_error(err)),
        };
        if resp.device_id.trim().is_empty() {
            bail!("RomM returned an empty device ID during registration");
        }
        {
            let mut sync = self.romm.save_sync.write();
            sync.reset_for_server(&server_url);
            sync.device_id = Some(resp.device_id.clone());
            sync.device_name = if !resp.name.trim().is_empty() {
                resp.name
            } else {
                device_name
            };
            sync.scope_error = false;
        }
        self.romm.save_save_sync().await?;
        Ok(resp.device_id)
    }

    pub(super) async fn resolve_romm_save_target(
        &self,
        app_name: &str,
        override_path: Option<&Path>,
    ) -> Result<SaveTarget> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        let overrides = load_game_overrides(app_name).await;
        let app = (self.settings)();
        let effective = overrides.apply(&app.game);
        let chosen_engine = effective.engine.clone();
        let pin = effective.engine_version.clone();
        let own_settings = effective.engine_own_settings;
        let custom_override = override_path.map(Path::to_path_buf).or_else(|| {
            let p = effective.saves_path.trim();
            (!p.is_empty()).then(|| irori_core::paths::expand_home(p))
        });
        let me = self.me.upgrade().context("the store is shutting down")?;
        let custom_roots = self.save_roots_override.read().clone();
        let entry_clone = entry.clone();

        irori_core::task::spawn_blocking(move || {
            resolve_target_blocking(
                &me,
                &entry_clone,
                &chosen_engine,
                &pin,
                own_settings,
                custom_override.as_deref(),
                custom_roots.as_ref(),
            )
        })
        .await
        .context("resolving emulator save path stopped")?
    }
}

fn scan_local_states(target: &SaveTarget) -> Vec<LocalStateFile> {
    let mut out = Vec::new();
    for path in target.discover_state_files() {
        if let Ok(meta) = std::fs::symlink_metadata(&path)
            && meta.file_type().is_file()
            && meta.len() <= MAX_SAVE_BYTES as u64
            && let Ok(hash) = md5_file(&path)
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
        {
            out.push(LocalStateFile {
                name: name.to_string(),
                path,
                hash,
                mtime: file_mtime_unix(&meta),
            });
        }
    }
    out
}

fn resolve_target_blocking(
    store: &EmulationStore,
    entry: &RomEntry,
    chosen_engine: &str,
    pin: &str,
    own_settings: bool,
    override_path: Option<&Path>,
    custom_roots: Option<&Roots>,
) -> Result<SaveTarget> {
    let choice = store
        .choice_for(&entry.system, chosen_engine)
        .with_context(|| format!("No emulator configured for {}", entry.system))?;
    let installation = irori_engines::engine(&choice.engine).and_then(|manifest| {
        let state = irori_engines::state::load();
        let installs = irori_engines::discovery::find(&manifest, &state);
        irori_engines::launch::resolve(
            &manifest,
            &installs,
            Some(pin),
            state.preferred.get(&manifest.id).map(String::as_str),
        )
        .ok()
        .cloned()
    });
    let roots = custom_roots.cloned().unwrap_or_else(Roots::current);
    let auto_target = irori_engines::saves::resolve(
        &ResolveSaveInput {
            engine_id: &choice.engine,
            core: choice.core.as_deref(),
            system: &entry.system,
            rom_path: &entry.path,
            rom_stem: &entry.stem,
            installation: installation.as_ref(),
            own_settings,
            override_path: None,
        },
        &roots,
    );
    // `Backend::save_locations_for` resolves `default_save_path` (so
    // `snapshot_saves` has a concrete path to back up) and passes that same
    // path into `store.sync_saves`. Keep the auto-resolved target whenever
    // `override_path` matches `auto_target.primary_path` so save-state dirs,
    // `scoped: true` pruning, and emulator-specific extensions stay intact.
    if let Some(custom) = override_path.filter(|p| !p.as_os_str().is_empty()) {
        let matches_auto = auto_target
            .primary_path
            .as_deref()
            .is_some_and(|p| p == custom || irori_core::paths::same_dir(p, custom));
        if !matches_auto {
            return Ok(irori_engines::saves::resolve(
                &ResolveSaveInput {
                    engine_id: &choice.engine,
                    core: choice.core.as_deref(),
                    system: &entry.system,
                    rom_path: &entry.path,
                    rom_stem: &entry.stem,
                    installation: installation.as_ref(),
                    own_settings,
                    override_path: Some(custom),
                },
                &roots,
            ));
        }
    }
    Ok(auto_target)
}

pub(super) async fn load_game_overrides(app_name: &str) -> GameSettingsOverrides {
    let Some(paths) = Paths::try_get() else {
        return GameSettingsOverrides::default();
    };
    let path = paths.game_settings_file(&GameId::new(Runner::Emulation, app_name));
    irori_core::task::spawn_blocking(move || json_store::read_or_default(&path))
        .await
        .unwrap_or_default()
}

/// Preserve a single `.irori-bak` copy inside `states_dir` before replacing an
/// existing local save state so local state progress is never silently lost.
fn backup_existing_state(states_dir: &Path, dest: &Path) -> Result<()> {
    let Ok(meta) = std::fs::symlink_metadata(dest) else {
        return Ok(());
    };
    if !meta.file_type().is_file() {
        return Ok(());
    }
    let Some(name) = dest.file_name().and_then(|n| n.to_str()) else {
        return Ok(());
    };
    let backup_dest = states_dir.join(format!("{name}.irori-bak"));
    let existing = std::fs::read(dest)
        .with_context(|| format!("reading existing save state {}", dest.display()))?;
    write_atomic_state(states_dir, &backup_dest, &existing, None)?;
    Ok(())
}

async fn hostname_string() -> Option<String> {
    if let Ok(env_host) = std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")) {
        let trimmed = env_host.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    tokio::fs::read_to_string("/etc/hostname")
        .await
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
