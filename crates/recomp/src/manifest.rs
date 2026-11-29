//! Parser for the declarative V1 subset of `recomplauncher.json` bundled inside
//! recomp release archives.
//!
//! V1 intentionally supports only declarative startup (`start`), player game
//! inputs (`inputs`), and player notes (`player_note`). Arbitrary pre-launch
//! `prepare` commands are not executed in V1.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

/// Upper bound on an individual `recomplauncher.json` file.
pub const MAX_MANIFEST_BYTES: usize = 512 * 1024;

/// Parsed V1 declarative manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub start: Option<ManifestStart>,
    pub inputs: BTreeMap<String, ManifestInput>,
    pub player_note: Option<String>,
}

/// Startup specification inside `recomplauncher.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManifestStart {
    /// Candidate program paths relative to `{install}`.
    #[serde(default, deserialize_with = "string_or_vec")]
    pub program: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// One player-supplied input (typically `"game"` for the user's ROM or disc).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManifestInput {
    pub label: Option<String>,
    pub kind: Option<String>,
    pub copy_to: Option<String>,
    pub folder: Option<String>,
    pub flag: Option<String>,
    pub env: Option<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
}

/// Parse and sanitize a `recomplauncher.json` buffer.
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        bail!("recomplauncher.json exceeds the 512 KiB safety limit");
    }
    let manifest: Manifest =
        serde_json::from_slice(bytes).context("could not parse recomplauncher.json")?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

/// Verify that every relative path inside `manifest` stays inside `{install}`.
fn validate_manifest(manifest: &Manifest) -> Result<()> {
    if let Some(start) = &manifest.start {
        for prog in &start.program {
            safe_rel_path(prog)
                .with_context(|| format!("unsafe start.program path in manifest: {prog}"))?;
        }
    }
    for (name, input) in &manifest.inputs {
        if let Some(dest) = input.copy_to.as_deref().or(input.folder.as_deref()) {
            safe_rel_path(dest)
                .with_context(|| format!("unsafe input.{name} destination path: {dest}"))?;
        }
    }
    Ok(())
}

/// Sanitize a manifest-supplied relative path, rejecting absolute paths,
/// Windows drive prefixes, null bytes, and parent directory (`..`) escapes.
/// `""` and `"."` normalize to an empty `PathBuf` (the install root).
pub fn safe_rel_path(raw: &str) -> Result<PathBuf> {
    if raw.contains('\0') {
        bail!("path contains a null byte");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(PathBuf::new());
    }
    // Reject Windows drive letters (`C:...`) even when running on Unix.
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        bail!("absolute drive path is not allowed");
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        bail!("absolute path is not allowed");
    }

    let normalized = trimmed.replace('\\', "/");
    let mut out = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => out.push(seg),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("path escapes the install directory");
            }
        }
    }
    Ok(out)
}

fn string_or_vec<'de, D>(deserializer: D) -> std::result::Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }

    Ok(match Option::<OneOrMany>::deserialize(deserializer)? {
        None => Vec::new(),
        Some(OneOrMany::One(s)) => vec![s],
        Some(OneOrMany::Many(v)) => v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_declarative_manifest_with_single_or_list_program() {
        let raw = br#"{
            "start": {
                "program": ["MyRecomp", "MyRecomp.exe"],
                "args": ["--rom", "{input:game}"],
                "env": {"GAME_MODE": "1"}
            },
            "inputs": {
                "game": {
                    "label": "Your N64 ROM",
                    "folder": "roms",
                    "extensions": [".z64", ".n64"]
                }
            },
            "player_note": "Pick your ROM once."
        }"#;
        let m = parse_manifest(raw).unwrap();
        let start = m.start.unwrap();
        assert_eq!(start.program, vec!["MyRecomp", "MyRecomp.exe"]);
        assert_eq!(start.args, vec!["--rom", "{input:game}"]);
        assert_eq!(m.inputs["game"].folder.as_deref(), Some("roms"));
        assert_eq!(m.player_note.as_deref(), Some("Pick your ROM once."));
    }

    #[test]
    fn rejects_path_traversal_and_absolute_paths() {
        for bad in [
            "../evil.exe",
            "sub/../../evil",
            "/usr/bin/sh",
            r"C:\Windows\cmd.exe",
            r"\Windows\system32",
            "foo\0bar",
        ] {
            assert!(safe_rel_path(bad).is_err(), "should reject {bad}");
        }
        assert_eq!(safe_rel_path(".").unwrap(), PathBuf::new());
        assert_eq!(
            safe_rel_path("bin/game.exe").unwrap(),
            PathBuf::from("bin/game.exe")
        );

        let evil = br#"{"start": {"program": "../outside.sh"}}"#;
        assert!(parse_manifest(evil).is_err());
    }
}
