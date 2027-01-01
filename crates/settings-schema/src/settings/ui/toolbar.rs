use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};
/// One tab in the library's top strip: a built-in preset or a dynamic
/// collection (smart category). `View(u64)` is kept deserializable so legacy
/// `library-views.json` files continue to load cleanly for the command palette.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum TabKey {
    All,
    Installed,
    Favorites,
    Emulated,
    RecentlyAdded,
    View(u64),
    Collection(String),
    ManualCollection(String),
}

impl TabKey {
    /// Whether this tab is one of the built-in library presets.
    pub fn is_preset(&self) -> bool {
        matches!(
            self,
            TabKey::All
                | TabKey::Installed
                | TabKey::Favorites
                | TabKey::Emulated
                | TabKey::RecentlyAdded
        )
    }

    /// Canonical JSON map key for per-tab visualization preferences.
    pub fn storage_key(&self) -> String {
        match self {
            TabKey::All => "all".into(),
            TabKey::Installed => "installed".into(),
            TabKey::Favorites => "favorites".into(),
            TabKey::Emulated => "emulated".into(),
            TabKey::RecentlyAdded => "recentlyAdded".into(),
            TabKey::View(id) => format!("view:{id}"),
            TabKey::Collection(id) => format!("collection:{id}"),
            TabKey::ManualCollection(name) => format!("manual:{name}"),
        }
    }
}

impl TabKey {
    pub fn resolve(order: &[Self], collections: &[Self], include_emulated: bool) -> Vec<Self> {
        let mut valid: BTreeSet<TabKey> = [
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::RecentlyAdded,
        ]
        .into_iter()
        .collect();
        if include_emulated {
            valid.insert(TabKey::Emulated);
        }
        for key in collections {
            valid.insert(key.clone());
        }

        let mut out = Vec::with_capacity(valid.len());
        let mut seen = BTreeSet::new();
        for key in order {
            if valid.contains(key) && seen.insert(key.clone()) {
                out.push(key.clone());
            }
        }
        for preset in [
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::RecentlyAdded,
        ] {
            if seen.insert(preset.clone()) {
                out.push(preset);
            }
        }
        for key in collections {
            if seen.insert(key.clone()) {
                if let Some(fav_ix) = out.iter().position(|t| *t == TabKey::Favorites) {
                    let mut insert_at = fav_ix + 1;
                    while matches!(
                        out.get(insert_at),
                        Some(TabKey::Collection(_) | TabKey::ManualCollection(_))
                    ) {
                        insert_at += 1;
                    }
                    out.insert(insert_at, key.clone());
                } else {
                    out.push(key.clone());
                }
            }
        }
        if include_emulated && seen.insert(TabKey::Emulated) {
            if let Some(recent_ix) = out.iter().position(|t| *t == TabKey::RecentlyAdded) {
                out.insert(recent_ix, TabKey::Emulated);
            } else {
                out.push(TabKey::Emulated);
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryControl {
    Tab(TabKey),
    Filters,
    Account,
    Search,
    Shuffle,
    View,
    Home,
    Widgets,
    Refresh,
    Add,
    Downloads,
    Settings,
    Selection,
    Clock,
}

/// Quarter-rem increments. Missing dimensions retain the native intrinsic size.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub key: LibraryControl,
    pub row: u8,
    pub width: Option<u8>,
    pub height: Option<u8>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub caption: Option<bool>,
}

impl Placement {
    pub fn new(key: LibraryControl) -> Self {
        Self {
            hidden: matches!(
                key,
                LibraryControl::Downloads
                    | LibraryControl::Settings
                    | LibraryControl::Selection
                    | LibraryControl::Clock
            ),
            caption: None,
            key,
            row: 0,
            width: None,
            height: None,
        }
    }
    pub fn show_text(&self) -> bool {
        self.caption.unwrap_or(matches!(
            self.key,
            LibraryControl::Tab(_)
                | LibraryControl::View
                | LibraryControl::Account
                | LibraryControl::Add
                | LibraryControl::Selection
                | LibraryControl::Clock
        ))
    }
    pub fn min_width(&self) -> u8 {
        match self.key {
            LibraryControl::Tab(_) if !self.show_text() => 8,
            LibraryControl::Tab(_) => 28,
            LibraryControl::Selection => 32,
            LibraryControl::Clock => 16,
            LibraryControl::Account | LibraryControl::View => 32,
            LibraryControl::Add => 24,
            _ => 6,
        }
    }
    pub fn width_rem(&self) -> Option<f32> {
        self.width
            .map(|v| f32::from(v.clamp(self.min_width(), 96)) / 4.)
    }
    pub fn height_rem(&self) -> Option<f32> {
        self.height.map(|v| f32::from(v.clamp(6, 20)) / 4.)
    }
    pub fn resize(&mut self, horizontal: bool, delta: i8) {
        if horizontal {
            let base = match self.key {
                LibraryControl::Tab(_) => 40,
                LibraryControl::View | LibraryControl::Account => 36,
                LibraryControl::Add => 28,
                _ => 8,
            };
            self.width = Some(
                self.width
                    .unwrap_or(base)
                    .saturating_add_signed(delta)
                    .clamp(self.min_width(), 96),
            );
        } else {
            self.height = Some(
                self.height
                    .unwrap_or(7)
                    .saturating_add_signed(delta)
                    .clamp(6, 20),
            );
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LibraryToolbar(pub Arc<Vec<Placement>>);
impl LibraryToolbar {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get(&self, key: &LibraryControl) -> Option<&Placement> {
        self.0.iter().find(|p| &p.key == key)
    }
    /// Preserve native order for new controls. Hidden or unavailable controls
    /// never generate phantom buttons. Keep only the first saved occurrence.
    pub fn arrange<T>(&self, items: Vec<(LibraryControl, T)>) -> Vec<(Placement, T)> {
        let mut slots = std::collections::HashMap::new();
        for (i, p) in self.0.iter().enumerate() {
            slots.entry(&p.key).or_insert((i, p));
        }
        let mut out = items
            .into_iter()
            .map(|(key, item)| {
                let (rank, mut p) = slots.get(&key).map_or_else(
                    || (usize::MAX, Placement::new(key)),
                    |(i, p)| (*i, (*p).clone()),
                );
                p.row = p.row.min(2);
                (rank, p, item)
            })
            .collect::<Vec<_>>();
        out.sort_by_key(|(rank, p, _)| (p.row, *rank));
        out.into_iter().map(|(_, p, v)| (p, v)).collect()
    }
    pub fn move_to(items: &mut Vec<Placement>, from: usize, to: usize) {
        if from != to && from < items.len() && to < items.len() {
            let row = items[to].row;
            let mut p = items.remove(from);
            p.row = row;
            items.insert(to, p);
        }
    }
}

impl LibraryToolbar {
    pub fn visible_tabs(&self, tabs: Vec<TabKey>) -> Vec<TabKey> {
        if self.is_empty() {
            return tabs;
        }
        let items = tabs
            .into_iter()
            .map(|k| (LibraryControl::Tab(k.clone()), k))
            .collect();
        self.arrange(items)
            .into_iter()
            .filter_map(|(p, k)| (!p.hidden).then_some(k))
            .collect()
    }
    pub fn move_tab(&self, from: &TabKey, to: &TabKey) -> Option<Self> {
        if self.is_empty() || from == to {
            return None;
        }
        let mut result = self.clone();
        let slots = Arc::make_mut(&mut result.0);
        for key in [from, to] {
            let id = LibraryControl::Tab(key.clone());
            if !slots.iter().any(|p| p.key == id) {
                slots.push(Placement::new(id));
            }
        }
        let index = |key: &TabKey| {
            slots
                .iter()
                .position(|p| matches!(&p.key,LibraryControl::Tab(k) if k==key))
        };
        let (a, b) = (index(from)?, index(to)?);
        Self::move_to(slots, a, b);
        Some(result)
    }
}

#[cfg(test)]
#[path = "toolbar_tests.rs"]
mod tests;
