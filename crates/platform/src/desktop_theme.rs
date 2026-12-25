//! Filesystem readers for desktop environment theme and palette files
//! (user `appearance.toml`, COSMIC config, KDE Plasma `kdeglobals`/schemes,
//! Omarchy palettes, and wallpaper colour files).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Result of reading a bounded desktop appearance file.
#[derive(Debug)]
pub enum BoundedRead {
    Ok(String),
    NotFound,
    TooLarge,
    Err(std::io::Error),
}

fn read_bounded_utf8(path: &Path, max_bytes: u64) -> BoundedRead {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return BoundedRead::NotFound,
        Err(e) => return BoundedRead::Err(e),
        Ok(meta) if meta.len() > max_bytes => return BoundedRead::TooLarge,
        Ok(_) => {}
    }
    match std::fs::read_to_string(path) {
        Ok(text) => BoundedRead::Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => BoundedRead::NotFound,
        Err(e) => BoundedRead::Err(e),
    }
}

/// Read a bounded UTF-8 appearance configuration file.
pub fn read_appearance_file(path: &Path, max_bytes: u64) -> BoundedRead {
    read_bounded_utf8(path, max_bytes)
}

/// Return the highest numeric `v<N>` schema directory under `roots[..]/<id>`.
pub fn cosmic_latest_version(roots: &[PathBuf], id: &str) -> Option<u32> {
    roots
        .iter()
        .filter_map(|root| std::fs::read_dir(root.join(id)).ok())
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.strip_prefix('v')?.parse().ok())
        .max()
}

/// Read the first existing COSMIC field file `roots[..]/<id>/v<version>/<field>`.
pub fn cosmic_read_field(roots: &[PathBuf], id: &str, version: u32, field: &str) -> Option<String> {
    roots.iter().find_map(|root| {
        std::fs::read_to_string(root.join(id).join(format!("v{version}")).join(field)).ok()
    })
}

/// Read every existing copy of `rel` across `dirs`, preserving priority order.
pub fn read_all_in_dirs(dirs: &[PathBuf], rel: impl AsRef<Path>) -> Vec<String> {
    let rel = rel.as_ref();
    dirs.iter()
        .filter_map(|dir| std::fs::read_to_string(dir.join(rel)).ok())
        .collect()
}

/// Read the first existing copy of `rel` across `dirs`.
pub fn read_first_in_dirs(dirs: &[PathBuf], rel: impl AsRef<Path>) -> Option<String> {
    let rel = rel.as_ref();
    dirs.iter()
        .find_map(|dir| std::fs::read_to_string(dir.join(rel)).ok())
}

/// Read a bounded wallpaper colour palette file (`pywal`, `matugen`, `wallust`,
/// etc.), returning `None` if missing, unreadable, or larger than `max_bytes`.
pub fn read_wallpaper_palette(path: &Path, max_bytes: u64) -> Option<String> {
    match read_bounded_utf8(path, max_bytes) {
        BoundedRead::Ok(text) => Some(text),
        BoundedRead::NotFound | BoundedRead::TooLarge | BoundedRead::Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosmic_version_and_field_reads_highest_version() {
        let dir = tempfile::tempdir().unwrap();
        let v1 = dir.path().join("com.system76.CosmicTheme.Dark/v1");
        let v3 = dir.path().join("com.system76.CosmicTheme.Dark/v3");
        std::fs::create_dir_all(&v1).unwrap();
        std::fs::create_dir_all(&v3).unwrap();
        std::fs::write(v3.join("accent"), "(0.2, 0.5, 0.9)").unwrap();

        let roots = vec![dir.path().to_path_buf()];
        assert_eq!(
            cosmic_latest_version(&roots, "com.system76.CosmicTheme.Dark"),
            Some(3)
        );
        assert_eq!(
            cosmic_read_field(&roots, "com.system76.CosmicTheme.Dark", 3, "accent").as_deref(),
            Some("(0.2, 0.5, 0.9)")
        );
    }

    #[test]
    fn read_first_and_all_respect_directory_order() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        std::fs::write(a.path().join("kdeglobals"), "first").unwrap();
        std::fs::write(b.path().join("kdeglobals"), "second").unwrap();
        let dirs = vec![a.path().to_path_buf(), b.path().to_path_buf()];
        assert_eq!(
            read_all_in_dirs(&dirs, "kdeglobals"),
            vec!["first", "second"]
        );
        assert_eq!(
            read_first_in_dirs(&dirs, "kdeglobals").as_deref(),
            Some("first")
        );
    }

    #[test]
    fn appearance_and_wallpaper_readers_enforce_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.toml");
        assert!(matches!(
            read_appearance_file(&missing, 64),
            BoundedRead::NotFound
        ));
        assert!(read_wallpaper_palette(&missing, 64).is_none());

        let file = dir.path().join("appearance.toml");
        std::fs::write(&file, "accent = \"#112233\"").unwrap();
        assert!(matches!(
            read_appearance_file(&file, 64),
            BoundedRead::Ok(ref s) if s.contains("#112233")
        ));
        assert!(matches!(
            read_appearance_file(&file, 4),
            BoundedRead::TooLarge
        ));
        assert!(read_wallpaper_palette(&file, 64).is_some());
        assert!(read_wallpaper_palette(&file, 4).is_none());
    }
}
