use super::Review;
use crate::scenes::templates::Templates;

/// One local, data-only definition. The importing destination validates its
/// identity, bindings and budgets before exposing it in the gallery.
pub fn load_card(path: &Path) -> Result<Templates> {
    let data = read_bounded_no_symlink(path, 64 * 1024)?;
    Ok(serde_json::from_slice(&data)?)
}
pub fn save_card(path: &Path, card: &Templates) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(card)?;
    ensure!(bytes.len() <= 64 * 1024, "component exceeds 64 KiB");
    save_new(path, &bytes)
}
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
    pub(crate) bytes: Arc<[u8]>,
    manifest: Arc<PackManifest>,
    digest: String,
}

impl Review {
    /// Worker only. Stage in an empty directory, validate both the inputs and
    /// the final compressed archive before offering a destination picker.
    pub fn build(&self) -> Result<Export> {
        self.build_with_preview().map(|(export, _)| export)
    }

    /// Return the very same image embedded in the archive for the review sheet.
    pub fn build_with_preview(&self) -> Result<(Export, Vec<u8>)> {
        let tmp = tempdir()?;
        let dir = tmp.path().join("source");
        let zip = tmp.path().join("appearance.irori-pack.zip");
        fs::create_dir(&dir)?;
        fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&self.manifest)?,
        )?;
        let png = self.preview()?;
        fs::write(dir.join("preview.png"), &png)?;
        for file in &self.media {
            let path = dir.join(file.kind().path());
            fs::create_dir_all(path.parent().context("media directory")?)?;
            fs::write(path, file.data.as_ref())?;
        }
        archive::build_pack_archive(&dir, &zip)?;
        archive::validate_pack_zip(&zip, ValidationProfile::HubStrict)?.into_result()?;
        let bytes = read_bounded_no_symlink(&zip, archive::MAX_PACK_UNPACKED_BYTES as usize)?;
        Ok((
            Export {
                digest: sha256_hex(&bytes),
                bytes: bytes.into(),
                manifest: Arc::new(self.manifest.clone()),
            },
            png,
        ))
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
        // Only stable, numeric Studio releases can affect a suggested path.
        let suffix = super::studio::PackVersion::read(&self.manifest.version)
            .unwrap_or_default()
            .filename_suffix();
        format!("{}{suffix}.irori-pack.zip", self.manifest.id)
    }

    pub fn save_new(&self, path: &Path) -> Result<()> {
        save_new(path, &self.bytes)
    }

    /// Exercise the real local import and each visual slot against a fresh
    /// profile. No running service, user directories, code or network involved.
    pub fn test_locally(&self) -> Result<()> {
        let tmp = tempdir()?;
        let service = PacksService::new(tmp.path().join("packs"));
        self.import_copy(&service)?;
        Ok(())
    }

    /// Install exactly the validated Studio archive, never update an existing package.
    /// Always called on a worker after explicit local installation consent.
    pub fn import_copy(&self, service: &PacksService) -> Result<crate::InstalledPack> {
        let tmp = tempdir()?;
        let zip = tmp.path().join(self.filename());
        self.save_new(&zip)?;
        let LocalReview::Pack(review) = review_local_source(&zip)? else {
            anyhow::bail!("expected a declarative pack");
        };
        ensure!(
            review.manifest() == self.manifest(),
            "manifest changed in transit"
        );
        review.ensure_available(service)?;
        let installed = review.install(service)?;
        let slots = PackSlotsPrefs {
            primary_pack: Some(installed.manifest.id.clone()),
            ..Default::default()
        };
        let view = PackComposition::saved(service, &slots);
        for (target, slot) in [
            (PackTarget::Desktop, PackSlotKind::Desktop),
            (PackTarget::Bigpicture, PackSlotKind::BigPicture),
        ] {
            ensure!(
                self.manifest.targets.contains(&target) == view.get(slot).is_some(),
                "surface mismatch"
            );
        }
        Ok(installed)
    }
}

/// Select only the visual fields of the legacy TV theme. In particular, the
/// base64 image and private shelf lists are never deserialized or decoded.
pub fn legacy_visual(path: &Path) -> Result<String> {
    #[derive(serde::Deserialize)]
    struct Visual {
        format: String,
        version: u32,
        colors: Option<serde_json::Value>,
        font: Option<String>,
        covers: Option<serde_json::Value>,
    }
    let source = read_bounded_no_symlink(path, 12 * 1024 * 1024)?;
    let v: Visual = serde_json::from_slice(&source)?;
    let object = || serde_json::json!({});
    let data = serde_json::json!({
        "format":v.format,"version":v.version,"name":"Preview",
        "colors":v.colors.unwrap_or_else(object),"font":v.font,"covers":v.covers.unwrap_or_else(object)
    });
    let text = serde_json::to_string(&data)?;
    ensure!(
        text.len() <= crate::MAX_MANIFEST_BYTES,
        "legacy palette too large"
    );
    Ok(text)
}

pub(super) fn save_new(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)
        .context("choose a new filename")?;
    Ok(())
}

/// Carry one tile without its surrounding dashboard or resolved library data.
pub fn save_widget(path: &Path, tile: &irori_core::settings::widgets::Tile) -> Result<()> {
    use irori_core::settings::widgets::Panel;
    ensure!(tile.valid(), "invalid widget");
    for part in &tile.parts {
        crate::public_text::field("widget title", &part.title)?;
        crate::public_text::field("widget value", &part.value)?;
    }
    let panel = Panel {
        tiles: vec![tile.clone()],
        ..Panel::default()
    };
    save_new(path, &serde_json::to_vec_pretty(&panel)?)
}

pub fn load_widget(path: &Path) -> Result<irori_core::settings::widgets::Tile> {
    let bytes = read_bounded_no_symlink(path, 16 * 1024)?;
    let mut p: irori_core::settings::widgets::Panel = serde_json::from_slice(&bytes)?;
    ensure!(p.tiles.len() == 1, "expected exactly one widget");
    p.tiles.pop().context("missing widget")
}

#[cfg(test)]
mod widget_tests {
    use super::*;
    use irori_core::settings::widgets::{Source, Tile};
    #[test]
    fn widget_round_trip_never_overwrites_or_imports_a_panel() {
        let d = tempdir().unwrap();
        let f = d.path().join("test.irori-widget");
        let tile = Tile::new(Source::Resume);
        save_widget(&f, &tile).unwrap();
        assert!(save_widget(&f, &Tile::new(Source::Text)).is_err());
        assert_eq!(load_widget(&f).unwrap(), tile);
        fs::write(&f, r#"{"version":1,"rows":1,"tiles":[]}"#).unwrap();
        assert!(load_widget(&f).is_err());
        fs::write(&f, vec![b' '; 17000]).unwrap();
        assert!(load_widget(&f).is_err());
        let mut unsafe_text = Tile::new(Source::Text);
        unsafe_text.parts[0].value = "file:///home/example".into();
        assert!(save_widget(&d.path().join("new.irori-widget"), &unsafe_text).is_err());
    }
}
