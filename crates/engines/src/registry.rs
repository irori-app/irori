//! Multi-layer engine manifest registry:
//!
//! 1. **Official layer:** bundled `BUILT_IN` manifests merged with the cached
//!    remote `engines-catalog.v2.json` (allowing new official emulators and
//!    pattern fixes without an Irori binary release).
//! 2. **Subscribed JSON catalogs:** enabled user subscriptions cached under
//!    `<cache>/engines/catalog/sub-<id>/catalog.json`. Collisions with
//!    official IDs are strictly rejected so external catalogs can never hijack
//!    official emulators.
//! 3. **Local overrides & custom emulators:** `<config>/engines/<id>.json`
//!    (RFC 7396 merge patch over an official/subscribed manifest, or a whole
//!    custom manifest).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anyhow::Context as _;
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde_json::Value;

use crate::catalog_sources::{
    CatalogOrigin, cached_official_catalog, cached_subscription_manifests, load_subscriptions,
};
use crate::manifest::{self, EngineManifest};

struct RegistryData {
    manifests: Arc<Vec<Arc<EngineManifest>>>,
    origins: BTreeMap<String, CatalogOrigin>,
}

static REGISTRY: Lazy<RwLock<RegistryData>> = Lazy::new(|| RwLock::new(load_registry()));

/// Every engine, official ones first, then subscribed catalogs, then custom
/// user emulators, with local overrides applied.
pub fn engines() -> Arc<Vec<Arc<EngineManifest>>> {
    REGISTRY.read().manifests.clone()
}

/// Look up a single engine manifest by id.
pub fn engine(id: &str) -> Option<Arc<EngineManifest>> {
    REGISTRY
        .read()
        .manifests
        .iter()
        .find(|m| m.id == id)
        .cloned()
}

/// Origin of `id` in the active registry.
pub fn engine_origin(id: &str) -> CatalogOrigin {
    REGISTRY
        .read()
        .origins
        .get(id)
        .cloned()
        .unwrap_or(CatalogOrigin::Official)
}

/// Reload manifests from disk (after editing overrides, importing JSON, or
/// syncing remote/subscribed catalogs).
pub fn reload() {
    *REGISTRY.write() = load_registry();
}

fn load_registry() -> RegistryData {
    let built_in = crate::unpack_built_in_manifests();
    let remote_official: BTreeMap<String, EngineManifest> = cached_official_catalog()
        .into_iter()
        .map(|m| (m.id.clone(), m))
        .collect();
    let overrides = read_overrides();
    let override_map: BTreeMap<String, Value> = overrides.iter().cloned().collect();

    let mut out: Vec<Arc<EngineManifest>> = Vec::with_capacity(built_in.len());
    let mut origins: BTreeMap<String, CatalogOrigin> = BTreeMap::new();
    let mut official_ids: BTreeSet<String> = BTreeSet::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();

    // 1a. Built-in official engines (updated by cached remote official catalog
    // when present, then patched by local user override).
    for (id, json) in &built_in {
        official_ids.insert(id.clone());
        let base_manifest: Option<EngineManifest> = remote_official
            .get(id)
            .cloned()
            .or_else(|| irori_core_io::json_store::from_str::<EngineManifest>(json).ok());
        let Some(base) = base_manifest else {
            tracing::error!("built-in engine {id} does not parse");
            continue;
        };
        let (final_manifest, origin) = apply_local_patch(id, base, override_map.get(id));
        seen_ids.insert(final_manifest.id.clone());
        origins.insert(final_manifest.id.clone(), origin);
        out.push(Arc::new(final_manifest));
    }

    // 1b. Additional official engines delivered via cached remote
    // `engines-catalog.v2.json` that weren't bundled into this binary yet.
    for (id, manifest) in remote_official {
        if official_ids.contains(&id) {
            continue;
        }
        official_ids.insert(id.clone());
        let (final_manifest, origin) = apply_local_patch(&id, manifest, override_map.get(&id));
        seen_ids.insert(final_manifest.id.clone());
        origins.insert(final_manifest.id.clone(), origin);
        out.push(Arc::new(final_manifest));
    }

    // 2. Enabled subscribed JSON catalogs (strictly blocked from overwriting
    // any official ID).
    for sub in load_subscriptions().into_iter().filter(|s| s.enabled) {
        for manifest in cached_subscription_manifests(&sub.id) {
            if official_ids.contains(&manifest.id) {
                tracing::warn!(
                    "subscribed catalog {:?} tried to override official engine {}; ignored",
                    sub.name,
                    manifest.id
                );
                continue;
            }
            if seen_ids.contains(&manifest.id) {
                continue;
            }
            let id = manifest.id.clone();
            let (final_manifest, patched_origin) =
                apply_local_patch(&id, manifest, override_map.get(&id));
            let origin = match patched_origin {
                CatalogOrigin::LocalOverride => CatalogOrigin::LocalOverride,
                _ => CatalogOrigin::Subscribed {
                    id: sub.id.clone(),
                    name: sub.name.clone(),
                },
            };
            seen_ids.insert(final_manifest.id.clone());
            origins.insert(final_manifest.id.clone(), origin);
            out.push(Arc::new(final_manifest));
        }
    }

    // 3. Standalone user manifests in `<config>/engines/<id>.json`.
    for (id, value) in overrides {
        if seen_ids.contains(&id) {
            continue;
        }
        match serde_json::from_value::<EngineManifest>(value)
            .context("invalid manifest")
            .and_then(|m| m.validate().map(|()| m))
        {
            Ok(m) if m.id == id => {
                let origin = if m.custom {
                    CatalogOrigin::Custom
                } else {
                    CatalogOrigin::LocalOverride
                };
                seen_ids.insert(m.id.clone());
                origins.insert(m.id.clone(), origin);
                out.push(Arc::new(m));
            }
            Ok(m) => tracing::warn!("engines/{id}.json declares id {}; ignored", m.id),
            Err(e) => tracing::warn!("engines/{id}.json: {e:#}"),
        }
    }

    RegistryData {
        manifests: Arc::new(out),
        origins,
    }
}

fn apply_local_patch(
    id: &str,
    base: EngineManifest,
    patch: Option<&Value>,
) -> (EngineManifest, CatalogOrigin) {
    let Some(patch) = patch else {
        return (base, CatalogOrigin::Official);
    };
    let Ok(mut value) = serde_json::to_value(&base) else {
        return (base, CatalogOrigin::Official);
    };
    manifest::merge_patch(&mut value, patch);
    match serde_json::from_value::<EngineManifest>(value)
        .context("invalid manifest")
        .and_then(|m| m.validate().map(|()| m))
    {
        Ok(m) => (m, CatalogOrigin::LocalOverride),
        Err(e) => {
            tracing::warn!("engine {id}: {e:#}; using base manifest");
            (base, CatalogOrigin::Official)
        }
    }
}

fn read_overrides() -> Vec<(String, Value)> {
    let Ok(entries) = std::fs::read_dir(crate::dirs::overrides()) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Value)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension()? != "json" || path.file_name()? == "state.json" {
                return None;
            }
            let id = path.file_stem()?.to_str()?.to_string();
            let text = std::fs::read_to_string(&path).ok()?;
            match irori_core_io::json_store::from_str(&text) {
                Ok(v) => Some((id, v)),
                Err(e) => {
                    tracing::warn!("{}: {e}", path.display());
                    None
                }
            }
        })
        .collect();
    irori_core::util::sort_by(&mut out, |a, b| a.0.cmp(&b.0));
    out
}
