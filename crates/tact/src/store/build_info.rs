// SPDX-License-Identifier: GPL-3.0-or-later
//! `.build.info` BPSV reader and atomic writer for Battle.net installations.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use crate::bpsv::Table;
use crate::{Error, Result};

/// Standard filename of the Battle.net installation metadata table.
pub const BUILD_INFO: &str = ".build.info";

const COLUMNS: [(&str, &str); 15] = [
    ("Branch", "STRING:0"),
    ("Active", "DEC:1"),
    ("Build Key", "HEX:16"),
    ("CDN Key", "HEX:16"),
    ("Install Key", "HEX:16"),
    ("IM Size", "DEC:4"),
    ("CDN Path", "STRING:0"),
    ("CDN Hosts", "STRING:0"),
    ("CDN Servers", "STRING:0"),
    ("Tags", "STRING:0"),
    ("Armadillo", "STRING:0"),
    ("Last Activated", "STRING:0"),
    ("Version", "STRING:0"),
    ("KeyRing", "HEX:16"),
    ("Product", "STRING:0"),
];

/// One row of a `.build.info` file describing an installed product build.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildInfoRow {
    pub branch: String,
    pub active: bool,
    pub build_key: String,
    pub cdn_key: String,
    pub install_key: String,
    pub im_size: String,
    pub cdn_path: String,
    pub cdn_hosts: String,
    pub cdn_servers: String,
    pub tags: String,
    pub armadillo: String,
    pub last_activated: String,
    pub version: String,
    pub key_ring: String,
    pub product: String,
}

impl BuildInfoRow {
    fn cell(&self, column: &str) -> &str {
        match column {
            "Branch" => &self.branch,
            "Active" => {
                if self.active {
                    "1"
                } else {
                    "0"
                }
            }
            "Build Key" => &self.build_key,
            "CDN Key" => &self.cdn_key,
            "Install Key" => &self.install_key,
            "IM Size" => &self.im_size,
            "CDN Path" => &self.cdn_path,
            "CDN Hosts" => &self.cdn_hosts,
            "CDN Servers" => &self.cdn_servers,
            "Tags" => &self.tags,
            "Armadillo" => &self.armadillo,
            "Last Activated" => &self.last_activated,
            "Version" => &self.version,
            "KeyRing" => &self.key_ring,
            "Product" => &self.product,
            _ => "",
        }
    }
}

/// Parsed `.build.info` table holding one or more installed products.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildInfo {
    pub rows: Vec<BuildInfoRow>,
}

impl BuildInfo {
    /// Parses `.build.info` BPSV text.
    pub fn parse(text: &str) -> Result<Self> {
        let table = Table::parse(text)?;
        let rows = table
            .rows()
            .map(|row| {
                let text = |col: &str| row.get(col).unwrap_or_default().to_owned();
                BuildInfoRow {
                    branch: text("Branch"),
                    active: row.get("Active") == Some("1"),
                    build_key: text("Build Key"),
                    cdn_key: text("CDN Key"),
                    install_key: text("Install Key"),
                    im_size: text("IM Size"),
                    cdn_path: text("CDN Path"),
                    cdn_hosts: text("CDN Hosts"),
                    cdn_servers: text("CDN Servers"),
                    tags: text("Tags"),
                    armadillo: text("Armadillo"),
                    last_activated: text("Last Activated"),
                    version: text("Version"),
                    key_ring: text("KeyRing"),
                    product: text("Product"),
                }
            })
            .collect();
        Ok(Self { rows })
    }

    /// Reads `<root>/.build.info`, returning `Ok(None)` if the file does not exist.
    pub fn read(root: &Path) -> Result<Option<Self>> {
        let path = root.join(BUILD_INFO);
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(Self::parse(&text)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(Error::Storage { path, source }),
        }
    }

    /// Finds the row for `product`, preferring active rows and matching unnamed
    /// rows whose `CDN Path` ends with `/<product>`.
    pub fn build(&self, product: &str) -> Option<&BuildInfoRow> {
        let named = |row: &&BuildInfoRow| row.product == product;
        let unnamed = |row: &&BuildInfoRow| {
            row.product.is_empty() && cdn_family(&row.cdn_path) == Some(product)
        };
        prefer_active(self.rows.iter().filter(named))
            .or_else(|| prefer_active(self.rows.iter().filter(unnamed)))
    }

    /// Inserts or replaces the row for `row.product` (or an unnamed row of the
    /// same `cdn_path`), preserving rows of other products sharing the folder.
    pub fn upsert(&mut self, row: BuildInfoRow) {
        self.rows.retain(|old| {
            let same_product = !row.product.is_empty() && old.product == row.product;
            let same_unnamed_family =
                old.product.is_empty() && !row.cdn_path.is_empty() && old.cdn_path == row.cdn_path;
            !(same_product || same_unnamed_family)
        });
        self.rows.push(row);
    }

    /// Removes rows belonging to `product` (or unnamed rows of `cdn_path`).
    pub fn remove(&mut self, product: &str, cdn_path: &str) -> bool {
        let before = self.rows.len();
        self.rows.retain(|row| {
            let same_product = !product.is_empty() && row.product == product;
            let same_unnamed =
                row.product.is_empty() && !cdn_path.is_empty() && row.cdn_path == cdn_path;
            !(same_product || same_unnamed)
        });
        self.rows.len() != before
    }

    /// Serializes this `.build.info` back to canonical BPSV text.
    pub fn to_bpsv(&self) -> String {
        let mut lines = Vec::with_capacity(self.rows.len() + 2);
        lines.push(
            COLUMNS
                .map(|(name, kind)| format!("{name}!{kind}"))
                .join("|"),
        );
        for row in &self.rows {
            let cells = COLUMNS.map(|(name, _)| sanitize_cell(row.cell(name)));
            lines.push(cells.join("|"));
        }
        lines.push(String::new());
        lines.join("\n")
    }

    /// Atomically writes `<root>/.build.info` via a temporary file + replace.
    pub fn write(&self, root: &Path) -> Result<()> {
        fs::create_dir_all(root).map_err(|source| Error::Storage {
            path: root.to_path_buf(),
            source,
        })?;
        let path = root.join(BUILD_INFO);
        let temp = root.join(".build.info.tmp");
        let content = self.to_bpsv();
        let write_result = File::create(&temp).and_then(|mut file| {
            file.write_all(content.as_bytes())?;
            file.sync_all()
        });
        if let Err(source) = write_result {
            if fs::remove_file(&temp).is_err() {
                // Best-effort temp cleanup; preserve the primary write error.
            }
            return Err(Error::Storage { path, source });
        }
        if let Err(source) = super::replace_file(&temp, &path) {
            if fs::remove_file(&temp).is_err() {
                // Best-effort temp cleanup; preserve the primary replace error.
            }
            return Err(Error::Storage { path, source });
        }
        Ok(())
    }
}

fn prefer_active<'a>(
    mut matching: impl Iterator<Item = &'a BuildInfoRow>,
) -> Option<&'a BuildInfoRow> {
    let first = matching.next()?;
    if first.active {
        return Some(first);
    }
    matching.find(|row| row.active).or(Some(first))
}

fn cdn_family(cdn_path: &str) -> Option<&str> {
    cdn_path.rsplit('/').next().filter(|name| !name.is_empty())
}

fn sanitize_cell(cell: &str) -> String {
    cell.replace(['|', '\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_multi_product_build_info_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        assert!(BuildInfo::read(dir.path()).unwrap().is_none());

        let mut info = BuildInfo::default();
        info.upsert(BuildInfoRow {
            branch: "us".into(),
            active: true,
            build_key: "c48c90b0e794a715ab3cb605fd964645".into(),
            cdn_key: "a5bee1bb8d8c1d424b443a4a22437d02".into(),
            cdn_path: "tpr/wow".into(),
            cdn_hosts: "us.cdn.blizzard.com".into(),
            cdn_servers: "https://us.cdn.blizzard.com/?maxhosts=4".into(),
            tags: "Windows x86_64 US? enUS speech?:Windows x86_64 US? enUS text?".into(),
            version: "12.1.7.71423".into(),
            product: "wow".into(),
            ..BuildInfoRow::default()
        });
        info.upsert(BuildInfoRow {
            branch: "us".into(),
            active: true,
            build_key: "bbbb90b0e794a715ab3cb605fd964645".into(),
            cdn_key: "a5bee1bb8d8c1d424b443a4a22437d02".into(),
            cdn_path: "tpr/wow".into(),
            tags: "OSX arm64 US? enUS speech?:OSX arm64 US? enUS text?".into(),
            version: "5.5.4.71317".into(),
            product: "wow_classic".into(),
            ..BuildInfoRow::default()
        });
        info.write(dir.path()).unwrap();

        let mut loaded = BuildInfo::read(dir.path()).unwrap().unwrap();
        assert_eq!(loaded.rows.len(), 2);
        assert_eq!(loaded.build("wow").unwrap().version, "12.1.7.71423");
        assert_eq!(loaded.build("wow_classic").unwrap().version, "5.5.4.71317");

        // Upserting an existing product replaces only its row.
        loaded.upsert(BuildInfoRow {
            branch: "us".into(),
            active: true,
            cdn_path: "tpr/wow".into(),
            version: "12.1.8.72000".into(),
            product: "wow".into(),
            ..BuildInfoRow::default()
        });
        loaded.write(dir.path()).unwrap();
        let reloaded = BuildInfo::read(dir.path()).unwrap().unwrap();
        assert_eq!(reloaded.rows.len(), 2);
        assert_eq!(reloaded.build("wow").unwrap().version, "12.1.8.72000");
        assert_eq!(
            reloaded.build("wow_classic").unwrap().version,
            "5.5.4.71317"
        );
    }

    #[test]
    fn replaces_unnamed_family_row_and_removes_entries() {
        let unnamed = "\
Branch!STRING:0|Active!DEC:1|CDN Path!STRING:0|Version!STRING:0|Product!STRING:0
us|1|tpr/fenris|2.5.1|
";
        let mut info = BuildInfo::parse(unnamed).unwrap();
        assert_eq!(info.build("fenris").unwrap().version, "2.5.1");

        info.upsert(BuildInfoRow {
            branch: "us".into(),
            active: true,
            cdn_path: "tpr/fenris".into(),
            version: "2.5.2".into(),
            product: "fenris".into(),
            ..BuildInfoRow::default()
        });
        assert_eq!(info.rows.len(), 1);
        assert_eq!(info.build("fenris").unwrap().version, "2.5.2");
        assert!(info.remove("fenris", "tpr/fenris"));
        assert!(info.rows.is_empty());
    }

    #[test]
    fn write_cleans_up_temp_file_on_replace_failure() {
        let dir = tempfile::tempdir().unwrap();
        // Block `.build.info` with a directory so replacement fails.
        fs::create_dir(dir.path().join(BUILD_INFO)).unwrap();
        assert!(BuildInfo::default().write(dir.path()).is_err());
        assert!(!dir.path().join(".build.info.tmp").exists());
    }
}
