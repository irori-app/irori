//! Recoverable collection removal. Both directions are serialized by the game lock.
//! Never overwrite a changed profile, a fresh install, or a replacement directory.
use super::{InstalledCollection, ModLibrary, ModList, Removal, removals};
use anyhow::{Context, Result, ensure};
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, path::PathBuf};

#[derive(Serialize, Deserialize)]
struct Journal {
    token: String,
    slug: String,
    list: ModList,
    records: Vec<InstalledCollection>,
    ids: BTreeSet<String>,
    staged: BTreeSet<String>,
}
impl Journal {
    fn after(&self) -> (ModList, Vec<InstalledCollection>) {
        let mut list = self.list.clone();
        list.mods.retain(|m| !self.ids.contains(&m.id));
        for id in &self.ids {
            list.disabled_files.remove(id);
        }
        crate::profiles::sync_active_profile(&mut list);
        let records = self
            .records
            .iter()
            .filter(|r| r.slug != self.slug)
            .cloned()
            .collect();
        (list, records)
    }
    fn staging(&self, lib: &ModLibrary) -> PathBuf {
        lib.root().join(format!(".collection-{}", self.token))
    }
    fn restore(&self, lib: &ModLibrary) -> Result<()> {
        let (after, records) = self.after();
        let current = lib.load()?;
        let collections = lib.collections()?;
        ensure!(
            current == after || current == self.list,
            "Mods or profiles changed since removal"
        );
        ensure!(
            collections == records || collections == self.records,
            "Collections changed since removal"
        );
        uuid::Uuid::parse_str(&self.token)?;
        let dir = self.staging(lib);
        ensure!(
            dir.symlink_metadata()?.file_type().is_dir(),
            "Invalid recovery directory"
        );
        let mut moves = vec![];
        for id in &self.staged {
            let dst = lib.mod_dir(id)?;
            let src = dir.join(id);
            if src.try_exists()? {
                ensure!(
                    src.symlink_metadata()?.file_type().is_dir()
                        && dst.symlink_metadata().is_err()
                        && !dst.try_exists()?,
                    "Cannot replace an existing mod"
                );
                moves.push((src, dst));
            } else {
                ensure!(dst.try_exists()?, "Missing recovery files");
            }
        }
        for (src, dst) in moves {
            fs::rename(src, dst)?;
        }
        lib.save(&self.list)?;
        lib.save_collections(&self.records)?;
        Ok(())
    }
}
impl ModLibrary {
    fn journal_path(&self) -> PathBuf {
        self.root().join("collection-undo.json")
    }
    pub fn last_collection_removal(&self) -> Result<Option<(String, String)>> {
        let journal: Option<Journal> = json_store::read(&self.journal_path())?;
        Ok(journal.map(|j| {
            (
                j.token,
                j.records
                    .iter()
                    .find(|r| r.slug == j.slug)
                    .map(|r| r.name.clone())
                    .unwrap_or(j.slug),
            )
        }))
    }
    fn finish_recovery(&self, j: &Journal) -> Result<()> {
        let dir = j.staging(self);
        let previous = dir.join("previous.json");
        if let Some(prev) = json_store::read::<Journal>(&previous)? {
            json_store::write(&self.journal_path(), &prev)?;
            fs::remove_file(previous)?;
        } else {
            fs::remove_file(self.journal_path())?;
        }
        fs::remove_dir(dir)?;
        Ok(())
    }
    pub fn undo_collection_removal(&self, token: &str) -> Result<()> {
        let j: Journal =
            json_store::read(&self.journal_path())?.context("No collection to restore")?;
        ensure!(j.token == token, "Recovery selection changed");
        j.restore(self)?;
        self.finish_recovery(&j)?;
        Ok(())
    }
    pub fn remove_collection_checked(
        &self,
        slug: String,
        remove: Vec<String>,
        review: Option<&[Removal]>,
    ) -> Result<String> {
        self.remove_with_checkpoint(slug, remove, review, |_| Ok(()))
    }
    fn remove_with_checkpoint(
        &self,
        slug: String,
        remove: Vec<String>,
        review: Option<&[Removal]>,
        mut checkpoint: impl FnMut(usize) -> Result<()>,
    ) -> Result<String> {
        let list = self.load()?;
        let records = self.collections()?;
        let actual = removals(&list, &records, &slug, &[]);
        ensure!(
            records.iter().any(|r| r.slug == slug) && review.is_none_or(|rows| rows == actual),
            "Collection changed. Review it again."
        );
        ensure!(
            remove.iter().all(|id| actual.iter().any(|m| &m.id == id)),
            "Unknown collection member"
        );
        let mut j = Journal {
            staged: BTreeSet::new(),
            token: uuid::Uuid::new_v4().simple().to_string(),
            slug,
            list,
            records,
            ids: remove.into_iter().collect(),
        };
        let dir = j.staging(self);
        for id in &j.ids {
            let path = self.mod_dir(id)?;
            match path.symlink_metadata() {
                Ok(meta) => {
                    ensure!(meta.file_type().is_dir(), "Invalid mod directory");
                    j.staged.insert(id.clone());
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        fs::create_dir(&dir)?;
        if let Some(prev) = json_store::read::<Journal>(&self.journal_path())? {
            json_store::write(&dir.join("previous.json"), &prev)?;
        }
        json_store::write(&self.journal_path(), &j)?;
        let result = (|| -> Result<()> {
            for (index, id) in j.staged.iter().enumerate() {
                checkpoint(index)?;
                fs::rename(self.mod_dir(id)?, dir.join(id))?;
            }
            let (list, records) = j.after();
            self.save(&list)?;
            checkpoint(j.staged.len())?;
            self.save_collections(&records)
        })();
        if let Err(e) = result {
            j.restore(self)
                .with_context(|| format!("Removal failed ({e}); recovery pending"))?;
            self.finish_recovery(&j)?;
            return Err(e);
        }
        Ok(j.token)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{list, record};
    use super::*;
    #[test]
    fn interrupted_removal_rolls_back_files_and_binding() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let lib = ModLibrary::new(temp.path());
        lib.save(&list())?;
        lib.save_collections(&record())?;
        for id in ["own", "shared"] {
            fs::create_dir(lib.mod_dir(id)?)?;
        }
        for at in [1, 2] {
            let error = lib
                .remove_with_checkpoint(
                    "a".into(),
                    vec!["own".into(), "shared".into()],
                    None,
                    |step| {
                        ensure!(step != at, "injected");
                        Ok(())
                    },
                )
                .unwrap_err();
            assert_eq!(error.to_string(), "injected");
            assert_eq!(lib.load()?, list());
            assert_eq!(lib.collections()?, record());
            assert!(lib.last_collection_removal()?.is_none());
            for id in ["own", "shared"] {
                assert!(lib.mod_dir(id)?.is_dir());
            }
        }
        Ok(())
    }
}
