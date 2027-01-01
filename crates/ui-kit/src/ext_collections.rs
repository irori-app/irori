//! Backend-free data types shared across `irori-ui`, `irori-extensions-ui`,
//! `irori-library`, and `irori-bigpicture` for extension collections and slots.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AnyElement, AnyView, App, Entity, SharedString, Window};

pub(crate) type PackHintsFn = fn(&App, bool) -> AnyElement;
pub type CustomizePackFn = fn(String, Option<PackHintsFn>, &mut Window, &mut App);
pub type InvalidateSoundPackFn = Arc<dyn Fn() + Send + Sync>;
pub type ClearTrialSentinelFn = Arc<dyn Fn() + Send + Sync>;
/// Renderer building a declarative `sidebar_page` view on demand.
pub type RenderSidebarPageFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyView>;
pub type PacksSettingsPanelFn = Arc<dyn Fn(&mut Window, &mut App) -> AnyView>;
pub type TrialBarViewFn = Arc<dyn Fn(&mut Window, &mut App) -> Option<AnyView>>;
pub type SidebarPagesFn = Arc<dyn Fn(&App) -> Vec<AddonSidebarEntry>>;
pub type BpExtensionShelvesFn = Arc<dyn Fn(&App) -> Vec<AddonBpShelf>>;
pub type BpPacksPanelFn = Arc<dyn Fn(&mut Window, &mut App) -> AnyView>;
pub type EnsureExtCollectionsFn = Arc<dyn Fn(&mut App) -> Entity<ExtCollectionsState>>;
pub type ExtCollectionsWithRevFn = Arc<dyn Fn(&App) -> (u64, Arc<Vec<ExtCollection>>)>;

/// Plugin pages inherit the enclosing shell. An untrusted slot cannot register
/// a structural template or replace a native destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotPolicy {
    Inherit,
}

/// Declarative `sidebar_page` entry contributed by an enabled extension.
#[derive(Clone)]
pub struct AddonSidebarEntry {
    pub policy: SlotPolicy,
    pub ext_id: String,
    pub title: SharedString,
    pub render_page: RenderSidebarPageFn,
}

/// Reject ambiguous identities before a page can be selected. The native and
/// extension namespaces stay separate, including when both IDs have the same text.
pub fn unique_pages(mut pages: Vec<AddonSidebarEntry>) -> Vec<AddonSidebarEntry> {
    if pages.is_empty() {
        return pages;
    }
    let mut seen = HashSet::new();
    let mut rejected = HashSet::new();
    for page in &pages {
        if page.ext_id.trim().is_empty() || !seen.insert(&page.ext_id) {
            rejected.insert(page.ext_id.clone());
        }
    }
    pages.retain(|page| match page.policy {
        SlotPolicy::Inherit => !rejected.contains(&page.ext_id),
    });
    pages
}

/// One ordered game reference returned by a `bigpicture_shelf` extension slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonBpShelfEntry {
    pub runner: String,
    pub app_name: String,
    pub subtitle: Option<String>,
}

/// Validated declarative Big Picture shelf contributed by an extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonBpShelf {
    pub extension_id: String,
    pub title: String,
    pub entries: Vec<AddonBpShelfEntry>,
}

/// One dynamic collection contributed by an enabled `collection.filter` extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtCollection {
    /// Canonical selection key (`"<ext_id>:<id>"`).
    pub key: String,
    pub ext_id: String,
    pub id: String,
    pub name: String,
    /// Validated game keys (`"<runner>:<app_name>"`).
    pub game_keys: HashSet<String>,
    pub thumbnails: Vec<String>,
    pub sort_only: bool,
    pub ranks: std::collections::HashMap<String, usize>,
    pub public: bool,
    pub value: Option<String>,
    pub values: std::collections::BTreeMap<String, String>,
    pub series: Vec<u16>,
    pub metric: Option<u32>,
    pub caption: Option<String>,
}

impl ExtCollection {
    /// Orders never filter the library. Multiple orders cancel one another.
    /// A ranked filter on its own still requests its original ordering.
    pub fn selection<'a>(
        active: impl Iterator<Item = &'a Self>,
        solo: bool,
    ) -> (Vec<&'a Self>, Option<&'a Self>) {
        let mut filters = Vec::new();
        let mut order = None;
        let mut conflict = false;
        for col in active {
            if col.sort_only {
                conflict |= order.replace(col).is_some();
            } else {
                filters.push(col);
            }
        }
        if conflict {
            order = None;
        } else if solo && let [only] = filters.as_slice() {
            order = Some(*only);
        }
        (filters, order.filter(|col| !col.ranks.is_empty()))
    }

    /// Unranked titles preserve their relative order at the end of a ranked selection.
    pub fn rank(&self, game: &str) -> usize {
        self.ranks.get(game).copied().unwrap_or(usize::MAX)
    }

    pub fn new(
        ext_id: impl Into<String>,
        id: impl Into<String>,
        name: impl Into<String>,
        game_keys: impl IntoIterator<Item = String>,
    ) -> Self {
        let ext_id = ext_id.into();
        let id = id.into();
        Self {
            key: ext_collection_key(&ext_id, &id),
            ext_id,
            id,
            name: name.into(),
            game_keys: game_keys.into_iter().collect(),
            thumbnails: Vec::new(),
            sort_only: false,
            ranks: Default::default(),
            public: false,
            value: None,
            values: Default::default(),
            series: Vec::new(),
            metric: None,
            caption: None,
        }
    }
}

/// Canonical selection key for an extension collection (`"<ext_id>:<id>"`).
pub fn ext_collection_key(ext_id: &str, id: &str) -> String {
    format!("{ext_id}:{id}")
}

/// Observable GPUI state holding the cached extension collections and their
/// monotonic revision counter.
#[derive(Default)]
pub struct ExtCollectionsState {
    pub collections: Arc<Vec<ExtCollection>>,
    pub revision: u64,
}

#[cfg(test)]
mod policy_tests {
    use super::*;

    #[test]
    fn ambiguous_dynamic_destinations_never_mount() {
        let pages = ["duplicate", "calendar", "", "duplicate"].map(|id| AddonSidebarEntry {
            ext_id: id.to_owned(),
            policy: SlotPolicy::Inherit,
            title: id.to_string().into(),
            render_page: Rc::new(|_, _| panic!("discovery must not render")),
        });
        let mounted = unique_pages(pages.into());
        assert_eq!(mounted.len(), 1);
        assert!(
            mounted
                .first()
                .is_some_and(|page| page.ext_id == "calendar")
        );
    }
}
