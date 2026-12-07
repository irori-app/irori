//! Surgical INI patching helpers for OptiScaler and fakenvapi.

use super::*;

/// Surgically patch INI key/value pairs in `input` while preserving comments,
/// section order, indentation, spacing around `=`, inline comments, line
/// endings, and unknown keys.
///
/// Each entry in `updates` is `(section, key, value)`. Section and key matching
/// is ASCII case-insensitive. Missing keys are inserted at the end of their
/// section; missing sections are appended at the end of the file.
pub fn patch_ini(input: &str, updates: &[(&str, &str, &str)]) -> String {
    if updates.is_empty() {
        return input.to_string();
    }

    let (has_bom, body) = match input.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, input),
    };
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };

    // Track which updates have already been applied.
    let mut applied = vec![false; updates.len()];
    let mut out_lines: Vec<String> = Vec::new();
    let mut current_section: Option<String> = None;

    // Flush any unapplied keys belonging to `section` before leaving it,
    // inserting them before trailing blank lines so section spacing stays clean.
    let flush_section = |section: &str, out: &mut Vec<String>, applied: &mut [bool]| {
        let mut trailing_blanks = 0usize;
        while out
            .len()
            .checked_sub(trailing_blanks + 1)
            .and_then(|idx| out.get(idx))
            .is_some_and(|l| l.trim().is_empty())
        {
            trailing_blanks += 1;
        }
        let insert_at = out.len() - trailing_blanks;
        let mut to_insert = Vec::new();
        for (idx, &(sec, key, val)) in updates.iter().enumerate() {
            if !applied[idx] && sec.eq_ignore_ascii_case(section) {
                to_insert.push(format!("{key}={val}{eol}"));
                applied[idx] = true;
            }
        }
        if !to_insert.is_empty() {
            // Ensure the line preceding insertion ends with a newline.
            if insert_at > 0 && !out[insert_at - 1].ends_with('\n') {
                out[insert_at - 1].push_str(eol);
            }
            out.splice(insert_at..insert_at, to_insert);
        }
    };

    for raw_line in body.split_inclusive('\n') {
        let (line_no_eol, line_eol) = if let Some(s) = raw_line.strip_suffix("\r\n") {
            (s, "\r\n")
        } else if let Some(s) = raw_line.strip_suffix('\n') {
            (s, "\n")
        } else {
            (raw_line, "")
        };

        let trimmed = line_no_eol.trim_start();
        if trimmed.starts_with(';') || trimmed.starts_with('#') || trimmed.is_empty() {
            out_lines.push(raw_line.to_string());
            continue;
        }

        if let Some(sec_name) = parse_section_header(trimmed) {
            if let Some(prev) = current_section.as_deref() {
                flush_section(prev, &mut out_lines, &mut applied);
            }
            current_section = Some(sec_name.to_string());
            out_lines.push(raw_line.to_string());
            continue;
        }

        if let Some(sec) = current_section.as_deref()
            && let Some(eq_idx) = line_no_eol.find('=')
        {
            let lhs = &line_no_eol[..eq_idx];
            let key_trimmed = lhs.trim();
            if let Some((idx, &(_, _, new_val))) =
                updates.iter().enumerate().find(|(_, (s, k, _))| {
                    s.eq_ignore_ascii_case(sec) && k.eq_ignore_ascii_case(key_trimmed)
                })
            {
                let rhs = &line_no_eol[eq_idx + 1..];
                let patched = replace_ini_value(lhs, rhs, new_val);
                applied[idx] = true;
                out_lines.push(format!("{patched}{line_eol}"));
                continue;
            }
        }

        out_lines.push(raw_line.to_string());
    }

    if let Some(prev) = current_section.as_deref() {
        flush_section(prev, &mut out_lines, &mut applied);
    }

    // Append any remaining updates whose sections did not exist in the input.
    let mut missing_sections: Vec<&str> = Vec::new();
    for (idx, &(sec, _, _)) in updates.iter().enumerate() {
        if !applied[idx] && !missing_sections.iter().any(|s| s.eq_ignore_ascii_case(sec)) {
            missing_sections.push(sec);
        }
    }

    for sec in missing_sections {
        if !out_lines.is_empty() {
            if let Some(last) = out_lines.last_mut()
                && !last.ends_with('\n')
            {
                last.push_str(eol);
            }
            if out_lines.last().is_some_and(|l| !l.trim().is_empty()) {
                out_lines.push(eol.to_string());
            }
        }
        out_lines.push(format!("[{sec}]{eol}"));
        for (idx, &(s, key, val)) in updates.iter().enumerate() {
            if !applied[idx] && s.eq_ignore_ascii_case(sec) {
                out_lines.push(format!("{key}={val}{eol}"));
                applied[idx] = true;
            }
        }
    }

    let mut result = String::with_capacity(input.len() + 64);
    if has_bom {
        result.push('\u{feff}');
    }
    for line in out_lines {
        result.push_str(&line);
    }
    result
}

fn parse_section_header(trimmed_start: &str) -> Option<&str> {
    let rest = trimmed_start.strip_prefix('[')?;
    let end = rest.find(']')?;
    let after = rest[end + 1..].trim();
    if after.is_empty() || after.starts_with(';') || after.starts_with('#') {
        let name = rest[..end].trim();
        (!name.is_empty()).then_some(name)
    } else {
        None
    }
}

/// Replace the value portion of `lhs=rhs` while preserving whitespace around
/// `=` and any trailing inline comment (`;...` or `#...`).
fn replace_ini_value(lhs: &str, rhs: &str, new_val: &str) -> String {
    let leading_ws_len = rhs.len() - rhs.trim_start().len();
    let leading_ws = &rhs[..leading_ws_len];
    let after_ws = &rhs[leading_ws_len..];

    let comment_start = find_inline_comment(after_ws);
    match comment_start {
        Some(pos) => {
            let before_comment = &after_ws[..pos];
            let trailing_ws_len = before_comment.len() - before_comment.trim_end().len();
            let sep_before_comment = &before_comment[before_comment.len() - trailing_ws_len..];
            let comment = &after_ws[pos..];
            format!("{lhs}={leading_ws}{new_val}{sep_before_comment}{comment}")
        }
        None => format!("{lhs}={leading_ws}{new_val}"),
    }
}

fn find_inline_comment(s: &str) -> Option<usize> {
    let mut in_quotes = false;
    for (idx, ch) in s.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ';' | '#' if !in_quotes => return Some(idx),
            _ => {}
        }
    }
    None
}

fn opt_bool_ini_value(v: Option<bool>) -> &'static str {
    match v {
        None => "auto",
        Some(true) => "true",
        Some(false) => "false",
    }
}

/// Surgically patch `OptiScaler.ini` for `config`:
/// - `[Plugins]` `Path=plugins` (when OptiPatcher is enabled) and `LoadAsiPlugins=true|false`
/// - `[fakenvapi]` `UseFakenvapi=true|false`
/// - `[Menu]` `ShortcutKey` when configured in `config.shortcut_key`
/// - `[Upscalers]` `Dx12Upscaler`, `Dx11Upscaler`, `VulkanUpscaler` when non-default (or changed from `previous`)
/// - `[Spoofing]` `Dxgi`, `StreamlineSpoofing` when set (or changed from `previous`)
/// - `[FrameGen]` `FGInput`, `FGOutput` when non-default (or changed from `previous`)
pub fn patch_optiscaler_ini(input: &str, config: &OptiscalerConfig) -> String {
    patch_optiscaler_ini_with_previous(input, None, config)
}

pub(super) fn patch_optiscaler_ini_with_previous(
    input: &str,
    previous: Option<&OptiscalerConfig>,
    config: &OptiscalerConfig,
) -> String {
    let use_fakenvapi = match config.gpu_driver {
        GpuDriverMode::MesaAuto => "true",
        GpuDriverMode::Nvidia => "false",
    };
    let mut updates: Vec<(&str, &str, &str)> = Vec::with_capacity(12);
    if config.enable_optipatcher {
        updates.push(("Plugins", "Path", "plugins"));
        updates.push(("Plugins", "LoadAsiPlugins", "true"));
    } else {
        updates.push(("Plugins", "LoadAsiPlugins", "false"));
    }
    updates.push(("fakenvapi", "UseFakenvapi", use_fakenvapi));

    let normalized_shortcut = config
        .shortcut_key
        .as_deref()
        .and_then(crate::optiscaler_keys::normalize_shortcut_key);
    if let Some(ref key) = normalized_shortcut {
        updates.push(("Menu", "ShortcutKey", key.as_str()));
    }

    if config.dx12_upscaler != UpscalerChoice::Auto
        || previous.is_some_and(|p| p.dx12_upscaler != config.dx12_upscaler)
    {
        updates.push((
            "Upscalers",
            "Dx12Upscaler",
            config.dx12_upscaler.as_ini_value(),
        ));
    }
    if config.dx11_upscaler != UpscalerChoice::Auto
        || previous.is_some_and(|p| p.dx11_upscaler != config.dx11_upscaler)
    {
        let v = config.dx11_upscaler.as_dx11_vk_ini_value();
        updates.push(("Upscalers", "Dx11Upscaler", v));
        updates.push(("Upscalers", "VulkanUpscaler", v));
    }
    if config.spoof_dxgi.is_some() || previous.is_some_and(|p| p.spoof_dxgi != config.spoof_dxgi) {
        updates.push(("Spoofing", "Dxgi", opt_bool_ini_value(config.spoof_dxgi)));
    }
    if config.streamline_spoofing.is_some()
        || previous.is_some_and(|p| p.streamline_spoofing != config.streamline_spoofing)
    {
        updates.push((
            "Spoofing",
            "StreamlineSpoofing",
            opt_bool_ini_value(config.streamline_spoofing),
        ));
    }
    if config.fg_input != FgInput::Auto || previous.is_some_and(|p| p.fg_input != config.fg_input) {
        updates.push(("FrameGen", "FGInput", config.fg_input.as_ini_value()));
    }
    if config.fg_output != FgOutput::Auto
        || previous.is_some_and(|p| p.fg_output != config.fg_output)
    {
        updates.push(("FrameGen", "FGOutput", config.fg_output.as_ini_value()));
    }
    if config.force_reflex != 0 || previous.is_some_and(|p| p.force_reflex != config.force_reflex) {
        let val = match config.force_reflex {
            1 => "1",
            2 => "2",
            _ => "0",
        };
        updates.push(("Reflex", "ForceReflex", val));
    }
    if config.force_latency_flex
        || previous.is_some_and(|p| p.force_latency_flex != config.force_latency_flex)
    {
        updates.push((
            "Reflex",
            "ForceLatencyFlex",
            if config.force_latency_flex {
                "true"
            } else {
                "false"
            },
        ));
    }
    if config.force_latency_flex
        || config.latency_flex_mode != 0
        || previous.is_some_and(|p| p.latency_flex_mode != config.latency_flex_mode)
    {
        let mode = match config.latency_flex_mode {
            1 => "1",
            2 => "2",
            _ => "0",
        };
        updates.push(("Reflex", "LatencyFlexMode", mode));
    }
    if config.force_fsr4_i8 || previous.is_some_and(|p| p.force_fsr4_i8 != config.force_fsr4_i8) {
        updates.push((
            "FSR",
            "Fsr4Update",
            if config.force_fsr4_i8 {
                "true"
            } else {
                "false"
            },
        ));
    }
    if config.force_mlfg_rdna3
        || previous.is_some_and(|p| p.force_mlfg_rdna3 != config.force_mlfg_rdna3)
    {
        updates.push((
            "FrameGen",
            "ForceMLFG",
            if config.force_mlfg_rdna3 {
                "true"
            } else {
                "false"
            },
        ));
    }

    patch_ini(input, &updates)
}

/// Surgically patch `fakenvapi.ini` with any requested `(section, key, value)`
/// overrides. Passing an empty slice preserves the file verbatim.
pub fn patch_fakenvapi_ini(input: &str, overrides: &[(&str, &str, &str)]) -> String {
    patch_ini(input, overrides)
}
