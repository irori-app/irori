//! Pure filtering, multi-term search, sorting, short console labels, and
//! per-render status snapshot helpers for the `Stores -> Recomp` storefront.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, SharedString};
use irori_core::Runner;
use irori_ui::i18n::t_args;
use irori_ui::models;
use irori_ui::store_ports::recomp::CatalogEntry;
use irori_ui::store_ports::recomp::DetectedCopy;

use super::{CardStatus, DisplayGroup, RecompSort, is_native_on_host, recomp_store};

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

fn group_variants(group: &DisplayGroup) -> impl Iterator<Item = &Arc<CatalogEntry>> + Clone {
    std::iter::once(&group.primary).chain(group.alternatives.iter())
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
        group_variants(group).any(|e| self.installed.contains(e.id.as_str()))
    }

    pub(crate) fn group_detected_copy(&self, group: &DisplayGroup) -> Option<&DetectedCopy> {
        group_variants(group).find_map(|e| self.detected_copies.get(e.id.as_str()))
    }

    pub(crate) fn group_has_copy(&self, group: &DisplayGroup) -> bool {
        self.group_detected_copy(group).is_some()
    }

    pub(crate) fn group_is_favorite(&self, group: &DisplayGroup) -> bool {
        group_variants(group).any(|e| self.favorites.contains(e.id.as_str()))
    }

    /// Resolve the active status and target entry for a grouped title.
    /// Downloading variants take priority, followed by installed variants (even
    /// if the player chose an alternative port), then `group.primary`.
    pub(crate) fn resolve_group<'a>(&'a self, group: &'a DisplayGroup) -> GroupState<'a> {
        let detected_copy = self.group_detected_copy(group);
        let is_favorite = self.group_is_favorite(group);
        let variants = group_variants(group);
        if let Some(entry) = variants
            .clone()
            .find(|e| self.active_downloads.contains(e.id.as_str()))
        {
            return GroupState {
                status: CardStatus::Busy,
                active_entry: entry,
                pending_setup: false,
                detected_copy,
                is_favorite,
            };
        }
        if let Some(entry) = variants
            .into_iter()
            .find(|e| self.installed.contains(e.id.as_str()))
        {
            return GroupState {
                status: CardStatus::Installed,
                active_entry: entry,
                pending_setup: self.pending_setup.contains(entry.id.as_str()),
                detected_copy,
                is_favorite,
            };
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
    pub selected_origins: &'a [String],
    pub query: &'a str,
    pub sort: RecompSort,
    pub native_only: bool,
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

const SHORT_ORIGINS: &[(&str, &str)] = &[
    ("pc", "PC"),
    ("n64", "N64"),
    ("gc", "GC"),
    ("wii", "Wii"),
    ("wiiu", "Wii U"),
    ("switch", "Switch"),
    ("switch2", "Switch 2"),
    ("snes", "SNES"),
    ("nes", "NES"),
    ("gba", "GBA"),
    ("gb", "GB"),
    ("gbc", "GBC"),
    ("ds", "DS"),
    ("3ds", "3DS"),
    ("vb", "VB"),
    ("ps1", "PS1"),
    ("ps2", "PS2"),
    ("ps3", "PS3"),
    ("ps4", "PS4"),
    ("ps5", "PS5"),
    ("psp", "PSP"),
    ("vita", "Vita"),
    ("xbox", "Xbox"),
    ("x360", "X360"),
    ("xone", "XOne"),
    ("xseries", "XSX"),
    ("dc", "DC"),
    ("saturn", "Saturn"),
    ("genesis", "Genesis"),
    ("s32x", "32X"),
    ("gg", "GG"),
    ("arcade", "Arcade"),
    ("amiga", "Amiga"),
    ("cdi", "CD-i"),
    ("atari2600", "2600"),
    ("pce", "PCE"),
    ("mobile", "Mobile"),
];

/// Compact platform pill label for covers and hero metadata (`"N64"`, `"GC"`,
/// `"PS4"`, `"X360"`, `"Switch"`, `"PC"`), preventing long console names from
/// crowding 2:3 poster covers while full names stay in Filters and Detail.
pub(crate) fn short_origin_label(
    origin_id: Option<&str>,
    full_fallback: Option<&str>,
) -> Option<String> {
    let raw = origin_id.map(str::trim).filter(|s| !s.is_empty());
    let short = raw.and_then(|id| {
        SHORT_ORIGINS
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(id))
            .map(|(_, v)| *v)
    });
    short
        .map(str::to_owned)
        .or_else(|| full_fallback.map(str::to_owned))
        .or_else(|| raw.map(|s| s.to_ascii_uppercase()))
}

/// Canonical `assets/brand/systems/<id>.svg` stem for a Recomp catalog origin id.
pub(super) fn origin_logo_id(origin: &str) -> String {
    let lower = origin.trim().to_ascii_lowercase();
    match lower.as_str() {
        "ps1" => "psx".into(),
        "gc" => "gamecube".into(),
        "ds" => "nds".into(),
        "vb" => "virtualboy".into(),
        "vita" => "psvita".into(),
        "dc" => "dreamcast".into(),
        "gg" => "gamegear".into(),
        "s32x" => "32x".into(),
        "x360" => "xbox360".into(),
        "xone" | "xseries" => "xbox".into(),
        _ => lower,
    }
}

/// Compact generation suffix shown next to the shared Xbox logo on cards so
/// Xbox One and Xbox Series X|S remain distinguishable from original Xbox.
pub(super) fn origin_logo_suffix(origin: &str) -> Option<&'static str> {
    match origin.trim().to_ascii_lowercase().as_str() {
        "xone" => Some("One"),
        "xseries" => Some("X|S"),
        _ => None,
    }
}

/// Full-bleed square badge SVGs (`switch`, `switch2`) need a subtle corner
/// radius so their solid red tile fits harmoniously inside cards and filters.
pub(super) fn is_square_badge_logo(logo_id: &str) -> bool {
    matches!(logo_id, "switch" | "switch2")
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
    let slice = trimmed.get(..byte_limit).unwrap_or(trimmed);
    let cut = slice
        .rfind(|c: char| c.is_whitespace())
        .filter(|&i| i >= byte_limit / 2)
        .unwrap_or(byte_limit);
    let clean = slice
        .get(..cut)
        .unwrap_or(slice)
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
    let mut push_opt = |opt: Option<&str>| {
        if let Some(s) = opt.map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(s.to_owned());
        }
    };
    if let Some(about) = entry.about.as_ref() {
        push_opt(about.released.as_deref());
        push_opt(about.developer.as_deref());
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
        return haystack
            .as_bytes()
            .windows(nb.len())
            .any(|w| w.eq_ignore_ascii_case(nb));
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
    let about = entry.about.as_ref();
    let fields = [
        Some(entry.id.as_str()),
        Some(entry.name.as_str()),
        entry.game.as_deref(),
        entry.author.as_deref(),
        entry.repo.as_deref(),
        entry.blurb.as_deref(),
        entry.adds.as_deref(),
        entry.origin.as_deref(),
        origin_label,
        entry.genre.as_deref(),
        about.and_then(|a| a.series.as_deref()),
        about.and_then(|a| a.developer.as_deref()),
    ];
    fields.into_iter().flatten().any(|s| contains_ci(s, term))
        || entry
            .tags
            .iter()
            .chain(entry.features.iter())
            .chain(about.into_iter().flat_map(|a| a.genres.iter()))
            .any(|s| contains_ci(s, term))
}

fn group_matches_terms(
    group: &DisplayGroup,
    origin_names: &HashMap<String, String>,
    terms: &[String],
) -> bool {
    terms.iter().all(|term| {
        contains_ci(&group.title, term)
            || group_variants(group).any(|e| entry_matches_term(e, origin_names, term))
    })
}

/// Filter and sort catalog groups according to `filter`.
pub(crate) fn filter_and_sort<'a>(
    groups: &'a [DisplayGroup],
    origin_names: &HashMap<String, String>,
    filter: &FilterState<'_>,
) -> Vec<&'a DisplayGroup> {
    let mut out = matching_groups(groups, origin_names, filter);
    sort_groups(&mut out, filter.sort);
    out
}

pub(super) fn matching_groups<'a>(
    groups: &'a [DisplayGroup],
    origin_names: &HashMap<String, String>,
    filter: &FilterState<'_>,
) -> Vec<&'a DisplayGroup> {
    let terms: Vec<String> = filter
        .query
        .split_whitespace()
        .map(|part| part.to_lowercase())
        .collect();

    groups
        .iter()
        .filter(|g| {
            if !filter.selected_origins.is_empty()
                && !g.primary.origin.as_deref().is_some_and(|o| {
                    filter
                        .selected_origins
                        .iter()
                        .any(|orig| o.eq_ignore_ascii_case(orig))
                })
            {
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
        .collect()
}

/// Best weekly trending rank across `group` variants (`1` = highest).
pub(crate) fn group_trending_rank(group: &DisplayGroup) -> Option<u32> {
    group_variants(group)
        .filter_map(|e| e.trending_rank)
        .filter(|&r| r > 0)
        .min()
}

/// Highest active player count reported across `group` variants.
pub(crate) fn group_players(group: &DisplayGroup) -> u64 {
    group_variants(group)
        .filter_map(|e| e.players)
        .max()
        .unwrap_or(0)
}

fn sort_groups(out: &mut [&DisplayGroup], sort: RecompSort) {
    let stars = |g: &DisplayGroup| g.primary.stars.unwrap_or(0);
    let dls = |g: &DisplayGroup| g.primary.downloads.unwrap_or(0);
    match sort {
        RecompSort::Popular => out.sort_by(|a, b| {
            group_trending_rank(a)
                .unwrap_or(u32::MAX)
                .cmp(&group_trending_rank(b).unwrap_or(u32::MAX))
                .then_with(|| group_players(b).cmp(&group_players(a)))
                .then_with(|| stars(b).cmp(&stars(a)))
                .then_with(|| dls(b).cmp(&dls(a)))
                .then_with(|| a.title.cmp(&b.title))
        }),
        RecompSort::Downloads => out.sort_by(|a, b| {
            dls(b)
                .cmp(&dls(a))
                .then_with(|| stars(b).cmp(&stars(a)))
                .then_with(|| a.title.cmp(&b.title))
        }),
        RecompSort::Rating => out.sort_by(|a, b| {
            entry_rating(&b.primary)
                .unwrap_or(0)
                .cmp(&entry_rating(&a.primary).unwrap_or(0))
                .then_with(|| stars(b).cmp(&stars(a)))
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
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use irori_ui::store_ports::recomp::DetectedSource;
    use irori_ui::store_ports::recomp::{AboutInfo, CatalogEntry, HandheldInfo};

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
            selected_origins: &[],
            query: "",
            sort: RecompSort::Popular,
            native_only: false,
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
        let selected = ["n64".to_owned(), "ps2".to_owned()];
        consoles.selected_origins = &selected;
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

    #[test]
    fn popular_sort_prefers_weekly_trending_rank_then_players_then_stars() {
        let origins = HashMap::from([
            ("switch2".into(), "Nintendo Switch 2".into()),
            ("switch".into(), "Nintendo Switch".into()),
            ("pc".into(), "PC".into()),
        ]);
        let groups = vec![
            DisplayGroup {
                title: "OpenRA".into(),
                why: None,
                primary: Arc::new(CatalogEntry {
                    id: "openra".into(),
                    name: "OpenRA".into(),
                    origin: Some("pc".into()),
                    stars: Some(18_100),
                    players: Some(100),
                    ..Default::default()
                }),
                alternatives: Vec::new(),
            },
            DisplayGroup {
                title: "Active Unranked".into(),
                why: None,
                primary: Arc::new(CatalogEntry {
                    id: "active".into(),
                    name: "Active".into(),
                    origin: Some("switch".into()),
                    stars: Some(400),
                    players: Some(2500),
                    ..Default::default()
                }),
                alternatives: Vec::new(),
            },
            DisplayGroup {
                title: "MKW Recomp".into(),
                why: None,
                primary: Arc::new(CatalogEntry {
                    id: "mkw-recomp".into(),
                    name: "MKW Recomp".into(),
                    origin: Some("switch2".into()),
                    stars: Some(2363),
                    players: Some(3310),
                    trending_rank: Some(2),
                    trending_delta: Some(1),
                    ..Default::default()
                }),
                alternatives: Vec::new(),
            },
            DisplayGroup {
                title: "Longshot".into(),
                why: None,
                primary: Arc::new(CatalogEntry {
                    id: "longshot".into(),
                    name: "Longshot".into(),
                    origin: Some("switch2".into()),
                    stars: Some(205),
                    players: Some(7752),
                    trending_rank: Some(1),
                    trending_delta: Some(0),
                    ..Default::default()
                }),
                alternatives: Vec::new(),
            },
        ];
        let ids: Vec<&str> = filter_and_sort(&groups, &origins, &default_filter())
            .into_iter()
            .map(|g| g.primary.id.as_str())
            .collect();
        assert_eq!(ids, vec!["longshot", "mkw-recomp", "active", "openra"]);
    }
}
