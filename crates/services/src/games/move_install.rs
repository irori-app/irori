//! Moving installed games across directories and filesystems.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use irori_core::{Event, GameId, InstallProgress, Notice, NoticeLevel, StatusKind, util};
use irori_settings_schema::LibraryFolder;

use super::MoveReport;
use crate::Backend;

impl Backend {
    pub async fn move_install(&self, id: &GameId, new_base: PathBuf) -> Result<()> {
        if self.move_install_quietly(id, &new_base).await? {
            let title = self.game(id).map(|g| g.title.clone()).unwrap_or_default();
            let dest = new_base.display().to_string();
            self.bus.notice(
                Notice::new(NoticeLevel::Success, format!("{title} moved to {dest}")).keys(
                    "shell.notice.moved",
                    None,
                    &[("title", &title), ("path", &dest)],
                ),
            );
        }
        Ok(())
    }

    /// Move each of `ids` into the library folder `folder` (into its store's
    /// own folder there with `iroriInstallPerStore`), one game at a time, as
    /// [`Self::move_install`] does but without a notice per game: the caller
    /// says how it went. Games running or busy stay where they are; games
    /// there already count as neither moved nor failed.
    pub async fn move_installs(&self, ids: &[GameId], folder: &LibraryFolder) -> MoveReport {
        let mut report = MoveReport::default();
        for id in ids {
            let title = self
                .game(id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string());
            let base = irori_core::paths::expand_home(
                &self
                    .settings
                    .app()
                    .install_folder_in(&folder.path, &id.runner),
            );
            let moved = if self.is_running(id) || self.statuses.is_busy(id) {
                Err(anyhow::anyhow!("{title} is running or busy"))
            } else {
                self.move_install_quietly(id, &base).await
            };
            match moved {
                Ok(true) => report.moved += 1,
                Ok(false) => {}
                Err(e) => report.failed.push((title, format!("{e:#}"))),
            }
        }
        report
    }

    /// Move one game; `false` when it was there already. Announces nothing
    /// but leftovers.
    async fn move_install_quietly(&self, id: &GameId, new_base: &Path) -> Result<bool> {
        self.ensure_managed(id)?;
        anyhow::ensure!(
            !self.is_queued(id),
            "Cancel or finish the active download for this game before moving"
        );
        let game = self.installed_game(id)?;
        let store = self.store(&id.runner).context("store not available")?;
        let src = game.install_path().context("unknown install location")?;
        let folder = src.file_name().context("invalid install path")?.to_owned();
        let dst = new_base.join(folder);
        if dst == src {
            return Ok(false);
        }
        if dst.exists() {
            bail!("{} already exists", dst.display());
        }
        let _guard = self.statuses.guard(id, StatusKind::Moving);
        let statuses = self.statuses.clone();
        let pid = id.clone();
        let (s, d) = (src.clone(), dst.clone());
        let moved = self
            .spawn_blocking(move || move_dir(&s, &d, &|p| statuses.progress(&pid, p)))
            .await??;
        // Point the install at the complete copy before the original goes,
        // so no failure from here on leaves the game pointing at a half
        // deleted folder.
        store.set_install_path(&id.app_name, &dst).await?;
        if moved == Moved::Copied {
            let app = self.settings.app();
            let old = src.clone();
            let removed = self
                .spawn_blocking(move || {
                    irori_core_io::fs_guard::ensure_deletable(&old, &app)?;
                    irori_core_io::fs_guard::remove_dir_all(&old)
                        .with_context(|| format!("Could not delete {}", old.display()))
                })
                .await?;
            if let Err(e) = removed {
                tracing::warn!("removing the old copy of {id}: {e:#}");
                let old = src.display().to_string();
                self.bus.notice(
                    Notice::new(
                        NoticeLevel::Warning,
                        format!("The old copy of {} is still at {old}", game.title),
                    )
                    .message(format!("{e:#}"))
                    .keys(
                        "shell.notice.move_leftover",
                        None,
                        &[("title", &game.title), ("path", &old)],
                    ),
                );
            }
        }
        self.bus.emit(Event::LibraryChanged(id.runner.clone()));
        Ok(true)
    }
}

/// How [`move_dir`] moved a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Moved {
    /// Renamed in place: same filesystem, nothing left behind.
    Renamed,
    /// Copied to another filesystem; the source is still there for the
    /// caller to delete once the copy is in use.
    Copied,
}

/// Move a directory: rename it on the same filesystem, else copy it with
/// progress. A failed copy removes what it wrote and leaves the source as
/// it was. Any rename error other than crossing filesystems (files in use,
/// permissions) is reported rather than worked around with a copy.
pub(super) fn move_dir(
    src: &Path,
    dst: &Path,
    progress: &dyn Fn(InstallProgress),
) -> Result<Moved> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Could not create {}", parent.display()))?;
    }
    match std::fs::rename(src, dst) {
        Ok(()) => return Ok(Moved::Renamed),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
        Err(e) => {
            return Err(e)
                .with_context(|| format!("Could not move {} to {}", src.display(), dst.display()));
        }
    }
    copy_dir(src, dst, progress)?;
    Ok(Moved::Copied)
}

/// Copy `src` to `dst`, which must not exist yet, with progress. On failure
/// remove what was written; `src` is never touched.
pub(super) fn copy_dir(src: &Path, dst: &Path, progress: &dyn Fn(InstallProgress)) -> Result<()> {
    let total = dir_size(src);
    if let Some(free) = free_space(dst)
        && free < total
    {
        bail!(
            "Not enough space: moving needs {} but only {} is free",
            util::format_bytes(total),
            util::format_bytes(free)
        );
    }
    let mut done = 0u64;
    let started = Instant::now();
    let copied = copy_tree(src, dst, &mut |n| {
        done += n;
        let secs = started.elapsed().as_secs_f64().max(0.001);
        let speed = (done as f64 / secs) as u64;
        progress(InstallProgress {
            percent: (total > 0).then(|| done as f32 * 100.0 / total as f32),
            bytes_done: Some(done),
            bytes_total: Some(total),
            eta_secs: (speed > 0).then(|| total.saturating_sub(done) / speed),
            disk_speed: Some(speed),
            ..Default::default()
        });
    });
    if let Err(e) = copied {
        // `dst` did not exist before the copy, so everything in it is ours.
        if let Err(cleanup) = irori_core_io::fs_guard::remove_dir_all(dst) {
            tracing::warn!("removing the partial copy {}: {cleanup}", dst.display());
        }
        return Err(e);
    }
    Ok(())
}

/// Free bytes on the filesystem that will hold `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|p| p.exists())?;
    fs4::available_space(existing).ok()
}

fn dir_size(path: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(path) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

fn copy_tree(src: &Path, dst: &Path, on_bytes: &mut dyn FnMut(u64)) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_tree(&entry.path(), &to, on_bytes)?;
        } else if ty.is_symlink() {
            let target = std::fs::read_link(entry.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, &to)?;
            #[cfg(windows)]
            if entry.path().is_dir() {
                std::os::windows::fs::symlink_dir(target, &to)?;
            } else {
                std::os::windows::fs::symlink_file(target, &to)?;
            }
        } else {
            let n = std::fs::copy(entry.path(), &to)
                .with_context(|| format!("copying {}", entry.path().display()))?;
            on_bytes(n);
        }
    }
    Ok(())
}

/// Whether `dir` (a save folder) holds a file anywhere below it. A missing
/// folder holds none. Blocking.
pub(super) fn holds_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| match e.file_type() {
        Ok(t) if t.is_dir() => holds_files(&e.path()),
        Ok(_) => true,
        Err(_) => false,
    })
}
