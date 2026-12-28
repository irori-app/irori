//! Standalone prefix creation, cloning, renaming, safe deletion, moving games
//! between prefixes, and detailed prefix inspection.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Event, GameId, cmd_spec::CancellationToken, util};
use irori_core_io::fs_guard;
use irori_runtime::prefix::{
    detect_prefix_arch, is_prefix_active, prefix_layout_tag, stop_prefix_servers,
    validate_resolved_prefix_path,
};
use irori_runtime::{LinkedFolderInfo, StandalonePrefixResult};
use irori_settings_schema::{
    GameSettings, OpContext, WineInstallation, settings::GameSettingsOverrides,
};

use crate::Svc;
use crate::fs_ops::{clone_prefix_dir, measure_prefix_disk_bytes};
use crate::registry::{PrefixRecord, folder_name, normalize_prefix_key, parse_game_id_key};
use crate::settings::filter_prefix_overrides;

/// Progress step callback for standalone prefix creation.
pub type PrefixStepCallback = std::sync::Arc<dyn Fn(&str) + Send + Sync>;

/// Input parameters for creating a standalone named Wine/Proton prefix before
/// any game exists.
#[derive(Clone, Default)]
pub struct CreatePrefixRequest {
    pub name: String,
    /// Optional explicit folder path; defaults to `<prefixes_root>/<sanitized_name>`.
    pub path: Option<PathBuf>,
    /// Wine/Proton build to pin on this prefix (`None` inherits global default).
    pub wine: Option<WineInstallation>,
    /// Optional architecture (`"win64"` or `"win32"`).
    pub arch: Option<String>,
    /// Optional Winetricks profile ID (`"gaming"`, custom profile ID, or `None`).
    pub profile_id: Option<String>,
    /// Optional initial prefix-level overrides (DLL overrides, env vars, toggles).
    pub settings: GameSettingsOverrides,
    /// Optional progress step callback.
    pub on_step: Option<PrefixStepCallback>,
}

/// Summary row for a Wine/Proton prefix combining disk discovery with
/// `prefixes.json` metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct ManagedPrefixSummary {
    pub id: Option<String>,
    pub name: String,
    pub path: PathBuf,
    pub is_managed: bool,
    pub is_default: bool,
    pub is_launcher: bool,
    pub wine_name: Option<String>,
    pub arch: Option<String>,
    pub games: Vec<(GameId, String)>,
    pub tools: Vec<PrefixToolSummary>,
    pub former: Vec<String>,
    pub settings_count: usize,
}

impl ManagedPrefixSummary {
    /// True when no installed games, tools, default flag, or launcher use it.
    pub fn unused(&self) -> bool {
        self.games.is_empty() && self.tools.is_empty() && !self.is_default && !self.is_launcher
    }
}

/// One tool program registered inside a managed prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixToolSummary {
    pub id: GameId,
    pub title: String,
    pub show_in_library: bool,
}

/// Complete detail model for the prefix detail page (`Route::WinePrefix`).
#[derive(Debug, Clone, PartialEq)]
pub struct PrefixDetail {
    pub id: Option<String>,
    pub name: String,
    pub path: PathBuf,
    pub is_managed: bool,
    pub is_default: bool,
    pub is_launcher: bool,
    pub layout: String,
    pub arch: Option<String>,
    pub disk_bytes: u64,
    pub effective_wine: WineInstallation,
    pub effective_settings: GameSettings,
    pub prefix_overrides: GameSettingsOverrides,
    pub games: Vec<(GameId, String)>,
    pub tools: Vec<PrefixToolSummary>,
    pub former: Vec<String>,
    pub linked_folders: Vec<LinkedFolderInfo>,
    pub wineserver_running: bool,
}

/// Outcome of deleting or trashing a prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeletePrefixOutcome {
    Trashed,
    Deleted,
    AlreadyGone,
    RefusedLinkedGames(Vec<String>),
    TrashUnavailable,
}

impl Svc {
    /// List every Wine/Proton prefix on disk + every registered managed prefix,
    /// enriched with display names, tool entries, architecture, and override counts.
    pub async fn list_all_prefixes(&self) -> Vec<ManagedPrefixSummary> {
        self.sync_registry_defaults();
        let disk_entries = self.wine_prefixes().await;
        let managed = self.registry().all();
        let lib = self.library();
        let mut by_canon: std::collections::BTreeMap<PathBuf, ManagedPrefixSummary> =
            std::collections::BTreeMap::new();

        for entry in disk_entries {
            let canon = normalize_prefix_key(&entry.path);
            let fallback_name = entry.name();
            by_canon.insert(
                canon.clone(),
                ManagedPrefixSummary {
                    id: None,
                    name: fallback_name,
                    path: canon,
                    is_managed: false,
                    is_default: entry.is_default,
                    is_launcher: entry.is_launcher,
                    wine_name: None,
                    arch: None,
                    games: entry.games,
                    tools: Vec::new(),
                    former: entry.former,
                    settings_count: 0,
                },
            );
        }

        for rec in managed {
            let canon = normalize_prefix_key(&rec.path);
            let wine_name = rec
                .settings
                .0
                .get("wineVersion")
                .and_then(|v| v.get("name"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            let mut tools = Vec::new();
            let mut tool_ids = HashSet::new();
            for t in &rec.tool_games {
                if let Some(gid) = parse_game_id_key(&t.game_id)
                    && let Some(game) = lib.get(&gid)
                {
                    tool_ids.insert(gid.clone());
                    tools.push(PrefixToolSummary {
                        id: gid,
                        title: game.title.clone(),
                        show_in_library: t.show_in_library,
                    });
                }
            }
            util::sort_by_key(&mut tools, |t| t.title.to_lowercase());
            let entry = by_canon
                .entry(canon.clone())
                .or_insert_with(|| ManagedPrefixSummary {
                    id: Some(rec.id.clone()),
                    name: rec.name.clone(),
                    path: canon,
                    is_managed: true,
                    is_default: false,
                    is_launcher: false,
                    wine_name: wine_name.clone(),
                    arch: rec.arch.clone(),
                    games: Vec::new(),
                    tools: Vec::new(),
                    former: Vec::new(),
                    settings_count: rec.settings.0.len(),
                });
            entry.id = Some(rec.id);
            entry.name = rec.name;
            entry.is_managed = true;
            entry.wine_name = wine_name;
            if entry.arch.is_none() {
                entry.arch = rec.arch;
            }
            entry.settings_count = rec.settings.0.len();
            entry.games.retain(|(gid, _)| !tool_ids.contains(gid));
            entry.tools = tools;
        }

        let mut list: Vec<ManagedPrefixSummary> = by_canon.into_values().collect();
        util::sort_by_key(&mut list, |e| e.name.to_lowercase());
        list
    }

    /// Gather full detail for one prefix path (runs disk inspection off the UI thread).
    pub async fn prefix_detail(&self, path: &Path) -> Result<PrefixDetail> {
        let canon = normalize_prefix_key(path);
        validate_resolved_prefix_path(&canon)?;
        let all = self.list_all_prefixes().await;
        let summary = all.into_iter().find(|e| e.path == canon);
        let rec = self.registry().find_by_path(&canon);
        let is_known = summary.is_some() || rec.is_some();
        let app = self.settings.app();
        let prefix_overrides = rec.as_ref().map(|r| r.settings.clone()).unwrap_or_default();
        let effective_settings = prefix_overrides.apply(&app.game);
        let effective_wine = effective_settings.wine_version.clone();

        let p_scan = canon.clone();
        let (layout, arch, disk_bytes, linked_folders, wineserver_running) = self
            .spawn_blocking(move || -> Result<_> {
                if !is_known && !has_wine_prefix_marker(&p_scan) {
                    bail!("Path is not a Wine/Proton prefix: {}", p_scan.display());
                }
                let layout = prefix_layout_tag(&p_scan).to_string();
                let arch = detect_prefix_arch(&p_scan);
                let disk_bytes = measure_prefix_disk_bytes(&p_scan);
                let links = irori_runtime::prefix::scan_external_symlinks(&p_scan);
                let running = is_prefix_active(&p_scan);
                Ok((layout, arch, disk_bytes, links, running))
            })
            .await??;

        let name = summary
            .as_ref()
            .map(|s| s.name.clone())
            .or_else(|| rec.as_ref().map(|r| r.name.clone()))
            .unwrap_or_else(|| folder_name(&canon));

        Ok(PrefixDetail {
            id: rec.as_ref().map(|r| r.id.clone()),
            name,
            path: canon,
            is_managed: rec.is_some(),
            is_default: summary.as_ref().is_some_and(|s| s.is_default),
            is_launcher: summary.as_ref().is_some_and(|s| s.is_launcher),
            layout,
            arch: arch.or_else(|| rec.and_then(|r| r.arch)),
            disk_bytes,
            effective_wine,
            effective_settings,
            prefix_overrides,
            games: summary
                .as_ref()
                .map(|s| s.games.clone())
                .unwrap_or_default(),
            tools: summary
                .as_ref()
                .map(|s| s.tools.clone())
                .unwrap_or_default(),
            former: summary
                .as_ref()
                .map(|s| s.former.clone())
                .unwrap_or_default(),
            linked_folders,
            wineserver_running,
        })
    }

    /// Measure disk usage of `path` off the UI thread (without following symlinks).
    pub async fn prefix_disk_bytes(&self, path: &Path) -> u64 {
        let p = path.to_path_buf();
        self.spawn_blocking(move || measure_prefix_disk_bytes(&p))
            .await
            .unwrap_or(0)
    }

    /// Create and initialize a standalone named Wine/Proton prefix before any
    /// game exists, then register it in `config/prefixes.json`.
    pub async fn create_standalone_prefix(
        &self,
        req: CreatePrefixRequest,
        cancel: CancellationToken,
    ) -> Result<(PrefixRecord, StandalonePrefixResult)> {
        let name = req.name.trim().to_string();
        anyhow::ensure!(!name.is_empty(), "Enter a name for the new prefix.");
        let app = self.settings.app();
        let target_dir = match req.path {
            Some(p) if !p.as_os_str().is_empty() => {
                irori_core::paths::expand_home(&p.to_string_lossy())
            }
            _ => {
                let folder = irori_core::paths::sanitize(&name);
                irori_runtime::prefixes_root(&app).join(folder)
            }
        };
        validate_resolved_prefix_path(&target_dir)?;

        let mut prefix_overrides = filter_prefix_overrides(&req.settings);
        if let Some(wine) = &req.wine
            && wine.is_set()
            && let Ok(val) = serde_json::to_value(wine)
        {
            prefix_overrides.set("wineVersion", val);
        }
        let effective = prefix_overrides.apply(&app.game);

        let lock = self.prefix_lock(&target_dir);
        let _prefix_guard = lock.lock_owned().await;
        let mut ctx = OpContext::detached();
        ctx.cancel = cancel;
        if let Some(step) = req.on_step {
            ctx.step = step;
        }
        let created = Box::pin(irori_runtime::create_standalone_prefix(
            &app,
            &effective,
            target_dir.clone(),
            req.arch.as_deref(),
            req.profile_id.as_deref(),
            &ctx,
        ))
        .await?;

        let detected_arch = req
            .arch
            .filter(|a| !a.trim().is_empty())
            .or_else(|| detect_prefix_arch(&created.prefix));
        let record = self.registry().upsert(PrefixRecord {
            id: String::new(),
            name,
            path: created.prefix.clone(),
            settings: prefix_overrides,
            tool_games: Vec::new(),
            arch: detected_arch,
            created_at: util::now_rfc3339(),
        })?;
        self.bus.emit(Event::PrefixesChanged);
        self.bus.emit(Event::WineVersionsChanged);
        Ok((record, created))
    }

    /// Clone an existing prefix directory and its managed settings into a new
    /// named prefix without duplicating external symlink targets.
    pub async fn clone_prefix(
        &self,
        src_path: &Path,
        new_name: String,
        dest_path: PathBuf,
        cancel: CancellationToken,
    ) -> Result<PrefixRecord> {
        let name = new_name.trim().to_string();
        anyhow::ensure!(!name.is_empty(), "Enter a name for the cloned prefix.");
        let canon_src = normalize_prefix_key(src_path);
        let dest = irori_core::paths::expand_home(&dest_path.to_string_lossy());
        validate_resolved_prefix_path(&dest)?;

        let src_lock = self.prefix_lock(&canon_src);
        let _src_guard = src_lock.lock_owned().await;
        if is_prefix_active(&canon_src) {
            bail!("Stop Wine processes in this prefix before cloning it.");
        }
        let src_owned = canon_src.clone();
        let dest_owned = dest.clone();
        self.spawn_blocking(move || clone_prefix_dir(&src_owned, &dest_owned, &cancel))
            .await??;

        let src_rec = self.registry().find_by_path(&canon_src);
        let record = self.registry().upsert(PrefixRecord {
            id: String::new(),
            name,
            path: dest.clone(),
            settings: src_rec
                .as_ref()
                .map(|r| r.settings.clone())
                .unwrap_or_default(),
            tool_games: Vec::new(),
            arch: src_rec
                .and_then(|r| r.arch)
                .or_else(|| detect_prefix_arch(&dest)),
            created_at: util::now_rfc3339(),
        })?;
        self.bus.emit(Event::PrefixesChanged);
        self.bus.emit(Event::WineVersionsChanged);
        Ok(record)
    }

    /// Rename a prefix's display name in `config/prefixes.json` (promoting an
    /// unmanaged prefix if not yet registered). Does not move files on disk.
    pub fn rename_prefix(&self, path: &Path, new_name: &str) -> Result<PrefixRecord> {
        let trimmed = new_name.trim();
        anyhow::ensure!(!trimmed.is_empty(), "Enter a name for the prefix.");
        let rec = self
            .registry()
            .mutate_or_promote(path, Some(trimmed), |r| {
                r.name = trimmed.to_string();
            })?;
        self.bus.emit(Event::PrefixesChanged);
        Ok(rec)
    }

    /// Safely delete (or Trash) a Wine/Proton prefix with `fs_guard` protection
    /// and an explicit linked-games refusal unless `force_with_games` is true.
    pub async fn delete_prefix(
        &self,
        path: &Path,
        delete_files: bool,
        force_with_games: bool,
    ) -> Result<DeletePrefixOutcome> {
        let canon = normalize_prefix_key(path);
        validate_resolved_prefix_path(&canon)?;
        let all = self.list_all_prefixes().await;
        let summary = all.into_iter().find(|e| e.path == canon);
        let is_known = summary.is_some() || self.registry().find_by_path(&canon).is_some();
        if let Some(ref s) = summary {
            if s.is_launcher {
                bail!("Launcher prefixes are managed by their third-party launcher.");
            }
            if (!s.games.is_empty() || !s.tools.is_empty()) && !force_with_games {
                let mut titles: Vec<String> = s.games.iter().map(|(_, t)| t.clone()).collect();
                titles.extend(s.tools.iter().map(|t| t.title.clone()));
                return Ok(DeletePrefixOutcome::RefusedLinkedGames(titles));
            }
        }
        let app = self.settings.app();
        if delete_files {
            if !canon.exists() {
                self.registry().remove_by_path(&canon)?;
                self.bus.emit(Event::PrefixesChanged);
                return Ok(DeletePrefixOutcome::AlreadyGone);
            }
            if !is_known {
                let check_dir = canon.clone();
                let has_marker = self
                    .spawn_blocking(move || has_wine_prefix_marker(&check_dir))
                    .await?;
                if !has_marker {
                    bail!(
                        "Refusing to delete {}: path is not a recognized Wine/Proton prefix.",
                        canon.display()
                    );
                }
            }
            fs_guard::ensure_deletable(&canon, &app)?;
            if is_prefix_active(&canon)
                && let Err(e) = stop_prefix_servers(None, &canon).await
            {
                tracing::warn!(
                    "stopping wineserver before deleting {}: {e:#}",
                    canon.display()
                );
            }
            let trash_path = canon.clone();
            let trashed = self
                .spawn_blocking(move || irori_services::trash::trash(&trash_path))
                .await??;
            if !trashed {
                return Ok(DeletePrefixOutcome::TrashUnavailable);
            }
        }
        self.registry().remove_by_path(&canon)?;
        if let Some(s) = summary
            && s.is_default
        {
            self.settings.update_app(|a| a.game.wine_prefix.clear());
        }
        self.bus.emit(Event::PrefixesChanged);
        self.bus.emit(Event::WineVersionsChanged);
        Ok(if delete_files {
            DeletePrefixOutcome::Trashed
        } else {
            DeletePrefixOutcome::Deleted
        })
    }

    /// Switch `id` to run in `target_prefix` (`Some(path)` = explicit prefix,
    /// `None` = game's default prefix). Leaves files and saves in the previous
    /// prefix untouched.
    pub fn move_game_to_prefix(&self, id: &GameId, target_prefix: Option<PathBuf>) -> Result<()> {
        let _game = self
            .game(id)
            .with_context(|| format!("{} is not in the library", id.app_name))?;
        let val = match target_prefix {
            Some(p) => {
                let expanded = irori_core::paths::expand_home(&p.to_string_lossy());
                validate_resolved_prefix_path(&expanded)?;
                Some(serde_json::Value::String(
                    expanded.to_string_lossy().into_owned(),
                ))
            }
            None => None,
        };
        self.settings.set_game_value(id, "winePrefix", val);
        self.sync_registry_defaults();
        self.bus.emit(Event::PrefixesChanged);
        Ok(())
    }
}

fn has_wine_prefix_marker(dir: &Path) -> bool {
    dir.join("drive_c").is_dir()
        || dir.join("pfx").join("drive_c").is_dir()
        || dir.join("system.reg").is_file()
        || dir.join("pfx").join("system.reg").is_file()
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
