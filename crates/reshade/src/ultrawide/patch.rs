//! Pure-Rust (`#![forbid(unsafe_code)]`) surgical `.ini` / `.cfg` patcher,
//! Wine/Proton `%LOCALAPPDATA%` path resolver for Unreal Engine `Engine.ini`,
//! and pattern-verified `HexPatch` engine with IEEE-754 aspect-ratio helpers.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::catalog::IniPatch;

/// Standard 16:9 IEEE-754 f32 little-endian hex constant (`16.0 / 9.0` ≈ `1.7777778`).
pub const HEX_PRESET_16_9_F32: &str = "39 8E E3 3F";

/// Result of previewing a hex pattern against a binary buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexPreview {
    pub matches: usize,
    pub offsets: Vec<usize>,
    pub computed_replace: String,
}

/// Format an aspect ratio as a decimal string (`3440x1440` -> `"2.3889"`).
pub fn format_aspect_ratio(width: u32, height: u32) -> String {
    if height == 0 {
        return "1.7778".into();
    }
    format!("{:.4}", f64::from(width) / f64::from(height))
}

/// Compute little-endian IEEE-754 `f32` hex bytes for `width / height`
/// (e.g. `3440x1440` -> `"8E E3 18 40"`).
pub fn aspect_f32_le_hex(width: u32, height: u32) -> String {
    let ratio = if height == 0 {
        16.0_f32 / 9.0_f32
    } else {
        width as f32 / height as f32
    };
    format_hex_bytes(&ratio.to_le_bytes())
}

/// Compute little-endian IEEE-754 `f64` hex bytes for `width / height`.
pub fn aspect_f64_le_hex(width: u32, height: u32) -> String {
    let ratio = if height == 0 {
        16.0_f64 / 9.0_f64
    } else {
        f64::from(width) / f64::from(height)
    };
    format_hex_bytes(&ratio.to_le_bytes())
}

/// Compute little-endian `u32` hex bytes (e.g. `3440` -> `"70 0D 00 00"`).
pub fn u32_le_hex(value: u32) -> String {
    format_hex_bytes(&value.to_le_bytes())
}

fn format_hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Expand display tokens (`{width}`, `{height}`, `{aspect_ratio}`, `{fov}`,
/// `{center_hud}`) inside an `.ini` template value.
pub fn expand_ini_tokens(
    template: &str,
    width: u32,
    height: u32,
    fov_scale: f32,
    center_hud: bool,
) -> String {
    template
        .replace("{width}", &width.to_string())
        .replace("{height}", &height.to_string())
        .replace("{aspect_ratio}", &format_aspect_ratio(width, height))
        .replace("{fov}", &format!("{fov_scale:.2}"))
        .replace("{center_hud}", if center_hud { "true" } else { "false" })
}

/// Surgically patch `.ini` / `.cfg` text while preserving existing comments,
/// blank lines, and untouched keys. Missing sections or keys are appended cleanly.
pub fn patch_ini_text(
    original: &str,
    patches: &[IniPatch],
    width: u32,
    height: u32,
    fov_scale: f32,
    center_hud: bool,
) -> String {
    let line_ending = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = if original.is_empty() {
        Vec::new()
    } else {
        original.lines().map(str::to_string).collect()
    };

    for patch in patches {
        let target_val = expand_ini_tokens(&patch.value, width, height, fov_scale, center_hud);
        let section_header = format!("[{}]", patch.section.trim());
        let mut in_section = false;
        let mut section_found = false;
        let mut last_section_line = None;
        let mut replaced = false;

        for (idx, line) in lines.iter_mut().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_section = trimmed.eq_ignore_ascii_case(&section_header);
                if in_section {
                    section_found = true;
                    last_section_line = Some(idx);
                }
                continue;
            }
            if !in_section {
                continue;
            }
            if !trimmed.is_empty() && !trimmed.starts_with(';') && !trimmed.starts_with('#') {
                last_section_line = Some(idx);
                if let Some((k, _)) = trimmed.split_once('=')
                    && k.trim().eq_ignore_ascii_case(patch.key.trim())
                {
                    *line = format!("{}={}", patch.key.trim(), target_val);
                    replaced = true;
                    break;
                }
            }
        }

        if !replaced {
            let new_line = format!("{}={}", patch.key.trim(), target_val);
            if section_found {
                let insert_at = last_section_line.map_or(lines.len(), |i| i + 1);
                lines.insert(insert_at, new_line);
            } else {
                if !lines.is_empty() && !lines.last().is_some_and(|l| l.is_empty()) {
                    lines.push(String::new());
                }
                lines.push(section_header);
                lines.push(new_line);
            }
        }
    }

    let mut result = lines.join(line_ending);
    if !result.is_empty() {
        result.push_str(line_ending);
    }
    result
}

/// Resolve a config path template (`%LOCALAPPDATA%`, `%APPDATA%`,
/// `%USERPROFILE%`, `<game>`) against the game folder and optional Wine/Proton
/// prefix on Linux/macOS (or real OS user folders on Windows).
pub fn resolve_config_path(
    template: &str,
    game_dir: &Path,
    prefix: Option<&Path>,
) -> Option<PathBuf> {
    let normalized = template.trim().replace('\\', "/");
    if normalized.is_empty() {
        return None;
    }
    if let Some(rest) = normalized
        .strip_prefix("<game>/")
        .or_else(|| normalized.strip_prefix("<path-to-game>/"))
    {
        return Some(game_dir.join(rest));
    }
    let user_root = prefix.and_then(find_prefix_user_dir).or_else(|| {
        if cfg!(windows) {
            std::env::var_os("USERPROFILE").map(PathBuf::from)
        } else {
            None
        }
    });
    if let Some(rest) = strip_prefix_ci(&normalized, "%LOCALAPPDATA%/") {
        let base = if let Some(u) = &user_root {
            u.join("AppData/Local")
        } else {
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?
        };
        return Some(base.join(rest));
    }
    if let Some(rest) = strip_prefix_ci(&normalized, "%APPDATA%/") {
        let base = if let Some(u) = &user_root {
            u.join("AppData/Roaming")
        } else {
            std::env::var_os("APPDATA").map(PathBuf::from)?
        };
        return Some(base.join(rest));
    }
    if let Some(rest) = strip_prefix_ci(&normalized, "%USERPROFILE%/") {
        let base = user_root.or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
        })?;
        return Some(base.join(rest));
    }
    Some(game_dir.join(normalized))
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Locate the active user directory (`drive_c/users/steamuser` or first real
/// user folder) inside a Wine or Proton prefix.
fn find_prefix_user_dir(prefix: &Path) -> Option<PathBuf> {
    for root in [prefix.join("pfx"), prefix.to_path_buf()] {
        let users = root.join("drive_c/users");
        if !users.is_dir() {
            continue;
        }
        let steamuser = users.join("steamuser");
        if steamuser.is_dir() {
            return Some(steamuser);
        }
        if let Ok(entries) = std::fs::read_dir(&users) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let s = name.to_string_lossy();
                if entry.path().is_dir()
                    && !s.eq_ignore_ascii_case("Public")
                    && !s.eq_ignore_ascii_case("Default")
                {
                    return Some(entry.path());
                }
            }
        }
    }
    None
}

/// Auto-discover an Unreal Engine `Engine.ini` inside the game's Wine/Proton
/// prefix `%LOCALAPPDATA%/<Project>/Saved/Config/Windows*/Engine.ini` (or
/// native `%LOCALAPPDATA%` on Windows), matching the project folder name
/// against the game folder or executable stem.
pub fn discover_unreal_engine_ini(
    game_dir: &Path,
    detected_exe: Option<&Path>,
    prefix: Option<&Path>,
) -> Option<PathBuf> {
    let local_app_data = prefix
        .and_then(find_prefix_user_dir)
        .map(|u| u.join("AppData/Local"))
        .or_else(|| {
            if cfg!(windows) {
                std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
            } else {
                None
            }
        })?;
    let mut hints: Vec<String> = Vec::new();
    if let Some(stem) = detected_exe
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
    {
        let clean = stem
            .trim_end_matches("-Win64-Shipping")
            .trim_end_matches("-Win32-Shipping");
        hints.push(clean.to_ascii_lowercase());
    }
    if let Some(name) = game_dir.file_name().and_then(|s| s.to_str()) {
        hints.push(name.to_ascii_lowercase());
    }

    let entries = std::fs::read_dir(&local_app_data).ok()?;
    let mut candidates: Vec<(u8, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let folder_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let saved_cfg = dir.join("Saved/Config");
        if !saved_cfg.is_dir() {
            continue;
        }
        for sub in ["Windows", "WindowsNoEditor", "WindowsClient"] {
            let ini = saved_cfg.join(sub).join("Engine.ini");
            if ini.is_file() || saved_cfg.join(sub).is_dir() {
                let score = if hints.iter().any(|h| {
                    !h.is_empty()
                        && (folder_lower == *h
                            || folder_lower.contains(h)
                            || h.contains(&folder_lower))
                }) {
                    2
                } else {
                    1
                };
                candidates.push((score, ini));
            }
        }
    }
    candidates.sort_by_key(|b| std::cmp::Reverse(b.0));
    candidates
        .into_iter()
        .find(|(score, _)| *score >= 2)
        .map(|(_, path)| path)
}

/// Parse a hex pattern string (`"39 8E ?? 3F"`) into optional bytes (`None` = wildcard).
fn parse_hex_pattern(pattern: &str) -> Result<Vec<Option<u8>>> {
    let mut out = Vec::new();
    for token in pattern.split_whitespace() {
        if token == "??" || token == "?" {
            out.push(None);
        } else {
            if token.len() != 2 {
                bail!("invalid hex byte token '{token}'");
            }
            let b = u8::from_str_radix(token, 16)
                .with_context(|| format!("invalid hex byte '{token}'"))?;
            out.push(Some(b));
        }
    }
    if out.is_empty() {
        bail!("hex pattern must not be empty");
    }
    Ok(out)
}

/// Expand display tokens inside a replacement hex pattern (`{aspect_f32_le}`,
/// `{aspect_f64_le}`, `{width_u32_le}`, `{height_u32_le}`).
pub fn expand_hex_tokens(pattern: &str, width: u32, height: u32) -> String {
    pattern
        .replace("{aspect_f32_le}", &aspect_f32_le_hex(width, height))
        .replace("{aspect_f64_le}", &aspect_f64_le_hex(width, height))
        .replace("{width_u32_le}", &u32_le_hex(width))
        .replace("{height_u32_le}", &u32_le_hex(height))
}

/// Preview where `find_pattern` matches inside `bytes` without mutating anything.
pub fn preview_hex_patch(
    bytes: &[u8],
    find_pattern: &str,
    replace_pattern: &str,
    width: u32,
    height: u32,
) -> Result<HexPreview> {
    let needle = parse_hex_pattern(find_pattern)?;
    let computed_replace = expand_hex_tokens(replace_pattern, width, height);
    let repl = parse_hex_pattern(&computed_replace)?;
    if needle.len() != repl.len() {
        bail!(
            "hex find ({} bytes) and replace ({} bytes) patterns must have the same length",
            needle.len(),
            repl.len()
        );
    }
    let mut offsets = Vec::new();
    if bytes.len() >= needle.len() {
        for i in 0..=bytes.len() - needle.len() {
            let matched = needle
                .iter()
                .enumerate()
                .all(|(j, want)| want.is_none_or(|b| bytes[i + j] == b));
            if matched {
                offsets.push(i);
            }
        }
    }
    Ok(HexPreview {
        matches: offsets.len(),
        offsets,
        computed_replace,
    })
}

/// Apply a pattern-verified hex patch to `bytes`, returning the modified buffer
/// and total replacement count. Refuses to patch if zero matches exist or if
/// `expected_matches` does not match the exact occurrence count found.
pub fn apply_hex_patch_bytes(
    bytes: &[u8],
    find_pattern: &str,
    replace_pattern: &str,
    expected_matches: Option<usize>,
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, usize)> {
    let preview = preview_hex_patch(bytes, find_pattern, replace_pattern, width, height)?;
    if preview.matches == 0 {
        bail!("hex pattern was not found in the target executable");
    }
    if let Some(expected) = expected_matches
        && preview.matches != expected
    {
        bail!(
            "expected {expected} hex match(es) but found {}; refusing to modify the file",
            preview.matches
        );
    }
    let repl = parse_hex_pattern(&preview.computed_replace)?;
    let mut out = bytes.to_vec();
    for offset in &preview.offsets {
        for (j, byte) in repl.iter().enumerate() {
            if let Some(b) = byte {
                out[*offset + j] = *b;
            }
        }
    }
    Ok((out, preview.matches))
}
