//! Filesystem readers for desktop environment theme and palette files
//! (user `appearance.toml`, COSMIC config, KDE Plasma `kdeglobals`/schemes,
//! Omarchy palettes, and wallpaper colour files).

use std::path::{Path, PathBuf};

pub use crate::fs_util::BoundedRead;

/// Read a bounded UTF-8 appearance configuration file.
pub fn read_appearance_file(path: &Path, max_bytes: u64) -> BoundedRead {
    crate::fs_util::read_string_bounded(path, max_bytes)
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

/// Read a UTF-8 text file if readable.
pub fn read_text_file(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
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
}
