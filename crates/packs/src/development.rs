//! File observation lives for exactly one developer preview. A late edit
//! cannot replace a newer session, even if it points to the same directory.
use crate::{PacksService, PreviewMode, composition::PreviewStamp, trial};
use anyhow::{Context as _, Result, bail};
use irori_core_io::fs_watch::WatchGuard;
use std::{path::Path, sync::atomic::Ordering};

impl PacksService {
    /// Install an already registered OS subscription on the loading worker.
    pub fn attach_dev_watch(&self, expected: PreviewStamp, watch: WatchGuard) -> bool {
        let Ok(mode) = self.preview.read() else {
            return false;
        };
        if !matches!(*mode, PreviewMode::DevWatch(_)) || !self.dev_generation_matches(expected) {
            return false;
        }
        let Ok(mut current) = self.dev_subscription.lock() else {
            return false;
        };
        *current = Some(watch);
        true
    }

    fn dev_generation_matches(&self, expected: PreviewStamp) -> bool {
        expected == PreviewStamp::Dev(self.inventory.preview_generation.load(Ordering::Acquire))
    }

    pub(super) fn detach_dev_watch(&self) {
        if let Ok(mut current) = self.dev_subscription.lock() {
            drop(current.take());
        }
    }

    /// No preview lock or write transaction while checking user files.
    /// None means the current subscription has been superseded.
    pub fn reload_dev_watch(
        &self,
        dir: &Path,
        expected: PreviewStamp,
    ) -> Result<Option<PreviewStamp>> {
        if self.preview_stamp() != expected || !matches!(expected, PreviewStamp::Dev(_)) {
            return Ok(None);
        }
        let next = trial::load_dev_watch_dir(dir)?;
        let mut diagnostics = Vec::new();
        crate::validate::check_contents(dir, &next.manifest, &next.discovered, &mut diagnostics);
        if let Some(error) = diagnostics.iter().find(|d| {
            d.severity == crate::DiagnosticSeverity::Error
                || d.code == "scenes" && d.field_path.ends_with(".cards")
        }) {
            bail!("{} {}: {}", error.code, error.field_path, error.message);
        }
        let mut guard = self
            .preview
            .write()
            .ok()
            .context("pack preview unavailable")?;
        let PreviewMode::DevWatch(dev) = &mut *guard else {
            return Ok(None);
        };
        if dev.dir != dir || !self.dev_generation_matches(expected) {
            return Ok(None);
        }
        **dev = next;
        let revision = self
            .inventory
            .preview_generation
            .fetch_add(1, Ordering::Release)
            .wrapping_add(1);
        Ok(Some(PreviewStamp::Dev(revision)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn development_edits_are_transactional_and_expire_with_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("sample");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("manifest.json");
        let draft = |title: &str| {
            format!(r#"{{"manifest_version":2,"name":"{title}","targets":["desktop"]}}"#)
        };
        fs::write(&file, draft("First")).unwrap();
        let svc = PacksService::new(tmp.path().join("packs"));
        svc.start_dev_watch(&dir).unwrap();
        let first = svc.preview_stamp();
        let inventory = svc.inventory_revision();
        fs::write(&file, "{").unwrap();
        assert!(svc.reload_dev_watch(&dir, first).is_err());
        assert_eq!(first, svc.preview_stamp());
        assert_eq!(
            svc.preview_mode().dev_watch().unwrap().manifest.name,
            "First"
        );
        fs::write(&file,r#"{"manifest_version":2,"name":"Bad","targets":["desktop"],"scenes":{"desktop.library":{"cards":{"version":1,"definitions":{},"bindings":{"list":{"use_id":"missing"}}}}}}"#).unwrap();
        let error = svc.reload_dev_watch(&dir, first).unwrap_err();
        assert!(format!("{error:#}").contains("cards"));
        assert_eq!(first, svc.preview_stamp());
        fs::write(&file, draft("Second")).unwrap();
        let second = svc.reload_dev_watch(&dir, first).unwrap().unwrap();
        assert_ne!(first, second);
        assert_eq!(
            svc.preview_mode().dev_watch().unwrap().manifest.name,
            "Second"
        );
        assert_eq!(inventory, svc.inventory_revision());
        assert!(svc.reload_dev_watch(&dir, first).unwrap().is_none());
        assert!(svc.stop_dev_watch());
        assert!(svc.reload_dev_watch(&dir, second).unwrap().is_none());
        svc.start_dev_watch(&dir).unwrap();
        assert!(svc.reload_dev_watch(&dir, second).unwrap().is_none());
    }

    #[test]
    fn development_watch_reloads_jsonc_and_rolls_back_on_error() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("jsonc-dev");
        fs::create_dir_all(dir.join("scenes")).unwrap();
        let scene_file = dir.join("scenes/home.jsonc");
        fs::write(
            &scene_file,
            r#"{
                // v2 scene
                "composition": {
                    "version": 2,
                    "root": { "id": "stage", "kind": "virtual_orbit" },
                },
            }"#,
        )
        .unwrap();
        fs::write(
            dir.join("manifest.jsonc"),
            r#"{
                "manifest_version": 2,
                "name": "JSONC Dev One",
                "targets": ["desktop"],
                "scenes": { "desktop.library": { "$include": "./scenes/home.jsonc" } },
            }"#,
        )
        .unwrap();

        let svc = PacksService::new(tmp.path().join("packs"));
        svc.start_dev_watch(&dir).unwrap();
        let first = svc.preview_stamp();
        assert_eq!(
            svc.preview_mode().dev_watch().unwrap().manifest.name,
            "JSONC Dev One"
        );

        // Broken included scene rolls back cleanly.
        fs::write(&scene_file, "{ broken").unwrap();
        assert!(svc.reload_dev_watch(&dir, first).is_err());
        assert_eq!(first, svc.preview_stamp());

        // Fixing included scene and updating manifest reloads cleanly.
        fs::write(
            &scene_file,
            r#"{
                "composition": {
                    "version": 2,
                    "root": { "id": "stage", "kind": "virtual_rail" },
                },
            }"#,
        )
        .unwrap();
        fs::write(
            dir.join("manifest.jsonc"),
            r#"{
                "manifest_version": 2,
                "name": "JSONC Dev Two",
                "targets": ["desktop"],
                "scenes": { "desktop.library": { "$include": "./scenes/home.jsonc" } },
            }"#,
        )
        .unwrap();
        let second = svc.reload_dev_watch(&dir, first).unwrap().unwrap();
        assert_ne!(first, second);
        assert_eq!(
            svc.preview_mode().dev_watch().unwrap().manifest.name,
            "JSONC Dev Two"
        );
    }
}
