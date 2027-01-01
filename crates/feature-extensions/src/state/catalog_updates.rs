//! Update filtering never touches the filesystem or executes an extension.
use super::*;
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub(super) struct Updates {
    only: bool,
    installed: Vec<InstalledAddonRef>,
    entries: Vec<Release>,
    available: usize,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Release {
    Absent,
    Current,
    Newer(usize),
}

impl CatalogState {
    pub(crate) fn index_installed(&mut self, installed: &[InstalledAddonRef]) {
        self.revocations = evaluate_revocations(installed, &self.catalog_revocations).matches;
        let versions: HashMap<_, _> = installed
            .iter()
            .enumerate()
            .map(|(i, a)| ((a.kind, a.id.as_str()), i))
            .collect();
        self.updates.available = 0;
        self.updates.entries.clear();
        self.updates.entries.reserve(self.entries.len());
        for item in &self.entries {
            let e = &item.entry;
            let release = match versions.get(&(e.kind, e.id.as_str())) {
                None => Release::Absent,
                Some(&i)
                    if e.is_update_for(&installed[i]) && !self.is_entry_critically_revoked(e) =>
                {
                    self.updates.available += 1;
                    Release::Newer(i)
                }
                Some(_) => Release::Current,
            };
            self.updates.entries.push(release);
        }
        self.data_revision = self.data_revision.wrapping_add(1);
        self.updates.installed = installed.to_vec();
    }

    pub(crate) fn sync_installed(&mut self, installed: &[InstalledAddonRef]) -> bool {
        if self.updates.installed == installed {
            return false;
        }
        self.index_installed(installed);
        true
    }

    pub(crate) fn show_updates(&mut self, only: bool) {
        if self.updates.only != only {
            self.updates.only = only;
            self.data_revision = self.data_revision.wrapping_add(1);
        }
    }

    pub(crate) fn updates_only(&self) -> bool {
        self.updates.only
    }
    pub(crate) fn update_from(&self, i: usize) -> Option<&str> {
        let Release::Newer(local) = *self.updates.entries.get(i)? else {
            return None;
        };
        Some(&self.updates.installed[local].version)
    }
    pub(crate) fn release(&self, i: usize) -> Release {
        self.updates
            .entries
            .get(i)
            .copied()
            .unwrap_or(Release::Absent)
    }
    pub(crate) fn update_count(&self) -> usize {
        self.updates.available
    }
    pub(crate) fn no_updates(&self) -> bool {
        self.updates.available == 0
    }

    fn in_section(&self, i: usize) -> bool {
        !self.updates.only || self.update_from(i).is_some()
    }

    /// Return entries matching the active target filter and search query,
    /// sorted according to `self.sort`.
    pub fn visible_entries(&self) -> Vec<&CatalogEntryWithMetrics> {
        self.visible_entries_for_locale("en")
    }

    /// Return entry indices matching the active target filter and search query
    /// for `locale`, sorted according to `self.sort`.
    pub fn visible_indices_for_locale(&self, locale: &str) -> Vec<usize> {
        let query = self.query.trim().to_ascii_lowercase();
        let need_lower = !matches!(self.sort, CatalogSort::Featured);
        let mut filtered: Vec<(usize, &CatalogEntryWithMetrics, String)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(i, item)| self.in_section(*i) && self.target.matches_entry(&item.entry))
            .filter(|(_, item)| matches_query(&item.entry, &query, locale))
            .map(|(i, item)| {
                let lower = if need_lower {
                    item.entry.name.to_ascii_lowercase()
                } else {
                    String::new()
                };
                (i, item, lower)
            })
            .collect();

        match self.sort {
            CatalogSort::Featured => {}
            CatalogSort::Downloads => {
                filtered.sort_by(|(ia, a, la), (ib, b, lb)| {
                    b.metrics
                        .downloads
                        .cmp(&a.metrics.downloads)
                        .then_with(|| b.metrics.upvotes.cmp(&a.metrics.upvotes))
                        .then_with(|| la.cmp(lb))
                        .then_with(|| ia.cmp(ib))
                });
            }
            CatalogSort::Upvotes => {
                filtered.sort_by(|(ia, a, la), (ib, b, lb)| {
                    b.metrics
                        .upvotes
                        .cmp(&a.metrics.upvotes)
                        .then_with(|| b.metrics.downloads.cmp(&a.metrics.downloads))
                        .then_with(|| la.cmp(lb))
                        .then_with(|| ia.cmp(ib))
                });
            }
            CatalogSort::Name => {
                filtered.sort_by(|(ia, a, la), (ib, b, lb)| {
                    la.cmp(lb)
                        .then_with(|| a.entry.id.cmp(&b.entry.id))
                        .then_with(|| ia.cmp(ib))
                });
            }
        }

        filtered.into_iter().map(|(i, _, _)| i).collect()
    }

    /// Like [`Self::visible_entries`], also matching localized `l10n` names and
    /// descriptions for `locale`.
    pub fn visible_entries_for_locale(&self, locale: &str) -> Vec<&CatalogEntryWithMetrics> {
        self.visible_indices_for_locale(locale)
            .into_iter()
            .filter_map(|i| self.entries.get(i))
            .collect()
    }

    /// Count catalog entries for every [`CatalogTargetFilter`] in a single pass
    /// (ignoring the search query).
    pub fn count_all_filters(&self) -> [usize; CatalogTargetFilter::ALL.len()] {
        let mut counts = [0usize; CatalogTargetFilter::ALL.len()];
        for (index, item) in self.entries.iter().enumerate() {
            if !self.in_section(index) {
                continue;
            }
            for (slot, filter) in counts.iter_mut().zip(CatalogTargetFilter::ALL) {
                if filter.matches_entry(&item.entry) {
                    *slot += 1;
                }
            }
        }
        counts
    }

    /// Count catalog entries matching `filter` (ignoring the search query).
    pub fn count_for_filter(&self, filter: CatalogTargetFilter) -> usize {
        self.entries
            .iter()
            .enumerate()
            .filter(|(i, item)| self.in_section(*i) && filter.matches_entry(&item.entry))
            .count()
    }
}
