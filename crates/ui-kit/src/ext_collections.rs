//! Backend-free data types shared across `irori-ui`, `irori-extensions-ui`,
//! `irori-library`, and `irori-bigpicture` for extension collections and slots.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AnyElement, AnyView, App, Entity, SharedString, Window};

pub type PackHintsFn = fn(&App, bool) -> AnyElement;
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

/// Declarative `sidebar_page` entry contributed by an enabled extension.
#[derive(Clone)]
pub struct AddonSidebarEntry {
    pub ext_id: String,
    pub title: SharedString,
    pub render_page: RenderSidebarPageFn,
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
}

impl ExtCollection {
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
