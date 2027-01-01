//! A local, static author preview. Decode on demand away from the UI and
//! remove metadata and additional frames before any bytes reach the view.
use std::{io::Cursor, path::Path};

use crate::{DiscoveredAssets, PackInventory, PackManifest, validate::read_pack_file};
use anyhow::{Context as _, Result, ensure};
use image::{ImageFormat, ImageReader};

const MAX_BYTES: usize = 4 * 1024 * 1024;

fn read(dir: &Path, file: &str) -> Result<image::DynamicImage> {
    let bytes = read_pack_file(dir, file, MAX_BYTES)?;
    let format = image::guess_format(&bytes)?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
        ),
        "expected a PNG, JPEG or WebP preview"
    );
    let reader = || ImageReader::with_format(Cursor::new(&bytes), format);
    let (width, height) = reader().into_dimensions()?;
    ensure!(
        width > 0
            && height > 0
            && width <= 4096
            && height <= 4096
            && u64::from(width) * u64::from(height) <= 4_194_304,
        "preview exceeds 4096 pixels per side or 4 megapixels"
    );
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(32 * 1024 * 1024);
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    let mut source = reader();
    source.limits(limits);
    Ok(source.decode()?)
}

pub(crate) fn path<'a>(manifest: &'a PackManifest, files: &'a DiscoveredAssets) -> Option<&'a str> {
    manifest
        .assets
        .preview
        .as_deref()
        .or_else(|| files.preview.as_deref()?.to_str())
}

pub(crate) fn check(dir: &Path, file: &str) -> Result<()> {
    read(dir, file).map(drop)
}

impl PackInventory {
    /// Worker only. Invoked when opening the installed item's detail sheet.
    /// The returned PNG is never kept in the inventory or written to disk.
    pub fn preview_png(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let Some(entry) = self.get(id) else {
            return Ok(None);
        };
        let files = self.assets(id).context("missing pack assets")?;
        let Some(file) = path(&entry.manifest, files) else {
            return Ok(None);
        };
        let mut image = read(&entry.dir, file)?;
        if image.width() > 768 || image.height() > 432 {
            image = image.thumbnail(768, 432);
        }
        let mut out = Cursor::new(Vec::new());
        image.into_rgba8().write_to(&mut out, ImageFormat::Png)?;
        Ok(Some(out.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use crate::{ValidationProfile, validate_pack_dir};
    use std::{fs, path::Path};

    fn write(root: &Path, preview: &str) {
        let manifest = serde_json::json!({
            "manifest_version":2,"name":"Preview","id":"community.preview","version":"1.0.0","targets":["desktop"],
            "assets":{"preview":preview}
        });
        fs::write(root.join("manifest.json"), manifest.to_string()).unwrap();
    }

    #[test]
    fn explicit_preview_uses_a_local_image_and_survives_packaging() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("source");
        fs::create_dir_all(root.join("shots")).unwrap();
        write(&root, "shots/home.png");
        image::RgbaImage::from_pixel(20, 10, image::Rgba([36, 72, 127, 255]))
            .save(root.join("shots/home.png"))
            .unwrap();
        let report = validate_pack_dir(&root, ValidationProfile::HubStrict);
        assert!(report.is_ok(), "{report:?}");
        assert!(report.discovered_assets.has_preview);
        let file = temp.path().join("preview.irori-pack.zip");
        crate::build_pack_archive(&root, &file).unwrap();
        let installed = crate::install_pack_archive(&file, &temp.path().join("installed")).unwrap();
        assert!(installed.dir.join("shots/home.png").is_file());
        let service = crate::PacksService::new(temp.path().join("installed"));
        let inv = service.inventory();
        let image = inv.preview_png(&installed.manifest.id).unwrap().unwrap();
        let decoded = image::load_from_memory(&image).unwrap().into_rgba8();
        assert_eq!(decoded.dimensions(), (20, 10));
        assert_eq!(decoded.get_pixel(0, 0).0, [36, 72, 127, 255]);
        assert!(inv.preview_png("missing").unwrap().is_none());
    }

    #[test]
    fn preview_declarations_reject_non_images_and_unsafe_paths() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("invalid.png"), b"plain text").unwrap();
        for path in [
            "invalid.png",
            "https://example.invalid/preview.png",
            "../outside.jpg",
            "missing.webp",
            "/tmp/image.png",
        ] {
            write(temp.path(), path);
            let report = validate_pack_dir(temp.path(), ValidationProfile::HubStrict);
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|d| d.field_path == "assets.preview"),
                "{path} {report:?}"
            );
        }
    }
}

#[cfg(test)]
mod limits {
    use super::*;
    use std::fs;

    #[test]
    fn preview_priority_and_size_limits_are_checked_again_at_open() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("community.gallery");
        fs::create_dir(&dir).unwrap();
        let mut m = serde_json::json!({"manifest_version":2,"id":"community.gallery","name":"Gallery","version":"1.0.0","targets":["desktop"]});
        let manifest = dir.join("manifest.json");
        fs::write(&manifest, m.to_string()).unwrap();
        image::RgbaImage::new(1024, 512)
            .save(dir.join("preview.png"))
            .unwrap();
        let svc = crate::PacksService::new(root.path().into());
        let preview = || {
            svc.inventory()
                .preview_png("community.gallery")
                .map(|b| image::load_from_memory(&b.unwrap()).unwrap().into_rgba8())
        };
        assert_eq!(preview().unwrap().dimensions(), (768, 384));
        m["assets"] = serde_json::json!({"preview":"cover.png"});
        fs::write(&manifest, m.to_string()).unwrap();
        svc.invalidate_inventory();
        let file = dir.join("cover.png");
        image::RgbaImage::new(64, 96).save(&file).unwrap();
        assert_eq!(preview().unwrap().dimensions(), (64, 96));
        image::RgbaImage::new(4097, 1).save(&file).unwrap();
        assert!(preview().is_err());
        fs::write(&file, vec![0; MAX_BYTES + 1]).unwrap();
        assert!(preview().is_err());
        #[cfg(unix)]
        {
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(dir.join("preview.png"), &file).unwrap();
            assert!(preview().is_err());
        }
    }
}
