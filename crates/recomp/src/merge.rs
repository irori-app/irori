//! Merging RecompLauncher and Quiver catalogs into one deduplicated catalog.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::catalog::{Catalog, CatalogEntry, CatalogSource, Origin};
use crate::consoles;

/// Merge Quiver entries into a primary RecompLauncher catalog.
///
/// Entries sharing a unique repository key (`github.com/owner/repo` or
/// `gitlab.com/path`) are merged in-place so the primary entry keeps its
/// `titles` grouping, `boot` BYOD spec, IGDB metadata, and handheld reports
/// while gaining Quiver's verified build metadata and missing artwork.
/// Entries present only in Quiver are appended with normalized console origins.
pub fn merge_catalogs(mut primary: Catalog, quiver_entries: Vec<CatalogEntry>) -> Catalog {
    // Normalize primary origins and mark entries as originating from RecompLauncher.
    let mut apps: Vec<CatalogEntry> = primary
        .apps
        .into_iter()
        .map(|arc| {
            let mut e = Arc::unwrap_or_clone(arc);
            if e.sources.is_empty() {
                e.sources.push(CatalogSource::RecompLauncher);
            }
            if let Some(orig) = e.origin.as_deref() {
                let canon = consoles::canonical(orig);
                if !canon.is_empty() {
                    e.origin = Some(canon);
                }
            }
            e
        })
        .collect();

    if quiver_entries.is_empty() {
        primary.apps = apps.into_iter().map(Arc::new).collect();
        return primary;
    }

    let primary_counts = count_projects(&apps);
    let quiver_counts = count_projects(&quiver_entries);
    let primary_index: HashMap<String, usize> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.project_key().map(|k| (k, i)))
        .collect();

    let mut known_ids: HashSet<String> = apps.iter().map(|e| e.id.clone()).collect();
    let mut known_origins: HashSet<String> = primary
        .origins
        .iter()
        .map(|o| consoles::canonical(&o.id))
        .filter(|s| !s.is_empty())
        .collect();

    for mut q in quiver_entries {
        if let Some(key) = q.project_key()
            && primary_counts.get(&key).copied() == Some(1)
            && quiver_counts.get(&key).copied() == Some(1)
            && let Some(&idx) = primary_index.get(&key)
        {
            merge_into(&mut apps[idx], q);
            continue;
        }
        if known_ids.contains(&q.id) {
            continue;
        }
        if q.sources.is_empty() {
            q.sources.push(CatalogSource::Quiver);
        }
        if let Some(orig) = q.origin.as_deref() {
            let canon = consoles::canonical(orig);
            if !canon.is_empty() {
                q.origin = Some(canon.clone());
                if known_origins.insert(canon.clone()) {
                    let name = consoles::display_name(&canon)
                        .map(str::to_owned)
                        .unwrap_or_else(|| canon.to_ascii_uppercase());
                    primary.origins.push(Origin { id: canon, name });
                }
            }
        }
        known_ids.insert(q.id.clone());
        apps.push(q);
    }

    primary.apps = apps.into_iter().map(Arc::new).collect();
    primary
}

fn count_projects(entries: &[CatalogEntry]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for entry in entries {
        if let Some(key) = entry.project_key() {
            *counts.entry(key).or_default() += 1;
        }
    }
    counts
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
