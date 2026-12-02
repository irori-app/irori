//! Visual, comment-preserving Mod Config Editor supporting `.ini`, `.cfg`,
//! `.json`, and `.toml` files with automatic `.irori-default` backup on first
//! edit, humanized labels, per-key reset, and full-file reset.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::json_store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fsutil::walk_files;
use crate::library::ModLibrary;

const DEFAULT_BACKUP_SUFFIX: &str = ".irori-default";
const MAX_CONFIG_BYTES: u64 = 512 * 1024;
const MAX_DISCOVERED_FILES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigFormat {
    Ini,
    Cfg,
    Json,
    Toml,
}

impl ConfigFormat {
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let effective = name.strip_suffix(DEFAULT_BACKUP_SUFFIX).unwrap_or(name);
        let ext = Path::new(effective)
            .extension()?
            .to_str()?
            .to_ascii_lowercase();
        match ext.as_str() {
            "ini" => Some(Self::Ini),
            "cfg" => Some(Self::Cfg),
            "json" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            _ => None,
        }
    }
}

/// Summary of one discovered config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFileSummary {
    pub path: PathBuf,
    pub label: String,
    pub format: ConfigFormat,
    pub has_default_backup: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigValue {
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(String),
}

impl ConfigValue {
    pub fn as_display_string(&self) -> String {
        match self {
            ConfigValue::Bool(b) => b.to_string(),
            ConfigValue::Integer(n) => n.to_string(),
            ConfigValue::Float(f) => format!("{f}"),
            ConfigValue::Text(s) => s.clone(),
        }
    }

    pub fn parse_like(template: &Self, raw: &str) -> Self {
        let t = raw.trim();
        match template {
            ConfigValue::Bool(_) => ConfigValue::Bool(matches!(
                t.to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on"
            )),
            ConfigValue::Integer(_) => t
                .parse::<i64>()
                .map(ConfigValue::Integer)
                .unwrap_or_else(|_| ConfigValue::Text(t.to_string())),
            ConfigValue::Float(_) => t
                .parse::<f64>()
                .map(ConfigValue::Float)
                .unwrap_or_else(|_| ConfigValue::Text(t.to_string())),
            ConfigValue::Text(_) => ConfigValue::Text(raw.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigEntry {
    pub key: String,
    pub label: String,
    pub value: ConfigValue,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigSection {
    pub name: String,
    pub entries: Vec<ConfigEntry>,
}

#[derive(Debug, Clone)]
pub struct ConfigDocument {
    pub path: PathBuf,
    pub label: String,
    pub format: ConfigFormat,
    pub sections: Vec<ConfigSection>,
    pub raw_text: String,
    pub has_default_backup: bool,
}

/// Discover editable config files for a game's mods under `.written/`,
/// `<game_dir>/BepInEx/config/`, and each enabled mod's `files/` directory.
pub fn list_config_files(lib: &ModLibrary, game_dir: Option<&Path>) -> Vec<ConfigFileSummary> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    let mut scan_root = |root: PathBuf, prefix: &str| {
        if !root.is_dir() || out.len() >= MAX_DISCOVERED_FILES {
            return;
        }
        let Ok(files) = walk_files(&root) else {
            return;
        };
        for (rel, _) in files {
            if out.len() >= MAX_DISCOVERED_FILES {
                break;
            }
            if rel.ends_with(DEFAULT_BACKUP_SUFFIX) {
                continue;
            }
            let full = root.join(&rel);
            let Some(format) = ConfigFormat::from_path(&full) else {
                continue;
            };
            let Ok(meta) = std::fs::metadata(&full) else {
                continue;
            };
            if meta.len() > MAX_CONFIG_BYTES {
                continue;
            }
            // Skip manifest/metadata files
            if let Some(fname) = full.file_name().and_then(|n| n.to_str())
                && matches!(
                    fname.to_ascii_lowercase().as_str(),
                    "manifest.json" | "files.json" | "mods.json" | "deployment.json"
                )
            {
                continue;
            }
            if seen.insert(full.clone()) {
                let label = if prefix.is_empty() {
                    rel
                } else {
                    format!("{prefix}/{rel}")
                };
                let has_default_backup = backup_path(&full).is_file();
                out.push(ConfigFileSummary {
                    path: full,
                    label,
                    format,
                    has_default_backup,
                });
            }
        }
    };

    scan_root(lib.written_dir(), "Written");
    if let Some(dir) = game_dir {
        scan_root(dir.join("BepInEx").join("config"), "BepInEx/config");
    }
    if let Ok(list) = lib.load() {
        for m in list.mods.iter().filter(|m| m.enabled) {
            if let Ok(files_dir) = lib.files_dir(&m.id) {
                scan_root(files_dir, &m.name);
            }
        }
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(DEFAULT_BACKUP_SUFFIX);
    path.with_file_name(name)
}

/// Read and parse a config file into section-grouped typed entries.
pub fn read_config(path: &Path, label: String) -> Result<ConfigDocument> {
    let format = ConfigFormat::from_path(path)
        .with_context(|| format!("unsupported config format: {}", path.display()))?;
    let meta = std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if meta.len() > MAX_CONFIG_BYTES {
        bail!("config file exceeds {} KiB limit", MAX_CONFIG_BYTES / 1024);
    }
    let raw_text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let sections = match format {
        ConfigFormat::Json => parse_json_sections(&raw_text)?,
        ConfigFormat::Ini | ConfigFormat::Cfg | ConfigFormat::Toml => {
            parse_ini_like_sections(&raw_text, format == ConfigFormat::Toml)
        }
    };
    Ok(ConfigDocument {
        has_default_backup: backup_path(path).is_file(),
        path: path.to_path_buf(),
        label,
        format,
        sections,
        raw_text,
    })
}

/// Ensure `<path>.irori-default` backup exists before the first user edit.
fn ensure_default_backup(path: &Path) -> Result<()> {
    let bak = backup_path(path);
    if !bak.exists() && path.is_file() {
        std::fs::copy(path, &bak)
            .with_context(|| format!("creating default backup {}", bak.display()))?;
    }
    Ok(())
}

/// Save a single updated key/value cleanly while preserving comments & layout.
pub fn save_config_key(
    path: &Path,
    section: &str,
    key: &str,
    new_value: &ConfigValue,
) -> Result<()> {
    let format = ConfigFormat::from_path(path).context("unsupported config format")?;
    ensure_default_backup(path)?;
    let raw = std::fs::read_to_string(path)?;
    let updated = match format {
        ConfigFormat::Json => update_json_key(&raw, section, key, new_value)?,
        ConfigFormat::Ini | ConfigFormat::Cfg | ConfigFormat::Toml => {
            update_ini_like_key(&raw, section, key, new_value, format == ConfigFormat::Toml)
        }
    };
    json_store::write_bytes(path, updated.as_bytes())
}

/// Save raw text directly (used by the Raw tab), backing up original first.
pub fn save_config_raw(path: &Path, raw_text: &str) -> Result<()> {
    let format = ConfigFormat::from_path(path).context("unsupported config format")?;
    if format == ConfigFormat::Json {
        let _: Value =
            serde_json::from_str(raw_text).context("JSON syntax error in raw config text")?;
    }
    ensure_default_backup(path)?;
    json_store::write_bytes(path, raw_text.as_bytes())
}

/// Reset a single key back to its value from `<path>.irori-default`.
pub fn reset_config_key(path: &Path, section: &str, key: &str) -> Result<bool> {
    let bak = backup_path(path);
    if !bak.is_file() {
        return Ok(false);
    }
    let bak_doc = read_config(&bak, String::new())?;
    let Some(orig_val) = bak_doc
        .sections
        .iter()
        .find(|s| s.name == section)
        .and_then(|s| s.entries.iter().find(|e| e.key == key))
        .map(|e| e.value.clone())
    else {
        return Ok(false);
    };
    save_config_key(path, section, key, &orig_val)?;
    Ok(true)
}

/// Restore the entire config file from `<path>.irori-default`.
pub fn reset_config_file(path: &Path) -> Result<bool> {
    let bak = backup_path(path);
    if !bak.is_file() {
        return Ok(false);
    }
    let bytes = std::fs::read(&bak)?;
    json_store::write_bytes(path, &bytes)?;
    Ok(true)
}

/// Humanize camelCase / snake_case / PascalCase config keys (`bEnableShadows` -> `Enable shadows`).
pub fn humanize_key(key: &str) -> String {
    let stripped = key
        .strip_prefix("b_")
        .or_else(|| key.strip_prefix("f_"))
        .or_else(|| key.strip_prefix("i_"))
        .unwrap_or(key);
    let mut out = String::with_capacity(stripped.len() + 4);
    let mut prev_lower = false;
    for ch in stripped.chars() {
        if ch == '_' || ch == '-' || ch == '.' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            prev_lower = false;
        } else if ch.is_uppercase() && prev_lower {
            out.push(' ');
            out.push(ch.to_ascii_lowercase());
            prev_lower = false;
        } else {
            if out.is_empty() {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
            } else {
                out.push(ch);
            }
            prev_lower = ch.is_lowercase();
        }
    }
    if out.is_empty() { key.to_string() } else { out }
}

fn infer_value(raw: &str, is_toml: bool) -> ConfigValue {
    let t = raw.trim();
    if is_toml
        && t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        return ConfigValue::Text(t[1..t.len() - 1].to_string());
    }
    match t.to_ascii_lowercase().as_str() {
        "true" => ConfigValue::Bool(true),
        "false" => ConfigValue::Bool(false),
        _ => {
            if let Ok(i) = t.parse::<i64>() {
                ConfigValue::Integer(i)
            } else if let Ok(f) = t.parse::<f64>() {
                ConfigValue::Float(f)
            } else {
                ConfigValue::Text(t.to_string())
            }
        }
    }
}

fn parse_ini_like_sections(raw: &str, is_toml: bool) -> Vec<ConfigSection> {
    let mut sections: Vec<ConfigSection> = Vec::new();
    let mut current_name = "General".to_string();
    let mut current_entries: Vec<ConfigEntry> = Vec::new();
    let mut pending_comment: Vec<String> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            pending_comment.clear();
            continue;
        }
        if let Some(comment) = trimmed
            .strip_prefix('#')
            .or_else(|| trimmed.strip_prefix(';'))
            .or_else(|| trimmed.strip_prefix("//"))
        {
            let c = comment.trim();
            if !c.is_empty() {
                pending_comment.push(c.to_string());
            }
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            if !current_entries.is_empty() {
                sections.push(ConfigSection {
                    name: current_name,
                    entries: std::mem::take(&mut current_entries),
                });
            }
            current_name = trimmed[1..trimmed.len() - 1].trim().to_string();
            pending_comment.clear();
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                let comment = (!pending_comment.is_empty()).then(|| pending_comment.join(" "));
                pending_comment.clear();
                current_entries.push(ConfigEntry {
                    key: key.to_string(),
                    label: humanize_key(key),
                    value: infer_value(v, is_toml),
                    comment,
                });
            }
        }
    }
    if !current_entries.is_empty() {
        sections.push(ConfigSection {
            name: current_name,
            entries: current_entries,
        });
    }
    sections
}

fn format_ini_value(val: &ConfigValue, is_toml: bool) -> String {
    match val {
        ConfigValue::Bool(b) => b.to_string(),
        ConfigValue::Integer(n) => n.to_string(),
        ConfigValue::Float(f) => format!("{f}"),
        ConfigValue::Text(s) => {
            if is_toml {
                format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                s.clone()
            }
        }
    }
}

fn update_ini_like_key(
    raw: &str,
    target_section: &str,
    target_key: &str,
    new_value: &ConfigValue,
    is_toml: bool,
) -> String {
    let mut out = Vec::new();
    let mut current_section = "General".to_string();
    let mut replaced = false;
    let formatted = format_ini_value(new_value, is_toml);

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            current_section = trimmed[1..trimmed.len() - 1].trim().to_string();
            out.push(line.to_string());
            continue;
        }
        if !replaced
            && current_section == target_section
            && !trimmed.starts_with('#')
            && !trimmed.starts_with(';')
            && !trimmed.starts_with("//")
            && let Some((lhs, _)) = line.split_once('=')
            && lhs.trim() == target_key
        {
            out.push(format!("{lhs}= {formatted}"));
            replaced = true;
            continue;
        }
        out.push(line.to_string());
    }

    if !replaced {
        if target_section != "General" {
            out.push(format!("[{target_section}]"));
        }
        out.push(format!("{target_key} = {formatted}"));
    }
    let mut joined = out.join("\n");
    if raw.ends_with('\n') || !joined.is_empty() {
        joined.push('\n');
    }
    joined
}

fn parse_json_sections(raw: &str) -> Result<Vec<ConfigSection>> {
    let val: Value = serde_json::from_str(raw).context("parsing JSON config")?;
    let Some(obj) = val.as_object() else {
        return Ok(Vec::new());
    };
    let mut general = Vec::new();
    let mut sections = Vec::new();
    for (k, v) in obj {
        if let Some(sub) = v.as_object() {
            let mut entries = Vec::new();
            for (sk, sv) in sub {
                if let Some(cv) = json_to_config_value(sv) {
                    entries.push(ConfigEntry {
                        key: sk.clone(),
                        label: humanize_key(sk),
                        value: cv,
                        comment: None,
                    });
                }
            }
            if !entries.is_empty() {
                sections.push(ConfigSection {
                    name: k.clone(),
                    entries,
                });
            }
        } else if let Some(cv) = json_to_config_value(v) {
            general.push(ConfigEntry {
                key: k.clone(),
                label: humanize_key(k),
                value: cv,
                comment: None,
            });
        }
    }
    if !general.is_empty() {
        sections.insert(
            0,
            ConfigSection {
                name: "General".into(),
                entries: general,
            },
        );
    }
    Ok(sections)
}

fn json_to_config_value(v: &Value) -> Option<ConfigValue> {
    match v {
        Value::Bool(b) => Some(ConfigValue::Bool(*b)),
        Value::Number(n) => n
            .as_i64()
            .map(ConfigValue::Integer)
            .or_else(|| n.as_f64().map(ConfigValue::Float)),
        Value::String(s) => Some(ConfigValue::Text(s.clone())),
        _ => None,
    }
}

fn config_value_to_json(v: &ConfigValue) -> Value {
    match v {
        ConfigValue::Bool(b) => Value::Bool(*b),
        ConfigValue::Integer(n) => Value::from(*n),
        ConfigValue::Float(f) => Value::from(*f),
        ConfigValue::Text(s) => Value::String(s.clone()),
    }
}

fn update_json_key(raw: &str, section: &str, key: &str, new_value: &ConfigValue) -> Result<String> {
    let mut root: Value = serde_json::from_str(raw).context("parsing JSON config")?;
    let Some(obj) = root.as_object_mut() else {
        bail!("JSON config root must be an object");
    };
    if section == "General" {
        obj.insert(key.to_string(), config_value_to_json(new_value));
    } else if let Some(sub) = obj.get_mut(section).and_then(Value::as_object_mut) {
        sub.insert(key.to_string(), config_value_to_json(new_value));
    } else {
        let mut sub = serde_json::Map::new();
        sub.insert(key.to_string(), config_value_to_json(new_value));
        obj.insert(section.to_string(), Value::Object(sub));
    }
    serde_json::to_string_pretty(&root).context("serializing JSON config")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_edit_preserves_comments_and_supports_per_key_and_full_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("BepInEx.cfg");
        let original = "[General]\n# Enable debug overlay\nShowOverlay = false\nMaxFps = 60\n";
        std::fs::write(&path, original).unwrap();

        let doc = read_config(&path, "BepInEx.cfg".into()).unwrap();
        assert_eq!(doc.sections.len(), 1);
        assert_eq!(doc.sections[0].entries.len(), 2);
        assert_eq!(doc.sections[0].entries[0].value, ConfigValue::Bool(false));
        assert_eq!(
            doc.sections[0].entries[0].comment.as_deref(),
            Some("Enable debug overlay")
        );

        save_config_key(&path, "General", "ShowOverlay", &ConfigValue::Bool(true)).unwrap();
        save_config_key(&path, "General", "MaxFps", &ConfigValue::Integer(144)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# Enable debug overlay"));
        assert!(text.contains("ShowOverlay = true"));
        assert!(text.contains("MaxFps = 144"));

        assert!(reset_config_key(&path, "General", "ShowOverlay").unwrap());
        let after_key_reset = std::fs::read_to_string(&path).unwrap();
        assert!(after_key_reset.contains("ShowOverlay = false"));
        assert!(after_key_reset.contains("MaxFps = 144"));

        assert!(reset_config_file(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn json_config_round_trip_works() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"audio":{"volume":0.8},"enabled":true}"#).unwrap();

        let doc = read_config(&path, "settings.json".into()).unwrap();
        assert_eq!(doc.sections.len(), 2);
        save_config_key(&path, "audio", "volume", &ConfigValue::Float(0.5)).unwrap();
        let doc2 = read_config(&path, "settings.json".into()).unwrap();
        let audio = doc2.sections.iter().find(|s| s.name == "audio").unwrap();
        assert_eq!(audio.entries[0].value, ConfigValue::Float(0.5));
    }
}
