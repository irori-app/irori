//! Library sync between computers (a desktop and a Steam Deck, Linux and
//! Windows on one PC) through a folder something else syncs, WebDAV, or a
//! remote of the user's own rclone (Google Drive, Dropbox, OneDrive…).
//!
//! Each device writes one file, `<device id>.json` in the `Irori sync`
//! folder, with everything it knows, and reads the others'. What is merged
//! and how is in [`merge`]. Synced: favourites, hidden games, ratings, play
//! statuses, categories, custom titles and web art, games' own links,
//! yearly goals, playtime and sessions. Install paths, per-game and app settings, recently played
//! and store sign-ins stay on each device. A device set to send only
//! playtime (`iroriSync.playtimeOnly`) exchanges playtime and sessions and
//! keeps its organisation to itself.
//!
//! Changes are noted on every periodic tick while sync is on, also when the
//! other devices are out of reach, so they keep the time they were made.
//! The state between syncs is `state/sync.json`; the WebDAV login is kept
//! with `irori_secrets`.

pub mod art;
pub mod copies;
pub mod merge;
pub mod sideload;
pub use irori_sync::{rclone, target};

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{Event, Notice, NoticeLevel, Paths, SyncArtworkMode, SyncMode, json_store, util};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::{Backend, UserData, sessions};
use art::SyncedArtSlots;
pub use merge::{ConflictField, Millis};
use merge::{Local, Registers, Shared};
pub use sideload::{LocalSideloadApp, RemoteSideload, SideloadSyncBridge, SyncedSideloadCreate};
use sideload::{SyncedSideload, collect_remote_sideloads, prepare_outgoing_sideloads};
use target::Target;
pub use target::WebDavLogin;

/// Marks a file as an Irori sync file.
const FORMAT: &str = "irori-sync";
/// Newest layout this version reads and writes.
const VERSION: u32 = 1;
/// How often other devices' changes are fetched while nothing changes here.
const INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Whether sync may reach its target now: it is on, and a target on the
/// network (WebDAV, rclone) waits while Irori works offline. A folder is
/// written as files, whatever keeps it in sync.
pub(crate) fn syncs_now(mode: SyncMode, working_offline: bool) -> bool {
    match mode {
        SyncMode::Off => false,
        SyncMode::Folder => true,
        SyncMode::Webdav | SyncMode::Rclone => !working_offline,
    }
}
/// Conflicts kept for the user to read.
const MAX_CONFLICTS: usize = 30;

/// Another device that syncs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncDevice {
    pub id: String,
    pub name: String,
    /// `linux`, `windows`, `macos`.
    pub os: String,
    pub irori_version: String,
    /// RFC 3339 time it last wrote its file.
    pub updated: String,
}

/// A change made here that lost to one made at about the same time on
/// another device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncConflict {
    pub field: ConflictField,
    /// The game key, category name or year.
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The device whose change was kept, by name.
    pub device: String,
    /// RFC 3339 time of the change that was kept.
    pub at: String,
}

/// How the last sync went.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncReport {
    /// RFC 3339 time it ran.
    pub at: String,
    /// Why it failed.
    pub error: Option<String>,
    pub devices: Vec<SyncDevice>,
    /// Values other devices changed here.
    pub changed: usize,
    pub sessions_added: usize,
    /// Files that could not be used: unreadable, or from a newer Irori.
    pub skipped: Vec<String>,
    /// Some files came from a newer Irori.
    pub newer_version: bool,
}

/// rclone as the settings page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcloneInfo {
    pub program: String,
    pub version: Option<String>,
    /// The remotes set up in rclone, or why they couldn't be listed.
    pub remotes: Result<Vec<String>, String>,
}

/// What the settings page shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncStatus {
    pub device_id: String,
    pub device_name: String,
    pub last: Option<SyncReport>,
    /// RFC 3339 time of the last sync that worked.
    pub last_success: Option<String>,
    /// Newest first.
    pub conflicts: Vec<SyncConflict>,
    /// Sideloaded games seen on other computers that are not here (excluding
    /// ones the user dismissed on this computer).
    pub remote_sideloads: Vec<RemoteSideload>,
    /// How many remote sideloaded games are currently dismissed on this computer.
    pub dismissed_sideload_count: usize,
    pub running: bool,
}

/// What this device keeps between syncs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct SyncState {
    device_id: String,
    registers: Registers,
    known_playtime: BTreeSet<String>,
    clock: Millis,
    synced: Option<Millis>,
    last: Option<SyncReport>,
    last_success: Option<String>,
    conflicts: Vec<SyncConflict>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    remote_sideloads: Vec<RemoteSideload>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    dismissed_sideloads: BTreeSet<String>,
    /// Target key -> local art filenames (`<sha256>.<ext>`) already uploaded.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    uploaded_art: BTreeMap<String, BTreeSet<String>>,
}

/// A device's file in the sync folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct DeviceFile {
    format: String,
    version: u32,
    device: SyncDevice,
    #[serde(flatten)]
    shared: Shared,
    /// Sideloaded apps on this device: identity, artwork refs, and path hints.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sideloads: Vec<SyncedSideload>,
}

/// Pre-fetched inputs for [`Backend::merge_and_apply`].
struct MergeInputs {
    remotes: Vec<DeviceFile>,
    artwork: SyncArtworkMode,
    local_art_files: Option<BTreeMap<String, Option<SyncedArtSlots>>>,
    outgoing_sideloads: Vec<SyncedSideload>,
    remote_sideloads: Vec<RemoteSideload>,
    target_key: String,
    uploaded: BTreeSet<String>,
}

fn state_file() -> PathBuf {
    Paths::get().state_dir().join("sync.json")
}

fn login_file() -> PathBuf {
    Paths::get().config.join("sync").join("webdav.json")
}

/// A new device id: random enough that two devices never share one.
fn new_device_id() -> String {
    use std::hash::{BuildHasher as _, Hasher as _};
    let mut id = String::new();
    for _ in 0..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        h.write_u32(std::process::id());
        id.push_str(&format!("{:016x}", h.finish()));
    }
    id
}

/// What other devices call this one when the user hasn't named it.
pub fn default_device_name() -> String {
    sysinfo::System::host_name()
        .ok()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Irori".into())
}

pub(crate) fn os() -> &'static str {
    std::env::consts::OS
}

fn now_millis() -> Millis {
    chrono::Utc::now().timestamp_millis()
}

fn rfc(ms: Millis) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// Sync's share of the backend.
pub struct SyncService {
    state: Mutex<SyncState>,
    /// One sync at a time.
    running: tokio::sync::Mutex<()>,
    busy: AtomicBool,
    /// The library data as of the last time changes were noted.
    noted: Mutex<Option<Arc<UserData>>>,
    /// When the last sync was tried.
    last_try: Mutex<Option<std::time::Instant>>,
    /// Held while a session's playtime and history are written, so a sync
    /// never sees one without the other.
    playtime: Mutex<()>,
    /// The user was told sync failed; not again until it works.
    told: AtomicBool,
}

impl SyncService {
    pub(crate) fn load() -> Self {
        let mut state: SyncState = json_store::read_or_default(&state_file());
        if state.device_id.is_empty() {
            state.device_id = new_device_id();
        }
        Self {
            state: Mutex::new(state),
            running: tokio::sync::Mutex::new(()),
            busy: AtomicBool::new(false),
            noted: Mutex::new(None),
            last_try: Mutex::new(None),
            playtime: Mutex::new(()),
            told: AtomicBool::new(false),
        }
    }

    /// Hold while recording a session's playtime and history together.
    pub(crate) fn playtime_guard(&self) -> parking_lot::MutexGuard<'_, ()> {
        self.playtime.lock()
    }

    fn save(&self, state: &SyncState) {
        if let Err(e) = json_store::write(&state_file(), state) {
            tracing::warn!("saving the sync state: {e:#}");
        }
    }
}

impl Backend {
    /// How sync stands, for the settings page.
    pub fn sync_status(&self) -> SyncStatus {
        let local_ids = self.local_sideload_ids();
        let state = self.sync.state.lock();
        let name = self.settings.app().sync.device_name.trim().to_string();
        let mut remote_sideloads = Vec::new();
        let mut dismissed_sideload_count = 0;
        for item in &state.remote_sideloads {
            if local_ids.contains(&item.app_name) {
                continue;
            }
            if state.dismissed_sideloads.contains(&item.app_name) {
                dismissed_sideload_count += 1;
            } else {
                remote_sideloads.push(item.clone());
            }
        }
        SyncStatus {
            device_id: state.device_id.clone(),
            device_name: if name.is_empty() {
                default_device_name()
            } else {
                name
            },
            last: state.last.clone(),
            last_success: state.last_success.clone(),
            conflicts: state.conflicts.clone(),
            remote_sideloads,
            dismissed_sideload_count,
            running: self.sync.busy.load(Ordering::Relaxed),
        }
    }

    /// Forget the conflicts the user has read.
    pub fn clear_sync_conflicts(&self) {
        let mut state = self.sync.state.lock();
        state.conflicts.clear();
        self.sync.save(&state);
        drop(state);
        self.bus.emit(Event::SettingsChanged);
    }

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

    async fn sync_target(&self) -> Result<Option<Target>> {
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
        })
    }

    /// Note changes made here, and sync when they or the interval call for
    /// it. Runs on the periodic tick.
    pub(crate) async fn sync_when_due(&self) {
        if !syncs_now(self.settings.app().sync.mode, self.working_offline()) {
            return;
        }
        let noted_changes = self.note_sync_changes();
        let due = self
            .sync
            .last_try
            .lock()
            .is_none_or(|t| t.elapsed() >= INTERVAL);
        if noted_changes || due {
            // Failures are reported through the status and a notice.
            let _ = self.sync_now().await;
        }
    }

    /// Record what changed here since the last look. Returns whether
    /// anything did.
    fn note_sync_changes(&self) -> bool {
        let data = self.userdata.snapshot();
        {
            let noted = self.sync.noted.lock();
            if noted.as_ref().is_some_and(|n| Arc::ptr_eq(n, &data)) {
                return false;
            }
        }
        let prefs = self.settings.app().sync.clone();
        let artwork = if prefs.playtime_only {
            SyncArtworkMode::Off
        } else {
            prefs.artwork
        };
        let mut state = self.sync.state.lock();
        let dating = merge::Dating::for_now(state.synced, now_millis(), state.clock);
        let device = state.device_id.clone();
        let known = state.known_playtime.clone();
        let changed = merge::record_with_artwork(
            &mut state.registers,
            &data,
            &known,
            &device,
            dating,
            artwork,
        );
        if changed > 0 {
            state.clock = state.clock.max(state.registers.newest());
            self.sync.save(&state);
        }
        *self.sync.noted.lock() = Some(data);
        changed > 0
    }

    /// Sync now: read the other devices' files, merge, apply and publish.
    pub async fn sync_now(&self) -> Result<SyncReport> {
        let _one = self.sync.running.lock().await;
        *self.sync.last_try.lock() = Some(std::time::Instant::now());
        self.sync.busy.store(true, Ordering::Relaxed);
        let result = self.sync_inner().await;
        self.sync.busy.store(false, Ordering::Relaxed);
        let report = match &result {
            Ok(report) => {
                self.sync.told.store(false, Ordering::Relaxed);
                report.clone()
            }
            Err(e) => {
                tracing::warn!("sync: {e:#}");
                if !self.sync.told.swap(true, Ordering::Relaxed) {
                    self.bus.notice(
                        Notice::new(NoticeLevel::Warning, "Library sync failed")
                            .message(format!("{e:#}"))
                            .keys("shell.notice.sync_failed", None, &[]),
                    );
                }
                SyncReport {
                    at: util::now_rfc3339(),
                    error: Some(format!("{e:#}")),
                    ..Default::default()
                }
            }
        };
        {
            let mut state = self.sync.state.lock();
            if report.error.is_some() {
                // Keep the devices last seen.
                let devices = state
                    .last
                    .as_ref()
                    .map(|l| l.devices.clone())
                    .unwrap_or_default();
                state.last = Some(SyncReport {
                    devices,
                    ..report.clone()
                });
            } else {
                state.last = Some(report.clone());
                state.last_success = Some(report.at.clone());
            }
            self.sync.save(&state);
        }
        self.bus.emit(Event::SettingsChanged);
        result
    }

    async fn sync_inner(&self) -> Result<SyncReport> {
        let target = self.sync_target().await?.context("Sync is off")?;
        let (me, own) = {
            let state = self.sync.state.lock();
            (state.device_id.clone(), format!("{}.json", state.device_id))
        };

        // Every other device's file.
        let mut report = SyncReport {
            at: util::now_rfc3339(),
            ..Default::default()
        };
        let mut remotes = Vec::new();
        for name in target.list().await? {
            if name == own {
                continue;
            }
            let file = match target.read(&name).await.and_then(|bytes| {
                serde_json::from_slice::<DeviceFile>(&bytes).context("not a sync file")
            }) {
                Ok(file) if file.format == FORMAT => file,
                Ok(_) => continue,
                Err(e) => {
                    tracing::warn!("sync: skipping {name}: {e:#}");
                    report.skipped.push(name);
                    continue;
                }
            };
            if file.version > VERSION {
                report.newer_version = true;
                report.skipped.push(file.device.name.clone());
                continue;
            }
            if file.device.id != me && !report.devices.iter().any(|d| d.id == file.device.id) {
                report.devices.push(file.device.clone());
            }
            remotes.push(file);
        }

        // Prepare outgoing artwork files & sideloads (async I/O off the lock).
        let prefs = self.settings.app().sync.clone();
        let artwork = if prefs.playtime_only {
            SyncArtworkMode::Off
        } else {
            prefs.artwork
        };
        let target_key = target.key();
        let (mut uploaded, existing_art_files) = {
            let state = self.sync.state.lock();
            (
                state
                    .uploaded_art
                    .get(&target_key)
                    .cloned()
                    .unwrap_or_default(),
                state.registers.art_files.clone(),
            )
        };
        let local_art_files = if artwork == SyncArtworkMode::LinksAndFiles {
            let overrides = self.userdata.snapshot().overrides.clone();
            Some(
                art::prepare_outgoing_override_art_files(
                    &overrides,
                    &existing_art_files,
                    &me,
                    &target,
                    &mut uploaded,
                )
                .await,
            )
        } else {
            None
        };
        let local_apps = self.local_sideload_apps();
        let local_ids: BTreeSet<String> = local_apps.iter().map(|a| a.app_name.clone()).collect();
        let outgoing_sideloads =
            prepare_outgoing_sideloads(local_apps, artwork, &me, &target, &mut uploaded).await;
        let remote_sideloads = collect_remote_sideloads(
            remotes
                .iter()
                .filter(|f| f.device.id != me)
                .map(|f| (&f.device, f.sideloads.as_slice())),
            &local_ids,
        );

        // Merge and apply, with the session history and playtime held still.
        let b = self.clone();
        let inputs = MergeInputs {
            remotes,
            artwork,
            local_art_files,
            outgoing_sideloads,
            remote_sideloads,
            target_key,
            uploaded,
        };
        let (merged, bytes) = self
            .spawn_blocking(move || b.merge_and_apply(inputs))
            .await??;

        let mut art_changed = 0;
        if artwork == SyncArtworkMode::LinksAndFiles && !merged.registers.art_files.is_empty() {
            let materialized =
                art::materialize_override_art_files(&merged.registers.art_files, &target).await;
            let b = self.clone();
            art_changed = self
                .spawn_blocking(move || {
                    let mut applied = 0;
                    b.userdata.update_if(None, |d| {
                        applied =
                            art::apply_materialized_override_art(&mut d.overrides, &materialized);
                        applied > 0
                    });
                    if applied > 0 {
                        *b.sync.noted.lock() = Some(b.userdata.snapshot());
                    }
                    applied
                })
                .await?;
        }

        report.changed = merged.changed + art_changed;
        report.sessions_added = merged.sessions_added;
        if report.changed > 0 {
            self.rebuild_library();
        }
        target.write(&own, bytes).await?;
        Ok(report)
    }

    /// Merge `remotes` into this device's data and state; returns the merge
    /// and this device's new file.
    fn merge_and_apply(&self, inputs: MergeInputs) -> Result<(merge::Merged, Vec<u8>)> {
        let MergeInputs {
            remotes,
            artwork,
            local_art_files,
            outgoing_sideloads,
            remote_sideloads,
            target_key,
            uploaded,
        } = inputs;
        let _playtime = self.sync.playtime_guard();
        let local_sessions = sessions::read_all();
        let names: BTreeMap<String, String> = remotes
            .iter()
            .map(|f| (f.device.id.clone(), f.device.name.clone()))
            .collect();
        let scope = if self.settings.app().sync.playtime_only {
            merge::Scope::PlaytimeOnly
        } else {
            merge::Scope::Everything
        };
        let incoming: Vec<Shared> = remotes.iter().map(|f| scope.filter(&f.shared)).collect();
        let shared: Vec<&Shared> = incoming.iter().collect();
        let mut state = self.sync.state.lock();
        let mut result = None;
        self.userdata.update_if(None, |d| {
            let merged = merge::merge_with_artwork(
                Local {
                    device: &state.device_id,
                    data: d,
                    sessions: &local_sessions,
                    registers: &state.registers,
                    known_playtime: &state.known_playtime,
                    now: now_millis(),
                    clock: state.clock,
                    synced: state.synced,
                },
                &shared,
                artwork,
                local_art_files.as_ref(),
            );
            let apply = merged.changed > 0;
            if apply {
                *d = merged.data.clone();
            }
            result = Some(merged);
            apply
        });
        #[expect(clippy::expect_used, reason = "the update ran")]
        let merged = result.expect("the update ran");
        if merged.sessions_added > 0 {
            sessions::replace_all(&merged.sessions)?;
        }
        state.registers = merged.registers.clone();
        state.known_playtime = merged.data.playtime.keys().cloned().collect();
        state.clock = merged.clock;
        state.synced = Some(merged.clock);
        state.remote_sideloads = remote_sideloads;
        if uploaded.is_empty() {
            state.uploaded_art.remove(&target_key);
        } else {
            state.uploaded_art.insert(target_key, uploaded);
        }
        for c in merged.conflicts.iter().rev() {
            state.conflicts.insert(
                0,
                SyncConflict {
                    field: c.field,
                    subject: c.subject.clone(),
                    category: c.category.clone(),
                    device: names.get(&c.kept_from).cloned().unwrap_or_default(),
                    at: rfc(c.kept_at),
                },
            );
        }
        state.conflicts.truncate(MAX_CONFLICTS);
        self.sync.save(&state);
        *self.sync.noted.lock() = Some(self.userdata.snapshot());

        let name = self.settings.app().sync.device_name.trim().to_string();
        let mut out_registers = merged.registers.clone();
        if artwork != SyncArtworkMode::LinksAndFiles {
            out_registers.art_files.clear();
        }
        let file = DeviceFile {
            format: FORMAT.into(),
            version: VERSION,
            device: SyncDevice {
                id: state.device_id.clone(),
                name: if name.is_empty() {
                    default_device_name()
                } else {
                    name
                },
                os: os().into(),
                irori_version: env!("CARGO_PKG_VERSION").into(),
                updated: util::now_rfc3339(),
            },
            shared: scope.filter(&Shared {
                registers: out_registers,
                playtime: merged.playtime.clone(),
                sessions: merged.sessions.clone(),
                status_history: merged.data.status_history.clone(),
            }),
            sideloads: outgoing_sideloads,
        };
        let bytes = serde_json::to_vec(&file)?;
        Ok((merged, bytes))
    }
}

#[cfg(test)]
mod tests;
