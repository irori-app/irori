//! Discovery, import, and follow/takeover of recompilations installed by
//! RecompLauncher or Quiver Launcher.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::InstallPlatform;
use irori_core_io::json_store;
use irori_recomp_api::{
    Catalog, CatalogEntry, CatalogSource, ExternalInstallEntry, Os, parse_quiver_installs,
    parse_recomplauncher_library,
};

use crate::records::{BroughtRecord, ByodState, InstalledRecord, Layout, ReleaseManifest};
use crate::{RecompStore, extract};

/// Maximum single play session duration accepted from an external launcher (30 days).
const MAX_SESSION_SECS: u64 = 30 * 24 * 3600;

/// One externally installed recompilation offered for import into Irori.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRecomp {
    /// Stable import key (`"<launcher>:<external_id>"`).
    pub key: String,
    pub launcher: CatalogSource,
    pub data_dir: PathBuf,
    pub external_id: String,
    /// Target Irori app id (`CatalogEntry::id` when matched, else synthesized).
    pub app_name: String,
    pub title: String,
    pub game: Option<String>,
    pub origin: Option<String>,
    pub repo: Option<String>,
    pub version: String,
    pub platform: InstallPlatform,
    pub folder: PathBuf,
    pub executable: PathBuf,
    pub asset: String,
    pub sha256: Option<String>,
    pub prefix: Option<PathBuf>,
    pub played_secs: u64,
    pub last_played: i64,
    pub sessions: Vec<(i64, u64)>,
    pub dismissed: bool,
}

/// Result returned when an external recompilation is imported so the shell can
/// merge playtime, sessions, and Wine prefix settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedExternalRecomp {
    pub app_name: String,
    pub title: String,
    pub launcher: CatalogSource,
    pub platform: InstallPlatform,
    pub prefix: Option<PathBuf>,
    pub played_secs: u64,
    pub last_played: i64,
    pub sessions: Vec<(i64, u64)>,
}

fn platform_of(os: Os) -> InstallPlatform {
    match os {
        Os::Linux => InstallPlatform::Linux,
        Os::Windows => InstallPlatform::Windows,
        Os::Mac => InstallPlatform::Mac,
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

/// Discover default OS data folders for RecompLauncher and Quiver Launcher
/// (both Quiver 4.x `com.quiverlauncher.app` and 3.x `QuiverLauncher`).
pub fn discover_external_dirs(layout: &Layout) -> Vec<(CatalogSource, PathBuf)> {
    if let Some(over) = &layout.external_launcher_dirs {
        return over.iter().filter(|(_, p)| p.is_dir()).cloned().collect();
    }
    let home = irori_core::paths::expand_home("~");
    let mut dirs = Vec::new();
    let mut push_unique = |source: CatalogSource, path: PathBuf| {
        if path.is_dir()
            && !dirs
                .iter()
                .any(|(s, p): &(CatalogSource, PathBuf)| *s == source && same_path(p, &path))
        {
            dirs.push((source, path));
        }
    };

    if let Some(data) = platform_data_dir(&home) {
        push_unique(
            CatalogSource::RecompLauncher,
            data.join("com.recomplauncher.app"),
        );
        push_unique(CatalogSource::Quiver, data.join("com.quiverlauncher.app"));
        // Quiver 3.x default data folder (on Linux/macOS shares data dir; on Windows also check LOCALAPPDATA below).
        push_unique(CatalogSource::Quiver, data.join("QuiverLauncher"));
    }
    #[cfg(target_os = "windows")]
    {
        let local = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"));
        push_unique(CatalogSource::Quiver, local.join("QuiverLauncher"));
    }
    #[cfg(target_os = "linux")]
    {
        push_unique(
            CatalogSource::RecompLauncher,
            home.join(".var/app/com.recomplauncher.RecompLauncher/data/com.recomplauncher.app"),
        );
        push_unique(
            CatalogSource::Quiver,
            home.join(".var/app/com.quiverlauncher.app/data/com.quiverlauncher.app"),
        );
        if let Some(host_xdg) = std::env::var_os("HOST_XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            push_unique(
                CatalogSource::Quiver,
                PathBuf::from(host_xdg).join("QuiverLauncher"),
            );
        }
        push_unique(
            CatalogSource::Quiver,
            home.join(".local/share/QuiverLauncher"),
        );
    }
    dirs
}

fn platform_data_dir(home: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(home.join("AppData").join("Roaming")))
    }
    #[cfg(target_os = "macos")]
    {
        Some(home.join("Library").join("Application Support"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(home.join(".local").join("share")))
    }
}

pub(crate) fn read_external_entries(
    launcher: CatalogSource,
    data_dir: &Path,
) -> Vec<ExternalInstallEntry> {
    match launcher {
        CatalogSource::RecompLauncher => parse_recomplauncher_library(data_dir),
        CatalogSource::Quiver => parse_quiver_installs(data_dir),
        CatalogSource::Unbaked => Vec::new(),
    }
}

fn resolve_executable(
    entry: &ExternalInstallEntry,
    catalog_entry: Option<&CatalogEntry>,
    title: &str,
) -> Option<(PathBuf, InstallPlatform)> {
    let plat = platform_of(entry.os);
    if let Some(exe) = &entry.executable
        && exe.is_file()
    {
        let resolved_plat = if cfg!(not(windows))
            && exe
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            InstallPlatform::Windows
        } else {
            plat
        };
        return Some((exe.clone(), resolved_plat));
    }
    if !entry.folder.is_dir() {
        return None;
    }
    let mut preferred = entry.preferred_executables.clone();
    if let Some(cat) = catalog_entry {
        if let Some(start) = cat.boot.as_ref().and_then(|b| b.start.clone()) {
            preferred.push(start);
        }
        if let Some(q) = &cat.quiver {
            for names in q.preferred_executables.values() {
                preferred.extend(names.iter().cloned());
            }
        }
    }
    if let Some(found) = extract::detect_result(&entry.folder, plat, title, &preferred)
        .best
        .map(|c| entry.folder.join(c.rel_path))
        .filter(|p| p.is_file())
    {
        return Some((found, plat));
    }
    if cfg!(not(windows))
        && plat != InstallPlatform::Windows
        && let Some(found) =
            extract::detect_result(&entry.folder, InstallPlatform::Windows, title, &preferred)
                .best
                .map(|c| entry.folder.join(c.rel_path))
                .filter(|p| p.is_file())
    {
        return Some((found, InstallPlatform::Windows));
    }
    None
}

fn match_catalog_entry<'a>(
    catalog: Option<&'a Catalog>,
    entry: &ExternalInstallEntry,
) -> Option<&'a CatalogEntry> {
    let cat = catalog?;
    let by_id = match entry.launcher {
        CatalogSource::RecompLauncher => cat.find(&entry.id),
        CatalogSource::Quiver => cat
            .find(&format!("quiver:{}", entry.id))
            .or_else(|| cat.find(&entry.id)),
        CatalogSource::Unbaked => None,
    };
    by_id.or_else(|| entry.repo.as_deref().and_then(|r| cat.find_by_repo(r)))
}

fn load_dismissed(layout: &Layout) -> HashSet<String> {
    let list: Vec<String> = json_store::read_or_default(&layout.dismissed_imports_file());
    list.into_iter().collect()
}

fn filter_sessions(raw: &[(i64, u64)]) -> Vec<(i64, u64)> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(i64::MAX, |d| d.as_secs() as i64)
        .saturating_add(24 * 3600);
    raw.iter()
        .copied()
        .filter(|&(start, secs)| start > 0 && start < now && secs > 0 && secs < MAX_SESSION_SECS)
        .collect()
}

/// Build the baseline [`ReleaseManifest`] when taking over an externally
/// installed folder during an Irori update.
pub(crate) fn takeover_manifest_for(record: &InstalledRecord) -> ReleaseManifest {
    let Some(brought) = record.kept_by_external() else {
        return ReleaseManifest::default();
    };
    let entries = read_external_entries(brought.launcher, &brought.data_dir);
    let Some(found) = entries.into_iter().find(|e| {
        e.id == brought.external_id && same_path(&e.folder, Path::new(&record.install_path))
    }) else {
        return ReleaseManifest::default();
    };
    let Some(files) = found.files else {
        return ReleaseManifest::default();
    };
    extract::manifest_for_external_takeover(
        Path::new(&record.install_path),
        &files,
        found.installed_at,
    )
}

impl RecompStore {
    /// Discover recompilations installed by RecompLauncher or Quiver Launcher
    /// that are not yet present in Irori's installed library.
    pub async fn discover_external_recomps(&self) -> Vec<ExternalRecomp> {
        let (catalog, installed) = {
            let s = self.state.read();
            (s.catalog.clone(), s.installed.clone())
        };
        let layout = self.layout.clone();
        Self::blocking(move || {
            let dirs = discover_external_dirs(&layout);
            if dirs.is_empty() {
                return Vec::new();
            }
            let dismissed = load_dismissed(&layout);
            let existing_folders: Vec<PathBuf> = installed
                .values()
                .filter(|r| r.installed)
                .map(|r| PathBuf::from(&r.install_path))
                .collect();
            let existing_exes: Vec<PathBuf> = installed
                .values()
                .filter(|r| r.installed)
                .filter_map(InstalledRecord::executable_path)
                .collect();

            let mut out: Vec<ExternalRecomp> = Vec::new();
            let mut seen_apps: HashSet<String> = HashSet::new();

            for (launcher, data_dir) in dirs {
                for entry in read_external_entries(launcher, &data_dir) {
                    let matched = match_catalog_entry(catalog.as_deref(), &entry);
                    let app_name = match matched {
                        Some(cat) => cat.id.clone(),
                        None if !entry.name.is_empty() => {
                            let prefix = match launcher {
                                CatalogSource::RecompLauncher => "rl",
                                CatalogSource::Quiver => "quiver",
                                CatalogSource::Unbaked => "unbaked",
                            };
                            format!("{prefix}:{}", entry.id)
                        }
                        None => continue,
                    };
                    if installed.get(&app_name).is_some_and(|r| r.installed)
                        || seen_apps.contains(&app_name)
                    {
                        continue;
                    }
                    if existing_folders.iter().any(|f| same_path(f, &entry.folder)) {
                        continue;
                    }
                    let title = matched
                        .map(|c| c.name.clone())
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| entry.name.clone());
                    if title.trim().is_empty() {
                        continue;
                    }
                    let Some((executable, platform)) = resolve_executable(&entry, matched, &title)
                    else {
                        continue;
                    };
                    if existing_exes.iter().any(|e| same_path(e, &executable)) {
                        continue;
                    }
                    let key = format!(
                        "{}:{}",
                        match launcher {
                            CatalogSource::RecompLauncher => "recomplauncher",
                            CatalogSource::Quiver => "quiver",
                            CatalogSource::Unbaked => "unbaked",
                        },
                        entry.id
                    );
                    seen_apps.insert(app_name.clone());
                    out.push(ExternalRecomp {
                        dismissed: dismissed.contains(&key),
                        key,
                        launcher,
                        data_dir: data_dir.clone(),
                        external_id: entry.id,
                        app_name,
                        title,
                        game: matched
                            .and_then(|c| c.game.clone())
                            .or_else(|| (!entry.game.is_empty()).then_some(entry.game)),
                        origin: matched.and_then(|c| c.origin.clone()),
                        repo: matched.and_then(|c| c.repo.clone()).or(entry.repo),
                        version: entry.version,
                        platform,
                        folder: entry.folder,
                        executable,
                        asset: entry.asset,
                        sha256: entry.sha256,
                        prefix: entry.prefix,
                        played_secs: entry.played_secs,
                        last_played: entry.last_played,
                        sessions: filter_sessions(&entry.sessions),
                    });
                }
            }
            out.sort_by_cached_key(|a| a.title.to_lowercase());
            out
        })
        .await
        .unwrap_or_default()
    }

    /// Import one externally installed recompilation by its [`ExternalRecomp::key`].
    pub async fn import_external_recomp(&self, key: &str) -> Result<ImportedExternalRecomp> {
        let discovered = self.discover_external_recomps().await;
        let item = discovered
            .into_iter()
            .find(|e| e.key == key)
            .with_context(|| format!("external recomp {key} is no longer available"))?;

        let catalog_entry = self
            .state
            .read()
            .catalog
            .as_ref()
            .and_then(|c| c.find(&item.app_name).cloned());
        if self.record(&item.app_name).is_some_and(|r| r.installed) {
            bail!("{} is already in your library", item.title);
        }

        let folder_for_size = item.folder.clone();
        let size = Self::blocking(move || extract::folder_size(&folder_for_size))
            .await
            .unwrap_or(0);
        let rel_exe = item
            .executable
            .strip_prefix(&item.folder)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| item.executable.to_string_lossy().into_owned());

        let record = InstalledRecord {
            installed: true,
            title: item.title.clone(),
            origin: item.origin.clone(),
            repo: item.repo.clone(),
            store_url: catalog_entry.as_ref().and_then(CatalogEntry::repo_url),
            version: if item.version.is_empty() {
                "imported".into()
            } else {
                item.version.clone()
            },
            tag: item.version.clone(),
            asset_name: item.asset.clone(),
            sha256: item.sha256.clone(),
            catalog_source: Some(item.launcher),
            quiver_slug: catalog_entry
                .as_ref()
                .and_then(|c| c.quiver.as_ref())
                .map(|q| q.slug.clone()),
            listed_version: None,
            brought: Some(BroughtRecord {
                launcher: item.launcher,
                data_dir: item.data_dir.clone(),
                external_id: item.external_id.clone(),
                prefix: item.prefix.clone(),
                handed_over: false,
            }),
            platform: item.platform,
            install_path: item.folder.to_string_lossy().into_owned(),
            executable: rel_exe,
            executable_source: irori_core::ExecutableSource::Manifest,
            executable_ambiguous: false,
            executable_user_chosen: false,
            size,
            art_cover: catalog_entry.as_ref().and_then(|c| c.cover.clone()),
            art_background: catalog_entry.as_ref().and_then(|c| c.hero.clone()),
            art_logo: catalog_entry.as_ref().and_then(|c| c.logo.clone()),
            needs: catalog_entry.as_ref().and_then(|c| c.needs.clone()),
            player_note: catalog_entry
                .as_ref()
                .and_then(|c| c.boot.as_ref())
                .and_then(|b| b.player_note.clone()),
            boot: catalog_entry.as_ref().and_then(|c| c.boot.clone()),
            // External launchers already set up or manage their own copies.
            byod: ByodState::NotNeeded,
            first_run_shown: true,
            pinned_version: false,
        };

        let app_name = item.app_name.clone();
        self.update_installed(|m| {
            m.insert(app_name, record);
        })
        .await?;

        Ok(ImportedExternalRecomp {
            app_name: item.app_name,
            title: item.title,
            launcher: item.launcher,
            platform: item.platform,
            prefix: item.prefix,
            played_secs: item.played_secs,
            last_played: item.last_played,
            sessions: item.sessions,
        })
    }

    /// Persist dismissed external import keys so they stop surfacing in banners.
    pub async fn dismiss_external_recomps(&self, keys: &[String]) -> Result<()> {
        let layout = self.layout.clone();
        let keys = keys.to_vec();
        Self::blocking(move || {
            let mut set = load_dismissed(&layout);
            set.extend(keys);
            let mut list: Vec<String> = set.into_iter().collect();
            list.sort();
            json_store::write(&layout.dismissed_imports_file(), &list)
        })
        .await?
    }

    /// Sync version/folder/executable changes made externally by RecompLauncher
    /// or Quiver Launcher for imported entries not yet handed over to Irori.
    pub async fn follow_external_updates(&self) -> Result<bool> {
        let (catalog, candidates): (_, Vec<(String, InstalledRecord)>) = {
            let s = self.state.read();
            let list = s
                .installed
                .iter()
                .filter(|(_, r)| r.installed && r.kept_by_external().is_some())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            (s.catalog.clone(), list)
        };
        if candidates.is_empty() {
            return Ok(false);
        }

        let updates: Vec<(String, InstalledRecord)> = Self::blocking(move || {
            let mut changed = Vec::new();
            let mut entries_cache: HashMap<(CatalogSource, PathBuf), Vec<ExternalInstallEntry>> =
                HashMap::new();
            for (app_name, mut rec) in candidates {
                let Some(brought) = rec.kept_by_external().cloned() else {
                    continue;
                };
                let entries = entries_cache
                    .entry((brought.launcher, brought.data_dir.clone()))
                    .or_insert_with(|| read_external_entries(brought.launcher, &brought.data_dir));
                let Some(entry) = entries.iter().find(|e| e.id == brought.external_id) else {
                    continue;
                };
                let cat_entry = catalog.as_deref().and_then(|c| c.find(&app_name));
                let Some((exe, new_platform)) = resolve_executable(entry, cat_entry, &rec.title)
                else {
                    continue;
                };
                let rel_exe = exe
                    .strip_prefix(&entry.folder)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| exe.to_string_lossy().into_owned());
                let new_folder = entry.folder.to_string_lossy().into_owned();
                let new_version = if entry.version.is_empty() {
                    rec.version.clone()
                } else {
                    entry.version.clone()
                };
                if (
                    new_version.as_str(),
                    new_folder.as_str(),
                    rel_exe.as_str(),
                    new_platform,
                ) == (
                    rec.version.as_str(),
                    rec.install_path.as_str(),
                    rec.executable.as_str(),
                    rec.platform,
                ) {
                    continue;
                }
                rec.version = new_version;
                rec.tag = entry.version.clone();
                rec.asset_name = entry.asset.clone();
                if let Some(sha) = &entry.sha256 {
                    rec.sha256 = Some(sha.clone());
                }
                rec.install_path = new_folder;
                rec.executable = rel_exe;
                rec.platform = new_platform;
                rec.size = extract::folder_size(&entry.folder);
                changed.push((app_name, rec));
            }
            changed
        })
        .await?;

        if updates.is_empty() {
            return Ok(false);
        }
        self.update_installed(|m| {
            for (app_name, rec) in updates {
                m.insert(app_name, rec);
            }
        })
        .await?;
        Ok(true)
    }
}
