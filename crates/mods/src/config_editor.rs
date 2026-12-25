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
    pub package: Option<String>,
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
    /// Original value from the same backup used by per-key reset.
    pub original: Option<ConfigValue>,
    /// Documented default when a BepInEx entry has no backup yet.
    pub declared: Option<ConfigValue>,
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

    let mut scan_root = |root: PathBuf, prefix: &str, package: bool| {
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
                    package: package.then(|| prefix.to_string()),
                    path: full,
                    label,
                    format,
                    has_default_backup,
                });
            }
        }
    };

    scan_root(lib.written_dir(), "Written", false);
    if let Some(dir) = game_dir {
        scan_root(dir.join("BepInEx").join("config"), "BepInEx/config", false);
    }
    if let Ok(list) = lib.load() {
        for m in list.mods.iter().filter(|m| m.enabled) {
            if let Ok(files_dir) = lib.files_dir(&m.id) {
                scan_root(files_dir, &m.name, true);
            }
        }
    }
    irori_core::util::sort_by(&mut out, |a, b| {
        a.package
            .cmp(&b.package)
            .then_with(|| a.label.cmp(&b.label))
    });
    out
}

pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(DEFAULT_BACKUP_SUFFIX);
    path.with_file_name(name)
}

/// Compare against the restorable backup first, then documented defaults.
impl ConfigEntry {
    pub fn modified(&self) -> bool {
        self.original
            .as_ref()
            .or(self.declared.as_ref())
            .is_some_and(|v| v != &self.value)
    }
}

pub fn read_config(path: &Path, label: String) -> Result<ConfigDocument> {
    let mut doc = read_document(path, label)?;
    if doc.has_default_backup
        && let Ok(backup) = read_document(&backup_path(path), String::new())
    {
        let mut defaults = std::collections::HashMap::new();
        for section in &backup.sections {
            for entry in &section.entries {
                defaults
                    .entry((section.name.as_str(), entry.key.as_str()))
                    .or_insert(&entry.value);
            }
        }
        for section in &mut doc.sections {
            for entry in &mut section.entries {
                entry.original = defaults
                    .get(&(section.name.as_str(), entry.key.as_str()))
                    .copied()
                    .cloned();
            }
        }
    }
    Ok(doc)
}

fn read_document(path: &Path, label: String) -> Result<ConfigDocument> {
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
        let _: Value = irori_core::json_store::from_str(raw_text)
            .context("JSON syntax error in raw config text")?;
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
    let bak_doc = read_document(&bak, String::new())?;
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

/// Humanize camelCase / snake_case / PascalCase config keys (`bEnableShadows` -> `Enable shadows`,
/// `auto_dlaa_min` -> `Auto DLAA min`).
pub fn humanize_key(key: &str) -> String {
    let stripped = key
        .strip_prefix("b_")
        .or_else(|| key.strip_prefix("f_"))
        .or_else(|| key.strip_prefix("i_"))
        .or_else(|| {
            // Hungarian prefix like `bEnableShadows` -> `EnableShadows`
            let mut chars = key.chars();
            let first = chars.next()?;
            let second = chars.next()?;
            if matches!(first, 'b' | 'f' | 'i') && second.is_uppercase() {
                key.get(1..)
            } else {
                None
            }
        })
        .unwrap_or(key);

    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in stripped.chars() {
        if ch == '_' || ch == '-' || ch == '.' || ch.is_whitespace() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
        } else if ch.is_uppercase() && prev_lower {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            cur.push(ch);
            prev_lower = false;
        } else {
            cur.push(ch);
            prev_lower = ch.is_lowercase();
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    if words.is_empty() {
        return key.to_string();
    }

    let mut out = String::with_capacity(stripped.len() + 4);
    for (ix, word) in words.iter().enumerate() {
        if ix > 0 {
            out.push(' ');
        }
        let lower = word.to_ascii_lowercase();
        if is_known_acronym(&lower) {
            out.push_str(&lower.to_ascii_uppercase());
        } else if ix == 0 {
            let mut chars = lower.chars();
            if let Some(first) = chars.next() {
                for up in first.to_uppercase() {
                    out.push(up);
                }
                out.push_str(chars.as_str());
            }
        } else {
            out.push_str(&lower);
        }
    }
    out
}

fn is_known_acronym(lower: &str) -> bool {
    matches!(
        lower,
        "dlss"
            | "dlaa"
            | "fsr"
            | "xess"
            | "taa"
            | "fxaa"
            | "msaa"
            | "smaa"
            | "ssao"
            | "hbao"
            | "hdr"
            | "sdr"
            | "fov"
            | "fps"
            | "dof"
            | "hud"
            | "ui"
            | "gpu"
            | "cpu"
            | "rtx"
            | "vrr"
            | "vsync"
            | "fg"
            | "api"
            | "vram"
            | "lod"
            | "ao"
            | "aa"
            | "rt"
            | "gi"
    )
}

enum CommentBanner {
    Section(String),
    Divider,
    Text,
}

fn is_banner_char(c: char) -> bool {
    matches!(c, '-' | '=' | '*' | '#' | '~' | '_')
}

fn classify_comment_line(comment: &str) -> CommentBanner {
    let trimmed = comment.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .all(|c| is_banner_char(c) || c.is_whitespace())
    {
        return CommentBanner::Divider;
    }
    let leading_banner = trimmed.chars().take_while(|&c| is_banner_char(c)).count();
    if leading_banner >= 3 {
        let inner = trimmed
            .trim_matches(|c: char| is_banner_char(c) || c.is_whitespace())
            .trim();
        if !inner.is_empty()
            && inner.len() <= 64
            && !inner.contains('=')
            && !inner.contains(':')
            && inner.chars().any(char::is_alphanumeric)
        {
            return CommentBanner::Section(inner.to_string());
        }
    }
    CommentBanner::Text
}

/// Split an INI/CFG/TOML right-hand side into `(value_part, Option<trailing_with_ws>)`.
///
/// Only recognizes `#`, `;`, or `//` outside quotes when at the start of `rhs` or
/// immediately preceded by ASCII whitespace, so hex colors (`#FF00AA`), URLs
/// (`https://example.com`), and semicolon-delimited paths (`a;b`) stay intact.
fn split_inline_comment(rhs: &str) -> (&str, Option<&str>) {
    let bytes = rhs.as_bytes();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    let mut seen_value = false;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            seen_value = true;
            i += 1;
            continue;
        }
        if in_double {
            if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_double = false;
            }
            seen_value = true;
            i += 1;
            continue;
        }
        if in_single {
            if b == b'\'' {
                in_single = false;
            }
            seen_value = true;
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                in_double = true;
                seen_value = true;
            }
            b'\'' => {
                in_single = true;
                seen_value = true;
            }
            b'#' | b';' => {
                let followed_by_ws = i + 1 >= bytes.len() || bytes[i + 1].is_ascii_whitespace();
                let preceded_by_ws = i > 0 && bytes[i - 1].is_ascii_whitespace();
                if (seen_value && preceded_by_ws) || (!seen_value && followed_by_ws) {
                    let mut ws_start = i;
                    while ws_start > 0 && bytes[ws_start - 1].is_ascii_whitespace() {
                        ws_start -= 1;
                    }
                    return (rhs.get(..ws_start).unwrap_or(rhs), rhs.get(ws_start..));
                }
                seen_value = true;
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                let preceded_by_ws = i > 0 && bytes[i - 1].is_ascii_whitespace();
                if !seen_value || preceded_by_ws {
                    let mut ws_start = i;
                    while ws_start > 0 && bytes[ws_start - 1].is_ascii_whitespace() {
                        ws_start -= 1;
                    }
                    return (rhs.get(..ws_start).unwrap_or(rhs), rhs.get(ws_start..));
                }
                seen_value = true;
            }
            _ => {
                if !b.is_ascii_whitespace() {
                    seen_value = true;
                }
            }
        }
        i += 1;
    }
    (rhs, None)
}

fn clean_inline_comment(raw_trailing: &str) -> Option<&str> {
    let t = raw_trailing.trim_start();
    let body = t
        .strip_prefix('#')
        .or_else(|| t.strip_prefix(';'))
        .or_else(|| t.strip_prefix("//"))
        .unwrap_or(t)
        .trim();
    (!body.is_empty()).then_some(body)
}

fn infer_value(raw: &str, is_toml: bool) -> ConfigValue {
    let t = raw.trim();
    if is_toml
        && t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        return ConfigValue::Text(t.get(1..t.len() - 1).unwrap_or_default().to_string());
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
            match classify_comment_line(comment) {
                CommentBanner::Section(title) => {
                    if !current_entries.is_empty() {
                        sections.push(ConfigSection {
                            name: current_name,
                            entries: std::mem::take(&mut current_entries),
                        });
                    }
                    current_name = title;
                    pending_comment.clear();
                }
                CommentBanner::Divider => {}
                CommentBanner::Text => {
                    let c = comment.trim();
                    if !c.is_empty() {
                        pending_comment.push(c.to_string());
                    }
                }
            }
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if !current_entries.is_empty() {
                sections.push(ConfigSection {
                    name: current_name,
                    entries: std::mem::take(&mut current_entries),
                });
            }
            current_name = inner.trim().to_string();
            pending_comment.clear();
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                let (val_part, trailing) = split_inline_comment(v);
                let inline_text = trailing.and_then(clean_inline_comment);
                let mut comment_parts = std::mem::take(&mut pending_comment);
                if let Some(inline) = inline_text
                    && !comment_parts.iter().any(|p| p == inline)
                {
                    comment_parts.push(inline.to_string());
                }
                let declared = comment_parts.iter().find_map(|line| {
                    line.strip_prefix("Default value: ")
                        .map(|v| infer_value(v, is_toml))
                });
                let comment = (!comment_parts.is_empty()).then(|| {
                    comment_parts.join(
                        if declared.is_some()
                            || comment_parts
                                .iter()
                                .any(|line| line.starts_with("Setting type:"))
                        {
                            "\n"
                        } else {
                            " "
                        },
                    )
                });
                current_entries.push(ConfigEntry {
                    original: None,
                    declared,
                    key: key.to_string(),
                    label: humanize_key(key),
                    value: infer_value(val_part, is_toml),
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
        if let Some(comment) = trimmed
            .strip_prefix('#')
            .or_else(|| trimmed.strip_prefix(';'))
            .or_else(|| trimmed.strip_prefix("//"))
        {
            if let CommentBanner::Section(title) = classify_comment_line(comment) {
                current_section = title;
            }
            out.push(line.to_string());
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current_section = inner.trim().to_string();
            out.push(line.to_string());
            continue;
        }
        if !replaced
            && current_section == target_section
            && let Some((lhs, rhs)) = line.split_once('=')
            && lhs.trim() == target_key
        {
            let (_, trailing) = split_inline_comment(rhs);
            let trailing_str = trailing.unwrap_or("");
            let sep = if lhs.ends_with(' ') || rhs.starts_with(' ') || rhs.starts_with('\t') {
                "= "
            } else {
                "="
            };
            out.push(format!("{lhs}{sep}{formatted}{trailing_str}"));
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
    let val: Value = irori_core::json_store::from_str(raw).context("parsing JSON config")?;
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
                        original: None,
                        declared: None,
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
                original: None,
                declared: None,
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
    let mut root: Value = irori_core::json_store::from_str(raw).context("parsing JSON config")?;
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
    fn compares_keys_by_section_and_preserves_bepinex_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.cfg");
        let raw = "[One]\n## Keep this\n# Setting type: Boolean\n# Default value: true\nEnabled = false\n[Two]\nEnabled = false\n";
        std::fs::write(&path, raw).unwrap();
        let doc = read_config(&path, String::new()).unwrap();
        assert!(doc.sections[0].entries[0].modified());
        assert!(!doc.sections[1].entries[0].modified());
        save_config_key(&path, "Two", "Enabled", &ConfigValue::Bool(true)).unwrap();
        let doc = read_config(&path, String::new()).unwrap();
        assert!(!doc.sections[0].entries[0].modified());
        assert!(doc.sections[1].entries[0].modified());
        assert!(reset_config_key(&path, "Two", "Enabled").unwrap());
        assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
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

    #[test]
    fn cfg_splits_inline_comments_promotes_banners_and_preserves_comments_on_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dbh_layer.cfg");
        let original = "\
# dbh_layer.cfg - settings for DBH DLSS.
# ----------------

# -------- Target --------
target_exe=DetroitBecomeHuman.exe   # Executable the mod is active in.

# -------- DLSS Super Resolution --------
dlss=1   # Start state of DLSS upscaling: 1 = on, 0 = off.
auto_dlaa_min=0.83   # Thresholds for DLAA.
# Manual model presets, used only when dlss_preset=manual.
dlss_preset_dlaa=auto   # DLSS model preset for the DLAA mode.
tint_color=#FF00AA
homepage=https://example.com/mod
";
        std::fs::write(&path, original).unwrap();

        let doc = read_config(&path, "dbh_layer.cfg".into()).unwrap();
        assert_eq!(doc.sections.len(), 2);
        assert_eq!(doc.sections[0].name, "Target");
        assert_eq!(doc.sections[0].entries.len(), 1);
        assert_eq!(
            doc.sections[0].entries[0].value,
            ConfigValue::Text("DetroitBecomeHuman.exe".into())
        );
        assert_eq!(
            doc.sections[0].entries[0].comment.as_deref(),
            Some("Executable the mod is active in.")
        );

        let dlss_sec = &doc.sections[1];
        assert_eq!(dlss_sec.name, "DLSS Super Resolution");
        assert_eq!(dlss_sec.entries[0].label, "DLSS");
        assert_eq!(dlss_sec.entries[0].value, ConfigValue::Integer(1));
        assert_eq!(
            dlss_sec.entries[0].comment.as_deref(),
            Some("Start state of DLSS upscaling: 1 = on, 0 = off.")
        );
        assert_eq!(dlss_sec.entries[1].label, "Auto DLAA min");
        assert_eq!(dlss_sec.entries[1].value, ConfigValue::Float(0.83));
        assert_eq!(dlss_sec.entries[2].label, "DLSS preset DLAA");
        assert_eq!(
            dlss_sec.entries[2].comment.as_deref(),
            Some(
                "Manual model presets, used only when dlss_preset=manual. DLSS model preset for the DLAA mode."
            )
        );
        // Hex colors and URLs without leading whitespace before # or // stay intact.
        assert_eq!(
            dlss_sec.entries[3].value,
            ConfigValue::Text("#FF00AA".into())
        );
        assert_eq!(
            dlss_sec.entries[4].value,
            ConfigValue::Text("https://example.com/mod".into())
        );

        save_config_key(
            &path,
            "DLSS Super Resolution",
            "dlss",
            &ConfigValue::Integer(0),
        )
        .unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.contains("dlss=0   # Start state of DLSS upscaling: 1 = on, 0 = off."));
        assert!(!after.contains("[DLSS Super Resolution]"));

        assert!(reset_config_key(&path, "DLSS Super Resolution", "dlss").unwrap());
        let after_reset = std::fs::read_to_string(&path).unwrap();
        assert!(after_reset.contains("dlss=1   # Start state of DLSS upscaling: 1 = on, 0 = off."));
    }

    #[test]
    fn humanize_key_preserves_technical_acronyms() {
        assert_eq!(humanize_key("dlss"), "DLSS");
        assert_eq!(humanize_key("auto_dlaa_min"), "Auto DLAA min");
        assert_eq!(humanize_key("taa_skip"), "TAA skip");
        assert_eq!(humanize_key("dof_off"), "DOF off");
        assert_eq!(humanize_key("bEnableShadows"), "Enable shadows");
        assert_eq!(humanize_key("MaxFps"), "Max FPS");
    }
}
