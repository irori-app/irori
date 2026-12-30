//! Keeping installs in sync with an Epic Games Launcher (EGL) running in a
//! Wine prefix (or the native Windows launcher): games installed by EGL show up in Irori and Irori's installs
//! show up in EGL.
//!
//! Linked or not, Epic's own record of a build (`.egstore` in the install)
//! says when the Epic Games Launcher updated a game Irori knows, so the update
//! Irori offered goes away ([`EpicStore::adopt_egl_updates`]).
//!
//! The second launcher (EGL 2, Windows, December 2026) deletes v1's
//! `ProgramData` records and lists its installs in its own
//! `com.epicgames.eglv2\installations.jsonl`. A linked folder holding that
//! log is read only: its installs are imported and its uninstalls dropped,
//! but nothing is ever written into it, so Irori's own installs are not
//! exported to EGL 2.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use irori_epic_api::egl::{self, EglItem, ExportInfo};
use irori_epic_api::{Manifest, Secrets};

use crate::EpicStore;
use crate::state::{self, InstalledGame, real_prefix};

/// Host path of a Windows path from EGL (`Z:\home\…`, `C:\Games\…`).
fn host_path(prefix: &Path, win: &str) -> Option<PathBuf> {
    if cfg!(windows) {
        let path = PathBuf::from(win);
        return path.is_absolute().then_some(path);
    }
    if win.starts_with('/') {
        return Some(PathBuf::from(win));
    }
    let unified = win.replace('\\', "/");
    let (drive, rest) = unified.split_once(':')?;
    if drive.eq_ignore_ascii_case("z") {
        return Some(PathBuf::from(rest));
    }
    let mapped = prefix
        .join("dosdevices")
        .join(format!("{}:", drive.to_lowercase()));
    let base = std::fs::canonicalize(&mapped).ok()?;
    let mut out = base;
    out.extend(rest.split('/').filter(|p| !p.is_empty()));
    Some(out)
}

/// Windows path of a host path, through the `Z:` drive.
fn windows_path(host: &str) -> String {
    if cfg!(windows) {
        host.replace('/', "\\")
    } else {
        format!("Z:{}", host.replace('/', "\\"))
    }
}

/// On Windows the user selects EGL's native Data folder or its Manifests
/// subfolder. On Wine hosts the selection remains the Wine prefix.
pub(crate) fn linked_manifests_dir(root: &Path) -> PathBuf {
    if cfg!(windows) {
        if root
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("Manifests"))
        {
            root.to_path_buf()
        } else {
            root.join("Manifests")
        }
    } else {
        egl::manifests_dir(root)
    }
}

/// The Wine prefix that holds a linked EGL 2 data folder
/// (`<prefix>/drive_c/users/<user>/AppData/Local/com.epicgames.eglv2`), or
/// the folder itself on Windows, where paths need no prefix. Blocking.
fn v2_prefix(root: &Path) -> PathBuf {
    root.ancestors()
        .skip(1)
        .find(|dir| dir.join("dosdevices").is_dir())
        .unwrap_or(root)
        .to_path_buf()
}

/// Remove an install's EGL record (and `.egstore` when its files go).
pub(crate) fn forget_export(
    prefix: &Path,
    installed: &InstalledGame,
    delete_files: bool,
    settings: &irori_settings_schema::AppSettings,
) {
    let pfx = if cfg!(windows) {
        prefix.to_path_buf()
    } else {
        real_prefix(prefix).unwrap_or_else(|| prefix.to_path_buf())
    };
    if !installed.egl_guid.is_empty()
        && let Err(e) = egl::delete_item(&linked_manifests_dir(&pfx), &installed.egl_guid)
    {
        tracing::warn!("removing the EGL record of {}: {e:#}", installed.app_name);
    }
    if delete_files && !installed.install_path.is_empty() {
        let egstore = egl::egstore_dir(Path::new(&installed.install_path));
        if egstore.exists() {
            if let Err(e) = irori_core_io::fs_guard::ensure_deletable(&egstore, settings) {
                tracing::warn!("refusing to delete {}: {e:#}", egstore.display());
            } else if let Err(e) = irori_core_io::fs_guard::remove_dir_all(&egstore) {
                tracing::warn!("removing {}: {e}", egstore.display());
            }
        }
    }
}

/// The manifest the Epic Games Launcher left in `install_dir`'s `.egstore`
/// for build `version` of `app`, with its bytes.
///
/// Manifests older than `not_before` (Irori's own copy of the installed
/// build's manifest) are skipped unread: EGL can only have updated the game
/// after Irori last wrote its build, and a big manifest is costly to parse on
/// every refresh. Blocking.
fn egstore_build(
    install_dir: &Path,
    app: &str,
    version: &str,
    not_before: Option<SystemTime>,
    secrets: &Secrets,
) -> Option<(Vec<u8>, Manifest)> {
    let entries = std::fs::read_dir(egl::egstore_dir(install_dir)).ok()?;
    entries.flatten().find_map(|entry| {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "manifest") {
            return None;
        }
        let modified = entry.metadata().and_then(|m| m.modified()).ok();
        if let (Some(modified), Some(not_before)) = (modified, not_before)
            && modified < not_before
        {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        let manifest = Manifest::parse(&bytes, secrets)
            .map_err(|e| tracing::debug!("EGL manifest {}: {e:#}", path.display()))
            .ok()?;
        (manifest.meta.app_name == app && manifest.meta.build_version == version)
            .then_some((bytes, manifest))
    })
}

impl EpicStore {
    /// Take the installed build from Epic's own records when the Epic Games
    /// Launcher updated a game to the build Epic offers, whether or not EGL
    /// sync is on (Heronite #347: the update stayed on offer after updating
    /// in EGL).
    ///
    /// Only the current build is taken: a record of an older build (left by
    /// an earlier export while Irori updated the game itself) never lowers
    /// the version Irori knows.
    pub(crate) async fn adopt_egl_updates(&self) -> Result<()> {
        let candidates: Vec<(InstalledGame, String)> = {
            let state = self.state.read();
            state
                .installed
                .values()
                .filter(|g| !g.third_party && !g.is_dlc && !g.pinned_version)
                .filter_map(|g| {
                    let latest = state.version(&g.app_name, g.platform_arg())?;
                    (latest != g.version).then(|| (g.clone(), latest.to_string()))
                })
                .collect()
        };
        for (installed, latest) in candidates {
            let layout = self.layout.clone();
            let app = installed.app_name.clone();
            let dir = PathBuf::from(&installed.install_path);
            let secrets = installed.secrets();
            let found = Self::blocking(move || {
                let not_before = std::fs::metadata(layout.build_manifest(&app))
                    .and_then(|m| m.modified())
                    .ok();
                egstore_build(&dir, &app, &latest, not_before, &secrets)
            })
            .await?;
            let Some((bytes, manifest)) = found else {
                continue;
            };
            let path = self.layout.build_manifest(&installed.app_name);
            Self::blocking(move || irori_core_io::json_store::write_bytes(&path, &bytes)).await??;
            tracing::info!(
                "{} was updated to {} outside Irori",
                installed.app_name,
                manifest.meta.build_version
            );
            let app = installed.app_name.clone();
            self.update_installed(|map| {
                if let Some(g) = map.get_mut(&app) {
                    g.version = manifest.meta.build_version.clone();
                    g.install_size = manifest.install_size(&g.install_tags);
                    g.prereq = crate::install_info::prerequisites_of(&manifest);
                }
            })
            .await?;
            self.install_info.clear().await;
        }
        Ok(())
    }

    /// The linked EGL prefix, if sync is enabled.
    pub(crate) fn egl_prefix(&self) -> Option<PathBuf> {
        let linked = (self.settings)().egs_linked_path.clone();
        (!linked.trim().is_empty()).then(|| irori_core::paths::expand_home(linked.trim()))
    }

    /// Link with an Epic Games Launcher in a Wine prefix (`Some(prefix)`) and
    /// sync once, or unlink (`None`). Returns a summary.
    pub async fn egl_sync(&self, egl_prefix: Option<&Path>) -> Result<String> {
        match egl_prefix {
            Some(prefix) => self.egl_sync_with(prefix).await,
            None => {
                self.update_installed(|map| {
                    for g in map.values_mut() {
                        g.egl_guid.clear();
                    }
                })
                .await?;
                Ok("Unlinked from the Epic Games Launcher. Games stay installed in both.".into())
            }
        }
    }

    /// Import EGL's installs, export Irori's, and drop installs EGL removed.
    pub(crate) async fn egl_sync_with(&self, prefix: &Path) -> Result<String> {
        let v2_log = {
            let root = prefix.to_path_buf();
            Self::blocking(move || egl::v2_installations_file(&root)).await?
        };
        if let Some(log) = v2_log {
            return self.egl_v2_sync(prefix, log).await;
        }
        let pfx = real_prefix(prefix).unwrap_or_else(|| prefix.to_path_buf());
        let dir = linked_manifests_dir(&pfx);
        if !dir.is_dir() {
            let data = dir.parent().map(Path::to_path_buf).unwrap_or_default();
            if !data.is_dir() {
                bail!(
                    "No Epic Games Launcher data in {} (wrong folder, or EGL was never started there)",
                    prefix.display()
                );
            }
            std::fs::create_dir_all(&dir)?;
        }
        let items = {
            let dir = dir.clone();
            Self::blocking(move || egl::read_items(&dir)).await?
        };
        let mut imported = Vec::new();
        for item in items
            .iter()
            .filter(|i| i.app_name() == i.main_game_app_name())
        {
            let owned = self
                .state
                .read()
                .version(item.app_name(), "Windows")
                .is_some();
            if !owned {
                continue;
            }
            let current = self.installed_entry(item.app_name());
            let changed = current.as_ref().is_none_or(|g| {
                g.version != item.version() || g.install_tags != item.install_tags()
            });
            if changed {
                match self.egl_import(prefix, &pfx, item).await {
                    Ok(()) => imported.push(item.display_name().to_string()),
                    Err(e) => tracing::warn!("importing {} from EGL: {e:#}", item.app_name()),
                }
            }
        }

        let known: std::collections::HashSet<String> =
            items.iter().map(|i| i.app_name().to_string()).collect();
        let installs: Vec<InstalledGame> = self.state.read().installed.values().cloned().collect();
        let mut exported = Vec::new();
        for g in installs {
            if g.third_party || g.is_dlc || !g.platform.starts_with("Win") {
                continue;
            }
            if known.contains(&g.app_name) {
                continue;
            }
            let exe = Path::new(&g.install_path).join(g.executable.trim_start_matches('/'));
            if !g.egl_guid.is_empty() && !exe.exists() {
                // Uninstalled through EGL.
                self.update_installed(|map| {
                    map.remove(&g.app_name);
                })
                .await?;
                continue;
            }
            match self.egl_export(prefix, &g.app_name).await {
                Ok(()) => exported.push(g.title.clone()),
                Err(e) => tracing::warn!("exporting {} to EGL: {e:#}", g.app_name),
            }
        }
        Ok(format!(
            "Imported from the Epic Games Launcher: {}. Exported: {}.",
            if imported.is_empty() {
                "nothing".into()
            } else {
                imported.join(", ")
            },
            if exported.is_empty() {
                "nothing".into()
            } else {
                exported.join(", ")
            },
        ))
    }

    /// Import EGL 2's installs from its log and drop the ones it removed.
    /// Nothing is written into the EGL 2 folder.
    async fn egl_v2_sync(&self, root: &Path, log: PathBuf) -> Result<String> {
        let layout = self.layout.clone();
        let root_dir = root.to_path_buf();
        let (installs, library, pfx) = Self::blocking(move || {
            let installs = egl::read_v2_installations(&log)?;
            anyhow::Ok((installs, state::read_library(&layout), v2_prefix(&root_dir)))
        })
        .await??;
        let mut imported = Vec::new();
        for install in installs
            .iter()
            .filter(|i| i.platform.is_empty() || i.platform.starts_with("Win"))
        {
            let app = install.artifact_id.as_str();
            let Some(record) = library.iter().find(|r| r.app_name == app) else {
                continue;
            };
            let owned = self.state.read().version(app, "Windows").is_some();
            if !owned || record.is_dlc() {
                continue;
            }
            let changed = self
                .installed_entry(app)
                .is_none_or(|g| g.version != install.version || g.install_tags != install.tags);
            if !changed {
                continue;
            }
            let item = EglItem::from_export(&ExportInfo {
                app_name: app,
                title: &record.app_title,
                version: &install.version,
                namespace: &install.namespace,
                catalog_item_id: &install.item_id,
                folder_name: record.folder_name(),
                install_location: &install.dir,
                install_size: 0,
                install_tags: &install.tags,
                installation_guid: &install.installation_id,
                launch_command: &install.launch_command,
                executable: &install.launch_executable,
                can_run_offline: record.can_run_offline(),
                requires_ownership_token: record.requires_ownership_token(),
                base_urls: &[],
            });
            match self.egl_import(&pfx, &pfx, &item).await {
                Ok(()) => imported.push(record.app_title.clone()),
                Err(e) => tracing::warn!("importing {app} from EGL 2: {e:#}"),
            }
        }

        let known: std::collections::HashSet<&str> =
            installs.iter().map(|i| i.artifact_id.as_str()).collect();
        let unlisted: Vec<(String, PathBuf)> = self
            .state
            .read()
            .installed
            .values()
            .filter(|g| !g.third_party && !g.is_dlc && !g.egl_guid.is_empty())
            .filter(|g| !known.contains(g.app_name.as_str()))
            .map(|g| {
                (
                    g.app_name.clone(),
                    Path::new(&g.install_path).join(g.executable.trim_start_matches(['/', '\\'])),
                )
            })
            .collect();
        let gone: Vec<String> = Self::blocking(move || {
            unlisted
                .into_iter()
                .filter(|(_, exe)| !exe.exists())
                .map(|(app, _)| app)
                .collect()
        })
        .await?;
        if !gone.is_empty() {
            // Uninstalled through EGL 2.
            self.update_installed(|map| {
                for app in &gone {
                    map.remove(app);
                }
            })
            .await?;
        }
        Ok(format!(
            "Imported from the Epic Games Launcher: {}.",
            if imported.is_empty() {
                "nothing".into()
            } else {
                imported.join(", ")
            },
        ))
    }

    /// Take EGL's install of `item`. `prefix` is the linked prefix as the
    /// user chose it, `pfx` the folder holding its `drive_c`.
    async fn egl_import(&self, prefix: &Path, pfx: &Path, item: &EglItem) -> Result<()> {
        let path = host_path(pfx, item.install_location())
            .with_context(|| format!("cannot resolve {}", item.install_location()))?;
        let manifest =
            egl::egstore_dir(&path).join(format!("{}.manifest", item.installation_guid()));
        let bytes = std::fs::read(&manifest)
            .with_context(|| format!("{} is missing", manifest.display()))?;
        let parsed = irori_epic_api::Manifest::parse(&bytes, &Default::default())
            .context("the EGL manifest is unreadable")?;
        irori_core_io::json_store::write_bytes(
            &self.layout.build_manifest(item.app_name()),
            &bytes,
        )?;
        let previous = self.installed_entry(item.app_name());
        // A game first installed in EGL's prefix keeps its saves and
        // configuration there (Heroic #6001). One Irori already had (its own
        // install, exported to EGL) stays in the prefix it played in.
        let wine_prefix = match &previous {
            Some(previous) => previous.wine_prefix.clone(),
            None if cfg!(windows) => String::new(),
            None => prefix.to_string_lossy().into_owned(),
        };
        let previous = previous.unwrap_or_default();
        let entry = InstalledGame {
            app_name: item.app_name().to_string(),
            title: item.display_name().to_string(),
            version: item.version().to_string(),
            platform: "Windows".into(),
            install_path: path.to_string_lossy().into_owned(),
            executable: item.executable().to_string(),
            launch_parameters: item.launch_command().to_string(),
            // EGL 2 records no size.
            install_size: match item.install_size() {
                0 => parsed.install_size(&item.install_tags()),
                size => size,
            },
            install_tags: item.install_tags(),
            can_run_offline: item.can_run_offline(),
            requires_ot: item.requires_ownership_token(),
            egl_guid: item.installation_guid().to_string(),
            save_path: previous.save_path,
            save_timestamp: previous.save_timestamp,
            prereq: previous.prereq,
            pinned_version: previous.pinned_version,
            wine_prefix,
            ..Default::default()
        };
        let app = item.app_name().to_string();
        self.update_installed(|map| {
            map.insert(app, entry);
        })
        .await
    }

    /// Write EGL's record (and `.egstore`) for an Irori install.
    /// A no-op for a linked EGL 2, which is never written to.
    pub(crate) async fn egl_export(&self, prefix: &Path, app: &str) -> Result<()> {
        let v2 = {
            let root = prefix.to_path_buf();
            Self::blocking(move || egl::v2_installations_file(&root).is_some()).await?
        };
        if v2 {
            return Ok(());
        }
        let pfx = real_prefix(prefix).unwrap_or_else(|| prefix.to_path_buf());
        let g = self.installed_entry(app).context("not installed")?;
        let record = self.require_record(app).await?;
        let bytes = std::fs::read(self.layout.build_manifest(app))
            .context("the build's manifest is missing")?;
        let guid = if g.egl_guid.is_empty() {
            egl::new_installation_guid()
        } else {
            g.egl_guid.clone()
        };
        let install_dir = PathBuf::from(&g.install_path);
        egl::write_egstore(
            &install_dir,
            &guid,
            &bytes,
            app,
            record.namespace(),
            record.catalog_item_id(),
        )?;
        let location = windows_path(&g.install_path);
        let item = EglItem::from_export(&ExportInfo {
            app_name: app,
            title: &g.title,
            version: &g.version,
            namespace: record.namespace(),
            catalog_item_id: record.catalog_item_id(),
            folder_name: record.folder_name(),
            install_location: &location,
            install_size: g.install_size,
            install_tags: &g.install_tags,
            installation_guid: &guid,
            launch_command: &g.launch_parameters,
            executable: &g.executable,
            can_run_offline: g.can_run_offline,
            requires_ownership_token: g.requires_ot,
            base_urls: &[],
        });
        egl::write_item(&linked_manifests_dir(&pfx), &item)?;
        if g.egl_guid != guid {
            self.update_installed(|map| {
                if let Some(e) = map.get_mut(app) {
                    e.egl_guid = guid;
                }
            })
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn native_egl_paths_preserve_drive_and_unc_roots() {
        let root = Path::new(r"C:\ProgramData\Epic\EpicGamesLauncher\Data");
        assert_eq!(linked_manifests_dir(root), root.join("Manifests"));
        assert_eq!(
            linked_manifests_dir(&root.join("Manifests")),
            root.join("Manifests")
        );
        for path in [r"D:\Games\Example", r"\\server\games\Example"] {
            assert_eq!(host_path(root, path), Some(PathBuf::from(path)));
            assert_eq!(windows_path(path), path);
        }
        assert!(host_path(root, "relative/game").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn maps_paths() {
        let dir = tempfile::tempdir().unwrap();
        let pfx = dir.path();
        std::fs::create_dir_all(pfx.join("drive_c/Games")).unwrap();
        std::fs::create_dir_all(pfx.join("dosdevices")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("../drive_c", pfx.join("dosdevices/c:")).unwrap();
        assert_eq!(
            host_path(pfx, r"Z:\home\u\Games\X"),
            Some(PathBuf::from("/home/u/Games/X"))
        );
        #[cfg(unix)]
        assert_eq!(
            host_path(pfx, r"C:\Games\X"),
            Some(
                std::fs::canonicalize(pfx.join("drive_c"))
                    .unwrap()
                    .join("Games/X")
            )
        );
        assert_eq!(host_path(pfx, r"D:\X"), None);
        assert_eq!(windows_path("/home/u/G"), r"Z:\home\u\G");
    }
}
