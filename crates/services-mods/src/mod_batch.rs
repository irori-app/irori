//! Headless sequential queue for installing multiple local mod archives and
//! standalone recompilation packages, shared by the Game Page Mods tab and
//! Game Settings Mods quick panel.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

/// Format a download count compactly for mod store cards (`12.4K`, `1.2M`).
pub fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Localization key for a [`irori_mods::DeployMethod`] badge/label.
pub fn deploy_method_key(method: irori_mods::DeployMethod) -> &'static str {
    match method {
        irori_mods::DeployMethod::Auto => "ui.mod_deploy.auto",
        irori_mods::DeployMethod::Vfs => "ui.mod_deploy.vfs",
        irori_mods::DeployMethod::Hardlinks => "ui.mod_deploy.hardlinks",
        irori_mods::DeployMethod::Symlinks => "ui.mod_deploy.symlinks",
    }
}

/// Whether `path` has a supported local mod archive or recompilation package
/// extension listed in [`irori_mods::archive::EXTENSIONS`].
pub fn is_archive_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            irori_mods::archive::EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

/// Final summary produced once an [`ArchiveBatch`] finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveBatchSummary {
    pub total: usize,
    pub installed: usize,
    pub failed: Vec<(String, String)>,
    pub skipped_fomod: usize,
}

/// Sequential local archive installation queue with FOMOD pause/resume support.
#[derive(Debug)]
pub struct ArchiveBatch {
    pending: VecDeque<PathBuf>,
    total: usize,
    processed: usize,
    current: Option<String>,
    waiting_fomod: bool,
    fomod_installed: bool,
    installed: usize,
    failed: Vec<(String, String)>,
    skipped_fomod: usize,
}

impl ArchiveBatch {
    /// Create a queue from `paths`, returning `None` when empty.
    pub fn new(paths: Vec<PathBuf>) -> Option<Self> {
        if paths.is_empty() {
            return None;
        }
        let total = paths.len();
        Some(Self {
            pending: paths.into(),
            total,
            processed: 0,
            current: None,
            waiting_fomod: false,
            fomod_installed: false,
            installed: 0,
            failed: Vec::new(),
            skipped_fomod: 0,
        })
    }

    /// Total archives queued initially.
    pub fn total(&self) -> usize {
        self.total
    }

    /// 1-based index of the archive currently being installed.
    pub fn step(&self) -> usize {
        (self.processed + usize::from(self.current.is_some())).min(self.total)
    }

    /// Pop the next archive and its display file name, or `None` when paused or done.
    pub fn pop_next(&mut self) -> Option<(PathBuf, String)> {
        if self.current.is_some() || self.waiting_fomod {
            return None;
        }
        let path = self.pending.pop_front()?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.current = Some(name.clone());
        Some((path, name))
    }

    pub fn record_ok(&mut self) {
        if self.current.take().is_some() {
            self.installed += 1;
            self.processed += 1;
        }
    }

    pub fn record_err(&mut self, error: String) {
        if let Some(name) = self.current.take() {
            self.failed.push((name, error));
            self.processed += 1;
        }
    }

    pub fn pause_fomod(&mut self) {
        self.waiting_fomod = true;
        self.fomod_installed = false;
    }

    pub fn mark_fomod_installed(&mut self) {
        self.fomod_installed = true;
    }

    pub fn resume_fomod(&mut self) {
        if !self.waiting_fomod {
            return;
        }
        self.waiting_fomod = false;
        self.current = None;
        self.processed += 1;
        if self.fomod_installed {
            self.installed += 1;
        } else {
            self.skipped_fomod += 1;
        }
        self.fomod_installed = false;
    }

    pub fn is_waiting_fomod(&self) -> bool {
        self.waiting_fomod
    }

    pub fn is_done(&self) -> bool {
        self.current.is_none() && !self.waiting_fomod && self.pending.is_empty()
    }

    pub fn finish(self) -> ArchiveBatchSummary {
        ArchiveBatchSummary {
            total: self.total,
            installed: self.installed,
            failed: self.failed,
            skipped_fomod: self.skipped_fomod,
        }
    }
}

/// Pure headless multi-selection state for an installed-mods list, shared by
/// `Stores > Mods > Installed` and `Game Page > Mods`.
#[derive(Debug, Default, Clone)]
pub struct InstalledSelection {
    active: bool,
    ids: HashSet<String>,
    anchor: Option<String>,
}

impl InstalledSelection {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn start(&mut self) {
        self.active = true;
    }

    pub fn end(&mut self) {
        self.active = false;
        self.ids.clear();
        self.anchor = None;
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    pub fn toggle(&mut self, id: &str) {
        self.active = true;
        if !self.ids.remove(id) {
            self.ids.insert(id.to_string());
        }
        self.anchor = Some(id.to_string());
    }

    pub fn extend_to(&mut self, id: &str, ordered_ids: &[&str]) {
        self.active = true;
        let Some(target_ix) = ordered_ids.iter().position(|&e| e == id) else {
            return;
        };
        let Some(anchor_ix) = self
            .anchor
            .as_deref()
            .and_then(|a| ordered_ids.iter().position(|&e| e == a))
        else {
            self.toggle(id);
            return;
        };
        let (lo, hi) = if anchor_ix <= target_ix {
            (anchor_ix, target_ix)
        } else {
            (target_ix, anchor_ix)
        };
        if let Some(slice) = ordered_ids.get(lo..=hi) {
            for &entry_id in slice {
                self.ids.insert(entry_id.to_string());
            }
        }
    }

    pub fn select_all(&mut self, ordered_ids: &[&str]) {
        self.active = true;
        for &id in ordered_ids {
            self.ids.insert(id.to_string());
        }
        self.anchor = ordered_ids.last().map(|s| (*s).to_string());
    }

    pub fn prune(&mut self, existing_ids: &HashSet<&str>) {
        self.ids.retain(|id| existing_ids.contains(id.as_str()));
        if let Some(anchor) = &self.anchor
            && !existing_ids.contains(anchor.as_str())
        {
            self.anchor = None;
        }
    }

    pub fn selected_ids_in_order(&self, ordered_ids: &[&str]) -> Vec<String> {
        ordered_ids
            .iter()
            .filter(|&&id| self.ids.contains(id))
            .map(|&id| id.to_string())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_archive_extensions() {
        for ext in irori_mods::archive::EXTENSIONS {
            let lower = format!("/tmp/mod.{ext}");
            let upper = format!("/tmp/mod.{}", ext.to_ascii_uppercase());
            assert!(is_archive_path(Path::new(&lower)), "expected .{ext}");
            assert!(is_archive_path(Path::new(&upper)), "expected upper .{ext}");
        }
        assert!(is_archive_path(Path::new("/tmp/a.zip")));
        assert!(is_archive_path(Path::new("/tmp/b.7Z")));
        assert!(is_archive_path(Path::new("/tmp/c.Rar")));
        assert!(is_archive_path(Path::new("/tmp/d.nrm")));
        assert!(is_archive_path(Path::new("/tmp/e.OTR")));
        assert!(is_archive_path(Path::new("/tmp/f.o2r")));
        assert!(!is_archive_path(Path::new("/tmp/readme.txt")));
        assert!(!is_archive_path(Path::new("/tmp/game.exe")));
        assert!(!is_archive_path(Path::new("/tmp/noext")));
    }

    #[test]
    fn batch_handles_success_failure_and_fomod_install_or_cancel() {
        assert!(ArchiveBatch::new(Vec::new()).is_none());
        let mut q = ArchiveBatch::new(vec![
            PathBuf::from("/mods/one.zip"),
            PathBuf::from("/mods/two.7z"),
            PathBuf::from("/mods/three.rar"),
            PathBuf::from("/mods/four.zip"),
        ])
        .unwrap();

        let (_, name) = q.pop_next().unwrap();
        assert_eq!(name, "one.zip");
        assert_eq!(q.step(), 1);
        q.record_ok();

        let (_, name) = q.pop_next().unwrap();
        assert_eq!(name, "two.7z");
        q.pause_fomod();
        assert!(q.is_waiting_fomod());
        assert!(q.pop_next().is_none());
        q.mark_fomod_installed();
        q.resume_fomod();

        let (_, name) = q.pop_next().unwrap();
        assert_eq!(name, "three.rar");
        q.pause_fomod();
        q.resume_fomod(); // cancelled FOMOD

        let (_, name) = q.pop_next().unwrap();
        assert_eq!(name, "four.zip");
        q.record_err("corrupt archive".into());

        assert!(q.is_done());
        let summary = q.finish();
        assert_eq!(summary.total, 4);
        assert_eq!(summary.installed, 2);
        assert_eq!(summary.skipped_fomod, 1);
        assert_eq!(
            summary.failed,
            vec![("four.zip".into(), "corrupt archive".into())]
        );
    }
}
