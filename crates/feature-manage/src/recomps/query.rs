//! Pure filtering, multi-term search, sorting, short console labels, and
//! per-render status snapshot helpers for the `Stores -> Recomp` storefront.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, SharedString};
use irori_core::Runner;
use irori_recomp::DetectedCopy;
use irori_recomp_api::CatalogEntry;
use irori_ui::i18n::t_args;
use irori_ui::models;

use super::{CardStatus, DisplayGroup, RecompSort, is_native_on_host, recomp_store};

/// Whether the top hero showcase displays library-compatible ports or falls
/// back to popular console highlights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShowcaseKind {
    Compatible,
    Popular,
}

/// Per-render in-memory snapshot of installed ports, active downloads,
/// ports still waiting for BYOD setup, locally detected copies (ROM/ISO or
/// installed PC store games), and bookmarked favorites.
#[derive(Debug, Default, Clone)]
pub(crate) struct StoreSnapshot {
    pub installed: Arc<HashSet<String>>,
    pub active_downloads: Arc<HashSet<String>>,
    pub pending_setup: Arc<HashSet<String>>,
    pub detected_copies: Arc<HashMap<String, DetectedCopy>>,
    pub favorites: Arc<HashSet<String>>,
}

/// Resolved card state for a grouped title (checking primary and alternatives).
#[derive(Debug, Clone, Copy)]
pub(crate) struct GroupState<'a> {
    pub status: CardStatus,
    pub active_entry: &'a CatalogEntry,
    pub pending_setup: bool,
    pub detected_copy: Option<&'a DetectedCopy>,
    pub is_favorite: bool,
}

impl StoreSnapshot {
    pub(crate) fn capture(
        cx: &App,
        detected_copies: &Arc<HashMap<String, DetectedCopy>>,
        favorites: &Arc<HashSet<String>>,
    ) -> Self {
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
            installed: Arc::new(installed),
            active_downloads: Arc::new(active_downloads),
            pending_setup: Arc::new(pending_setup),
            detected_copies: Arc::clone(detected_copies),
            favorites: Arc::clone(favorites),
        }
    }

    pub(crate) fn group_has_installed(&self, group: &DisplayGroup) -> bool {
        self.installed.contains(group.primary.id.as_str())
            || group
                .alternatives
                .iter()
                .any(|alt| self.installed.contains(alt.id.as_str()))
    }

    pub(crate) fn group_detected_copy(&self, group: &DisplayGroup) -> Option<&DetectedCopy> {
        self.detected_copies
            .get(group.primary.id.as_str())
            .or_else(|| {
                group
                    .alternatives
                    .iter()
                    .find_map(|alt| self.detected_copies.get(alt.id.as_str()))
            })
    }

    pub(crate) fn group_has_copy(&self, group: &DisplayGroup) -> bool {
        self.group_detected_copy(group).is_some()
    }

    pub(crate) fn group_is_favorite(&self, group: &DisplayGroup) -> bool {
        self.favorites.contains(group.primary.id.as_str())
            || group
                .alternatives
                .iter()
                .any(|alt| self.favorites.contains(alt.id.as_str()))
    }

    /// Resolve the active status and target entry for a grouped title.
    /// Downloading variants take priority, followed by installed variants (even
    /// if the player chose an alternative port), then `group.primary`.
    pub(crate) fn resolve_group<'a>(&'a self, group: &'a DisplayGroup) -> GroupState<'a> {
        let detected_copy = self.group_detected_copy(group);
        let is_favorite = self.group_is_favorite(group);
        let variants = std::iter::once(&group.primary).chain(group.alternatives.iter());
        for entry in variants.clone() {
            if self.active_downloads.contains(entry.id.as_str()) {
                return GroupState {
                    status: CardStatus::Busy,
                    active_entry: entry,
                    pending_setup: false,
                    detected_copy,
                    is_favorite,
                };
            }
        }
        for entry in variants {
            if self.installed.contains(entry.id.as_str()) {
                return GroupState {
                    status: CardStatus::Installed,
                    active_entry: entry,
                    pending_setup: self.pending_setup.contains(entry.id.as_str()),
                    detected_copy,
                    is_favorite,
                };
            }
        }
        GroupState {
            status: CardStatus::Available,
            active_entry: &group.primary,
            pending_setup: false,
            detected_copy,
            is_favorite,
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
    pub consoles_only: bool,
}

pub(crate) fn is_console_entry(entry: &CatalogEntry) -> bool {
    entry
        .origin
        .as_deref()
        .map(str::trim)
        .is_some_and(|o| !o.is_empty() && !o.eq_ignore_ascii_case("pc"))
}

pub(crate) fn entry_rating(entry: &CatalogEntry) -> Option<u64> {
    entry
        .about
        .as_ref()
        .and_then(|a| a.rating)
        .filter(|&r| (1..=100).contains(&r))
}

/// Compact platform pill label for covers and hero metadata (`"N64"`, `"GC"`,
/// `"PS4"`, `"X360"`, `"Switch"`, `"PC"`), preventing long console names from
/// crowding 2:3 poster covers while full names stay in Filters and Detail.
pub(crate) fn short_origin_label(
    origin_id: Option<&str>,
    full_fallback: Option<&str>,
) -> Option<String> {
    let raw = origin_id.map(str::trim).filter(|s| !s.is_empty());
    let short = match raw.map(str::to_ascii_lowercase).as_deref() {
        Some("pc") => Some("PC"),
        Some("n64") => Some("N64"),
        Some("gc") => Some("GC"),
        Some("wii") => Some("Wii"),
        Some("wiiu") => Some("Wii U"),
        Some("switch") => Some("Switch"),
        Some("switch2") => Some("Switch 2"),
        Some("snes") => Some("SNES"),
        Some("nes") => Some("NES"),
        Some("gba") => Some("GBA"),
        Some("gb") => Some("GB"),
        Some("gbc") => Some("GBC"),
        Some("ds") => Some("DS"),
        Some("3ds") => Some("3DS"),
        Some("vb") => Some("VB"),
        Some("ps1") => Some("PS1"),
        Some("ps2") => Some("PS2"),
        Some("ps3") => Some("PS3"),
        Some("ps4") => Some("PS4"),
        Some("ps5") => Some("PS5"),
        Some("psp") => Some("PSP"),
        Some("vita") => Some("Vita"),
        Some("xbox") => Some("Xbox"),
        Some("x360") => Some("X360"),
        Some("xone") => Some("XOne"),
        Some("xseries") => Some("XSX"),
        Some("dc") => Some("DC"),
        Some("saturn") => Some("Saturn"),
        Some("genesis") => Some("Genesis"),
        Some("s32x") => Some("32X"),
        Some("gg") => Some("GG"),
        Some("arcade") => Some("Arcade"),
        Some("amiga") => Some("Amiga"),
        Some("cdi") => Some("CD-i"),
        Some("atari2600") => Some("2600"),
        Some("pce") => Some("PCE"),
        Some("mobile") => Some("Mobile"),
        _ => None,
    };
    short
        .map(str::to_owned)
        .or_else(|| full_fallback.map(str::to_owned))
        .or_else(|| raw.map(|s| s.to_ascii_uppercase()))
}

/// Original game title shown as a muted subtitle beneath a port card when it
/// differs from the port's display title (e.g. `OpenMW` -> `The Elder Scrolls III: Morrowind`).
pub(crate) fn original_game_subtitle<'a>(
    display_title: &str,
    entry: &'a CatalogEntry,
) -> Option<&'a str> {
    let game = entry.game.as_deref()?.trim();
    if game.is_empty() || game.eq_ignore_ascii_case(display_title.trim()) {
        return None;
    }
    Some(game)
}

pub(crate) fn format_downloads(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

/// Truncate `text` cleanly on a word boundary to at most `max_chars` characters,
/// appending `…`. Returns `(display_text, was_truncated)`.
pub(crate) fn truncate_ellipsis(text: &str, max_chars: usize) -> (String, bool) {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return (trimmed.to_owned(), false);
    }
    let byte_limit = trimmed
        .char_indices()
        .nth(max_chars)
        .map(|(i, _)| i)
        .unwrap_or(trimmed.len());
    let slice = &trimmed[..byte_limit];
    let cut = slice
        .rfind(|c: char| c.is_whitespace())
        .filter(|&i| i >= byte_limit / 2)
        .unwrap_or(byte_limit);
    let clean = slice[..cut]
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-'));
    (format!("{clean}…"), true)
}

/// Drop upstream-only phrases (like "Settings in the launcher") from `why`.
pub(crate) fn clean_why(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw
        .split('·')
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case("settings in the launcher"))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Deduplicated high-signal port features merged from `tags` and `features`.
pub(crate) fn collect_feature_chips(entry: &CatalogEntry) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in entry.tags.iter().chain(entry.features.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            continue;
        }
        out.push(trimmed.to_owned());
    }
    out
}

/// Compact one-line summary of original game metadata and port author.
pub(crate) fn build_facts_line(entry: &CatalogEntry) -> Option<SharedString> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(about) = entry.about.as_ref() {
        if let Some(rel) = about
            .released
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(rel.to_owned());
        }
        if let Some(dev) = about
            .developer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(dev.to_owned());
        }
        let genres: Vec<&str> = about
            .genres
            .iter()
            .map(|g| g.trim())
            .filter(|g| !g.is_empty())
            .take(3)
            .collect();
        if !genres.is_empty() {
            parts.push(genres.join(", "));
        }
    }
    if let Some(author) = entry
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(t_args("manage.recomps.detail.by_author", &[("author", author)]).to_string());
    }
    (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")))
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

/// Filter and sort catalog groups according to `filter`.
pub(crate) fn filter_and_sort<'a>(
    groups: &'a [DisplayGroup],
    origin_names: &HashMap<String, String>,
    filter: &FilterState<'_>,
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
            if filter.native_only && !is_native_on_host(&g.primary) {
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
    use std::path::PathBuf;
    use std::sync::Arc;

    use irori_recomp::DetectedSource;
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
                primary: Arc::new(soh),
                alternatives: vec![Arc::new(soh_alt)],
            },
            DisplayGroup {
                title: "OpenRA".into(),
                why: None,
                primary: Arc::new(openra),
                alternatives: Vec::new(),
            },
            DisplayGroup {
                title: "Gran Turismo 4".into(),
                why: None,
                primary: Arc::new(gt4),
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
            consoles_only: false,
        }
    }

    #[test]
    fn search_matches_console_name_series_author_genre_tags_and_adds() {
        let (groups, origins) = sample_groups();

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
            let got = filter_and_sort(&groups, &origins, &f);
            assert_eq!(got.len(), 1, "query `{q}` should match one group");
        }
    }

    #[test]
    fn sorts_by_downloads_and_rating_and_filters_consoles() {
        let (groups, origins) = sample_groups();

        let mut by_dl = default_filter();
        by_dl.sort = RecompSort::Downloads;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &by_dl)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert_eq!(ids, vec!["shipwright", "openra", "gt4-recomp"]);

        let mut by_rating = default_filter();
        by_rating.sort = RecompSort::Rating;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &by_rating)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert_eq!(ids, vec!["gt4-recomp", "shipwright", "openra"]);

        let mut consoles = default_filter();
        consoles.consoles_only = true;
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &consoles)
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert!(!ids.contains(&"openra"));
        assert_eq!(ids.len(), 2);
    }

    #[test]
    fn alternative_installed_port_detected_copy_and_favorite_are_resolved() {
        let (groups, _origins) = sample_groups();
        let copy = DetectedCopy {
            source: DetectedSource::RomFile("Z64".into()),
            path: PathBuf::from("/roms/n64/oot.z64"),
        };
        let snap = StoreSnapshot {
            installed: Arc::new(HashSet::from(["oot-recomp".into()])),
            active_downloads: Arc::new(HashSet::new()),
            pending_setup: Arc::new(HashSet::from(["oot-recomp".into()])),
            detected_copies: Arc::new(HashMap::from([("shipwright".into(), copy.clone())])),
            favorites: Arc::new(HashSet::from(["shipwright".into()])),
        };

        let resolved = snap.resolve_group(&groups[0]);
        assert_eq!(resolved.status, CardStatus::Installed);
        assert_eq!(resolved.active_entry.id, "oot-recomp");
        assert!(resolved.pending_setup);
        assert_eq!(resolved.detected_copy, Some(&copy));
        assert!(resolved.is_favorite);
        assert!(snap.group_has_installed(&groups[0]));
        assert!(!snap.group_has_installed(&groups[1]));
    }
}
