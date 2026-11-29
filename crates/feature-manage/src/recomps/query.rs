//! Pure filtering, multi-term search, sorting, and per-render status snapshot
//! helpers for the `Stores -> Recomp` storefront.

use std::collections::{HashMap, HashSet};

use gpui_kit::App;
use irori_core::Runner;
use irori_recomp_api::CatalogEntry;
use irori_ui::models;

use super::{CardStatus, DisplayGroup, RecompSort, is_native_on_host, recomp_store};

/// Per-render in-memory snapshot of installed ports, active downloads, and
/// ports still waiting for BYOD ROM setup. Captured once per render pass so
/// filtering and cards avoid repeated library/store scans.
#[derive(Debug, Default)]
pub(crate) struct StoreSnapshot {
    pub installed: HashSet<String>,
    pub active_downloads: HashSet<String>,
    pub pending_setup: HashSet<String>,
}

/// Resolved card state for a grouped title (checking primary and alternatives).
#[derive(Debug, Clone, Copy)]
pub(crate) struct GroupState<'a> {
    pub status: CardStatus,
    pub active_entry: &'a CatalogEntry,
    pub pending_setup: bool,
}

impl StoreSnapshot {
    pub(crate) fn capture(cx: &App) -> Self {
        let installed: HashSet<String> = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| g.runner == Some(Runner::Recomp))
            .map(|g| g.app_name.clone())
            .collect();
        let active_downloads: HashSet<String> = models(cx)
            .downloads
            .read(cx)
            .queue
            .active
            .iter()
            .filter(|item| item.id.runner == Runner::Recomp)
            .map(|item| item.id.app_name.to_string())
            .collect();
        let pending_setup = recomp_store(cx)
            .map(|store| store.pending_setup_apps())
            .unwrap_or_default();
        Self {
            installed,
            active_downloads,
            pending_setup,
        }
    }

    pub(crate) fn group_has_installed(&self, group: &DisplayGroup) -> bool {
        self.installed.contains(group.primary.id.as_str())
            || group
                .alternatives
                .iter()
                .any(|alt| self.installed.contains(alt.id.as_str()))
    }

    /// Resolve the active status and target entry for a grouped title.
    /// Downloading variants take priority, followed by installed variants (even
    /// if the player chose an alternative port), then `group.primary`.
    pub(crate) fn resolve_group<'a>(&self, group: &'a DisplayGroup) -> GroupState<'a> {
        let variants = std::iter::once(&group.primary).chain(group.alternatives.iter());
        for entry in variants.clone() {
            if self.active_downloads.contains(entry.id.as_str()) {
                return GroupState {
                    status: CardStatus::Busy,
                    active_entry: entry,
                    pending_setup: false,
                };
            }
        }
        for entry in variants {
            if self.installed.contains(entry.id.as_str()) {
                return GroupState {
                    status: CardStatus::Installed,
                    active_entry: entry,
                    pending_setup: self.pending_setup.contains(entry.id.as_str()),
                };
            }
        }
        GroupState {
            status: CardStatus::Available,
            active_entry: &group.primary,
            pending_setup: false,
        }
    }
}

/// Active storefront filter and sort criteria.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FilterState<'a> {
    pub selected_origin: Option<&'a str>,
    pub query: &'a str,
    pub sort: RecompSort,
    pub native_only: bool,
    pub hide_installed: bool,
    pub consoles_only: bool,
    pub steam_deck_only: bool,
}

pub(crate) fn is_console_entry(entry: &CatalogEntry) -> bool {
    entry
        .origin
        .as_deref()
        .map(str::trim)
        .is_some_and(|o| !o.is_empty() && !o.eq_ignore_ascii_case("pc"))
}

pub(crate) fn group_supports_steam_deck(group: &DisplayGroup) -> bool {
    group.primary.supports_steam_deck()
        || group
            .alternatives
            .iter()
            .any(CatalogEntry::supports_steam_deck)
}

pub(crate) fn entry_rating(entry: &CatalogEntry) -> Option<u64> {
    entry
        .about
        .as_ref()
        .and_then(|a| a.rating)
        .filter(|&r| (1..=100).contains(&r))
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if needle_lower.is_ascii() {
        let nb = needle_lower.as_bytes();
        let hb = haystack.as_bytes();
        return hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb));
    }
    haystack.to_lowercase().contains(needle_lower)
}

fn entry_matches_term(
    entry: &CatalogEntry,
    origin_names: &HashMap<String, String>,
    term: &str,
) -> bool {
    let origin_label = entry
        .origin
        .as_deref()
        .and_then(|o| origin_names.get(&o.to_ascii_lowercase()))
        .map(String::as_str);

    contains_ci(&entry.id, term)
        || contains_ci(&entry.name, term)
        || entry.game.as_deref().is_some_and(|s| contains_ci(s, term))
        || entry
            .author
            .as_deref()
            .is_some_and(|s| contains_ci(s, term))
        || entry.repo.as_deref().is_some_and(|s| contains_ci(s, term))
        || entry.blurb.as_deref().is_some_and(|s| contains_ci(s, term))
        || entry.adds.as_deref().is_some_and(|s| contains_ci(s, term))
        || entry
            .origin
            .as_deref()
            .is_some_and(|s| contains_ci(s, term))
        || origin_label.is_some_and(|s| contains_ci(s, term))
        || entry.genre.as_deref().is_some_and(|s| contains_ci(s, term))
        || entry.tags.iter().any(|t| contains_ci(t, term))
        || entry.features.iter().any(|f| contains_ci(f, term))
        || entry.about.as_ref().is_some_and(|a| {
            a.series.as_deref().is_some_and(|s| contains_ci(s, term))
                || a.developer.as_deref().is_some_and(|s| contains_ci(s, term))
                || a.genres.iter().any(|g| contains_ci(g, term))
        })
}

fn group_matches_terms(
    group: &DisplayGroup,
    origin_names: &HashMap<String, String>,
    terms: &[String],
) -> bool {
    terms.iter().all(|term| {
        contains_ci(&group.title, term)
            || entry_matches_term(&group.primary, origin_names, term)
            || group
                .alternatives
                .iter()
                .any(|alt| entry_matches_term(alt, origin_names, term))
    })
}

/// Filter and sort catalog groups according to `filter` and `snap`.
pub(crate) fn filter_and_sort<'a>(
    groups: &'a [DisplayGroup],
    origin_names: &HashMap<String, String>,
    filter: &FilterState<'_>,
    snap: &StoreSnapshot,
) -> Vec<&'a DisplayGroup> {
    let terms: Vec<String> = filter
        .query
        .split_whitespace()
        .map(|part| part.to_lowercase())
        .collect();

    let mut out: Vec<&DisplayGroup> = groups
        .iter()
        .filter(|g| {
            if let Some(orig) = filter.selected_origin
                && !g
                    .primary
                    .origin
                    .as_deref()
                    .is_some_and(|o| o.eq_ignore_ascii_case(orig))
            {
                return false;
            }
            if filter.consoles_only && !is_console_entry(&g.primary) {
                return false;
            }
            if filter.steam_deck_only && !group_supports_steam_deck(g) {
                return false;
            }
            if filter.native_only && !is_native_on_host(&g.primary) {
                return false;
            }
            if filter.hide_installed && snap.group_has_installed(g) {
                return false;
            }
            if !terms.is_empty() && !group_matches_terms(g, origin_names, &terms) {
                return false;
            }
            true
        })
        .collect();

    match filter.sort {
        RecompSort::Popular => out.sort_by(|a, b| {
            b.primary
                .stars
                .unwrap_or(0)
                .cmp(&a.primary.stars.unwrap_or(0))
                .then_with(|| {
                    b.primary
                        .downloads
                        .unwrap_or(0)
                        .cmp(&a.primary.downloads.unwrap_or(0))
                })
                .then_with(|| a.title.cmp(&b.title))
        }),
        RecompSort::Downloads => out.sort_by(|a, b| {
            b.primary
                .downloads
                .unwrap_or(0)
                .cmp(&a.primary.downloads.unwrap_or(0))
                .then_with(|| {
                    b.primary
                        .stars
                        .unwrap_or(0)
                        .cmp(&a.primary.stars.unwrap_or(0))
                })
                .then_with(|| a.title.cmp(&b.title))
        }),
        RecompSort::Rating => out.sort_by(|a, b| {
            entry_rating(&b.primary)
                .unwrap_or(0)
                .cmp(&entry_rating(&a.primary).unwrap_or(0))
                .then_with(|| {
                    b.primary
                        .stars
                        .unwrap_or(0)
                        .cmp(&a.primary.stars.unwrap_or(0))
                })
                .then_with(|| a.title.cmp(&b.title))
        }),
        RecompSort::Updated => out.sort_by(|a, b| {
            b.primary
                .released
                .as_deref()
                .unwrap_or("")
                .cmp(a.primary.released.as_deref().unwrap_or(""))
                .then_with(|| a.title.cmp(&b.title))
        }),
        RecompSort::Alpha => out.sort_by(|a, b| {
            a.title
                .to_ascii_lowercase()
                .cmp(&b.title.to_ascii_lowercase())
        }),
    }
    out
}

#[cfg(test)]
mod tests {
    use irori_recomp_api::{AboutInfo, CatalogEntry, HandheldInfo};

    use super::*;

    fn sample_groups() -> (Vec<DisplayGroup>, HashMap<String, String>) {
        let origins = HashMap::from([
            ("n64".into(), "Nintendo 64".into()),
            ("ps2".into(), "PlayStation 2".into()),
            ("pc".into(), "PC".into()),
        ]);
        let soh = CatalogEntry {
            id: "shipwright".into(),
            name: "Ship of Harkinian".into(),
            game: Some("The Legend of Zelda: Ocarina of Time".into()),
            origin: Some("n64".into()),
            author: Some("HarbourMasters".into()),
            stars: Some(6200),
            downloads: Some(2_600_000),
            tags: vec!["Widescreen".into(), "High FPS".into()],
            features: vec!["Save states".into()],
            about: Some(AboutInfo {
                genres: vec!["Adventure".into(), "Puzzle".into()],
                rating: Some(92),
                series: Some("The Legend of Zelda".into()),
                developer: Some("Nintendo EAD".into()),
                ..Default::default()
            }),
            handheld: Some(HandheldInfo {
                ok: true,
                devices: vec!["Steam Deck".into()],
                reports: Some(12),
            }),
            systems: vec!["linux".into(), "windows".into()],
            ..Default::default()
        };
        let soh_alt = CatalogEntry {
            id: "oot-recomp".into(),
            name: "OoT Recompiled".into(),
            origin: Some("n64".into()),
            adds: Some("Vulkan RTGI renderer".into()),
            stars: Some(900),
            downloads: Some(40_000),
            systems: vec!["linux".into(), "windows".into()],
            ..Default::default()
        };
        let openra = CatalogEntry {
            id: "openra".into(),
            name: "OpenRA".into(),
            origin: Some("pc".into()),
            stars: Some(17_800),
            downloads: Some(1_550_000),
            about: Some(AboutInfo {
                genres: vec!["Strategy".into()],
                rating: Some(85),
                ..Default::default()
            }),
            systems: vec!["linux".into(), "windows".into()],
            ..Default::default()
        };
        let gt4 = CatalogEntry {
            id: "gt4-recomp".into(),
            name: "GT4 Recomp".into(),
            game: Some("Gran Turismo 4".into()),
            origin: Some("ps2".into()),
            stars: Some(700),
            downloads: Some(90_000),
            about: Some(AboutInfo {
                genres: vec!["Racing".into()],
                rating: Some(96),
                ..Default::default()
            }),
            systems: vec!["windows".into()],
            ..Default::default()
        };
        let groups = vec![
            DisplayGroup {
                title: "Ocarina of Time".into(),
                why: Some("Easy Setup".into()),
                primary: soh,
                alternatives: vec![soh_alt],
            },
            DisplayGroup {
                title: "OpenRA".into(),
                why: None,
                primary: openra,
                alternatives: Vec::new(),
            },
            DisplayGroup {
                title: "Gran Turismo 4".into(),
                why: None,
                primary: gt4,
                alternatives: Vec::new(),
            },
        ];
        (groups, origins)
    }

    fn default_filter<'a>() -> FilterState<'a> {
        FilterState {
            selected_origin: None,
            query: "",
            sort: RecompSort::Popular,
            native_only: false,
            hide_installed: false,
            consoles_only: false,
            steam_deck_only: false,
        }
    }

    #[test]
    fn search_matches_console_name_series_author_genre_tags_and_adds() {
        let (groups, origins) = sample_groups();
        let snap = StoreSnapshot::default();

        for q in [
            "Nintendo 64",
            "nintendo 64 widescreen",
            "HarbourMasters",
            "zelda adventure",
            "save states",
            "rtgi",
            "playstation 2 racing",
        ] {
            let mut f = default_filter();
            f.query = q;
            let got = filter_and_sort(&groups, &origins, &f, &snap);
            assert_eq!(got.len(), 1, "query `{q}` should match one group");
        }
    }

    #[test]
    fn sorts_by_downloads_and_rating_and_filters_consoles_and_steam_deck() {
        let (groups, origins) = sample_groups();
        let snap = StoreSnapshot::default();

        let mut by_dl = default_filter();
        by_dl.sort = RecompSort::Downloads;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &by_dl, &snap)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert_eq!(ids, vec!["shipwright", "openra", "gt4-recomp"]);

        let mut by_rating = default_filter();
        by_rating.sort = RecompSort::Rating;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &by_rating, &snap)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert_eq!(ids, vec!["gt4-recomp", "shipwright", "openra"]);

        let mut consoles = default_filter();
        consoles.consoles_only = true;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &consoles, &snap)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert!(!ids.contains(&"openra"));
        assert_eq!(ids.len(), 2);

        let mut deck = default_filter();
        deck.steam_deck_only = true;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &deck, &snap)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert_eq!(ids, vec!["shipwright"]);
    }

    #[test]
    fn alternative_installed_port_is_hidden_and_resolved_with_pending_flag() {
        let (groups, origins) = sample_groups();
        let snap = StoreSnapshot {
            installed: HashSet::from(["oot-recomp".into()]),
            active_downloads: HashSet::new(),
            pending_setup: HashSet::from(["oot-recomp".into()]),
        };

        let resolved = snap.resolve_group(&groups[0]);
        assert_eq!(resolved.status, CardStatus::Installed);
        assert_eq!(resolved.active_entry.id, "oot-recomp");
        assert!(resolved.pending_setup);

        let mut hide = default_filter();
        hide.hide_installed = true;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &hide, &snap)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert!(!ids.contains(&"shipwright"));
        assert_eq!(ids.len(), 2);
    }
}
