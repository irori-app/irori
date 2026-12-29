//! Whether installed collections and modlists have a newer version online.
//! Answers are kept for an hour, so views can ask whenever they load.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use irori_core::GameId;
use irori_mods::nexus::{self, collections};
use irori_mods::{ModLibrary, wabbajack::Modlist};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use crate::Svc;
use crate::mods::InstalledCollectionSummary;
use crate::wabbajack::InstalledList;

const FRESH: Duration = Duration::from_secs(60 * 60);

type Kept<K, V> = Lazy<Mutex<HashMap<K, (Instant, V)>>>;

/// The latest revision by collection slug.
static REVISIONS: Kept<String, u32> = Lazy::new(Mutex::default);
/// The gallery's modlists by game.
static GALLERY: Kept<GameId, Arc<Vec<Modlist>>> = Lazy::new(Mutex::default);

fn kept<K: std::hash::Hash + Eq, V: Clone>(cache: &Kept<K, V>, key: &K) -> Option<V> {
    let cache = cache.lock();
    let (at, value) = cache.get(key)?;
    (at.elapsed() < FRESH).then(|| value.clone())
}

impl Svc<'_> {
    /// [`Svc::installed_collections`], with those marked that have a newer
    /// revision. A collection that cannot be asked about stays unmarked.
    pub async fn installed_collections_checked(
        &self,
        id: &GameId,
    ) -> Result<Vec<InstalledCollectionSummary>> {
        let mut found = self.installed_collections(id).await?;
        let lib = ModLibrary::for_game(id);
        let records = self.spawn_blocking(move || lib.collections()).await??;
        let key = self.nexus_api_key_opt().await;
        for summary in &mut found {
            let Some(record) = records
                .iter()
                .find(|r| r.slug == summary.slug && r.revision.is_some())
            else {
                continue;
            };
            let latest = match kept(&REVISIONS, &record.slug) {
                Some(latest) => latest,
                None => {
                    match collections::latest_revision(nexus::API, key.as_ref(), &record.slug).await
                    {
                        Ok(latest) => {
                            REVISIONS
                                .lock()
                                .insert(record.slug.clone(), (Instant::now(), latest));
                            latest
                        }
                        Err(e) => {
                            tracing::warn!("checking “{}” for an update: {e:#}", record.name);
                            continue;
                        }
                    }
                }
            };
            summary.update = record.outdated(latest);
        }
        Ok(found)
    }

    /// The game's installed modlists the gallery has another version of,
    /// each with the gallery's list.
    pub async fn wabbajack_updates(&self, id: &GameId) -> Result<Vec<(InstalledList, Modlist)>> {
        let installed = self.wabbajack_installed(id).await?;
        // Without a noted version there is nothing to compare.
        if installed.iter().all(|l| l.version.is_none()) {
            return Ok(Vec::new());
        }
        let lists = match kept(&GALLERY, id) {
            Some(lists) => lists,
            None => {
                let lists = Arc::new(self.wabbajack_lists(id).await?);
                GALLERY
                    .lock()
                    .insert(id.clone(), (Instant::now(), lists.clone()));
                lists
            }
        };
        Ok(installed
            .into_iter()
            .filter_map(|have| {
                let newer = lists.iter().find(|l| have.outdated(l))?.clone();
                Some((have, newer))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;
    use irori_mods::collection_record::{CollectionMember, record_member};
    use irori_mods::{ModList, ModSource, wabbajack};
    use irori_services::Backend;

    use super::*;
    use crate::ModsServiceExt as _;

    #[tokio::test]
    async fn marks_what_has_a_newer_version() -> Result<()> {
        crate::test_paths::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new())?;
        let id = GameId::new(Runner::Gog, "mod-updates");

        let tmp = tempfile::tempdir()?;
        let folder = tmp.path().join("list");
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("ModOrganizer.exe"), "exe")?;
        let lists = |version: &str| {
            let body = format!(
                r#"[{{"title":"T","game":"skyrimspecialedition","version":"{version}","links":{{"machineURL":"t"}}}}]"#
            );
            wabbajack::parse_lists("repo", body.as_bytes())
        };
        Svc(&backend)
            .add_list(&id, Some(("repo/t".into(), "1.0".into())), None, folder)
            .await?;
        for (version, outdated) in [("1.0", false), ("1.1", true)] {
            let gallery = Arc::new(lists(version)?);
            GALLERY.lock().insert(id.clone(), (Instant::now(), gallery));
            assert_eq!(
                backend.wabbajack_updates(&id).await?.len(),
                usize::from(outdated)
            );
        }

        let lib = ModLibrary::for_game(&id);
        let entry = serde_json::from_value(serde_json::json!({
            "id": "m", "name": "M", "enabled": true,
            "source": { "kind": "archive", "fileName": "m.zip" },
        }))?;
        lib.save(&ModList {
            mods: vec![entry],
            ..ModList::default()
        })?;
        let mut all = Vec::new();
        let member = CollectionMember {
            id: "m".into(),
            source: ModSource::Archive {
                file_name: "m.zip".into(),
            },
            added: true,
        };
        record_member(&mut all, "updates-test", "C", None, member);
        for c in &mut all {
            c.ran(3, true);
        }
        lib.save_collections(&all)?;
        for (latest, outdated) in [(3, false), (4, true)] {
            REVISIONS
                .lock()
                .insert("updates-test".into(), (Instant::now(), latest));
            let found = backend.installed_collections_checked(&id).await?;
            assert_eq!(found.first().map(|c| c.update), Some(outdated));
        }
        Ok(())
    }
}
