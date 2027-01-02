//! Portable desktop shortcuts. Only named native actions can appear in a pack.
use NavLink::*;
use serde::{Deserialize, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavLink {
    #[default]
    Library,
    Downloads,
    Stores,
    Stats,
    Settings,
    Search,
}
impl NavLink {
    /// Sidebar order. Search is a separate control supplied by the command palette.
    pub const ALL: [Self; 5] = [Library, Downloads, Stores, Stats, Settings];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleZone {
    Left,
    Center,
    Right,
}
impl TitleZone {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Entry {
    Legacy(NavLink),
    Positioned { link: NavLink, zone: TitleZone },
}

/// Keep a fixed upper bound in every scene style. Missing Search inherits widget settings.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<Entry>")]
pub struct TitleLinks([Option<(NavLink, TitleZone)>; NavLink::ALL.len() + 1]);

impl TitleLinks {
    pub fn zone(self, link: NavLink) -> Option<TitleZone> {
        self.0
            .into_iter()
            .flatten()
            .find(|(l, _)| *l == link)
            .map(|(_, z)| z)
    }
    pub fn contains(self, link: NavLink) -> bool {
        self.zone(link).is_some()
    }
    pub fn iter(self) -> impl Iterator<Item = NavLink> {
        self.0.into_iter().flatten().map(|(l, _)| l)
    }
    pub fn in_zone(self, zone: TitleZone) -> impl Iterator<Item = NavLink> {
        self.0
            .into_iter()
            .flatten()
            .filter_map(move |(l, z)| (z == zone).then_some(l))
    }
    /// Remove from the old position before inserting. A missing target returns
    /// a shortcut to the sidebar or restores the widget's default search placement.
    pub fn place(
        mut self,
        link: NavLink,
        target: Option<TitleZone>,
        before: Option<NavLink>,
    ) -> Self {
        if before == Some(link) {
            return self;
        }
        if let Some(index) = self
            .0
            .iter()
            .position(|v| v.is_some_and(|(l, _)| l == link))
        {
            self.0[index] = None;
            self.0[index..].rotate_left(1);
        }
        if let Some(zone) = target
            && let Some(index) = self
                .0
                .iter()
                .position(|v| v.is_none_or(|(l, z)| z > zone || (z == zone && Some(l) == before)))
        {
            self.0[index..].rotate_right(1);
            self.0[index] = Some((link, zone));
        }
        self
    }
}
impl Serialize for TitleLinks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().flatten().map(|&(link, zone)| {
            if zone == TitleZone::Right && link != Search {
                Entry::Legacy(link)
            } else {
                Entry::Positioned { link, zone }
            }
        }))
    }
}
impl TryFrom<Vec<Entry>> for TitleLinks {
    type Error = &'static str;
    fn try_from(entries: Vec<Entry>) -> Result<Self, Self::Error> {
        let mut links = Self::default();
        for entry in entries {
            let (link, zone) = match entry {
                Entry::Legacy(Search) => return Err("search needs a title zone"),
                Entry::Legacy(l) => (l, TitleZone::Right),
                Entry::Positioned { link, zone } => (link, zone),
            };
            if links.contains(link) {
                return Err("duplicate title bar link");
            }
            links = links.place(link, Some(zone), None);
        }
        Ok(links)
    }
}

#[cfg(test)]
#[path = "title_links_tests.rs"]
mod tests;
