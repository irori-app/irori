//! A one-shot local catalog. Opening a folder never installs, trusts or
//! executes its contents. Keep the validated snapshot, never reopen by path.
use super::Design;
use crate::validate::read_bounded_no_symlink;
use anyhow::{Result, ensure};
use std::{fs, path::Path};

const FILE_LIMIT: usize = 2 * 1024 * 1024;
const TOTAL: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 24;

#[derive(Default)]
pub struct LocalGallery {
    pub items: Vec<(String, Design)>,
    pub excluded: usize,
    pub truncated: bool,
}

impl LocalGallery {
    pub fn read(folder: &Path) -> Result<Self> {
        ensure!(
            fs::symlink_metadata(folder)?.is_dir(),
            "choose a local folder"
        );
        let mut out = Self::default();
        let mut list = Vec::new();
        for (index, item) in fs::read_dir(folder)?.enumerate() {
            if index >= 512 {
                out.truncated = true;
                break;
            }
            let Ok(entry) = item else {
                out.excluded += 1;
                continue;
            };
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.ends_with(".irori-draft") || name.ends_with(".irori-pack.zip") {
                list.push(path);
            }
        }
        list.sort_unstable();
        let mut remaining = TOTAL;
        for (index, path) in list.into_iter().enumerate() {
            if index >= 48 || remaining == 0 || out.items.len() >= MAX_ENTRIES {
                out.truncated = true;
                break;
            }
            let Ok(bytes) = read_bounded_no_symlink(&path, FILE_LIMIT.min(remaining)) else {
                out.excluded += 1;
                continue;
            };
            remaining -= bytes.len();
            match Self::visuals(&bytes, path.extension().is_some_and(|s| s == "zip")) {
                Ok(item) => out.items.push(item),
                Err(_) => out.excluded += 1,
            }
        }
        Ok(out)
    }
    fn visuals(bytes: &[u8], package: bool) -> Result<(String, Design)> {
        if package {
            let m = crate::archive::inspect_pack_archive_bytes(bytes)?;
            // Author opt-in, fresh identity and no bundled files or grants.
            let d = Design::copy(&m)?;
            Ok((m.name, d))
        } else {
            let d = Design::decode(bytes, false)?;
            ensure!(!d.draft.name.trim().is_empty(), "unnamed project");
            Ok((d.draft.name.clone(), d))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::Preset;

    #[test]
    fn folder_uses_only_validated_snapshots_and_respects_remix() {
        let folder = tempfile::tempdir().unwrap();
        let f = |name: &str| folder.path().join(name);
        let mut design = Design::starter(Preset::Showcase).unwrap();
        design.draft.name = "North".into();
        design.save_new(&f("a.irori-draft")).unwrap();
        let package = |d: &Design, path: &str| {
            d.review()
                .unwrap()
                .build()
                .unwrap()
                .save_new(&f(path))
                .unwrap()
        };
        package(&design, "b.irori-pack.zip");
        design.allow_remix = true;
        package(&design, "c.irori-pack.zip");
        fs::write(f("d.irori-draft"), b"invalid").unwrap();
        fs::write(f("e.zip"), b"ignored").unwrap();
        fs::File::create(f("f.irori-draft"))
            .unwrap()
            .set_len(FILE_LIMIT as u64 + 1)
            .unwrap();
        fs::create_dir(f("g.irori-draft")).unwrap();
        let gallery = LocalGallery::read(folder.path()).unwrap();
        assert_eq!(gallery.items.len(), 2);
        assert_eq!(gallery.excluded, 4);
        fs::write(f("a.irori-draft"), b"changed").unwrap();
        assert_eq!(gallery.items[0].1.draft.name, "North");
        assert!(gallery.items[1].1.draft.name.is_empty());
        assert!(!gallery.items[1].1.allow_remix);
        assert!(gallery.items.iter().all(|(_, d)| d.files.is_empty()));
    }
    #[test]
    fn caps_catalog_and_skips_links() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("original");
        let mut d = Design::starter(Preset::Compact).unwrap();
        d.draft.name = "North".into();
        d.save_new(&path).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&path, tmp.path().join("a.irori-draft")).unwrap();
            let gallery = LocalGallery::read(tmp.path()).unwrap();
            assert_eq!(gallery.excluded, 1);
            assert!(gallery.items.is_empty());
        }
        for i in 0..30 {
            fs::copy(&path, tmp.path().join(format!("theme{i}.irori-draft"))).unwrap();
        }
        let gallery = LocalGallery::read(tmp.path()).unwrap();
        assert_eq!(gallery.items.len(), MAX_ENTRIES);
        assert!(gallery.truncated);
    }
}
