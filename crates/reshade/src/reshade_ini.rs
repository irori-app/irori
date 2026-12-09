//! Surgical `ReShade.ini` configuration reader, writer, hotkey codec, and
//! preset manager.
//!
//! Preserves user comments, unknown sections, and custom keys in `ReShade.ini`
//! while letting Irori configure overlay hotkeys, active presets, Performance
//! Mode, startup tutorial skipping, and ReShade's own FPS/clock toggles.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::download::default_ini;
use crate::optiscaler_keys::{gpui_key_to_vk, vk_display_name};

/// Maximum size in bytes accepted when reading `ReShade.ini` or importing a preset.
const MAX_INI_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum number of `.ini` presets returned to the UI.
const MAX_PRESETS: usize = 200;

/// Files in a game directory that are configuration files rather than ReShade presets.
const IGNORED_INI_NAMES: &[&str] = &[
    "reshade.ini",
    "optiscaler.ini",
    "fakenvapi.ini",
    "imgui.ini",
    "compatibility.ini",
    "d3dx.ini",
    "nvngx.ini",
];

/// A ReShade keyboard shortcut encoded in `ReShade.ini` as `VK,Ctrl,Shift,Alt`
/// (for example `36,0,0,0` for `Home`, or `113,0,1,0` for `Shift + F2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReshadeKey {
    pub vk: u16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl ReshadeKey {
    /// ReShade's built-in default overlay key (`Home`, `VK_HOME` = `0x24` = `36`).
    pub const HOME: Self = Self {
        vk: 0x24,
        ctrl: false,
        shift: false,
        alt: false,
    };

    /// Parse ReShade's `VK,Ctrl,Shift,Alt` format. Returns `None` when unset (`0,...`)
    /// or malformed.
    pub fn parse(raw: &str) -> Option<Self> {
        let mut parts = raw.split(',').map(str::trim);
        let vk = parts.next()?.parse::<u16>().ok()?;
        if !(1..=0xFE).contains(&vk) {
            return None;
        }
        let flag = |part: Option<&str>| matches!(part, Some("1") | Some("true") | Some("True"));
        let ctrl = flag(parts.next());
        let shift = flag(parts.next());
        let alt = flag(parts.next());
        Some(Self {
            vk,
            ctrl,
            shift,
            alt,
        })
    }

    /// Encode in ReShade's `VK,Ctrl,Shift,Alt` format.
    pub fn to_ini_value(self) -> String {
        format!(
            "{},{},{},{}",
            self.vk,
            u8::from(self.ctrl),
            u8::from(self.shift),
            u8::from(self.alt)
        )
    }

    /// Convert a GPUI `Keystroke::key` string plus modifier flags into a ReShade key.
    pub fn from_gpui_key(key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Self> {
        let hex = gpui_key_to_vk(key)?;
        let stripped = hex.strip_prefix("0x").or_else(|| hex.strip_prefix("0X"))?;
        let vk = u16::from_str_radix(stripped, 16).ok()?;
        (1..=0xFE).contains(&vk).then_some(Self {
            vk,
            ctrl,
            shift,
            alt,
        })
    }

    /// Human-readable shortcut label (for example `"Home"` or `"Shift + F2"`).
    pub fn display_label(self) -> String {
        let mut out = String::new();
        if self.ctrl {
            out.push_str("Ctrl + ");
        }
        if self.shift {
            out.push_str("Shift + ");
        }
        if self.alt {
            out.push_str("Alt + ");
        }
        let hex = format!("0x{:02X}", self.vk);
        out.push_str(&vk_display_name(&hex));
        out
    }
}

/// Parsed user-facing ReShade settings from `ReShade.ini`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReshadeConfig {
    /// `[INPUT] KeyOverlay` (`None` means ReShade's default `Home`).
    pub overlay_key: Option<ReshadeKey>,
    /// `[INPUT] KeyEffects` (`None` means unbound).
    pub effects_key: Option<ReshadeKey>,
    /// `[GENERAL] PresetPath` normalized as a relative path with forward slashes
    /// when inside the game folder (for example `"ReShadePreset.ini"`).
    pub preset_path: Option<String>,
    /// `[GENERAL] PerformanceMode=1`.
    pub performance_mode: bool,
    /// `[OVERLAY] TutorialProgress>=4`.
    pub skip_tutorial: bool,
    /// `[OVERLAY] ShowFPS=1`.
    pub show_fps: bool,
    /// `[OVERLAY] ShowClock=1`.
    pub show_clock: bool,
}

/// Partial update to apply surgically to `ReShade.ini`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReshadeConfigPatch {
    /// `Some(Some(k))` sets `KeyOverlay`; `Some(None)` resets to `Home` (`36,0,0,0`).
    pub overlay_key: Option<Option<ReshadeKey>>,
    /// `Some(Some(k))` sets `KeyEffects`; `Some(None)` unbinds (`0,0,0,0`).
    pub effects_key: Option<Option<ReshadeKey>>,
    /// Relative or absolute path for `[GENERAL] PresetPath`.
    pub preset_path: Option<String>,
    pub performance_mode: Option<bool>,
    pub skip_tutorial: Option<bool>,
    pub show_fps: Option<bool>,
    pub show_clock: Option<bool>,
}

/// Path to `ReShade.ini` inside the game's ReShade directory.
pub fn ini_path(game_dir: &Path) -> PathBuf {
    game_dir.join("ReShade.ini")
}

/// Read `ReShade.ini` from `game_dir`. Missing files return defaults.
pub fn read_config(game_dir: &Path) -> Result<ReshadeConfig> {
    let path = ini_path(game_dir);
    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ReshadeConfig::default()),
        Err(e) => return Err(e).with_context(|| format!("Could not read {}", path.display())),
    };
    if meta.len() > MAX_INI_BYTES {
        bail!("ReShade.ini is larger than 2 MiB and was left untouched");
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("Could not read {}", path.display()))?;
    Ok(parse_config(&text))
}

/// Parse `ReshadeConfig` from the text of `ReShade.ini`.
pub fn parse_config(text: &str) -> ReshadeConfig {
    let mut cfg = ReshadeConfig::default();
    let mut section = String::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[')
            && let Some(end) = rest.find(']')
            && let Some(name) = rest.get(..end)
        {
            section.clear();
            section.push_str(name.trim());
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if section.eq_ignore_ascii_case("INPUT") {
            if key.eq_ignore_ascii_case("KeyOverlay") {
                cfg.overlay_key = ReshadeKey::parse(val);
            } else if key.eq_ignore_ascii_case("KeyEffects") {
                cfg.effects_key = ReshadeKey::parse(val);
            }
        } else if section.eq_ignore_ascii_case("GENERAL") {
            if key.eq_ignore_ascii_case("PresetPath") {
                let norm = normalize_preset_for_display(val);
                if !norm.is_empty() {
                    cfg.preset_path = Some(norm);
                }
            } else if key.eq_ignore_ascii_case("PerformanceMode") {
                cfg.performance_mode = parse_ini_bool(val);
            }
        } else if section.eq_ignore_ascii_case("OVERLAY") {
            if key.eq_ignore_ascii_case("TutorialProgress") {
                cfg.skip_tutorial = val.parse::<u32>().is_ok_and(|n| n >= 4);
            } else if key.eq_ignore_ascii_case("ShowFPS") {
                cfg.show_fps = parse_ini_bool(val);
            } else if key.eq_ignore_ascii_case("ShowClock") {
                cfg.show_clock = parse_ini_bool(val);
            }
        }
    }
    cfg
}

/// Apply `patch` surgically to `game_dir/ReShade.ini`, preserving unrelated
/// keys and comments, and return the resulting [`ReshadeConfig`].
pub fn update_config(game_dir: &Path, patch: &ReshadeConfigPatch) -> Result<ReshadeConfig> {
    let path = ini_path(game_dir);
    let existing = match fs::metadata(&path) {
        Ok(m) => {
            if m.len() > MAX_INI_BYTES {
                bail!("ReShade.ini is larger than 2 MiB and was left untouched");
            }
            fs::read_to_string(&path)
                .with_context(|| format!("Could not read {}", path.display()))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            String::from_utf8_lossy(&default_ini()).into_owned()
        }
        Err(e) => return Err(e).with_context(|| format!("Could not read {}", path.display())),
    };

    let updated = apply_patch_text(&existing, patch);
    write_atomic(&path, updated.as_bytes())
        .with_context(|| format!("Could not write {}", path.display()))?;
    Ok(parse_config(&updated))
}

/// Pure text transformation applying `patch` to `ReShade.ini` content.
pub fn apply_patch_text(text: &str, patch: &ReshadeConfigPatch) -> String {
    let mut updates: Vec<(&'static str, &'static str, String)> = Vec::new();
    if let Some(key_opt) = patch.overlay_key {
        let key = key_opt.unwrap_or(ReshadeKey::HOME);
        updates.push(("INPUT", "KeyOverlay", key.to_ini_value()));
    }
    if let Some(key_opt) = patch.effects_key {
        let val = key_opt
            .map(ReshadeKey::to_ini_value)
            .unwrap_or_else(|| "0,0,0,0".to_string());
        updates.push(("INPUT", "KeyEffects", val));
    }
    if let Some(preset) = &patch.preset_path {
        updates.push(("GENERAL", "PresetPath", to_reshade_preset_path(preset)));
    }
    if let Some(on) = patch.performance_mode {
        updates.push(("GENERAL", "PerformanceMode", ini_bool(on).to_string()));
    }
    if let Some(skip) = patch.skip_tutorial {
        updates.push((
            "OVERLAY",
            "TutorialProgress",
            if skip { "4" } else { "0" }.to_string(),
        ));
    }
    if let Some(on) = patch.show_fps {
        updates.push(("OVERLAY", "ShowFPS", ini_bool(on).to_string()));
    }
    if let Some(on) = patch.show_clock {
        updates.push(("OVERLAY", "ShowClock", ini_bool(on).to_string()));
    }
    let mut out = text.to_string();
    for (section, key, value) in updates {
        out = set_ini_key(&out, section, key, &value);
    }
    out
}

/// Discover `.ini` preset files inside `game_dir` (and `game_dir/reshade-presets`
/// if present), excluding known engine/mod config files.
pub fn list_presets(game_dir: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    collect_presets_in(game_dir, "", &mut found);
    let sub = game_dir.join("reshade-presets");
    if sub.is_dir() {
        collect_presets_in(&sub, "reshade-presets/", &mut found);
    }
    irori_core::util::sort_by(&mut found, |a, b| {
        let a_default = a.eq_ignore_ascii_case("ReShadePreset.ini");
        let b_default = b.eq_ignore_ascii_case("ReShadePreset.ini");
        b_default
            .cmp(&a_default)
            .then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
    });
    found.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    Ok(found)
}

/// Copy a user-chosen `.ini` preset into `game_dir` and return its relative
/// name (for example `"Vivid.ini"`).
pub fn import_preset(game_dir: &Path, source: &Path) -> Result<String> {
    let meta =
        fs::metadata(source).with_context(|| format!("Could not read {}", source.display()))?;
    if !meta.is_file() {
        bail!("The chosen preset is not a file");
    }
    if meta.len() > MAX_INI_BYTES {
        bail!("Preset files larger than 2 MiB are not supported");
    }
    let raw_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .context("Preset file has an invalid name")?;
    let mut dest_name = sanitize_preset_filename(raw_name);
    if IGNORED_INI_NAMES
        .iter()
        .any(|bad| dest_name.eq_ignore_ascii_case(bad))
    {
        dest_name = "ReShadePreset-imported.ini".to_string();
    }
    let dest = game_dir.join(&dest_name);
    let same_file = fs::canonicalize(source).ok() == fs::canonicalize(&dest).ok();
    if !same_file {
        let bytes =
            fs::read(source).with_context(|| format!("Could not read {}", source.display()))?;
        write_atomic(&dest, &bytes)
            .with_context(|| format!("Could not write {}", dest.display()))?;
    }
    Ok(dest_name)
}

fn collect_presets_in(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_PRESETS {
            break;
        }
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".ini") {
            continue;
        }
        if prefix.is_empty()
            && IGNORED_INI_NAMES
                .iter()
                .any(|ignored| name.eq_ignore_ascii_case(ignored))
        {
            continue;
        }
        out.push(format!("{prefix}{name}"));
    }
}

fn sanitize_preset_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            )
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        return "ReShadePreset-imported.ini".to_string();
    }
    if trimmed.to_ascii_lowercase().ends_with(".ini") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.ini")
    }
}

fn normalize_preset_for_display(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let slashes = trimmed.replace('\\', "/");
    slashes.strip_prefix("./").unwrap_or(&slashes).to_string()
}

fn to_reshade_preset_path(preset: &str) -> String {
    let trimmed = preset.trim();
    if trimmed.is_empty() {
        return ".\\ReShadePreset.ini".to_string();
    }
    // Preserve absolute Windows/POSIX paths as-is; normalize relative paths to `.\foo\bar.ini`.
    let is_abs = trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.as_bytes().get(1) == Some(&b':');
    if is_abs {
        return trimmed.to_string();
    }
    let clean = normalize_preset_for_display(trimmed).replace('/', "\\");
    format!(".\\{clean}")
}

fn parse_ini_bool(val: &str) -> bool {
    matches!(val.trim(), "1" | "true" | "True" | "TRUE")
}

fn ini_bool(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

fn set_ini_key(text: &str, target_section: &str, target_key: &str, value: &str) -> String {
    let eol = if text.contains("\r\n") || text.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut current_section: Option<String> = None;
    let mut section_start: Option<usize> = None;
    let mut section_end: usize = lines.len();

    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix('[')
            && let Some(end) = rest.find(']')
            && let Some(raw_name) = rest.get(..end)
        {
            let name = raw_name.trim();
            if current_section
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(target_section))
            {
                section_end = idx;
                break;
            }
            if name.eq_ignore_ascii_case(target_section) {
                section_start = Some(idx);
            }
            current_section = Some(name.to_string());
        }
    }

    let formatted = format!("{target_key}={value}");
    if let Some(start) = section_start {
        if let Some(slice) = lines.get_mut(start + 1..section_end) {
            for line in slice {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
                    continue;
                }
                if let Some((k, _)) = trimmed.split_once('=')
                    && k.trim().eq_ignore_ascii_case(target_key)
                {
                    *line = formatted;
                    return join_ini(&lines, eol);
                }
            }
        }
        // Insert before trailing blank lines of the section.
        let mut insert_at = section_end;
        while insert_at > start + 1
            && lines
                .get(insert_at - 1)
                .is_some_and(|l| l.trim().is_empty())
        {
            insert_at -= 1;
        }
        lines.insert(insert_at, formatted);
        return join_ini(&lines, eol);
    }

    if !lines.is_empty() && !lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.push(String::new());
    }
    lines.push(format!("[{target_section}]"));
    lines.push(formatted);
    join_ini(&lines, eol)
}

fn join_ini(lines: &[String], eol: &str) -> String {
    let mut out = lines.join(eol);
    out.push_str(eol);
    out
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("Path has no parent directory")?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("reshade");
    let tmp = parent.join(format!(".{name}.irori-tmp-{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_round_trips_with_modifiers() {
        let k = ReshadeKey::from_gpui_key("f2", false, true, false).unwrap();
        assert_eq!(k.to_ini_value(), "113,0,1,0");
        assert_eq!(ReshadeKey::parse("113,0,1,0"), Some(k));
        assert_eq!(k.display_label(), "Shift + F2");
        assert_eq!(ReshadeKey::parse("0,0,0,0"), None);
        assert_eq!(ReshadeKey::HOME.display_label(), "Home");
    }

    #[test]
    fn patch_preserves_comments_and_other_sections() {
        let input = "\
; User comment\r\n\
[GENERAL]\r\n\
EffectSearchPaths=.\\reshade-shaders\\Shaders\\**\r\n\
PresetPath=.\\ReShadePreset.ini\r\n\
\r\n\
[CUSTOM]\r\n\
KeepMe=42\r\n";

        let patch = ReshadeConfigPatch {
            overlay_key: Some(Some(
                ReshadeKey::from_gpui_key("insert", false, false, false).unwrap(),
            )),
            effects_key: Some(Some(
                ReshadeKey::from_gpui_key("f11", true, false, false).unwrap(),
            )),
            preset_path: Some("Vivid.ini".to_string()),
            performance_mode: Some(true),
            skip_tutorial: Some(true),
            show_fps: Some(true),
            show_clock: Some(false),
        };
        let out = apply_patch_text(input, &patch);
        assert!(out.contains("; User comment"));
        assert!(out.contains("EffectSearchPaths=.\\reshade-shaders\\Shaders\\**"));
        assert!(out.contains("KeepMe=42"));
        assert!(out.contains("PresetPath=.\\Vivid.ini"));

        let parsed = parse_config(&out);
        assert_eq!(parsed.overlay_key.unwrap().vk, 0x2D);
        assert_eq!(parsed.effects_key.unwrap().vk, 0x7A);
        assert!(parsed.effects_key.unwrap().ctrl);
        assert_eq!(parsed.preset_path.as_deref(), Some("Vivid.ini"));
        assert!(parsed.performance_mode);
        assert!(parsed.skip_tutorial);
        assert!(parsed.show_fps);
        assert!(!parsed.show_clock);
    }

    #[test]
    fn list_and_import_presets_filters_config_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("ReShade.ini"), "[GENERAL]\r\n").unwrap();
        fs::write(dir.path().join("OptiScaler.ini"), "[Menu]\r\n").unwrap();
        fs::write(dir.path().join("ReShadePreset.ini"), "Techniques=\r\n").unwrap();
        fs::write(dir.path().join("Cinematic.ini"), "Techniques=\r\n").unwrap();
        fs::create_dir_all(dir.path().join("reshade-presets")).unwrap();
        fs::write(
            dir.path().join("reshade-presets/Noir.ini"),
            "Techniques=\r\n",
        )
        .unwrap();

        let listed = list_presets(dir.path()).unwrap();
        assert_eq!(
            listed,
            vec![
                "ReShadePreset.ini",
                "Cinematic.ini",
                "reshade-presets/Noir.ini"
            ]
        );

        let src_dir = tempfile::tempdir().unwrap();
        let src = src_dir.path().join("WarmHDR.ini");
        fs::write(&src, "Techniques=Color\r\n").unwrap();
        let imported = import_preset(dir.path(), &src).unwrap();
        assert_eq!(imported, "WarmHDR.ini");
        assert!(dir.path().join("WarmHDR.ini").is_file());
    }
}
