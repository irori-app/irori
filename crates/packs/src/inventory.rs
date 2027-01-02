//! One immutable, ID-sorted view of installed packs per revision. The
//! inventory owns only metadata. No image decode, file handles or polling.

use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};

use anyhow::Result;

use crate::{DiscoveredAssets, InstalledPack, PacksService};

#[derive(Debug, Default)]
pub(crate) struct InventoryCache {
    revision: AtomicU64,
    pub(crate) preview_generation: AtomicU64,
    pub(crate) option_generation: AtomicU64,
    current: Mutex<Option<Arc<PackInventory>>>,
}

#[derive(Debug)]
pub struct PackInventory {
    revision: u64,
    entries: Vec<InstalledPack>,
    assets: Vec<OnceLock<DiscoveredAssets>>,
    palettes: Vec<crate::composition::external::Cache>,
}

impl PackInventory {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn entries(&self) -> &[InstalledPack] {
        &self.entries
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.entries
            .binary_search_by(|p| p.manifest.id.as_str().cmp(id))
            .ok()
    }

    pub fn get(&self, id: &str) -> Option<&InstalledPack> {
        self.index(id).map(|i| &self.entries[i])
    }

    /// Worker-only palette for a v1 swatch or a selected slot. The installed
    /// manifest and its target flags stay unchanged.
    pub fn external_seed(&self, id: &str, surface: crate::PackTarget) -> Option<&crate::ThemeSeed> {
        let i = self.index(id)?;
        self.palettes[i].get(&self.entries[i], surface)
    }

    /// Worker threads only. Cache file names on first demand for this ID.
    pub fn assets(&self, id: &str) -> Option<&DiscoveredAssets> {
        let i = self.index(id)?;
        Some(self.assets[i].get_or_init(|| {
            DiscoveredAssets::discover_dir(&self.entries[i].dir).unwrap_or_default()
        }))
    }
}

impl PacksService {
    /// Cheap change signal, including for the UI. Never waits for disk I/O.
    pub fn inventory_revision(&self) -> u64 {
        self.inventory.revision.load(Ordering::Acquire)
    }

    /// Signal an explicit reload or a successful external edit. The next
    /// worker coalesces all pending invalidations into a single scan.
    pub fn invalidate_inventory(&self) {
        self.inventory.revision.fetch_add(1, Ordering::AcqRel);
    }

    /// Worker threads only. Concurrent readers share the initial scan. A
    /// caller holding an older snapshot can still finish rendering it safely.
    pub fn inventory(&self) -> Arc<PackInventory> {
        let mut current = self
            .inventory
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        loop {
            let revision = self.inventory_revision();
            if let Some(view) = &*current
                && view.revision == revision
            {
                return Arc::clone(view);
            }
            let entries = self.list_installed();
            if self.inventory_revision() != revision {
                continue;
            }
            let assets = (0..entries.len()).map(|_| OnceLock::new()).collect();
            let next = Arc::new(PackInventory {
                revision,
                palettes: (0..entries.len()).map(|_| Default::default()).collect(),
                entries,
                assets,
            });
            *current = Some(Arc::clone(&next));
            return next;
        }
    }

    /// Worker-only. Hold the same guard as removal and upgrades for the
    /// short profile write. A replaced package requires a fresh review.
    pub(crate) fn with_current_entry<T>(
        &self,
        revision: u64,
        id: &str,
        write: impl FnOnce(&InstalledPack) -> Result<T>,
    ) -> Result<T> {
        let current = self
            .inventory
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(entry) = current
            .as_ref()
            .filter(|v| v.revision == revision && self.inventory_revision() == revision)
            .and_then(|v| v.get(id))
        else {
            anyhow::bail!("options: installed package changed")
        };
        write(entry)
    }

    /// Serialize disk mutations with inventory construction. Publish a new
    /// revision only after the final directory is visible.
    pub(crate) fn update_inventory<T>(&self, write: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut current = self
            .inventory
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let value = write()?;
        *current = None;
        self.invalidate_inventory();
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::{LocalReview, review_local_source};
    use std::fs;

    #[test]
    fn concurrent_readers_share_a_scan_and_refresh_only_on_a_new_revision() {
        let temp = tempfile::tempdir().unwrap();
        let service = PacksService::new(temp.path().join("packs"));
        let root = service.packs_root();
        for n in (0..100).rev() {
            let id = format!("example.pack{n:03}");
            let dir = root.join(&id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("manifest.json"), format!(r#"{{"manifest_version":1,"name":"Pack","id":"{id}","version":"1.0","targets":["desktop"]}}"#)).unwrap();
        }
        let readers = (0..8)
            .map(|_| {
                let sibling = service.clone();
                std::thread::spawn(move || sibling.inventory())
            })
            .collect::<Vec<_>>();
        let view = service.inventory();
        for reader in readers {
            assert!(Arc::ptr_eq(&view, &reader.join().unwrap()));
        }
        for n in 0..100 {
            let key = format!("example.pack{n:03}");
            assert_eq!(view.get(&key), view.entries().get(n));
        }
        assert!(view.assets.iter().all(|slot| slot.get().is_none()));
        assert!(view.assets("example.pack002").is_some());
        assert_eq!(
            view.assets
                .iter()
                .filter(|slot| slot.get().is_some())
                .count(),
            1
        );
        fs::remove_file(root.join("example.pack007/manifest.json")).unwrap();
        assert!(service.inventory().get("example.pack007").is_some());
        service.invalidate_inventory();
        let next = service.inventory();
        assert_ne!(next.revision(), view.revision());
        assert!(next.get("example.pack007").is_none());
        assert_eq!(view.entries().len(), 100);
    }

    #[test]
    fn successful_install_and_removal_each_publish_once_and_conflicts_publish_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let service = PacksService::new(temp.path().join("packs"));
        let theme = temp.path().join("tv.json");
        fs::write(
            &theme,
            r#"{"format":"irori-bigpicture-theme","version":1,"name":"TV"}"#,
        )
        .unwrap();
        let LocalReview::Pack(pack) = review_local_source(&theme).unwrap() else {
            panic!()
        };
        assert!(service.inventory().entries().is_empty());
        let installed = pack.install(&service.clone()).unwrap();
        let view = service.inventory();
        assert_eq!(view.revision(), 1);
        assert_eq!(view.get(&installed.manifest.id), Some(&installed));
        assert!(pack.install(&service).is_err());
        assert!(Arc::ptr_eq(&view, &service.inventory()));
        service.uninstall(&installed.manifest.id).unwrap();
        assert!(service.inventory().entries().is_empty());
        assert_eq!(service.inventory_revision(), 2);
    }
}
