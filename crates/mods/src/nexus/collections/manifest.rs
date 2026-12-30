//! `collection.json`: what a collection's archive says beyond its mod list.
//! The format belongs to Nexus Mods' Vortex; every field is optional here and
//! unknown ones are ignored, so a newer collection still reads.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use serde::{Deserialize, Deserializer};

use super::super::Client;

/// The manifest is small; this stops a misbehaving server.
const MAX_MANIFEST_BYTES: u64 = 32 << 20;
/// The archive with the manifest and bundled files.
const MAX_ARCHIVE_BYTES: u64 = 1 << 30;

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Manifest {
    pub info: Info,
    pub mods: Vec<ManifestMod>,
    #[serde(rename = "modRules")]
    pub mod_rules: Vec<Rule>,
    /// A Bethesda game's plugins in load order (absent when the author
    /// ordered by drag and drop).
    pub plugins: Vec<Plugin>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Info {
    pub author: String,
    pub name: String,
    pub description: String,
    #[serde(rename = "installInstructions")]
    pub install_instructions: String,
    #[serde(rename = "domainName")]
    pub domain_name: String,
    #[serde(rename = "gameVersions")]
    pub game_versions: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ManifestMod {
    pub name: String,
    pub version: String,
    pub optional: bool,
    #[serde(rename = "domainName")]
    pub domain_name: String,
    pub source: Source,
    /// The installer choices the author made (FOMOD).
    pub choices: Option<Choices>,
    /// Installation phase: all of one finish before the next starts.
    #[serde(deserialize_with = "lenient_u64")]
    pub phase: Option<u64>,
    #[serde(rename = "fileOverrides")]
    pub file_overrides: Vec<String>,
    pub instructions: Option<String>,
    pub author: Option<String>,
}

/// Where a collection's mod comes from.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Source {
    /// `nexus`, `bundle`, `direct`, `browse` or `manual`.
    #[serde(rename = "type")]
    pub kind: String,
    pub url: Option<String>,
    pub instructions: Option<String>,
    #[serde(rename = "modId", deserialize_with = "lenient_u64")]
    pub mod_id: Option<u64>,
    #[serde(rename = "fileId", deserialize_with = "lenient_u64")]
    pub file_id: Option<u64>,
    pub md5: Option<String>,
    #[serde(rename = "fileSize", deserialize_with = "lenient_u64")]
    pub file_size: Option<u64>,
    #[serde(rename = "logicalFilename")]
    pub logical_filename: Option<String>,
    #[serde(rename = "fileExpression")]
    pub file_expression: Option<String>,
    pub tag: Option<String>,
}

/// An installer's choices: per step, group and option.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Choices {
    #[serde(rename = "type")]
    pub kind: String,
    pub options: Option<Vec<ChoiceStep>>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ChoiceStep {
    pub name: String,
    pub groups: Vec<ChoiceGroup>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ChoiceGroup {
    pub name: String,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Choice {
    pub name: String,
    /// The option's place in its group.
    pub idx: usize,
}

/// `source` must come `before`/`after` `reference` (and so on).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Rule {
    #[serde(rename = "type")]
    pub kind: String,
    pub source: Reference,
    pub reference: Reference,
}

/// How a rule names a mod: by hash, file name or id, whichever it has.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Reference {
    #[serde(rename = "fileMD5")]
    pub file_md5: Option<String>,
    #[serde(rename = "md5Hint")]
    pub md5_hint: Option<String>,
    #[serde(rename = "logicalFileName")]
    pub logical_file_name: Option<String>,
    #[serde(rename = "fileExpression")]
    pub file_expression: Option<String>,
    #[serde(rename = "idHint")]
    pub id_hint: Option<String>,
    pub tag: Option<String>,
    pub repo: Option<Repo>,
}

/// A mod on Nexus Mods, as a rule names it.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Repo {
    #[serde(rename = "modId", deserialize_with = "lenient_u64")]
    pub mod_id: Option<u64>,
    #[serde(rename = "fileId", deserialize_with = "lenient_u64")]
    pub file_id: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Plugin {
    pub name: String,
    pub enabled: Option<bool>,
}

/// A number the file may write as a string.
fn lenient_u64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Num {
        Int(u64),
        Float(f64),
        Text(String),
    }
    Ok(match Option::<Num>::deserialize(d)? {
        Some(Num::Int(n)) => Some(n),
        // A whole, non-negative finite float within u64 range is a number written with a decimal point.
        Some(Num::Float(f))
            if f.is_finite() && f >= 0. && f.fract() == 0. && f <= u64::MAX as f64 =>
        {
            Some(f as u64)
        }
        Some(Num::Text(s)) => s.trim().parse().ok(),
        _ => None,
    })
}

/// Read a manifest from its JSON text.
pub fn parse(bytes: &[u8]) -> Result<Manifest> {
    serde_json::from_slice(bytes).context("reading the collection's collection.json")
}

/// Find and read `collection.json` in the unpacked archive `dir`.
pub fn read(dir: &Path) -> Result<Manifest> {
    let file = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(Result::ok)
        .find(|e| e.file_name().eq_ignore_ascii_case("collection.json"))
        .context("the collection's archive has no collection.json")?
        .path();
    let size = std::fs::metadata(&file)?.len();
    if size > MAX_MANIFEST_BYTES {
        bail!("the collection's collection.json is too large");
    }
    parse(&std::fs::read(&file)?)
}

/// Download the collection's archive (from the link the revision names) and
/// unpack it into the empty folder `work`; its `collection.json` is read and
/// the bundled files stay in `work`.
pub async fn fetch(
    client: &Client,
    download_link: &str,
    work: &Path,
    cancel: &CancellationToken,
) -> Result<Manifest> {
    let url = client.collection_archive_url(download_link).await?;
    std::fs::create_dir_all(work).with_context(|| format!("creating {}", work.display()))?;
    let archive = work.join("collection.7z");
    crate::net::download_to(&url, &archive, MAX_ARCHIVE_BYTES, None, cancel).await?;
    let files = work.join("files");
    crate::archive::extract(&archive, &files, cancel).await?;
    let manifest = read(&files);
    // The archive's own copy isn't needed once it is unpacked.
    std::fs::remove_file(&archive).ok();
    manifest
}
