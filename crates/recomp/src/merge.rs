//! Merging RecompLauncher, Quiver, and unbaked.games catalogs into one
//! deduplicated catalog.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::catalog::{AboutInfo, Catalog, CatalogEntry, CatalogSource, Origin};
use crate::consoles;

/// Normalize `origin` in place only when it differs from its canonical form.
fn normalize_origin_in_place(origin: &mut Option<String>) {
    let Some(orig) = origin.as_deref() else {
        return;
    };
    if let Some(known) = consoles::canonical_known(orig) {
        if orig != known {
            *origin = Some(known.to_owned());
        }
        return;
    }
    let trimmed = orig.trim();
    if trimmed.is_empty() {
        return;
    }
    if trimmed != orig || trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
        *origin = Some(trimmed.to_ascii_lowercase());
    }
}

/// Return true if `origin` needs normalization before mutating through `Arc::make_mut`.
fn origin_needs_normalization(origin: Option<&str>) -> bool {
    let Some(orig) = origin else {
        return false;
    };
    if let Some(known) = consoles::canonical_known(orig) {
        return orig != known;
    }
    let trimmed = orig.trim();
    !trimmed.is_empty() && (trimmed != orig || trimmed.bytes().any(|b| b.is_ascii_uppercase()))
}

/// Merge Quiver and `unbaked.games` entries into a primary RecompLauncher catalog.
///
/// Priority order: RecompLauncher > Quiver > `unbaked.games`.
/// * Quiver entries sharing a unique repository key (`github.com/owner/repo` or
///   `gitlab.com/path`) merge in-place so the primary entry keeps its `titles`
///   grouping, `boot` BYOD spec, IGDB metadata, and handheld reports while
///   gaining Quiver's verified build metadata and missing artwork.
/// * `unbaked.games` entries (game-level index without repo URLs) deduplicate
///   against existing entries and `TitleGroup`s by normalized
///   `(canonical_origin, normalized_title)`, enriching matched entries in-place
///   and appending unique games as `unbaked:{slug}`.
pub fn merge_all_catalogs(
    mut primary: Catalog,
    quiver_entries: Vec<CatalogEntry>,
    unbaked_entries: Vec<CatalogEntry>,
) -> Catalog {
    // Normalize primary origins and mark entries as originating from RecompLauncher
    // directly in-place through `Arc::make_mut` without rebuilding the `Vec<Arc<_>>`.
    for arc in &mut primary.apps {
        if arc.sources.is_empty() || origin_needs_normalization(arc.origin.as_deref()) {
            let e = Arc::make_mut(arc);
            if e.sources.is_empty() {
                e.sources.push(CatalogSource::RecompLauncher);
            }
            normalize_origin_in_place(&mut e.origin);
        }
    }

    let mut known_ids: HashSet<String> =
        HashSet::with_capacity(primary.apps.len() + quiver_entries.len() + unbaked_entries.len());
    for e in &primary.apps {
        known_ids.insert(e.id.clone());
    }
    let mut known_origins: HashSet<String> = primary
        .origins
        .iter()
        .map(|o| consoles::canonical(&o.id))
        .filter(|s| !s.is_empty())
        .collect();

    if !quiver_entries.is_empty() {
        merge_quiver_entries(
            &mut primary,
            quiver_entries,
            &mut known_ids,
            &mut known_origins,
        );
    }

    if !unbaked_entries.is_empty() {
        merge_unbaked_entries(
            &mut primary,
            unbaked_entries,
            &mut known_ids,
            &mut known_origins,
        );
    }

    primary
}

fn ensure_origin(primary: &mut Catalog, known_origins: &mut HashSet<String>, origin: Option<&str>) {
    if let Some(canon) = origin.filter(|s| !s.is_empty())
        && !known_origins.contains(canon)
    {
        let canon_owned = canon.to_owned();
        let name = consoles::display_name(&canon_owned)
            .map(str::to_owned)
            .unwrap_or_else(|| canon_owned.to_ascii_uppercase());
        known_origins.insert(canon_owned.clone());
        primary.origins.push(Origin {
            id: canon_owned,
            name,
        });
    }
}

fn merge_quiver_entries(
    primary: &mut Catalog,
    quiver_entries: Vec<CatalogEntry>,
    known_ids: &mut HashSet<String>,
    known_origins: &mut HashSet<String>,
) {
    // Build a unique project_key -> primary index map in a single pass:
    // `Some(idx)` means the key occurs once in `primary.apps`; `None` means ambiguous.
    let mut primary_index: HashMap<String, Option<usize>> =
        HashMap::with_capacity(primary.apps.len());
    for (i, e) in primary.apps.iter().enumerate() {
        if let Some(key) = e.project_key() {
            primary_index
                .entry(key)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(i));
        }
    }

    let quiver_keys: Vec<Option<String>> = quiver_entries
        .iter()
        .map(CatalogEntry::project_key)
        .collect();
    let mut quiver_counts: HashMap<&str, usize> = HashMap::with_capacity(quiver_keys.len());
    for key in quiver_keys.iter().flatten() {
        *quiver_counts.entry(key.as_str()).or_default() += 1;
    }

    for (mut q, key) in quiver_entries.into_iter().zip(quiver_keys.iter()) {
        if let Some(key) = key.as_deref()
            && quiver_counts.get(key).copied() == Some(1)
            && let Some(Some(idx)) = primary_index.get(key).copied()
            && let Some(slot) = primary.apps.get_mut(idx)
        {
            merge_into(Arc::make_mut(slot), q);
            continue;
        }
        if known_ids.contains(&q.id) {
            continue;
        }
        if q.sources.is_empty() {
            q.sources.push(CatalogSource::Quiver);
        }
        normalize_origin_in_place(&mut q.origin);
        ensure_origin(primary, known_origins, q.origin.as_deref());
        known_ids.insert(q.id.clone());
        primary.apps.push(Arc::new(q));
    }
}

/// Normalize a game title for cross-catalog deduplication (lowercase ASCII
/// alphanumerics, collapsed single spaces, stripping leading `"the "` article).
fn normalize_title_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    let trimmed = out.trim();
    trimmed
        .strip_prefix("the ")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(trimmed)
        .to_owned()
}

fn rank_for_title_match(entry: &CatalogEntry) -> (bool, u64, u64) {
    (
        entry.is_easy_setup(),
        entry.stars.unwrap_or(0),
        entry.downloads.unwrap_or(0),
    )
}

fn merge_unbaked_entries(
    primary: &mut Catalog,
    unbaked_entries: Vec<CatalogEntry>,
    known_ids: &mut HashSet<String>,
    known_origins: &mut HashSet<String>,
) {
    let mut id_to_idx: HashMap<String, usize> = HashMap::with_capacity(primary.apps.len());
    // Map `(canonical_origin, normalized_title)` -> best existing app index.
    let mut title_index: HashMap<(String, String), usize> =
        HashMap::with_capacity(primary.apps.len() * 2);

    for (idx, e) in primary.apps.iter().enumerate() {
        id_to_idx.insert(e.id.clone(), idx);
        let origin = e
            .origin
            .as_deref()
            .map(consoles::canonical)
            .unwrap_or_default();
        if origin.is_empty() {
            continue;
        }
        let rank = rank_for_title_match(e);
        for candidate in [e.game.as_deref(), Some(e.name.as_str())]
            .into_iter()
            .flatten()
        {
            let norm = normalize_title_key(candidate);
            if norm.is_empty() {
                continue;
            }
            let key = (origin.clone(), norm);
            match title_index.get(&key).copied() {
                Some(prev)
                    if primary
                        .apps
                        .get(prev)
                        .is_some_and(|p| rank_for_title_match(p) >= rank) => {}
                _ => {
                    title_index.insert(key, idx);
                }
            }
        }
    }

    // Prefer a TitleGroup's recommended pick when matching by group title.
    for group in &primary.titles {
        let origin = group
            .origin
            .as_deref()
            .map(consoles::canonical)
            .unwrap_or_default();
        let norm = normalize_title_key(&group.name);
        if origin.is_empty() || norm.is_empty() {
            continue;
        }
        let target_idx = group
            .pick_id()
            .and_then(|pid| id_to_idx.get(pid).copied())
            .or_else(|| {
                group
                    .pc
                    .iter()
                    .find_map(|id| id_to_idx.get(id.as_str()).copied())
            });
        if let Some(idx) = target_idx {
            title_index.insert((origin, norm), idx);
        }
    }

    for mut u in unbaked_entries {
        normalize_origin_in_place(&mut u.origin);
        let origin = u.origin.as_deref().unwrap_or_default();
        let norm = normalize_title_key(u.game.as_deref().unwrap_or(&u.name));
        if !origin.is_empty()
            && !norm.is_empty()
            && let Some(&idx) = title_index.get(&(origin.to_owned(), norm))
            && let Some(slot) = primary.apps.get_mut(idx)
        {
            merge_unbaked_into(Arc::make_mut(slot), u);
            continue;
        }
        if known_ids.contains(&u.id) {
            continue;
        }
        if u.sources.is_empty() {
            u.sources.push(CatalogSource::Unbaked);
        }
        ensure_origin(primary, known_origins, u.origin.as_deref());
        known_ids.insert(u.id.clone());
        primary.apps.push(Arc::new(u));
    }
}

fn merge_unbaked_into(dst: &mut CatalogEntry, src: CatalogEntry) {
    for source in src.sources {
        if !dst.sources.contains(&source) {
            dst.sources.push(source);
        }
    }
    if dst.unbaked.is_none() {
        dst.unbaked = src.unbaked;
    }
    if dst.stars.unwrap_or(0) == 0 && src.stars.unwrap_or(0) > 0 {
        dst.stars = src.stars;
    }
    for tag in src.tags {
        if !tag.trim().is_empty() && !dst.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
            dst.tags.push(tag);
        }
    }
    if let Some(src_year) = src
        .about
        .as_ref()
        .and_then(|a| a.released.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        match &mut dst.about {
            Some(about) => fill_if_empty(&mut about.released, Some(src_year.to_owned())),
            None => {
                dst.about = Some(AboutInfo {
                    released: Some(src_year.to_owned()),
                    ..Default::default()
                });
            }
        }
    }
}

fn merge_into(dst: &mut CatalogEntry, src: CatalogEntry) {
    for source in src.sources {
        if !dst.sources.contains(&source) {
            dst.sources.push(source);
        }
    }
    if dst.quiver.is_none() {
        dst.quiver = src.quiver;
    }
    for sys in src.systems {
        if !dst.systems.iter().any(|s| s.eq_ignore_ascii_case(&sys)) {
            dst.systems.push(sys);
        }
    }
    fill_if_empty(&mut dst.game, src.game);
    fill_if_empty(&mut dst.description, src.description);
    fill_if_empty(&mut dst.blurb, src.blurb);
    fill_if_empty(&mut dst.author, src.author);
    fill_if_empty(&mut dst.cover, src.cover);
    fill_if_empty(&mut dst.hero, src.hero);
    fill_if_empty(&mut dst.origin, src.origin);
    if dst.features.is_empty() {
        dst.features = src.features;
    }
}

fn fill_if_empty(dst: &mut Option<String>, src: Option<String>) {
    let empty = dst.as_deref().is_none_or(|s| s.trim().is_empty());
    if empty {
        *dst = src.filter(|s| !s.trim().is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::QuiverInfo;

    #[test]
    fn merges_matching_repo_and_appends_quiver_only_entries() {
        let primary = crate::catalog::parse_bytes(
            br#"{
                "origins": [{"id": "n64", "name": "Nintendo 64"}],
                "apps": [{
                    "id": "shipwright",
                    "name": "Ship of Harkinian",
                    "origin": "n64",
                    "repo": "HarbourMasters/Shipwright",
                    "systems": ["windows"]
                }]
            }"#,
        )
        .unwrap();

        let quiver = vec![
            CatalogEntry {
                id: "quiver:q_soh".into(),
                name: "Ship of Harkinian".into(),
                origin: Some("n64".into()),
                repo: Some("harbourmasters/shipwright".into()),
                cover: Some("https://cdn.example/soh.webp".into()),
                systems: vec!["linux".into(), "windows".into()],
                sources: vec![CatalogSource::Quiver],
                quiver: Some(QuiverInfo {
                    catalog_id: "q_soh".into(),
                    slug: "ship-of-harkinian".into(),
                    version: Some("9.3.3".into()),
                    pinned: true,
                    installable_systems: vec!["linux".into(), "windows".into()],
                    ..Default::default()
                }),
                ..Default::default()
            },
            CatalogEntry {
                id: "quiver:q_only".into(),
                name: "Quiver Exclusive".into(),
                origin: Some("gc".into()),
                repo: Some("Team/Exclusive".into()),
                systems: vec!["linux".into()],
                sources: vec![CatalogSource::Quiver],
                quiver: Some(QuiverInfo {
                    catalog_id: "q_only".into(),
                    slug: "quiver-exclusive".into(),
                    version: Some("1.0".into()),
                    pinned: true,
                    installable_systems: vec!["linux".into()],
                    ..Default::default()
                }),
                ..Default::default()
            },
        ];

        let merged = merge_all_catalogs(primary, quiver, Vec::new());
        assert_eq!(merged.apps.len(), 2);

        let soh = merged.find("shipwright").unwrap();
        assert_eq!(
            soh.sources,
            vec![CatalogSource::RecompLauncher, CatalogSource::Quiver]
        );
        assert_eq!(soh.cover.as_deref(), Some("https://cdn.example/soh.webp"));
        assert!(soh.supports_system("linux"));
        assert!(soh.quiver.is_some());

        let excl = merged.find("quiver:q_only").unwrap();
        assert_eq!(excl.sources, vec![CatalogSource::Quiver]);
        assert!(
            merged
                .origins
                .iter()
                .any(|o| o.id == "gc" && o.name == "GameCube")
        );
    }

    #[test]
    fn merge_all_deduplicates_unbaked_by_origin_and_title_group_and_appends_unique() {
        use crate::catalog::UnbakedInfo;

        let primary = crate::catalog::parse_bytes(
            br#"{
                "origins": [{"id": "n64", "name": "Nintendo 64"}],
                "titles": [{
                    "id": "zelda-oot",
                    "name": "The Legend of Zelda: Ocarina of Time",
                    "origin": "n64",
                    "pick": "pc:shipwright",
                    "pc": ["shipwright", "oot-alt"]
                }],
                "apps": [
                    {
                        "id": "shipwright",
                        "name": "Ship of Harkinian",
                        "title": "zelda-oot",
                        "origin": "n64",
                        "repo": "HarbourMasters/Shipwright",
                        "systems": ["linux", "windows"]
                    },
                    {
                        "id": "oot-alt",
                        "name": "OoT Alt",
                        "title": "zelda-oot",
                        "origin": "n64",
                        "repo": "example/oot-alt",
                        "systems": ["windows"]
                    }
                ]
            }"#,
        )
        .unwrap();

        let unbaked = vec![
            CatalogEntry {
                id: "unbaked:ocarina-of-time".into(),
                name: "Legend of Zelda: Ocarina of Time".into(),
                game: Some("Legend of Zelda: Ocarina of Time".into()),
                origin: Some("n64".into()),
                stars: Some(6100),
                systems: vec!["windows".into(), "linux".into()],
                tags: vec!["Matching decomp".into()],
                about: Some(AboutInfo {
                    released: Some("1998".into()),
                    ..Default::default()
                }),
                sources: vec![CatalogSource::Unbaked],
                unbaked: Some(UnbakedInfo {
                    slug: "ocarina-of-time".into(),
                    methods: vec!["Matching decomp".into()],
                    toolchains: vec![],
                    native_build: true,
                }),
                ..Default::default()
            },
            CatalogEntry {
                id: "unbaked:unique-saturn".into(),
                name: "Panzer Dragoon".into(),
                game: Some("Panzer Dragoon".into()),
                origin: Some("Sega Saturn".into()),
                systems: vec!["windows".into()],
                sources: vec![CatalogSource::Unbaked],
                unbaked: Some(UnbakedInfo {
                    slug: "unique-saturn".into(),
                    methods: vec!["Static recomp".into()],
                    toolchains: vec![],
                    native_build: true,
                }),
                ..Default::default()
            },
        ];

        let merged = merge_all_catalogs(primary, Vec::new(), unbaked);
        assert_eq!(merged.apps.len(), 3, "Ocarina of Time must not duplicate");

        let soh = merged.find("shipwright").unwrap();
        assert_eq!(
            soh.sources,
            vec![CatalogSource::RecompLauncher, CatalogSource::Unbaked]
        );
        assert_eq!(
            soh.unbaked.as_ref().map(|u| u.slug.as_str()),
            Some("ocarina-of-time")
        );
        assert_eq!(soh.stars, Some(6100));
        assert_eq!(
            soh.about.as_ref().and_then(|a| a.released.as_deref()),
            Some("1998")
        );

        let uniq = merged.find("unbaked:unique-saturn").unwrap();
        assert_eq!(uniq.origin.as_deref(), Some("saturn"));
        assert_eq!(uniq.sources, vec![CatalogSource::Unbaked]);
        assert!(
            merged
                .origins
                .iter()
                .any(|o| o.id == "saturn" && o.name == "Sega Saturn")
        );
    }
}
