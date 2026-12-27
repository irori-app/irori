//! Merging RecompLauncher and Quiver catalogs into one deduplicated catalog.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::catalog::{Catalog, CatalogEntry, CatalogSource, Origin};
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

/// Merge Quiver entries into a primary RecompLauncher catalog.
///
/// Entries sharing a unique repository key (`github.com/owner/repo` or
/// `gitlab.com/path`) are merged in-place so the primary entry keeps its
/// `titles` grouping, `boot` BYOD spec, IGDB metadata, and handheld reports
/// while gaining Quiver's verified build metadata and missing artwork.
/// Entries present only in Quiver are appended with normalized console origins.
pub fn merge_catalogs(mut primary: Catalog, quiver_entries: Vec<CatalogEntry>) -> Catalog {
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

    if quiver_entries.is_empty() {
        return primary;
    }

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

    let mut known_ids: HashSet<String> =
        HashSet::with_capacity(primary.apps.len() + quiver_entries.len());
    for e in &primary.apps {
        known_ids.insert(e.id.clone());
    }
    let mut known_origins: HashSet<String> = primary
        .origins
        .iter()
        .map(|o| consoles::canonical(&o.id))
        .filter(|s| !s.is_empty())
        .collect();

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
        if let Some(canon) = q.origin.as_deref().filter(|s| !s.is_empty())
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
        known_ids.insert(q.id.clone());
        primary.apps.push(Arc::new(q));
    }

    primary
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

        let merged = merge_catalogs(primary, quiver);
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
}
