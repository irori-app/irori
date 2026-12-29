//! Removing an installed collection: what it holds, what else uses those
//! mods, and taking out the ones the user picked.

use anyhow::{Result, bail};
use irori_core::GameId;
use irori_mods::collection_record::{
    CollectionMember, adopt, enabled_count, record_member, removals, set_enabled,
};
use irori_mods::{ModLibrary, ModSource};

pub use irori_mods::collection_record::Removal as CollectionRemovalMod;

use super::super::lock_for;
use crate::Svc;

/// What removing a collection would touch.
#[derive(Debug, Clone, Default)]
pub struct CollectionRemoval {
    /// Irori noted the install. Without that, the mods are found by the
    /// collection's files and other such installs are not known.
    pub tracked: bool,
    pub mods: Vec<CollectionRemovalMod>,
}

/// An installed collection, completely or in part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledCollectionSummary {
    pub slug: String,
    pub name: String,
    /// Its mods that are still installed.
    pub mods: usize,
    /// Of the mods it switches, how many the current profile has on.
    pub active: usize,
    pub switched: usize,
    /// Nexus Mods has a newer revision. Only
    /// [`Svc::installed_collections_checked`] looks.
    pub update: bool,
}

/// Where a collection stands in the current profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionActivity {
    Active,
    Partly,
    Inactive,
}

impl InstalledCollectionSummary {
    pub fn activity(&self) -> CollectionActivity {
        match self.active {
            0 => CollectionActivity::Inactive,
            n if n >= self.switched => CollectionActivity::Active,
            _ => CollectionActivity::Partly,
        }
    }
}

impl Svc<'_> {
    /// The game's installed collections that still have mods.
    pub async fn installed_collections(
        &self,
        id: &GameId,
    ) -> Result<Vec<InstalledCollectionSummary>> {
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || {
            let (list, all) = (lib.load()?, lib.collections()?);
            Ok(all
                .iter()
                .map(|c| {
                    let (active, switched) = enabled_count(&list, &all, &c.slug);
                    InstalledCollectionSummary {
                        slug: c.slug.clone(),
                        name: c.name.clone(),
                        mods: removals(&list, &all, &c.slug, &[]).len(),
                        active,
                        switched,
                        update: false,
                    }
                })
                .filter(|c| c.mods > 0)
                .collect())
        })
        .await?
    }

    /// See [`removals`]; `file_ids` are the collection's Nexus files.
    pub async fn collection_removal(
        &self,
        id: &GameId,
        slug: String,
        file_ids: Vec<u64>,
    ) -> Result<CollectionRemoval> {
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || {
            let (list, all) = (lib.load()?, lib.collections()?);
            Ok(CollectionRemoval {
                tracked: all.iter().any(|c| c.slug == slug),
                mods: removals(&list, &all, &slug, &file_ids),
            })
        })
        .await?
    }

    /// Switch an installed collection on or off in the current profile.
    /// Returns how many of its mods stay on because something else needs them.
    pub async fn set_collection_enabled(
        &self,
        id: &GameId,
        slug: String,
        on: bool,
    ) -> Result<usize> {
        let lib = ModLibrary::for_game(id);
        let all = self.spawn_blocking(move || lib.collections()).await??;
        let mut kept = 0;
        self.edit_mods(id, |list| {
            let before: Vec<bool> = list.mods.iter().map(|m| m.enabled).collect();
            kept = set_enabled(list, &all, &slug, on);
            list.mods.iter().map(|m| m.enabled).ne(before)
        })
        .await?;
        Ok(kept)
    }

    /// Remove the mods in `remove` and forget the collection `slug`. The mods
    /// left out stay installed.
    pub async fn uninstall_collection(
        &self,
        id: &GameId,
        slug: String,
        remove: Vec<String>,
    ) -> Result<()> {
        self.remove_reviewed(id, slug, remove, None)
            .await
            .map(|_| ())
    }
    pub(crate) async fn remove_reviewed(
        &self,
        id: &GameId,
        slug: String,
        remove: Vec<String>,
        review: Option<Vec<CollectionRemovalMod>>,
    ) -> Result<String> {
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        let lib = ModLibrary::for_game(id);
        let result = self
            .spawn_blocking(move || lib.remove_collection_checked(slug, remove, review.as_deref()))
            .await?;
        self.mods_changed(id);
        result
    }
    pub(crate) async fn restore_collection(&self, id: &GameId, token: String) -> Result<()> {
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || lib.undo_collection_removal(&token))
            .await??;
        self.mods_changed(id);
        Ok(())
    }
    pub(crate) async fn last_collection_removal(
        &self,
        id: &GameId,
    ) -> Result<Option<(String, String)>> {
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || lib.last_collection_removal())
            .await?
    }

    /// Note a collection that was installed completely before Irori kept a
    /// record, so the store can mark it. A failure only costs the mark.
    pub async fn adopt_collection(
        &self,
        id: &GameId,
        slug: String,
        name: String,
        required: Vec<u64>,
        file_ids: Vec<u64>,
        revision: u32,
    ) {
        if let Err(e) = self
            .note_earlier_install(id, slug, name, required, file_ids, revision)
            .await
        {
            tracing::warn!("noting an earlier collection install: {e:#}");
        }
    }

    async fn note_earlier_install(
        &self,
        id: &GameId,
        slug: String,
        name: String,
        required: Vec<u64>,
        file_ids: Vec<u64>,
        revision: u32,
    ) -> Result<()> {
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let adopted = self
            .spawn_blocking(move || -> Result<bool> {
                let (list, mut all) = (lib.load()?, lib.collections()?);
                let new = adopt(
                    &list, &mut all, &slug, &name, &required, &file_ids, revision,
                );
                if new {
                    lib.save_collections(&all)?;
                }
                Ok(new)
            })
            .await??;
        if adopted {
            self.mods_changed(id);
        }
        Ok(())
    }

    /// Note the revision a finished run of the collection installed.
    pub(super) async fn record_collection_revision(
        &self,
        id: &GameId,
        slug: String,
        revision: u32,
        complete: bool,
    ) -> Result<()> {
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || -> Result<()> {
            let mut all = lib.collections()?;
            if let Some(found) = all.iter_mut().find(|c| c.slug == slug) {
                found.ran(revision, complete);
                lib.save_collections(&all)?;
            }
            Ok(())
        })
        .await??;
        self.mods_changed(id);
        Ok(())
    }

    /// Note an installed mod of the collection as soon as it is there, so a
    /// run that stops half way can be removed too.
    pub(super) async fn record_collection_mod(
        &self,
        id: &GameId,
        slug: String,
        name: String,
        source: ModSource,
        added: bool,
    ) -> Result<()> {
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || -> Result<()> {
            let list = lib.load()?;
            let exact = list.mods.iter().find(|m| m.source == source);
            let Some(entry) = exact.or_else(|| list.find_source(&source)) else {
                return Ok(());
            };
            let member = CollectionMember {
                id: entry.id.clone(),
                source: entry.source.clone(),
                added,
            };
            let mut all = lib.collections()?;
            let profile = list.active_profile.as_deref();
            record_member(&mut all, &slug, &name, profile, member);
            lib.save_collections(&all)
        })
        .await??;
        self.mods_changed(id);
        Ok(())
    }
}
