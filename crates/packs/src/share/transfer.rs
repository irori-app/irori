use super::Review;
use crate::{
    PackManifest, PackTarget, PacksService, ValidationProfile, archive,
    composition::{PackComposition, PackSlotKind},
    crypto::sha256_hex,
    local::{LocalReview, review_local_source},
    validate::read_bounded_no_symlink,
};
use anyhow::{Context, Result, ensure};
use irori_core::settings::PackSlotsPrefs;
use std::{fs, io::Write as _, path::Path, sync::Arc};
use tempfile::{NamedTempFile, tempdir};

/// The immutable bytes used for the isolated test, save and release preparation.
#[derive(Clone)]
pub struct Export {
    bytes: Arc<[u8]>,
    manifest: Arc<PackManifest>,
    digest: String,
}

impl Review {
    /// Worker only. Stage in an empty directory, validate both the inputs and
    /// the final compressed archive before offering a destination picker.
    pub fn build(&self) -> Result<Export> {
        let tmp = tempdir()?;
        let dir = tmp.path().join("source");
        let zip = tmp.path().join("appearance.irori-pack.zip");
        fs::create_dir(&dir)?;
        fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&self.manifest)?,
        )?;
        fs::write(dir.join("preview.png"), self.preview()?)?;
        for file in &self.media {
            let path = dir.join(file.kind().path());
            fs::create_dir_all(path.parent().context("media directory")?)?;
            fs::write(path, file.data.as_ref())?;
        }
        archive::build_pack_archive(&dir, &zip)?;
        archive::validate_pack_zip(&zip, ValidationProfile::HubStrict)?.into_result()?;
        let bytes = read_bounded_no_symlink(&zip, archive::MAX_PACK_UNPACKED_BYTES as usize)?;
        Ok(Export {
            digest: sha256_hex(&bytes),
            bytes: bytes.into(),
            manifest: Arc::new(self.manifest.clone()),
        })
    }
}

impl Export {
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn size(&self) -> usize {
        self.bytes.len()
    }
    pub fn manifest(&self) -> &PackManifest {
        &self.manifest
    }
    pub fn filename(&self) -> String {
        format!("{}.irori-pack.zip", self.manifest.id)
    }

    pub fn save_new(&self, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = NamedTempFile::new_in(parent)?;
        temp.write_all(&self.bytes)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path)
            .context("choose a new filename")?;
        Ok(())
    }

    /// Exercise the real local import and each visual slot against a fresh
    /// profile. No running service, user directories, code or network involved.
    pub fn test_locally(&self) -> Result<()> {
        let tmp = tempdir()?;
        let zip = tmp.path().join(self.filename());
        self.save_new(&zip)?;
        let service = PacksService::new(tmp.path().join("packs"));
        let LocalReview::Pack(review) = review_local_source(&zip)? else {
            anyhow::bail!("expected a declarative pack");
        };
        ensure!(
            review.manifest() == self.manifest(),
            "manifest changed in transit"
        );
        let installed = review.install(&service)?;
        let slots = PackSlotsPrefs {
            primary_pack: Some(installed.manifest.id),
            ..Default::default()
        };
        let view = PackComposition::saved(&service, &slots);
        for (target, slot) in [
            (PackTarget::Desktop, PackSlotKind::Desktop),
            (PackTarget::Bigpicture, PackSlotKind::BigPicture),
        ] {
            ensure!(
                self.manifest.targets.contains(&target) == view.get(slot).is_some(),
                "surface mismatch"
            );
        }
        Ok(())
    }
}
