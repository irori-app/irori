//! Installed emulator and RetroArch core update discovery, preferring the
//! pre-resolved `releases-index.v2.json` catalog for official default-channel
//! engines before falling back to direct per-engine forge queries.

use std::collections::HashMap;

use anyhow::Result;
use irori_engines::discovery::Origin;
use irori_engines::{releases, retroarch};

use super::{
    ComponentKind, ComponentUpdate, Target, engine_update_entry, flatpak_update_entry,
    flatpak_updates,
};
use crate::Backend;

impl Backend {
    pub(super) async fn find_engine_component_updates(
        &self,
        check: irori_core_io::github_releases::CheckKind,
    ) -> (Vec<ComponentUpdate>, Vec<anyhow::Error>) {
        let mut found = Vec::new();
        let mut errors = Vec::new();
        let engines = self.engine_statuses().await;
        let from_flatpak = engines
            .iter()
            .flat_map(|s| &s.installations)
            .any(|i| i.origin == Origin::Flatpak);
        let flatpak = if from_flatpak {
            flatpak_updates().await
        } else {
            HashMap::new()
        };
        let has_checkable_engines = engines.iter().any(|s| {
            s.newest_managed().is_some()
                || s.external_portable
                    .as_ref()
                    .and_then(|e| e.version.as_deref())
                    .is_some()
        });
        let engine_index = if has_checkable_engines
            && check == irori_core_io::github_releases::CheckKind::Automatic
        {
            self.load_engine_releases_index().await
        } else {
            None
        };
        for status in engines {
            for install in status
                .installations
                .iter()
                .filter(|i| i.origin == Origin::Flatpak)
            {
                let Some(app) = install.flatpak.as_deref() else {
                    continue;
                };
                let Some(version) = flatpak.get(app) else {
                    continue;
                };
                let managed = status.managed_flatpak.as_deref() == Some(app);
                found.push(flatpak_update_entry(
                    app,
                    &status.manifest.name,
                    version,
                    managed,
                    status.effective_track_only,
                ));
            }
            match retroarch::check_core_updates(&status.cores).await {
                Ok(Some(update)) => found.push(ComponentUpdate {
                    id: "retroarch-cores".to_string(),
                    kind: ComponentKind::Cores,
                    name: status.manifest.name.clone(),
                    installed: update.oldest,
                    latest: update.newest,
                    // Nightly builds move the date daily; the set of cores
                    // says whether this is still what was skipped.
                    skip_key: update.cores.join(","),
                    skipped: false,
                    external: false,
                    in_place: false,
                    notes_url: None,
                    target: Target::Cores(update.cores),
                }),
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
            let (have, in_place_external) = if let Some(v) = status.newest_managed() {
                (v.to_string(), false)
            } else if let Some(v) = status
                .external_portable
                .as_ref()
                .and_then(|e| e.version.as_deref())
            {
                (v.to_string(), true)
            } else {
                continue;
            };
            let id = status.manifest.id.clone();
            match self
                .resolve_engine_releases_for_check(&status, engine_index.as_ref(), check)
                .await
            {
                Ok(list) => {
                    let Some(newest) = list
                        .into_iter()
                        .next()
                        .filter(|r| releases::compare_versions(&r.version, &have).is_gt())
                    else {
                        continue;
                    };
                    found.push(engine_update_entry(
                        &id,
                        &status.manifest.name,
                        have,
                        newest,
                        status.effective_track_only,
                        in_place_external,
                    ));
                }
                Err(e) => errors.push(e),
            }
        }
        (found, errors)
    }

    async fn load_engine_releases_index(&self) -> Option<irori_engines::catalog::ReleasesIndex> {
        if !self.isolated && self.is_online() {
            match irori_engines::catalog::fetch_releases_index(false).await {
                Ok(index) => Some(index),
                Err(e) => {
                    tracing::debug!("releases-index.v2.json unavailable: {e:#}");
                    irori_engines::catalog::cached_releases_index()
                }
            }
        } else {
            irori_engines::catalog::cached_releases_index()
        }
    }

    pub(super) async fn resolve_engine_releases_for_check(
        &self,
        status: &crate::engines::EngineStatus,
        index: Option<&irori_engines::catalog::ReleasesIndex>,
        check: irori_core_io::github_releases::CheckKind,
    ) -> Result<Vec<releases::Release>> {
        let id = &status.manifest.id;
        if check == irori_core_io::github_releases::CheckKind::Manual {
            return self.engine_releases_with_kind(id, true, check).await;
        }
        let can_use_index = !status.channel_overridden
            && status.origin == irori_engines::CatalogOrigin::Official
            && !irori_engines::catalog::has_user_override(id);
        if can_use_index
            && let Some(list) =
                index.and_then(|idx| idx.releases_for(id, irori_engines::Host::current()))
        {
            return Ok(list.to_vec());
        }
        self.engine_releases_with_kind(id, false, check).await
    }
}
