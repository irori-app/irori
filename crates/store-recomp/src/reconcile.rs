//! Automatic repair and external-launcher sync for installed recomp records
//! (used by `RecompStore::init`, `RecompStore::refresh`, and
//! `RecompStore::follow_external_updates`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use irori_recomp_api::{
    Catalog, CatalogEntry, CatalogSource, ExternalInstallEntry, ExternalLaunchOptions,
};

use crate::extract;
use crate::import_external::{read_external_entries, resolve_executable};
use crate::manifest_runtime;
use crate::records::{ByodState, InstalledMap, InstalledRecord, LinkKind};

/// Result of repairing or syncing installed recomp records on disk.
#[derive(Debug, Default)]
pub(crate) struct ReconcileOutcome {
    pub changed: bool,
    pub pending_launch_options: Vec<(String, ExternalLaunchOptions)>,
}

/// Reconcile every installed record against bundled `recomplauncher.json` and,
/// for entries imported from RecompLauncher or Quiver, against the external
/// launcher's saved inputs and launch options.
pub(crate) fn reconcile_installed_records(
    installed: &mut InstalledMap,
    catalog: Option<&Catalog>,
) -> ReconcileOutcome {
    let mut outcome = ReconcileOutcome::default();
    let mut entries_cache: HashMap<(CatalogSource, PathBuf), Vec<ExternalInstallEntry>> =
        HashMap::new();

    for (app_name, rec) in installed.iter_mut() {
        if !rec.installed || rec.install_path.trim().is_empty() {
            continue;
        }
        let cat_entry = catalog.and_then(|c| c.find(app_name));
        if let Some(brought) = rec.brought.clone() {
            let entries = entries_cache
                .entry((brought.launcher, brought.data_dir.clone()))
                .or_insert_with(|| read_external_entries(brought.launcher, &brought.data_dir));
            if let Some(ext) = entries.iter().find(|e| e.id == brought.external_id) {
                let (changed, pending) = reconcile_external_record(rec, ext, cat_entry, false);
                if changed {
                    outcome.changed = true;
                }
                if let Some(opts) = pending {
                    outcome
                        .pending_launch_options
                        .push((app_name.clone(), opts));
                }
                continue;
            }
        }

        // Fresh Irori installs (or external entries whose launcher data dir moved):
        // still reconcile bundled `recomplauncher.json` into `boot` / `byod`.
        if reconcile_manifest_only(rec, cat_entry) {
            outcome.changed = true;
        }
    }
    outcome
}

fn reconcile_manifest_only(rec: &mut InstalledRecord, cat_entry: Option<&CatalogEntry>) -> bool {
    let install_dir = Path::new(&rec.install_path);
    if !install_dir.is_dir() {
        return false;
    }
    let manifest = manifest_runtime::load_manifest(install_dir);
    let base_boot = rec
        .boot
        .as_ref()
        .or_else(|| cat_entry.and_then(|c| c.boot.as_ref()));
    let next_boot = manifest_runtime::effective_boot(base_boot, manifest.as_ref());

    let mut changed = false;
    if next_boot != rec.boot {
        rec.boot = next_boot;
        changed = true;
    }
    if rec.player_note.is_none()
        && let Some(note) = rec
            .boot
            .as_ref()
            .and_then(|b| b.player_note.clone())
            .filter(|s| !s.trim().is_empty())
    {
        rec.player_note = Some(note);
        changed = true;
    }

    if rec.byod == ByodState::NotNeeded
        && manifest_runtime::uses_flag_or_env(rec.boot.as_ref(), manifest.as_ref())
        && manifest
            .as_ref()
            .is_none_or(irori_recomp_api::Manifest::has_required_inputs)
    {
        let primary_id = manifest_runtime::primary_input_id(manifest.as_ref());
        let has_existing_input = rec
            .input_paths
            .get(&primary_id)
            .is_some_and(|p| Path::new(p).exists());
        if has_existing_input {
            if let Some(src) = rec.input_paths.get(&primary_id).cloned() {
                rec.byod = ByodState::Linked {
                    source: src,
                    relative_target: None,
                    link_kind: LinkKind::FlagOrEnv,
                };
                changed = true;
            }
        } else {
            rec.byod = ByodState::Pending;
            changed = true;
        }
    }
    changed
}

/// Reconcile a single record against its matching [`ExternalInstallEntry`].
/// When `sync_version_and_paths` is `true` (used by `follow_external_updates`),
/// also updates `version`, `install_path`, `executable`, `platform`, and `size`.
pub(crate) fn reconcile_external_record(
    rec: &mut InstalledRecord,
    entry: &ExternalInstallEntry,
    cat_entry: Option<&CatalogEntry>,
    sync_version_and_paths: bool,
) -> (bool, Option<ExternalLaunchOptions>) {
    let mut changed = false;

    if sync_version_and_paths
        && let Some((exe, new_platform)) = resolve_executable(entry, cat_entry, &rec.title)
    {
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
        ) != (
            rec.version.as_str(),
            rec.install_path.as_str(),
            rec.executable.as_str(),
            rec.platform,
        ) {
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
            changed = true;
        }
    }

    let install_dir = Path::new(&rec.install_path);
    let manifest = install_dir
        .is_dir()
        .then(|| manifest_runtime::load_manifest(install_dir))
        .flatten();
    let base_boot = rec
        .boot
        .as_ref()
        .or_else(|| cat_entry.and_then(|c| c.boot.as_ref()));
    let next_boot = manifest_runtime::effective_boot(base_boot, manifest.as_ref());
    if next_boot != rec.boot {
        rec.boot = next_boot;
        changed = true;
    }
    if rec.player_note.is_none()
        && let Some(note) = rec
            .boot
            .as_ref()
            .and_then(|b| b.player_note.clone())
            .filter(|s| !s.trim().is_empty())
    {
        rec.player_note = Some(note);
        changed = true;
    }

    // Reconcile BYOD and named inputs without clobbering a valid user-linked file.
    let (ext_byod, ext_inputs) = manifest_runtime::resolve_external_byod(
        install_dir,
        rec.boot.as_ref(),
        manifest.as_ref(),
        &entry.inputs,
    );
    for (k, v) in ext_inputs {
        let should_fill = rec
            .input_paths
            .get(&k)
            .is_none_or(|cur| !Path::new(cur).exists());
        if should_fill && rec.input_paths.get(&k) != Some(&v) {
            rec.input_paths.insert(k, v);
            changed = true;
        }
    }

    let has_valid_linked = matches!(
        &rec.byod,
        ByodState::Linked {
            source,
            relative_target,
            link_kind,
        } if Path::new(source).exists()
            || (*link_kind == LinkKind::ExternalPlaced
                && relative_target
                    .as_deref()
                    .is_none_or(|rel| install_dir.join(rel).exists()))
    );
    if !has_valid_linked && ext_byod != rec.byod {
        rec.byod = ext_byod;
        changed = true;
    }

    let pending = rec
        .brought
        .as_ref()
        .filter(|b| !b.launch_options_imported)
        .filter(|_| !entry.launch_options.is_empty())
        .map(|_| entry.launch_options.clone());

    (changed, pending)
}

impl crate::RecompStore {
    pub(crate) fn queue_pending_launch_options(&self, items: Vec<(String, ExternalLaunchOptions)>) {
        if items.is_empty() {
            return;
        }
        {
            let mut s = self.state.write();
            for (app, opts) in items {
                if !opts.is_empty() {
                    s.pending_launch_options.insert(app, opts);
                }
            }
        }
        self.pending_launch_tx
            .send_modify(|seq| *seq = seq.wrapping_add(1));
    }

    /// Subscribe to reactive notifications whenever external launch options are
    /// queued for sync into Irori's per-game settings.
    pub fn subscribe_pending_launch_options(&self) -> tokio::sync::watch::Receiver<u64> {
        self.pending_launch_tx.subscribe()
    }

    /// Drain all currently queued external launch options waiting to be merged
    /// into Irori's per-game settings.
    pub fn drain_pending_launch_options(&self) -> Vec<(String, ExternalLaunchOptions)> {
        let mut s = self.state.write();
        std::mem::take(&mut s.pending_launch_options)
            .into_iter()
            .collect()
    }

    /// Mark `apps` as having had their external launch options synced once.
    pub async fn mark_launch_options_imported(&self, apps: &[String]) -> anyhow::Result<()> {
        if apps.is_empty() {
            return Ok(());
        }
        let targets: std::collections::HashSet<&str> = apps.iter().map(String::as_str).collect();
        let any_change = self.state.read().installed.iter().any(|(k, r)| {
            targets.contains(k.as_str())
                && r.brought
                    .as_ref()
                    .is_some_and(|b| !b.launch_options_imported)
        });
        if !any_change {
            return Ok(());
        }
        self.update_installed(|m| {
            for (k, rec) in m.iter_mut() {
                if targets.contains(k.as_str())
                    && let Some(brought) = rec.brought.as_mut()
                {
                    brought.launch_options_imported = true;
                }
            }
        })
        .await
    }
}

/// Load `installed.json`, reconcile every installed entry against bundled
/// `recomplauncher.json` and external launchers, and persist back if repaired.
pub(crate) fn load_and_reconcile(
    layout: &crate::records::Layout,
    catalog: Option<&Catalog>,
) -> (InstalledMap, Vec<(String, ExternalLaunchOptions)>) {
    let mut installed: InstalledMap =
        irori_core_io::json_store::read_or_default(&layout.installed_file());
    if installed.is_empty() {
        return (installed, Vec::new());
    }
    let outcome = reconcile_installed_records(&mut installed, catalog);
    if outcome.changed
        && let Err(e) = irori_core_io::json_store::write(&layout.installed_file(), &installed)
    {
        tracing::warn!("saving repaired recomp records: {e:#}");
    }
    (installed, outcome.pending_launch_options)
}
