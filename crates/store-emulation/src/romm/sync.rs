//! RomM connection, disconnection, platform configuration, and on-demand
//! catalog synchronization.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::{Runner, SessionExpired};
use irori_core_io::json_store;
use irori_engines::systems;
use irori_romm_api::{Client, Platform, Rom, RommError, normalize_fingerprint};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::romm::mapping::map_platform;
use crate::romm::state::{
    RommAuth, RommConnectInput, RommExcludedGame, RommPlatformConfig, RommStatusSnapshot,
    RommSyncReport, build_client_from_parts, ensure_non_empty_token,
};
use crate::romm::{RommMeta, app_name_for};
use crate::{EmulationStore, RomEntry, names};

/// Maximum concurrent cover downloads during a RomM sync.
const MAX_COVER_CONCURRENCY: usize = 4;

/// Convert a [`RommError`] from an authenticated background/sync/install call
/// into an `anyhow::Error`, attaching [`SessionExpired`] strictly on HTTP 401
/// Unauthorized while preserving the underlying [`RommError`] in the chain.
pub(crate) fn map_authenticated_error(err: RommError) -> anyhow::Error {
    match err {
        RommError::Unauthorized => {
            anyhow::Error::new(RommError::Unauthorized).context(SessionExpired::new(
                Runner::Emulation,
                "RomM rejected the saved API token (HTTP 401 Unauthorized)",
            ))
        }
        other => anyhow::Error::new(other),
    }
}

struct SyncingGuard<'a>(&'a AtomicBool);

impl Drop for SyncingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

impl EmulationStore {
    /// Current RomM status snapshot from memory (zero blocking I/O).
    pub fn romm_status(&self) -> RommStatusSnapshot {
        self.romm.status()
    }

    /// Games the user removed from the RomM library (pure in-memory read).
    pub fn romm_excluded_games(&self) -> Vec<RommExcludedGame> {
        self.romm.excluded_games()
    }

    /// Whether a RomM server connection is currently saved in memory.
    pub fn romm_is_connected(&self) -> bool {
        self.romm.is_connected()
    }

    /// Re-evaluate RomM entry visibility after `AppSettings::romm` changes.
    pub fn reload_romm_visibility(&self) {
        self.republish();
    }

    /// Validate credentials against a RomM server, fetch its platforms, seal
    /// credentials into `<config_dir>/romm-auth.json`, and persist initial
    /// platform mappings into `<config_dir>/romm.json`.
    ///
    /// Preserves typed [`irori_romm_api::RommError`] values in the returned
    /// `anyhow::Error` chain so callers can downcast TLS, URL, and auth errors.
    pub async fn connect_romm(&self, input: RommConnectInput) -> Result<RommStatusSnapshot> {
        let token = ensure_non_empty_token(&input.api_token)?;
        let client = build_client_from_parts(
            &input.server_url,
            token,
            input.pinned_cert_sha256.as_deref(),
            input.allow_insecure_remote,
        )?;
        let user = client.verify_connection().await?;
        let remote_platforms = client.platforms().await?;

        let normalized_url = client.server_url().as_str().to_string();
        let canonical_pin = input
            .pinned_cert_sha256
            .as_deref()
            .and_then(normalize_fingerprint);

        let auth = RommAuth {
            server_url: normalized_url.clone(),
            api_token: token.to_string(),
            username: user.username,
            pinned_cert_sha256: canonical_pin,
            allow_insecure_remote: input.allow_insecure_remote,
        };
        self.romm.save_auth(&auth).await?;

        let same_server = self
            .romm
            .auth
            .read()
            .as_ref()
            .is_some_and(|prev| prev.server_url == normalized_url);

        self.romm.epoch.fetch_add(1, Ordering::AcqRel);
        {
            let mut auth_slot = self.romm.auth.write();
            *auth_slot = Some(auth);
        }
        {
            let mut catalog = self.romm.catalog.write();
            if !same_server {
                catalog.entries.clear();
                catalog.excluded_ids.clear();
                catalog.excluded_entries.clear();
                catalog.last_synced_at = None;
                catalog.platforms = merge_platforms(&[], &remote_platforms, true);
            } else {
                let enable_new = catalog.platforms.is_empty();
                catalog.platforms =
                    merge_platforms(&catalog.platforms, &remote_platforms, enable_new);
            }
            catalog.last_error = None;
        }
        {
            let mut save_sync = self.romm.save_sync.write();
            save_sync.reset_for_server(&normalized_url);
            save_sync.scope_error = false;
        }
        self.romm.save_catalog().await?;
        self.romm.save_save_sync().await?;
        self.republish();
        Ok(self.romm_status())
    }

    /// Disconnect from RomM: delete `romm-auth.json` and clear catalog entries
    /// without deleting any downloaded local ROM files on disk.
    pub async fn disconnect_romm(&self) -> Result<()> {
        self.romm.epoch.fetch_add(1, Ordering::AcqRel);
        self.romm.remove_auth_file().await?;
        *self.romm.auth.write() = None;
        *self.romm.catalog.write() = Default::default();
        *self.romm.save_sync.write() = Default::default();
        self.romm.save_catalog().await?;
        self.romm.save_save_sync().await?;
        self.republish();
        Ok(())
    }

    /// Persist user edits to RomM platform enable flags and system mappings.
    pub async fn update_romm_platforms(&self, platforms: Vec<RommPlatformConfig>) -> Result<()> {
        let sanitized: Vec<RommPlatformConfig> = platforms
            .into_iter()
            .map(|mut p| {
                p.system_id = p
                    .system_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| !id.is_empty() && systems::get(id).is_some())
                    .map(str::to_string);
                p.download_folder = p
                    .download_folder
                    .as_deref()
                    .map(str::trim)
                    .filter(|folder| !folder.is_empty())
                    .map(str::to_string);
                p
            })
            .collect();
        let map_by_id: HashMap<u64, Option<String>> = sanitized
            .iter()
            .map(|p| (p.platform_id, p.system_id.clone()))
            .collect();

        {
            let mut catalog = self.romm.catalog.write();
            catalog.platforms = sanitized;
            for entry in &mut catalog.entries {
                if let Some(meta) = entry.romm.as_ref()
                    && let Some(Some(new_system)) = map_by_id.get(&meta.platform_id)
                {
                    entry.system = new_system.clone();
                }
            }
        }
        self.romm.save_catalog().await?;
        self.republish();
        Ok(())
    }

    /// Clear `excluded_ids` and their kept entries so previously removed RomM
    /// games reappear on the next sync. Returns the number of restored IDs.
    pub async fn restore_romm_excluded(&self) -> Result<usize> {
        let cleared = {
            let mut catalog = self.romm.catalog.write();
            let count = catalog.excluded_ids.len();
            catalog.excluded_ids.clear();
            catalog.excluded_entries.clear();
            count
        };
        self.romm.save_catalog().await?;
        Ok(cleared)
    }

    /// Stop excluding one removed RomM game. When its entry was kept it goes
    /// straight back into the library; otherwise (removed before entries were
    /// kept) the next sync brings it back. Returns whether the game is in the
    /// library right away, which is also false while its platform is disabled.
    pub async fn restore_romm_excluded_game(&self, rom_id: u64) -> Result<bool> {
        let app_name = app_name_for(rom_id);
        {
            let mut catalog = self.romm.catalog.write();
            if !catalog.excluded_ids.remove(&rom_id) {
                bail!("RomM game {rom_id} is not in the removed list");
            }
            let kept = catalog
                .excluded_entries
                .iter()
                .position(|e| e.romm.as_ref().is_some_and(|m| m.rom_id == rom_id))
                .map(|index| catalog.excluded_entries.remove(index));
            let already_listed = catalog.entries.iter().any(|e| e.app_name == app_name);
            if let Some(entry) = kept
                && !already_listed
            {
                let key = entry.title.to_lowercase();
                let at = catalog
                    .entries
                    .partition_point(|e| e.title.to_lowercase() <= key);
                catalog.entries.insert(at, entry);
            }
        }
        self.romm.save_catalog().await?;
        self.republish();
        Ok(self
            .romm
            .visible_entries()
            .iter()
            .any(|e| e.app_name == app_name))
    }

    /// Explicit, on-demand RomM catalog synchronization. Never called by
    /// `init()` or `refresh()`.
    pub async fn sync_romm(&self) -> Result<RommSyncReport> {
        let _sync_guard = self.romm.sync_lock.lock().await;
        self.romm.syncing.store(true, Ordering::Relaxed);
        let _flag_guard = SyncingGuard(&self.romm.syncing);

        let start_epoch = self.romm.epoch.load(Ordering::Acquire);
        let client = self.romm.build_client()?;
        match self.run_romm_sync(&client, start_epoch).await {
            Ok(report) => Ok(report),
            Err(err) => {
                if self.romm.epoch.load(Ordering::Acquire) == start_epoch {
                    {
                        let mut catalog = self.romm.catalog.write();
                        catalog.last_error = Some(format!("{err:#}"));
                    }
                    if let Err(save_err) = self.romm.save_catalog().await {
                        tracing::warn!("saving RomM sync error state: {save_err:#}");
                    }
                }
                Err(err)
            }
        }
    }

    async fn run_romm_sync(&self, client: &Client, start_epoch: u64) -> Result<RommSyncReport> {
        let remote_platforms = client
            .platforms()
            .await
            .map_err(map_authenticated_error)
            .context("Fetching platforms from RomM")?;

        let (merged_platforms, existing_by_id, excluded_ids, known_excluded, previous_ids) = {
            let catalog = self.romm.catalog.read();
            let enable_new = catalog.platforms.is_empty();
            let merged = merge_platforms(&catalog.platforms, &remote_platforms, enable_new);
            let mut by_id = HashMap::with_capacity(catalog.entries.len());
            let mut prev_ids = HashSet::with_capacity(catalog.entries.len());
            for entry in &catalog.entries {
                if let Some(meta) = entry.romm.as_ref() {
                    prev_ids.insert(meta.rom_id);
                    by_id.insert(meta.rom_id, entry.clone());
                }
            }
            let known_excluded: HashSet<u64> = catalog
                .excluded_entries
                .iter()
                .filter_map(|e| e.romm.as_ref().map(|m| m.rom_id))
                .collect();
            (
                merged,
                by_id,
                catalog.excluded_ids.clone(),
                known_excluded,
                prev_ids,
            )
        };

        let active_platforms: Vec<(RommPlatformConfig, String)> = merged_platforms
            .iter()
            .filter_map(|p| {
                let sys = p.system_id.as_ref()?;
                (p.enabled && systems::get(sys).is_some()).then(|| (p.clone(), sys.clone()))
            })
            .collect();

        let existing_check = verify_installed_entries(existing_by_id).await;

        let mut synced_entries: Vec<RomEntry> = Vec::new();
        let mut seen_ids: HashSet<u64> = HashSet::new();
        // Removed games saved before Irori kept their entry are only known by
        // ID; name the ones this sync sees so the removed-games list can.
        let mut identified_ids = known_excluded;
        let mut newly_identified: Vec<RomEntry> = Vec::new();
        for (platform_cfg, system_id) in &active_platforms {
            let roms = client
                .platform_roms(platform_cfg.platform_id, |_, _| {})
                .await
                .map_err(map_authenticated_error)
                .with_context(|| format!("Fetching RomM games for {}", platform_cfg.name))?;
            for rom in roms {
                if excluded_ids.contains(&rom.id) {
                    if identified_ids.insert(rom.id) {
                        newly_identified.push(build_rom_entry(&rom, platform_cfg, system_id, None));
                    }
                    continue;
                }
                if !seen_ids.insert(rom.id) {
                    continue;
                }
                let prev = existing_check.get(&rom.id);
                let entry = build_rom_entry(&rom, platform_cfg, system_id, prev);
                synced_entries.push(entry);
            }
        }

        // Keep already-installed entries from platforms that are currently
        // disabled so downloaded local copies remain playable and uninstallable.
        for (rom_id, prev) in &existing_check {
            if excluded_ids.contains(rom_id) || seen_ids.contains(rom_id) {
                continue;
            }
            if prev.romm.as_ref().is_some_and(|m| m.installed) {
                seen_ids.insert(*rom_id);
                synced_entries.push(prev.clone());
            }
        }

        download_missing_covers(client, &self.romm.covers_dir, &mut synced_entries).await;
        synced_entries.sort_by_key(|e| e.title.to_lowercase());

        let added = seen_ids.difference(&previous_ids).count();
        let removed = previous_ids.difference(&seen_ids).count();
        let report = RommSyncReport {
            platforms: active_platforms.len(),
            games: synced_entries.len(),
            added,
            removed,
        };

        {
            let mut catalog = self.romm.catalog.write();
            if self.romm.epoch.load(Ordering::Acquire) != start_epoch {
                bail!("RomM connection changed while syncing");
            }
            catalog.platforms = merged_platforms;
            catalog.entries = synced_entries;
            for entry in newly_identified {
                let still_excluded = entry
                    .romm
                    .as_ref()
                    .is_some_and(|m| catalog.excluded_ids.contains(&m.rom_id));
                if still_excluded {
                    catalog.excluded_entries.push(entry);
                }
            }
            catalog.last_synced_at = Some(irori_core::util::now_rfc3339());
            catalog.last_error = None;
        }
        if self.romm.epoch.load(Ordering::Acquire) != start_epoch {
            bail!("RomM connection changed while syncing");
        }
        self.romm.save_catalog().await?;
        self.republish();
        self.update_covers().await;
        Ok(report)
    }
}

fn merge_platforms(
    existing: &[RommPlatformConfig],
    remote: &[Platform],
    enable_mapped_by_default: bool,
) -> Vec<RommPlatformConfig> {
    let existing_by_id: HashMap<u64, &RommPlatformConfig> =
        existing.iter().map(|p| (p.platform_id, p)).collect();
    let mut out: Vec<RommPlatformConfig> = remote
        .iter()
        .map(|p| {
            let label = p.label();
            let name = if label.is_empty() {
                p.slug.clone()
            } else {
                label.to_string()
            };
            if let Some(prev) = existing_by_id.get(&p.id) {
                let system_id = prev
                    .system_id
                    .clone()
                    .filter(|id| systems::get(id).is_some())
                    .or_else(|| map_platform(p));
                RommPlatformConfig {
                    platform_id: p.id,
                    slug: p.slug.clone(),
                    name,
                    rom_count: p.rom_count,
                    enabled: prev.enabled,
                    system_id,
                    download_folder: prev.download_folder.clone(),
                    auto_extract: prev.auto_extract,
                }
            } else {
                let system_id = map_platform(p);
                let enabled = enable_mapped_by_default
                    && system_id.is_some()
                    && p.rom_count > 0
                    && !p.missing_from_fs;
                RommPlatformConfig {
                    platform_id: p.id,
                    slug: p.slug.clone(),
                    name,
                    rom_count: p.rom_count,
                    enabled,
                    system_id,
                    download_folder: None,
                    auto_extract: false,
                }
            }
        })
        .collect();
    out.sort_by_key(|p| (p.name.to_lowercase(), p.platform_id));
    out
}

/// Verify on a blocking thread that previously-installed RomM entries and their
/// cached local covers still exist on disk.
async fn verify_installed_entries(existing: HashMap<u64, RomEntry>) -> HashMap<u64, RomEntry> {
    if existing.is_empty() {
        return existing;
    }
    irori_core::task::spawn_blocking(move || {
        existing
            .into_iter()
            .map(|(id, mut entry)| {
                if let Some(meta) = entry.romm.as_mut() {
                    if let Some(cover) = meta.local_cover.as_deref()
                        && !cover.is_file()
                    {
                        meta.local_cover = None;
                    }
                    if meta.installed {
                        let path_ok = !entry.path.as_os_str().is_empty() && entry.path.exists();
                        let dir_ok = meta.owned_dir.as_deref().is_none_or(Path::is_dir);
                        if !path_ok || !dir_ok {
                            meta.installed = false;
                            meta.installed_files.clear();
                            meta.owned_dir = None;
                            entry.path = PathBuf::new();
                            entry.discs.clear();
                            entry.size = 0;
                        }
                    }
                }
                (id, entry)
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

fn build_rom_entry(
    rom: &Rom,
    platform: &RommPlatformConfig,
    system_id: &str,
    prev: Option<&RomEntry>,
) -> RomEntry {
    let raw_stem = if !rom.fs_name_no_ext.trim().is_empty() {
        rom.fs_name_no_ext.trim()
    } else if !rom.fs_name.trim().is_empty() {
        Path::new(rom.fs_name.trim())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(rom.fs_name.trim())
    } else {
        rom.display_name()
    };
    let parsed = names::parse(raw_stem);
    let display = rom.display_name().trim();
    let title = if !display.is_empty() {
        display.to_string()
    } else if !parsed.title.is_empty() {
        parsed.title
    } else {
        format!("ROM {}", rom.id)
    };
    let stem = if !raw_stem.is_empty() {
        raw_stem.to_string()
    } else {
        title.clone()
    };

    let cover_source = rom.best_cover().map(str::to_string);
    let prev_meta = prev.and_then(|p| p.romm.as_ref());
    let local_cover = prev_meta
        .filter(|m| m.cover_source == cover_source)
        .and_then(|m| m.local_cover.clone());

    let (installed, path, discs, size, root, installed_files, owned_dir) =
        match (prev, prev_meta.filter(|m| m.installed)) {
            (Some(p), Some(m)) => (
                true,
                p.path.clone(),
                p.discs.clone(),
                p.size,
                p.root.clone(),
                m.installed_files.clone(),
                m.owned_dir.clone(),
            ),
            _ => (
                false,
                PathBuf::new(),
                Vec::new(),
                0,
                PathBuf::new(),
                Vec::new(),
                None,
            ),
        };

    let release_date = rom
        .metadatum
        .first_release_date
        .and_then(format_release_date);
    let developer = rom
        .metadatum
        .companies
        .iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .map(str::to_string);
    let summary = rom
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    RomEntry {
        app_name: app_name_for(rom.id),
        system: system_id.to_string(),
        title,
        tags: parsed.tags,
        path,
        discs,
        size,
        stem,
        root,
        exo: None,
        romm: Some(RommMeta {
            rom_id: rom.id,
            platform_id: platform.platform_id,
            platform_slug: if !rom.platform_slug.trim().is_empty() {
                rom.platform_slug.clone()
            } else {
                platform.slug.clone()
            },
            platform_name: rom
                .platform_display_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| platform.name.clone()),
            primary_file_id: rom
                .files
                .iter()
                .find(|f| f.id > 0 && f.category.eq_ignore_ascii_case("game"))
                .or_else(|| rom.files.iter().find(|f| f.id > 0))
                .map(|f| f.id)
                .or_else(|| prev_meta.and_then(|m| m.primary_file_id)),
            fs_name: rom.fs_name.clone(),
            fs_extension: rom.fs_extension.clone(),
            remote_size_bytes: rom.fs_size_bytes,
            multi: rom.is_multi_file(),
            cover_source,
            local_cover,
            summary,
            genres: rom.metadatum.genres.clone(),
            release_date,
            developer,
            installed,
            installed_files,
            owned_dir,
            ra_id: rom.ra_id.filter(|&id| id > 0),
            md5_hash: rom.md5_hash.clone(),
        }),
        scummvm: None,
    }
}

fn format_release_date(ts: i64) -> Option<String> {
    let secs = if ts.abs() > 1_000_000_000_000 {
        ts / 1000
    } else {
        ts
    };
    let rfc = irori_core::util::rfc3339_from_unix(secs)?;
    Some(rfc.get(..10).unwrap_or(&rfc).to_string())
}

async fn download_missing_covers(client: &Client, covers_dir: &Path, entries: &mut [RomEntry]) {
    let jobs: Vec<(usize, u64, String)> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, entry)| {
            let meta = entry.romm.as_ref()?;
            if meta.local_cover.is_some() {
                return None;
            }
            let src = meta.cover_source.as_deref()?.trim();
            (!src.is_empty()).then(|| (idx, meta.rom_id, src.to_string()))
        })
        .collect();
    if jobs.is_empty() {
        return;
    }

    let sem = Arc::new(Semaphore::new(MAX_COVER_CONCURRENCY));
    let mut set = JoinSet::new();
    for (idx, rom_id, src) in jobs {
        let sem = sem.clone();
        let client = client.clone();
        let dir = covers_dir.to_path_buf();
        set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return (idx, None);
            };
            match client.fetch_cover(&src).await {
                Ok(fetched) => {
                    let target = dir.join(format!("{rom_id}.{}", fetched.extension));
                    let save_path = target.clone();
                    let bytes = fetched.bytes;
                    let saved = irori_core::task::spawn_blocking(move || {
                        json_store::write_bytes(&save_path, &bytes)
                    })
                    .await;
                    match saved {
                        Ok(Ok(())) => (idx, Some(target)),
                        Ok(Err(err)) => {
                            tracing::debug!("saving RomM cover for {rom_id}: {err:#}");
                            (idx, None)
                        }
                        Err(err) => {
                            tracing::debug!("saving RomM cover task for {rom_id}: {err:#}");
                            (idx, None)
                        }
                    }
                }
                Err(err) => {
                    tracing::debug!("fetching RomM cover for {rom_id}: {err:#}");
                    (idx, None)
                }
            }
        });
    }

    while let Some(res) = set.join_next().await {
        if let Ok((idx, Some(path))) = res
            && let Some(entry) = entries.get_mut(idx)
            && let Some(meta) = entry.romm.as_mut()
        {
            meta.local_cover = Some(path);
        }
    }
}
