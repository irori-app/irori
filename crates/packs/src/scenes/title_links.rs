//! Only built-in destinations are portable. Never store routes or account data.
use serde::{Deserialize, Serialize, Serializer};

use super::NavLink;
use NavLink::*;
impl NavLink {
    pub const ALL: [Self; 5] = [Library, Downloads, Stores, Stats, Settings];
}

/// Ordered, unique and inline because every scene node carries a Style.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<NavLink>")]
pub struct TitleLinks([Option<NavLink>; NavLink::ALL.len()]);
impl TitleLinks {
    pub fn iter(self) -> impl Iterator<Item = NavLink> {
        self.0.into_iter().flatten()
    }
    pub fn contains(self, link: NavLink) -> bool {
        self.0.contains(&Some(link))
    }
    pub fn toggle(mut self, link: NavLink) -> Self {
        if let Some(index) = self.0.iter().position(|v| *v == Some(link)) {
            self.0[index..].rotate_left(1);
            self.0[NavLink::ALL.len() - 1] = None;
        } else if let Some(slot) = self.0.iter_mut().find(|v| v.is_none()) {
            *slot = Some(link);
        }
        self
    }
}
impl Serialize for TitleLinks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}
impl TryFrom<Vec<NavLink>> for TitleLinks {
    type Error = &'static str;
    fn try_from(links: Vec<NavLink>) -> Result<Self, Self::Error> {
        let mut result = Self::default();
        for link in links {
            if result.contains(link) {
                return Err("duplicate title bar link");
            }
            result = result.toggle(link);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_links_preserves_order_and_rejects_unknown_or_duplicate_routes() {
        let mut links = TitleLinks::default();
        for link in NavLink::ALL {
            links = links.toggle(link);
        }
        links = links.toggle(NavLink::Stores).toggle(NavLink::Stores);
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
}
