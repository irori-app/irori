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
mod tests {
    use super::*;
    #[test]
    fn moving_links_preserves_order_and_rejects_unknown_or_duplicate_routes() {
        let mut links = TitleLinks::default();
        for link in NavLink::ALL {
            links = links.place(link, Some(TitleZone::Right), None);
        }
        links = links
            .place(Stores, None, None)
            .place(Stores, Some(TitleZone::Right), None);
        let data = serde_json::to_string(&links).unwrap();
        assert_eq!(
            data,
            r#"["library","downloads","stats","settings","stores"]"#
        );
        assert_eq!(serde_json::from_str::<TitleLinks>(&data).unwrap(), links);
        for bad in [r#"["stores","stores"]"#, r#"["custom"]"#] {
            assert!(serde_json::from_str::<TitleLinks>(bad).is_err());
        }
    }

    #[test]
    fn a_full_bar_can_move_search_without_losing_a_destination() {
        let links = NavLink::ALL
            .into_iter()
            .fold(TitleLinks::default(), |bar, link| {
                bar.place(link, Some(TitleZone::Right), None)
            })
            .place(Search, Some(TitleZone::Left), None);
        let moved = links.place(Search, Some(TitleZone::Right), Some(Stores));
        assert_eq!(
            moved.in_zone(TitleZone::Right).collect::<Vec<_>>(),
            [Library, Downloads, Search, Stores, Stats, Settings]
        );
    }

    #[test]
    fn mixed_zones_roundtrip_and_reorder() {
        use TitleZone::*;
        let links = TitleLinks::default()
            .place(Stores, Some(Right), None)
            .place(Search, Some(Center), None)
            .place(Downloads, Some(Left), None)
            .place(Stores, Some(Left), Some(Downloads));
        assert_eq!(links.in_zone(Left).collect::<Vec<_>>(), [Stores, Downloads]);
        assert_eq!(links.zone(Search), Some(Center));
        assert_eq!(links.in_zone(Right).next(), None);
        assert_eq!(
            serde_json::from_value::<TitleLinks>(serde_json::to_value(links).unwrap()).unwrap(),
            links
        );
        let moved = links.place(Stores, Some(Left), None);
        assert_eq!(moved.in_zone(Left).collect::<Vec<_>>(), [Downloads, Stores]);
        for bad in [
            r#"["stores",{"link":"stores","zone":"left"}]"#,
            r#"[{"link":"search","zone":"side"}]"#,
        ] {
            assert!(serde_json::from_str::<TitleLinks>(bad).is_err());
        }
    }
}
