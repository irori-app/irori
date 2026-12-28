//! Synced sideloaded-game catalog, bridge trait, and remote discovery helpers.
//!
//! `irori-services` has zero compile-time dependency on `crates/store-sideload`:
//! the app shell (`crates/irori/src/stores.rs`) injects a [`SideloadSyncBridge`]
//! so Library Sync can publish local sideloaded entries and create unlinked
//! entries preserving their synced `sideload:<id>`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{Event, GameId, InstallPlatform};
use irori_settings_schema::SyncArtworkMode;
use irori_sync::target::Target;
use serde::{Deserialize, Serialize};

use crate::Svc;

use super::SyncDevice;
use super::art::{SyncedArt, materialize_incoming_art, prepare_outgoing_art};

/// Snapshot of one local sideloaded app returned by [`SideloadSyncBridge`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalSideloadApp {
    pub app_name: String,
    pub title: String,
    pub platform: InstallPlatform,
    pub executable: Option<PathBuf>,
    pub install_folder: Option<PathBuf>,
    pub command: Option<String>,
    pub browser_url: Option<String>,
    pub custom_user_agent: Option<String>,
    pub launch_fullscreen: bool,
    pub cover_art: Option<String>,
    pub background_art: Option<String>,
    pub icon_art: Option<String>,
    pub description: Option<String>,
    pub developer: Option<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub remote_path_hint: Option<String>,
}

/// Request passed to [`SideloadSyncBridge::add_synced_app`] to recreate a
/// sideloaded entry locally while preserving its synced `app_name` id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncedSideloadCreate {
    pub app_name: String,
    pub title: String,
    pub platform: InstallPlatform,
    pub browser_url: Option<String>,
    pub custom_user_agent: Option<String>,
    pub launch_fullscreen: bool,
    pub cover_art: Option<String>,
    pub background_art: Option<String>,
    pub icon_art: Option<String>,
    pub description: Option<String>,
    pub developer: Option<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub remote_path_hint: Option<String>,
}

/// Narrow bridge injected by `crates/irori/src/stores.rs` so `irori-services`
/// can read local sideloaded apps and create synced entries without a
/// compile-time dependency on `irori-sideload`.
#[irori_core::async_trait]
pub trait SideloadSyncBridge: Send + Sync + 'static {
    /// Snapshot every locally registered sideloaded app.
    fn list_apps(&self) -> Vec<LocalSideloadApp>;

    /// Create a sideloaded entry with a fixed `app_name` id (unlinked for
    /// non-browser apps until the user chooses a local executable).
    async fn add_synced_app(&self, entry: SyncedSideloadCreate) -> Result<GameId>;
}

/// Identity, artwork references, and non-executable path hints of one
/// sideloaded app published in a computer's `<device_id>.json` sync file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncedSideload {
    pub app_name: String,
    pub title: String,
    pub platform: InstallPlatform,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_art: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_art: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_art: Option<SyncedArt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executable_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_folder_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_user_agent: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub launch_fullscreen: bool,
}

impl SyncedSideload {
    /// Human-readable hint of where or how the app ran on the source computer.
    pub fn display_hint(&self) -> Option<&str> {
        self.executable_hint
            .as_deref()
            .or(self.command_hint.as_deref())
            .or(self.install_folder_hint.as_deref())
            .or(self.browser_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

/// One sideloaded game seen on another computer that is not present locally.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteSideload {
    pub app_name: String,
    pub title: String,
    pub platform: InstallPlatform,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub device_id: String,
    pub device_name: String,
    pub device_os: String,
    pub updated: String,
    pub entry: SyncedSideload,
}

/// Whether `id` is a safe sideload app id accepted from another computer.
pub fn is_valid_sideload_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Abbreviate a leading `$HOME` directory to `~` so sync files avoid exposing
/// the local OS username unnecessarily.
pub fn shorten_home(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        if rel.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", rel.to_string_lossy());
    }
    path.to_string_lossy().into_owned()
}

/// Convert locally registered sideloaded apps into published [`SyncedSideload`]
/// entries, uploading local artwork files only when `artwork` is
/// [`SyncArtworkMode::LinksAndFiles`].
pub async fn prepare_outgoing_sideloads(
    apps: Vec<LocalSideloadApp>,
    artwork: SyncArtworkMode,
    device_id: &str,
    target: &Target,
    uploaded: &mut BTreeSet<String>,
) -> Vec<SyncedSideload> {
    let mut out = Vec::with_capacity(apps.len());
    for app in apps {
        if !is_valid_sideload_id(&app.app_name) || app.title.trim().is_empty() {
            continue;
        }
        let cover_art = prepare_outgoing_art(
            app.cover_art.as_deref(),
            artwork,
            device_id,
            target,
            uploaded,
        )
        .await;
        let background_art = prepare_outgoing_art(
            app.background_art.as_deref(),
            artwork,
            device_id,
            target,
            uploaded,
        )
        .await;
        let icon_art = prepare_outgoing_art(
            app.icon_art.as_deref(),
            artwork,
            device_id,
            target,
            uploaded,
        )
        .await;
        let is_browser = app.platform == InstallPlatform::Browser;
        let executable_hint = if is_browser {
            None
        } else {
            app.executable.as_deref().map(shorten_home)
        };
        let command_hint = if is_browser {
            None
        } else {
            app.command.filter(|s| !s.trim().is_empty())
        };
        let install_folder_hint = if is_browser {
            None
        } else {
            app.install_folder.as_deref().map(shorten_home)
        };
        out.push(SyncedSideload {
            app_name: app.app_name,
            title: app.title,
            platform: app.platform,
            cover_art,
            background_art,
            icon_art,
            executable_hint,
            command_hint,
            install_folder_hint,
            description: app.description,
            developer: app.developer,
            release_date: app.release_date,
            genres: app.genres,
            browser_url: is_browser.then_some(app.browser_url).flatten(),
            custom_user_agent: is_browser.then_some(app.custom_user_agent).flatten(),
            launch_fullscreen: is_browser && app.launch_fullscreen,
        });
    }
    irori_core::util::sort_by(&mut out, |a, b| a.app_name.cmp(&b.app_name));
    out
}

/// Aggregate sideloaded apps seen on remote computers, excluding ids already
/// registered locally. When several computers publish the same id, prefer one
/// that carries an install/path hint and the most recent update timestamp.
pub fn collect_remote_sideloads<'a>(
    remotes: impl IntoIterator<Item = (&'a SyncDevice, &'a [SyncedSideload])>,
    local_ids: &BTreeSet<String>,
) -> Vec<RemoteSideload> {
    let mut best: BTreeMap<String, (bool, String, RemoteSideload)> = BTreeMap::new();
    for (device, sideloads) in remotes {
        for entry in sideloads {
            if !is_valid_sideload_id(&entry.app_name)
                || entry.title.trim().is_empty()
                || local_ids.contains(&entry.app_name)
            {
                continue;
            }
            let has_hint = entry.display_hint().is_some();
            let candidate = RemoteSideload {
                app_name: entry.app_name.clone(),
                title: entry.title.trim().to_string(),
                platform: entry.platform,
                hint: entry.display_hint().map(str::to_string),
                device_id: device.id.clone(),
                device_name: device.name.clone(),
                device_os: device.os.clone(),
                updated: device.updated.clone(),
                entry: entry.clone(),
            };
            let replace = match best.get(&entry.app_name) {
                None => true,
                Some((prev_hint, prev_updated, _)) => {
                    (has_hint, &device.updated) > (*prev_hint, prev_updated)
                }
            };
            if replace {
                best.insert(
                    entry.app_name.clone(),
                    (has_hint, device.updated.clone(), candidate),
                );
            }
        }
    }
    let mut out: Vec<RemoteSideload> = best.into_values().map(|(_, _, item)| item).collect();
    irori_core::util::sort_by_cached_key(&mut out, |item| {
        (item.title.to_lowercase(), item.app_name.clone())
    });
    out
}

impl Svc {
    /// Inject the sideload Library Sync bridge from the app crate.
    pub fn set_sideload_sync_bridge(&self, bridge: std::sync::Arc<dyn SideloadSyncBridge>) {
        *self.sideload_sync_bridge().0.write() = Some(bridge);
    }

    /// Local sideloaded apps via the injected [`SideloadSyncBridge`].
    pub(super) fn local_sideload_apps(&self) -> Vec<LocalSideloadApp> {
        self.sideload_sync_bridge()
            .0
            .read()
            .as_ref()
            .map(|bridge| bridge.list_apps())
            .unwrap_or_default()
    }

    /// Set of locally registered sideload `app_name` ids.
    pub(super) fn local_sideload_ids(&self) -> BTreeSet<String> {
        self.local_sideload_apps()
            .into_iter()
            .map(|a| a.app_name)
            .collect()
    }

    /// Add one remote sideloaded game to this computer, preserving its synced
    /// `sideload:<id>` so playtime, sessions, categories, favourites, ratings,
    /// status, and artwork attach immediately. Non-browser apps stay marked as
    /// not installed until the user locates the local program.
    pub async fn add_remote_sideload(&self, app_name: &str) -> Result<GameId> {
        let bridge = self
            .sideload_sync_bridge()
            .0
            .read()
            .clone()
            .context("Added-game sync is unavailable")?;
        let remote = {
            let sync = self.sync();
            let state = sync.state.lock();
            state
                .remote_sideloads
                .iter()
                .find(|r| r.app_name == app_name)
                .cloned()
                .context("That synced game is no longer available")?
        };
        let prefs = self.settings.app().sync.clone();
        let artwork = if prefs.playtime_only {
            SyncArtworkMode::Off
        } else {
            prefs.artwork
        };
        let target = if artwork == SyncArtworkMode::LinksAndFiles {
            self.sync_target().await.ok().flatten()
        } else {
            None
        };
        let (cover_art, background_art, icon_art) =
            resolve_sideload_art(&remote.entry, artwork, target.as_ref()).await;
        let create = SyncedSideloadCreate {
            app_name: remote.app_name.clone(),
            title: remote.title.clone(),
            platform: remote.platform,
            browser_url: remote.entry.browser_url.clone(),
            custom_user_agent: remote.entry.custom_user_agent.clone(),
            launch_fullscreen: remote.entry.launch_fullscreen,
            cover_art,
            background_art,
            icon_art,
            description: remote.entry.description.clone(),
            developer: remote.entry.developer.clone(),
            release_date: remote.entry.release_date.clone(),
            genres: remote.entry.genres.clone(),
            remote_path_hint: remote.hint.clone(),
        };
        let id = bridge.add_synced_app(create).await?;
        {
            let sync = self.sync();
            let mut state = sync.state.lock();
            state.remote_sideloads.retain(|r| r.app_name != app_name);
            state.dismissed_sideloads.remove(app_name);
            self.sync().save(&state);
        }
        self.rebuild_library();
        self.bus.emit(Event::SettingsChanged);
        Ok(id)
    }

    /// Add every currently visible (non-dismissed) remote sideloaded game to
    /// this computer. Returns the created [`GameId`]s in display order.
    pub async fn add_all_remote_sideloads(&self) -> Result<Vec<(RemoteSideload, GameId)>> {
        let pending = self.sync_status().remote_sideloads;
        let mut added = Vec::with_capacity(pending.len());
        for item in pending {
            let id = self.add_remote_sideload(&item.app_name).await?;
            added.push((item, id));
        }
        Ok(added)
    }

    /// Hide a remote sideloaded game from the Sync panel on this computer.
    pub fn dismiss_remote_sideload(&self, app_name: &str) {
        let sync = self.sync();
        let mut state = sync.state.lock();
        if state.dismissed_sideloads.insert(app_name.to_string()) {
            self.sync().save(&state);
            drop(state);
            self.bus.emit(Event::SettingsChanged);
        }
    }

    /// Show previously dismissed remote sideloaded games again on this computer.
    pub fn restore_dismissed_sideloads(&self) {
        let sync = self.sync();
        let mut state = sync.state.lock();
        if !state.dismissed_sideloads.is_empty() {
            state.dismissed_sideloads.clear();
            self.sync().save(&state);
            drop(state);
            self.bus.emit(Event::SettingsChanged);
        }
    }
}

async fn resolve_sideload_art(
    entry: &SyncedSideload,
    mode: SyncArtworkMode,
    target: Option<&Target>,
) -> (Option<String>, Option<String>, Option<String>) {
    async fn one(
        slot: Option<&SyncedArt>,
        mode: SyncArtworkMode,
        target: Option<&Target>,
    ) -> Option<String> {
        match (slot, mode, target) {
            (None, _, _) | (_, SyncArtworkMode::Off, _) => None,
            (Some(SyncedArt::Url { url }), _, _) => {
                let trimmed = url.trim();
                super::art::is_web_url(trimmed).then(|| trimmed.to_string())
            }
            (Some(art @ SyncedArt::File { .. }), SyncArtworkMode::LinksAndFiles, Some(target)) => {
                materialize_incoming_art(Some(art), mode, target).await
            }
            _ => None,
        }
    }
    (
        one(entry.cover_art.as_ref(), mode, target).await,
        one(entry.background_art.as_ref(), mode, target).await,
        one(entry.icon_art.as_ref(), mode, target).await,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str, updated: &str) -> SyncDevice {
        SyncDevice {
            id: id.into(),
            name: name.into(),
            os: "linux".into(),
            irori_version: "1.6.8".into(),
            updated: updated.into(),
        }
    }

    #[test]
    fn collect_deduplicates_prefers_hinted_newest_and_excludes_local() {
        let deck = dev("deck", "Steam Deck", "2026-12-20T12:00:00Z");
        let desktop = dev("desk", "Desktop", "2026-12-21T12:00:00Z");
        let deck_list = vec![
            SyncedSideload {
                app_name: "id1".into(),
                title: "Celeste".into(),
                platform: InstallPlatform::Linux,
                executable_hint: Some("~/Games/Celeste/Celeste".into()),
                ..Default::default()
            },
            SyncedSideload {
                app_name: "local1".into(),
                title: "Already Here".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            SyncedSideload {
                app_name: "../bad".into(),
                title: "Unsafe".into(),
                ..Default::default()
            },
        ];
        // Desktop has a newer timestamp for id1, but without a path hint;
        // Deck's hinted entry should still win so the user sees a real path.
        let desk_list = vec![
            SyncedSideload {
                app_name: "id1".into(),
                title: "Celeste".into(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            },
            SyncedSideload {
                app_name: "id2".into(),
                title: "Balatro".into(),
                platform: InstallPlatform::Windows,
                executable_hint: Some("D:\\Games\\Balatro\\Balatro.exe".into()),
                ..Default::default()
            },
        ];
        let local = BTreeSet::from(["local1".to_string()]);
        let found = collect_remote_sideloads(
            [
                (&deck, deck_list.as_slice()),
                (&desktop, desk_list.as_slice()),
            ],
            &local,
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "Balatro");
        assert_eq!(found[0].device_name, "Desktop");
        assert_eq!(found[1].title, "Celeste");
        assert_eq!(found[1].device_name, "Steam Deck");
        assert_eq!(found[1].hint.as_deref(), Some("~/Games/Celeste/Celeste"));
    }
}
