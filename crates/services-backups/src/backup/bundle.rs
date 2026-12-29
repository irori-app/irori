//! Library backup `.tar.zst` bundle orchestration (size estimation, background
//! writing with local task progress, and prefix extraction on restore).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result};
use irori_core::{Event, Notice, NoticeLevel, Paths, util};
use irori_runtime::prefix::{
    PREFIX_BACKUP_FORMAT, PREFIX_BACKUP_VERSION, PrefixBackupOptions, PrefixManifest,
    detect_prefix_arch, estimate_prefix_backup, extract_bundle_prefixes, is_prefix_active,
    is_zstd_archive, pack_prefix, prefix_layout_tag, validate_resolved_prefix_path,
    write_library_bundle,
};

static BUNDLE_STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

use super::{Backup, BackupParts, BackupPrefixEntry};
use crate::Svc;
use crate::backup_restore::all_remaps;
use irori_services::backup_paths::Remap;
use irori_services::local_tasks::{LocalTaskId, LocalTaskKind, LocalTaskState};
use irori_services::prefixes::resolve;

/// Estimated count and total uncompressed size of initialized Wine/Proton
/// prefixes that would be included in a Library backup bundle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LibraryPrefixesEstimate {
    pub count: usize,
    pub total_bytes: u64,
}

fn is_initialized_prefix(prefix: &Path) -> bool {
    prefix.join("system.reg").is_file() || prefix.join("pfx/system.reg").is_file()
}

fn prefix_slug(name: &str, used: &mut HashSet<String>) -> String {
    let clean = irori_core::paths::sanitize(name);
    let base = if clean.trim_matches(['_', ' ', '.']).is_empty() {
        "prefix".to_string()
    } else {
        clean
    };
    let mut candidate = base.clone();
    let mut n = 2usize;
    while !used.insert(candidate.to_ascii_lowercase()) {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    candidate
}

impl Svc {
    /// Collect initialized Wine/Proton prefixes alongside install directories
    /// located inside each prefix so they are excluded from size & bundle packing.
    async fn bundle_prefix_targets(&self) -> Vec<(String, PathBuf, Vec<PathBuf>)> {
        let entries = self.wine_prefixes().await;
        let mut out = Vec::new();
        for entry in entries {
            let path = resolve(&entry.path);
            let install_dirs: Vec<PathBuf> = entry
                .games
                .iter()
                .filter_map(|(id, _)| self.game(id)?.install_path())
                .collect();
            out.push((entry.name(), path, install_dirs));
        }
        out
    }

    /// Estimate the count and uncompressed size (excluding game installs and
    /// caches) of all initialized Wine/Proton prefixes on this computer.
    pub async fn estimate_library_prefixes(&self) -> LibraryPrefixesEstimate {
        if cfg!(windows) {
            return LibraryPrefixesEstimate::default();
        }
        let targets = self.bundle_prefix_targets().await;
        let opts = PrefixBackupOptions::default();
        self.spawn_blocking(move || {
            let mut est = LibraryPrefixesEstimate::default();
            for (_, path, install_dirs) in targets {
                if !is_initialized_prefix(&path) {
                    continue;
                }
                if let Ok(item) = estimate_prefix_backup(&path, &install_dirs) {
                    est.count += 1;
                    est.total_bytes = est.total_bytes.saturating_add(item.estimated_bytes(&opts));
                }
            }
            est
        })
        .await
        .unwrap_or_default()
    }

    /// Write a `.tar.zst` library backup bundle (`backup.json` + all initialized
    /// Wine/Proton prefixes) in the background, tracked in [`Backend::local_tasks`].
    pub async fn start_write_backup_bundle(
        &self,
        dest_path: PathBuf,
        parts: BackupParts,
        include_art: bool,
    ) -> Result<LocalTaskId> {
        let title = dest_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dest_path.display().to_string());
        let (task_id, cancel) = self.start_local_task(LocalTaskKind::LibraryBackup, title.clone());
        let b = self.clone();

        self.spawn(async move {
            let res = b
                .write_backup_bundle_inner(&dest_path, parts, include_art, task_id, &cancel)
                .await;
            match res {
                Ok(skipped_active) => {
                    b.finish_local_task(task_id, LocalTaskState::Done, None);
                    if skipped_active > 0 {
                        let count = skipped_active.to_string();
                        b.bus.notice(
                            Notice::new(
                                NoticeLevel::Warning,
                                format!(
                                    "Library backup saved ({title}); skipped {skipped_active} running prefix(es)"
                                ),
                            )
                            .keys(
                                "shell.notice.library_backup_partial",
                                None,
                                &[("name", &title), ("count", &count)],
                            ),
                        );
                    } else {
                        b.bus.notice(
                            Notice::new(NoticeLevel::Success, format!("Library backup saved: {title}"))
                                .keys("shell.notice.library_backup_done", None, &[("name", &title)]),
                        );
                    }
                }
                Err(e) if irori_runtime::is_cancelled(&e) => {
                    b.finish_local_task(task_id, LocalTaskState::Canceled, None);
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    b.finish_local_task(task_id, LocalTaskState::Failed, Some(msg.clone()));
                    b.bus.notice(
                        Notice::new(
                            NoticeLevel::Error,
                            format!("Couldn’t save library backup {title}"),
                        )
                        .message(msg)
                        .keys(
                            "shell.notice.library_backup_failed",
                            None,
                            &[("name", &title)],
                        ),
                    );
                }
            }
        });

        Ok(task_id)
    }

    pub(crate) async fn write_backup_bundle_inner(
        &self,
        dest_path: &Path,
        parts: BackupParts,
        include_art: bool,
        task_id: LocalTaskId,
        cancel: &irori_core::cmd_spec::CancellationToken,
    ) -> Result<usize> {
        let targets = self.bundle_prefix_targets().await;
        let dest_owned = dest_path.to_path_buf();
        let cancel_owned = cancel.clone();
        let b = self.clone();

        self.spawn_blocking(move || -> Result<usize> {
            let mut backup = b.create_backup(parts)?;
            let opts = PrefixBackupOptions::default();
            let mut active_targets = Vec::new();
            let mut skipped_active = 0usize;
            let mut total_payload = 0u64;
            for (name, path, install_dirs) in targets {
                if !is_initialized_prefix(&path) {
                    continue;
                }
                if is_prefix_active(&path) {
                    tracing::warn!(
                        "skipping active prefix {} in library backup bundle: wineserver is running",
                        path.display()
                    );
                    skipped_active += 1;
                    continue;
                }
                if let Ok(est) = estimate_prefix_backup(&path, &install_dirs) {
                    let bytes = est.estimated_bytes(&opts);
                    total_payload = total_payload.saturating_add(bytes);
                    active_targets.push((name, path, install_dirs, bytes));
                }
            }

            let pid = std::process::id();
            let seq = BUNDLE_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
            let stage_dir = Paths::get()
                .cache
                .join("bundle-stage")
                .join(format!("{pid}-{seq}"));
            fs::create_dir_all(&stage_dir)
                .with_context(|| format!("Cannot create {}", stage_dir.display()))?;

            let result = (|| -> Result<usize> {
                let mut used_slugs = HashSet::new();
                let mut bundled_entries: Vec<BackupPrefixEntry> = Vec::new();
                let mut archive_files: Vec<(String, PathBuf)> = Vec::new();
                let mut packed_so_far = 0u64;
                let origin_user = std::env::var("USER")
                    .ok()
                    .or_else(|| std::env::var("LOGNAME").ok())
                    .filter(|s| !s.trim().is_empty());
                let origin_home = dirs::home_dir().map(|p| p.display().to_string());
                // Reserve ~10% of the progress bar for the final outer bundle assembly.
                let pack_budget = total_payload.max(1);
                let total_progress_units = pack_budget.saturating_add(pack_budget / 10).max(1);

                for (name, path, install_dirs, est_bytes) in active_targets {
                    if cancel_owned.is_cancelled() {
                        return Err(irori_runtime::download::Cancelled.into());
                    }
                    let slug = prefix_slug(&name, &mut used_slugs);
                    let entry_name = format!("prefixes/{slug}.tar.zst");
                    let tmp_archive = stage_dir.join(format!("{slug}.tar.zst"));
                    let layout = prefix_layout_tag(&path).to_string();
                    let manifest = PrefixManifest {
                        format: PREFIX_BACKUP_FORMAT.into(),
                        version: PREFIX_BACKUP_VERSION,
                        created: util::now_rfc3339(),
                        irori_version: env!("CARGO_PKG_VERSION").into(),
                        layout: layout.clone(),
                        arch: detect_prefix_arch(&path),
                        original_path: path.display().to_string(),
                        origin_user: origin_user.clone(),
                        origin_home: origin_home.clone(),
                        wine_version: None,
                        uses_umu: layout == "flat-umu",
                        games: Vec::new(),
                        skipped_install_dirs: Vec::new(),
                        skipped_caches: true,
                        payload_bytes: est_bytes,
                        ..Default::default()
                    };
                    let base_done = packed_so_far;
                    pack_prefix(
                        &path,
                        &tmp_archive,
                        &manifest,
                        &install_dirs,
                        &opts,
                        &cancel_owned,
                        &mut |p| {
                            b.report_local_task_progress(
                                task_id,
                                base_done.saturating_add(p.bytes_done).min(pack_budget),
                                total_progress_units,
                            );
                        },
                    )?;
                    packed_so_far = packed_so_far.saturating_add(est_bytes);
                    bundled_entries.push(BackupPrefixEntry {
                        archive_entry: entry_name.clone(),
                        name,
                        original_path: path.display().to_string(),
                        payload_bytes: est_bytes,
                    });
                    archive_files.push((entry_name, tmp_archive));
                }

                backup.wine_prefixes = bundled_entries;
                let json_bytes = serde_json::to_vec_pretty(&backup)?;
                let bundle_span = total_progress_units.saturating_sub(pack_budget).max(1);
                crate::backup_schedule::with_art(
                    &dest_owned,
                    include_art,
                    parts.any() || !archive_files.is_empty(),
                    &cancel_owned,
                    || {
                        write_library_bundle(
                            &dest_owned,
                            &json_bytes,
                            &archive_files,
                            &cancel_owned,
                            &mut |done, total| {
                                let extra = done
                                    .saturating_mul(bundle_span)
                                    .checked_div(total)
                                    .unwrap_or(bundle_span);
                                b.report_local_task_progress(
                                    task_id,
                                    pack_budget.saturating_add(extra).min(total_progress_units),
                                    total_progress_units,
                                );
                            },
                        )
                    },
                )?;
                Ok(skipped_active)
            })();

            if let Err(rm_err) = irori_core_io::fs_guard::remove_dir_all(&stage_dir) {
                tracing::warn!(
                    "cleaning bundle staging {}: {rm_err:#}",
                    stage_dir.display()
                );
            }
            result
        })
        .await?
    }

    fn validated_bundle_targets(
        &self,
        backup: &Backup,
        user_remaps: &[Remap],
    ) -> Result<Vec<(String, PathBuf)>> {
        let app = self.settings.app();
        let remaps = all_remaps(backup, user_remaps);
        let (rewritten, _) = backup.rewritten(&remaps, cfg!(windows));
        let mut targets = Vec::new();
        for entry in rewritten.wine_prefixes {
            let trimmed = entry.original_path.trim();
            if trimmed.is_empty() {
                continue;
            }
            let dest = PathBuf::from(trimmed);
            validate_resolved_prefix_path(&dest)?;
            if fs::symlink_metadata(&dest).is_ok() {
                irori_core_io::fs_guard::ensure_deletable(&dest, &app)?;
            }
            targets.push((entry.archive_entry, dest));
        }
        Ok(targets)
    }

    /// Start restoring bundled Wine/Proton prefixes in the background, tracked
    /// in [`Backend::local_tasks`], so the UI dialog does not block during
    /// multi-GB extraction.
    pub async fn start_restore_bundle_prefixes(
        &self,
        bundle_path: PathBuf,
        backup: Backup,
        user_remaps: Vec<Remap>,
    ) -> Result<Option<LocalTaskId>> {
        if !backup.has_wine_prefixes() || cfg!(windows) {
            return Ok(None);
        }
        let b_check = self.clone();
        let targets = self
            .spawn_blocking(move || b_check.validated_bundle_targets(&backup, &user_remaps))
            .await??;
        if targets.is_empty() {
            return Ok(None);
        }
        let title = bundle_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| bundle_path.display().to_string());
        let (task_id, cancel) = self.start_local_task(LocalTaskKind::LibraryRestore, title.clone());
        let b = self.clone();

        self.spawn(async move {
            let progress_b = b.clone();
            let res = b
                .spawn_blocking(move || {
                    if !is_zstd_archive(&bundle_path) {
                        return Ok(irori_runtime::prefix::BundleExtractResult::default());
                    }
                    extract_bundle_prefixes(&bundle_path, &targets, &cancel, &mut |done, total| {
                        progress_b.report_local_task_progress(task_id, done, total);
                    })
                })
                .await;

            match res {
                Ok(Ok(extracted)) => {
                    b.finish_local_task(task_id, LocalTaskState::Done, None);
                    if extracted.restored > 0 {
                        b.bus.emit(Event::WineVersionsChanged);
                    }
                    let count = extracted.restored.to_string();
                    if !extracted.skipped_active.is_empty() {
                        let skipped = extracted.skipped_active.len().to_string();
                        b.bus.notice(
                            Notice::new(
                                NoticeLevel::Warning,
                                format!(
                                    "Restored {count} Wine prefix(es); skipped {skipped} running prefix(es)"
                                ),
                            )
                            .keys(
                                "shell.notice.library_restore_partial",
                                None,
                                &[("count", &count), ("skipped", &skipped)],
                            ),
                        );
                    } else if extracted.restored > 0 {
                        b.bus.notice(
                            Notice::new(
                                NoticeLevel::Success,
                                format!("Restored {count} Wine prefix(es) from {title}"),
                            )
                            .keys(
                                "shell.notice.library_restore_done",
                                None,
                                &[("name", &title), ("count", &count)],
                            ),
                        );
                    }
                }
                Ok(Err(e)) if irori_runtime::is_cancelled(&e) => {
                    b.finish_local_task(task_id, LocalTaskState::Canceled, None);
                }
                Ok(Err(e)) => {
                    let msg = format!("{e:#}");
                    b.finish_local_task(task_id, LocalTaskState::Failed, Some(msg.clone()));
                    b.bus.notice(
                        Notice::new(
                            NoticeLevel::Error,
                            format!("Couldn’t restore prefixes from {title}"),
                        )
                        .message(msg)
                        .keys(
                            "shell.notice.library_restore_failed",
                            None,
                            &[("name", &title)],
                        ),
                    );
                }
                Err(join_err) => {
                    b.finish_local_task(
                        task_id,
                        LocalTaskState::Failed,
                        Some(join_err.to_string()),
                    );
                }
            }
        });

        Ok(Some(task_id))
    }

    /// Restore bundled Wine/Proton prefixes from a `.tar.zst` library backup
    /// bundle synchronously (awaited), applying the backup's automatic + user
    /// path remaps and `fs_guard` validation.
    pub async fn restore_bundle_prefixes(
        &self,
        bundle_path: &Path,
        backup: &Backup,
        user_remaps: &[Remap],
    ) -> Result<usize> {
        if !backup.has_wine_prefixes() || cfg!(windows) {
            return Ok(0);
        }
        let path = bundle_path.to_path_buf();
        let backup_owned = backup.clone();
        let remaps_owned = user_remaps.to_vec();
        let b_check = self.clone();
        let targets = self
            .spawn_blocking(move || b_check.validated_bundle_targets(&backup_owned, &remaps_owned))
            .await??;
        if targets.is_empty() {
            return Ok(0);
        }

        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let (task_id, cancel) = self.start_local_task(LocalTaskKind::LibraryRestore, title);
        let b = self.clone();

        let res = self
            .spawn_blocking(
                move || -> Result<irori_runtime::prefix::BundleExtractResult> {
                    if !is_zstd_archive(&path) {
                        return Ok(irori_runtime::prefix::BundleExtractResult::default());
                    }
                    extract_bundle_prefixes(&path, &targets, &cancel, &mut |done, total| {
                        b.report_local_task_progress(task_id, done, total);
                    })
                },
            )
            .await;

        match res {
            Ok(Ok(extracted)) => {
                self.finish_local_task(task_id, LocalTaskState::Done, None);
                if extracted.restored > 0 {
                    self.bus.emit(Event::WineVersionsChanged);
                }
                Ok(extracted.restored)
            }
            Ok(Err(e)) if irori_runtime::is_cancelled(&e) => {
                self.finish_local_task(task_id, LocalTaskState::Canceled, None);
                Err(e)
            }
            Ok(Err(e)) => {
                self.finish_local_task(task_id, LocalTaskState::Failed, Some(format!("{e:#}")));
                Err(e)
            }
            Err(join_err) => {
                self.finish_local_task(task_id, LocalTaskState::Failed, Some(join_err.to_string()));
                Err(join_err.into())
            }
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests;
