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

use crate::catalog::{BootFiles, FileMode};

/// Upper bound on an individual `recomplauncher.json` file.
pub const MAX_MANIFEST_BYTES: usize = 512 * 1024;

/// Parsed V1 declarative manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub start: Option<ManifestStart>,
    #[serde(default, deserialize_with = "inputs_map_or_list")]
    pub inputs: BTreeMap<String, ManifestInput>,
    pub player_note: Option<String>,
}

/// Startup specification inside `recomplauncher.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManifestStart {
    /// Candidate program paths relative to `{install}`.
    #[serde(default, deserialize_with = "program_candidates")]
    pub program: Vec<String>,
    #[serde(default, deserialize_with = "string_or_vec")]
    pub args: Vec<String>,
    #[serde(default, deserialize_with = "opt_string_map")]
    pub env: BTreeMap<String, String>,
}

/// One accepted format entry inside a list-form `ManifestInput::formats`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ManifestInputFormat {
    #[serde(
        rename = "type",
        alias = "kind",
        skip_serializing_if = "Option::is_none"
    )]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// One player-supplied input (typically `"game"` for the user's ROM or disc).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManifestInput {
    #[serde(alias = "name")]
    pub label: Option<String>,
    #[serde(alias = "type")]
    pub kind: Option<String>,
    pub copy_to: Option<String>,
    pub folder: Option<String>,
    pub flag: Option<String>,
    pub env: Option<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) formats: Vec<ManifestInputFormat>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
}

impl ManifestInput {
    /// Whether this input must be supplied before launching the port.
    pub fn is_required(&self) -> bool {
        !self.optional && self.required.unwrap_or(true)
    }

    /// Coarse picker hint (`"file"` or `"folder"`) derived from `kind` or `formats`.
    pub fn accepts_kind(&self) -> Option<&'static str> {
        if let Some(kind) = self.kind.as_deref().and_then(normalize_accept_kind) {
            return Some(kind);
        }
        let mut saw_file = false;
        let mut saw_folder = false;
        for fmt in &self.formats {
            match fmt.kind.as_deref().and_then(normalize_accept_kind) {
                Some("file") => saw_file = true,
                Some("folder") => saw_folder = true,
                _ => {}
            }
        }
        match (saw_file, saw_folder) {
            (true, false) => Some("file"),
            (false, true) => Some("folder"),
            _ => None,
        }
    }

    /// Normalized lowercase extensions (without leading `.`) across top-level
    /// `extensions` and every entry in `formats`.
    pub fn all_extensions(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut push_ext = |raw: &str| {
            let clean = raw.trim().trim_start_matches('.').to_ascii_lowercase();
            if !clean.is_empty() && !out.contains(&clean) {
                out.push(clean);
            }
        };
        for ext in &self.extensions {
            push_ext(ext);
        }
        for fmt in &self.formats {
            for ext in &fmt.extensions {
                push_ext(ext);
            }
        }
        out
    }

    /// Relative in-folder destination (`copy_to` or `folder`), if declared.
    pub fn copy_destination(&self) -> Option<&str> {
        non_empty(self.copy_to.as_deref())
            .or_else(|| non_empty(self.folder.as_deref()))
            .or_else(|| {
                self.formats.iter().find_map(|f| {
                    non_empty(f.copy_to.as_deref()).or_else(|| non_empty(f.folder.as_deref()))
                })
            })
    }

    /// Best human-readable label describing what copy the player should pick.
    pub fn display_label(&self) -> Option<&str> {
        non_empty(self.label.as_deref())
            .or_else(|| non_empty(self.description.as_deref()))
            .or_else(|| {
                self.formats
                    .iter()
                    .find_map(|f| non_empty(f.label.as_deref()))
            })
    }
}

impl Manifest {
    /// Unique `<id>` names referenced via `{input:<id>}` in `start.args` or `start.env`.
    pub fn referenced_input_ids(&self) -> Vec<String> {
        let Some(start) = &self.start else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for tpl in start.args.iter().chain(start.env.values()) {
            collect_input_placeholders(tpl, &mut out);
        }
        out
    }

    /// Whether `start.args` references `{input:<id>}`.
    pub fn args_reference_input(&self, id: &str) -> bool {
        let needle = format!("{{input:{id}}}");
        self.start
            .as_ref()
            .is_some_and(|s| s.args.iter().any(|a| a.contains(&needle)))
    }

    /// Whether `start.env` references `{input:<id>}`.
    pub fn env_references_input(&self, id: &str) -> bool {
        let needle = format!("{{input:{id}}}");
        self.start
            .as_ref()
            .is_some_and(|s| s.env.values().any(|v| v.contains(&needle)))
    }

    /// Whether any declared input or `{input:<id>}` reference is required.
    pub fn has_required_inputs(&self) -> bool {
        if self.inputs.values().any(ManifestInput::is_required) {
            return true;
        }
        self.referenced_input_ids()
            .iter()
            .any(|id| self.inputs.get(id).is_none_or(ManifestInput::is_required))
    }

    /// Primary input `(id, input)` for single-file BYOD UI and auto-linking.
    /// Prefers `"game"`, then the first required input referenced in `start`,
    /// then the first required input, then the first declared input.
    pub fn primary_input(&self) -> Option<(&str, &ManifestInput)> {
        if let Some((k, v)) = self.inputs.get_key_value("game") {
            return Some((k.as_str(), v));
        }
        for id in self.referenced_input_ids() {
            if let Some((k, v)) = self.inputs.get_key_value(&id)
                && v.is_required()
            {
                return Some((k.as_str(), v));
            }
        }
        if let Some((k, v)) = self.inputs.iter().find(|(_, v)| v.is_required()) {
            return Some((k.as_str(), v));
        }
        self.inputs.iter().next().map(|(k, v)| (k.as_str(), v))
    }

    /// Primary input identifier, falling back to the first `{input:<id>}`
    /// referenced in `start.args` / `start.env` when `inputs` is empty.
    pub fn primary_input_id(&self) -> Option<String> {
        if let Some((id, _)) = self.primary_input() {
            return Some(id.to_owned());
        }
        self.referenced_input_ids().into_iter().next()
    }

    /// Synthesize [`BootFiles`] from declarative `inputs` and `start` templates
    /// when the catalog omits `boot.files`.
    pub fn inferred_boot_files(&self) -> Option<BootFiles> {
        if let Some((id, input)) = self.primary_input() {
            let accepts = input.accepts_kind().map(str::to_owned);
            let what = input.display_label().map(str::to_owned);
            if self.args_reference_input(id) || non_empty(input.flag.as_deref()).is_some() {
                return Some(BootFiles {
                    how: FileMode::Flag,
                    folder: None,
                    flag: non_empty(input.flag.as_deref()).map(str::to_owned),
                    env: None,
                    accepts,
                    what,
                });
            }
            if self.env_references_input(id) || non_empty(input.env.as_deref()).is_some() {
                return Some(BootFiles {
                    how: FileMode::Env,
                    folder: None,
                    flag: None,
                    env: non_empty(input.env.as_deref()).map(str::to_owned),
                    accepts,
                    what,
                });
            }
            if let Some(dest) = input.copy_destination() {
                return Some(BootFiles {
                    how: FileMode::Folder,
                    folder: Some(dest.to_owned()),
                    flag: None,
                    env: None,
                    accepts,
                    what,
                });
            }
            if input.is_required() {
                return Some(BootFiles {
                    how: FileMode::Folder,
                    folder: None,
                    flag: None,
                    env: None,
                    accepts,
                    what,
                });
            }
            return None;
        }

        let refs = self.referenced_input_ids();
        let first = refs.first()?;
        let how = if self.args_reference_input(first) {
            FileMode::Flag
        } else {
            FileMode::Env
        };
        Some(BootFiles {
            how,
            ..Default::default()
        })
    }
}

fn non_empty(opt: Option<&str>) -> Option<&str> {
    opt.map(str::trim).filter(|s| !s.is_empty())
}

fn normalize_accept_kind(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "file" | "iso" | "disc" | "rom" => Some("file"),
        "folder" | "dir" | "directory" => Some("folder"),
        _ => None,
    }
}

fn collect_input_placeholders(tpl: &str, out: &mut Vec<String>) {
    const PREFIX: &str = "{input:";
    let mut rest = tpl;
    while let Some(pos) = rest.find(PREFIX) {
        let Some(after) = rest.get(pos + PREFIX.len()..) else {
            break;
        };
        let Some(close) = after.find('}') else {
            break;
        };
        let id = after.get(..close).unwrap_or_default().trim();
        if !id.is_empty() && !out.iter().any(|existing| existing == id) {
            out.push(id.to_owned());
        }
        rest = after.get(close + 1..).unwrap_or_default();
    }
}

/// Parse and sanitize a `recomplauncher.json` buffer.
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        bail!("recomplauncher.json exceeds the 512 KiB safety limit");
    }
    let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let manifest: Manifest =
        serde_json::from_slice(trimmed).context("could not parse recomplauncher.json")?;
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
        if let Some(dest) = input.copy_to.as_deref() {
            safe_rel_path(dest)
                .with_context(|| format!("unsafe input.{name}.copy_to path: {dest}"))?;
        }
        if let Some(dest) = input.folder.as_deref() {
            safe_rel_path(dest)
                .with_context(|| format!("unsafe input.{name}.folder path: {dest}"))?;
        }
        for fmt in &input.formats {
            if let Some(dest) = fmt.copy_to.as_deref() {
                safe_rel_path(dest)
                    .with_context(|| format!("unsafe input.{name}.formats.copy_to path: {dest}"))?;
            }
            if let Some(dest) = fmt.folder.as_deref() {
                safe_rel_path(dest)
                    .with_context(|| format!("unsafe input.{name}.formats.folder path: {dest}"))?;
            }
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

fn program_candidates<'de, D>(deserializer: D) -> std::result::Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ProgramSpec {
        One(String),
        Many(Vec<String>),
        ByOs(BTreeMap<String, OneOrMany>),
    }

    Ok(match Option::<ProgramSpec>::deserialize(deserializer)? {
        None => Vec::new(),
        Some(ProgramSpec::One(s)) => vec![s],
        Some(ProgramSpec::Many(v)) => v,
        Some(ProgramSpec::ByOs(map)) => {
            let mut out = Vec::new();
            for val in map.into_values() {
                match val {
                    OneOrMany::One(s) => out.push(s),
                    OneOrMany::Many(v) => out.extend(v),
                }
            }
            out
        }
    })
}

fn opt_string_map<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<BTreeMap<String, String>>::deserialize(deserializer)?.unwrap_or_default())
}

fn inputs_map_or_list<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, ManifestInput>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    struct ListManifestInput {
        #[serde(default)]
        id: Option<String>,
        #[serde(flatten)]
        input: ManifestInput,
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum MapOrList {
        Map(BTreeMap<String, ManifestInput>),
        List(Vec<ListManifestInput>),
    }

    match Option::<MapOrList>::deserialize(deserializer)? {
        None => Ok(BTreeMap::new()),
        Some(MapOrList::Map(map)) => Ok(map),
        Some(MapOrList::List(list)) => {
            let mut map = BTreeMap::new();
            for item in list {
                let key = item
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| (!map.contains_key("game")).then(|| "game".to_owned()));
                if let Some(id) = key {
                    map.insert(id, item.input);
                }
            }
            Ok(map)
        }
    }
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
        let start = m.start.as_ref().unwrap();
        assert_eq!(start.program, vec!["MyRecomp", "MyRecomp.exe"]);
        assert_eq!(start.args, vec!["--rom", "{input:game}"]);
        assert_eq!(m.inputs["game"].folder.as_deref(), Some("roms"));
        assert_eq!(m.player_note.as_deref(), Some("Pick your ROM once."));
        assert_eq!(m.referenced_input_ids(), vec!["game"]);
        let boot_files = m.inferred_boot_files().unwrap();
        assert_eq!(boot_files.how, FileMode::Flag);
        assert_eq!(boot_files.what.as_deref(), Some("Your N64 ROM"));
    }

    #[test]
    fn parses_list_form_inputs_with_formats_and_infers_flag_boot_files() {
        let raw = br#"{
            "inputs": [
                {
                    "id": "game",
                    "label": "Silent Hill (USA) disc image",
                    "formats": [{ "type": "file", "extensions": [".bin", ".cue"] }]
                },
                {
                    "id": "bios",
                    "optional": true,
                    "formats": [{ "type": "file" }]
                }
            ],
            "start": {
                "program": {
                    "linux": "SilentHillPC",
                    "windows": ["SilentHillPC.exe"]
                },
                "args": ["--game={input:game}", "--bios", "{input:bios}"],
                "env": {"SH_DATA": "{data}"}
            }
        }"#;
        let m = parse_manifest(raw).unwrap();
        assert_eq!(m.inputs.len(), 2);
        assert!(m.inputs["game"].is_required());
        assert!(!m.inputs["bios"].is_required());
        assert_eq!(m.inputs["game"].accepts_kind(), Some("file"));
        assert_eq!(m.inputs["game"].all_extensions(), vec!["bin", "cue"]);
        assert_eq!(m.referenced_input_ids(), vec!["game", "bios"]);
        let start = m.start.as_ref().unwrap();
        assert_eq!(start.program, vec!["SilentHillPC", "SilentHillPC.exe"]);
        let boot_files = m.inferred_boot_files().unwrap();
        assert_eq!(boot_files.how, FileMode::Flag);
        assert_eq!(boot_files.accepts.as_deref(), Some("file"));
        assert_eq!(
            boot_files.what.as_deref(),
            Some("Silent Hill (USA) disc image")
        );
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

        let evil_fmt = br#"{
            "inputs": [{
                "id": "game",
                "formats": [{"type": "file", "copy_to": "../../escape"}]
            }]
        }"#;
        assert!(parse_manifest(evil_fmt).is_err());
    }
}
