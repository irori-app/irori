//! Surgical INI patching helpers and low-latency / FSR 4 config types for
//! OptiScaler and fakenvapi.

use super::*;

/// `[fakenvapi] LowLatencyOutput` selection matching upstream `LowLatencyMode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LowLatencyOutput {
    #[default]
    Auto,
    /// AMD Anti-Lag Vulkan (`VK_AMD_anti_lag`, value `5`), native on Linux RADV.
    AntiLagVk,
    /// AMD Anti-Lag 2 SDK (value `3`), Windows DX11/DX12 on RDNA 1+.
    AntiLag2,
    /// Cross-vendor LatencyFlex pacing (value `2`), compatible with native FSR FG.
    LatencyFlex,
    /// Intel Xe Low Latency (value `4`).
    XeLL,
}

impl LowLatencyOutput {
    pub const fn as_ini_value(self) -> &'static str {
        match self {
            LowLatencyOutput::Auto => "auto",
            LowLatencyOutput::LatencyFlex => "2",
            LowLatencyOutput::AntiLag2 => "3",
            LowLatencyOutput::XeLL => "4",
            LowLatencyOutput::AntiLagVk => "5",
        }
    }

    pub fn from_pref(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "antilagvk" | "anti_lag_vk" | "5" => LowLatencyOutput::AntiLagVk,
            "antilag2" | "anti_lag_2" | "3" => LowLatencyOutput::AntiLag2,
            "latencyflex" | "lfx" | "2" => LowLatencyOutput::LatencyFlex,
            "xell" | "4" => LowLatencyOutput::XeLL,
            _ => LowLatencyOutput::Auto,
        }
    }
}

/// `[FSR] Fsr4GpuSupport` override matching upstream `FSR4Support` (`0..=4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fsr4GpuMode {
    #[default]
    Auto,
    /// Native FP8 path (`1`, RDNA 4).
    Fp8,
    /// Full INT8 path (`2`, RDNA 3 / RX 7000).
    Int8,
    /// INT8 Lite path (`4`, APUs / lower-end GPUs).
    Int8Lite,
}

impl Fsr4GpuMode {
    pub const fn as_ini_value(self) -> &'static str {
        match self {
            Fsr4GpuMode::Auto => "auto",
            Fsr4GpuMode::Fp8 => "1",
            Fsr4GpuMode::Int8 => "2",
            Fsr4GpuMode::Int8Lite => "4",
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Fsr4GpuMode::Fp8,
            2 | 3 => Fsr4GpuMode::Int8,
            4 => Fsr4GpuMode::Int8Lite,
            _ => Fsr4GpuMode::Auto,
        }
    }

    pub const fn uses_int8(self) -> bool {
        matches!(self, Fsr4GpuMode::Int8 | Fsr4GpuMode::Int8Lite)
    }
}

impl OptiscalerConfig {
    /// Build an initial per-game configuration from the global [`irori_core::OptiscalerDefaults`].
    pub fn from_defaults(defaults: &irori_core::OptiscalerDefaults) -> Self {
        let channel = if defaults.channel.eq_ignore_ascii_case("nightly") {
            OptiscalerChannel::Nightly
        } else {
            OptiscalerChannel::Stable
        };
        let gpu_driver = if defaults.gpu_driver.eq_ignore_ascii_case("nvidia") {
            GpuDriverMode::Nvidia
        } else {
            GpuDriverMode::MesaAuto
        };
        let proxy_dll = ProxyDll::from_file_name(defaults.proxy_dll.trim()).unwrap_or_default();
        let dx12_upscaler =
            UpscalerChoice::from_ini_value(&defaults.dx12_upscaler).unwrap_or(UpscalerChoice::Auto);
        let dx11_upscaler =
            UpscalerChoice::from_ini_value(&defaults.dx11_upscaler).unwrap_or(UpscalerChoice::Auto);
        let low_latency_output = LowLatencyOutput::from_pref(&defaults.low_latency_output);
        let fsr4_gpu_mode = Fsr4GpuMode::from_u8(defaults.fsr4_gpu_mode);
        let fg_input = FgInput::from_ini_value(&defaults.fg_input).unwrap_or(FgInput::Auto);
        let fg_output = FgOutput::from_ini_value(&defaults.fg_output).unwrap_or(FgOutput::Auto);
        Self {
            channel,
            gpu_driver,
            proxy_dll,
            enable_optipatcher: defaults.enable_optipatcher,
            dx12_upscaler,
            dx11_upscaler,
            spoof_dxgi: defaults.spoof_dxgi,
            streamline_spoofing: defaults.streamline_spoofing,
            fg_input,
            fg_output,
            force_reflex: defaults.force_reflex.min(2),
            force_latency_flex: defaults.force_latency_flex
                || low_latency_output == LowLatencyOutput::LatencyFlex,
            latency_flex_mode: defaults.latency_flex_mode.min(2),
            force_fsr4_i8: defaults.force_fsr4_i8 || fsr4_gpu_mode.uses_int8(),
            force_mlfg_rdna3: defaults.force_mlfg_rdna3,
            low_latency_output,
            fsr4_gpu_mode,
            ..Self::default()
        }
    }

    /// Whether any setting backed by `OptiScaler.ini` differs from `other`.
    pub fn ini_differs_from(&self, other: &Self) -> bool {
        self.gpu_driver != other.gpu_driver
            || self.enable_optipatcher != other.enable_optipatcher
            || self.enable_anr_fg != other.enable_anr_fg
            || self.shortcut_key != other.shortcut_key
            || self.dx12_upscaler != other.dx12_upscaler
            || self.dx11_upscaler != other.dx11_upscaler
            || self.spoof_dxgi != other.spoof_dxgi
            || self.streamline_spoofing != other.streamline_spoofing
            || self.fg_input != other.fg_input
            || self.fg_output != other.fg_output
            || self.force_reflex != other.force_reflex
            || self.effective_low_latency() != other.effective_low_latency()
            || self.effective_force_latency_flex() != other.effective_force_latency_flex()
            || self.latency_flex_mode != other.latency_flex_mode
            || self.effective_fsr4_mode() != other.effective_fsr4_mode()
    }

    /// Whether any key managed in `nr_fg.ini` differs from `other`.
    pub fn anr_fg_ini_differs_from(&self, other: &Self) -> bool {
        self.anr_fg_max_generated != other.anr_fg_max_generated
            || self.anr_fg_scene_cut != other.anr_fg_scene_cut
    }

    /// Whether all user-editable options match `other` (ignoring installer-managed
    /// companion metadata such as `anr_fg_version`).
    pub fn user_options_eq(&self, other: &Self) -> bool {
        self.channel == other.channel
            && self.gpu_driver == other.gpu_driver
            && self.proxy_dll == other.proxy_dll
            && self.enable_optipatcher == other.enable_optipatcher
            && self.enable_anr_fg == other.enable_anr_fg
            && self.anr_fg_max_generated == other.anr_fg_max_generated
            && self.anr_fg_scene_cut == other.anr_fg_scene_cut
            && self.shortcut_key == other.shortcut_key
            && self.dx12_upscaler == other.dx12_upscaler
            && self.dx11_upscaler == other.dx11_upscaler
            && self.spoof_dxgi == other.spoof_dxgi
            && self.streamline_spoofing == other.streamline_spoofing
            && self.fsr4_upgrade == other.fsr4_upgrade
            && self.fg_input == other.fg_input
            && self.fg_output == other.fg_output
            && self.force_reflex == other.force_reflex
            && self.effective_low_latency() == other.effective_low_latency()
            && self.effective_force_latency_flex() == other.effective_force_latency_flex()
            && self.latency_flex_mode == other.latency_flex_mode
            && self.effective_fsr4_mode() == other.effective_fsr4_mode()
            && self.force_mlfg_rdna3 == other.force_mlfg_rdna3
    }

    /// Effective `[fakenvapi] LowLatencyOutput`, respecting legacy
    /// `force_latency_flex = true` when `low_latency_output` is still `Auto`.
    pub const fn effective_low_latency(&self) -> LowLatencyOutput {
        match self.low_latency_output {
            LowLatencyOutput::Auto if self.force_latency_flex => LowLatencyOutput::LatencyFlex,
            other => other,
        }
    }

    /// Whether LatencyFlex should be forced (`[fakenvapi] ForceLatencyFlex=true`).
    pub const fn effective_force_latency_flex(&self) -> bool {
        self.force_latency_flex || matches!(self.low_latency_output, LowLatencyOutput::LatencyFlex)
    }

    /// Effective `[FSR] Fsr4GpuSupport`, respecting legacy `force_fsr4_i8 = true`
    /// when `fsr4_gpu_mode` is still `Auto`.
    pub const fn effective_fsr4_mode(&self) -> Fsr4GpuMode {
        match self.fsr4_gpu_mode {
            Fsr4GpuMode::Auto if self.force_fsr4_i8 => Fsr4GpuMode::Int8,
            other => other,
        }
    }

    /// Whether any key managed in standalone `fakenvapi.ini` differs.
    pub const fn fakenvapi_ini_differs_from(&self, other: &Self) -> bool {
        self.force_reflex != other.force_reflex
            || self.effective_force_latency_flex() != other.effective_force_latency_flex()
            || self.latency_flex_mode != other.latency_flex_mode
    }
}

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
            && let Some((lhs, rhs)) = line_no_eol.split_once('=')
        {
            let key_trimmed = lhs.trim();
            if let Some((idx, &(_, _, new_val))) =
                updates.iter().enumerate().find(|(_, (s, k, _))| {
                    s.eq_ignore_ascii_case(sec) && k.eq_ignore_ascii_case(key_trimmed)
                })
            {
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
    let (name, after) = trimmed_start.strip_prefix('[')?.split_once(']')?;
    let after = after.trim();
    if after.is_empty() || after.starts_with(';') || after.starts_with('#') {
        let name = name.trim();
        (!name.is_empty()).then_some(name)
    } else {
        None
    }
}

/// Replace the value portion of `lhs=rhs` while preserving whitespace around
/// `=` and any trailing inline comment (`;...` or `#...`).
fn replace_ini_value(lhs: &str, rhs: &str, new_val: &str) -> String {
    let after_ws = rhs.trim_start();
    let leading_ws = rhs.strip_suffix(after_ws).unwrap_or_default();

    let comment_start = find_inline_comment(after_ws);
    match comment_start.and_then(|pos| after_ws.split_at_checked(pos)) {
        Some((before_comment, comment)) => {
            let trimmed_val = before_comment.trim_end();
            let sep_before_comment = before_comment.strip_prefix(trimmed_val).unwrap_or_default();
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

/// Read a single value from `input` under `[section]` / `key` (ASCII
/// case-insensitive), stripping whitespace, inline comments, and optional
/// surrounding quotes.
pub(super) fn read_ini_value(input: &str, section: &str, key: &str) -> Option<String> {
    let body = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut current_section: Option<&str> = None;
    for raw_line in body.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if let Some(sec_name) = parse_section_header(trimmed) {
            current_section = Some(sec_name);
            continue;
        }
        if let Some(sec) = current_section
            && sec.eq_ignore_ascii_case(section)
            && let Some((lhs, rhs)) = line.split_once('=')
            && lhs.trim().eq_ignore_ascii_case(key)
        {
            let rhs_trimmed = rhs.trim_start();
            let val_part = match find_inline_comment(rhs_trimmed) {
                Some(pos) => rhs_trimmed.get(..pos).unwrap_or(rhs_trimmed),
                None => rhs_trimmed,
            };
            let trimmed_val = val_part.trim();
            let unquoted = trimmed_val
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(trimmed_val)
                .trim();
            if !unquoted.is_empty() {
                return Some(unquoted.to_string());
            }
        }
    }
    None
}

/// Return true when the OptiScaler plugins folder (`[Plugins] Path` in
/// `ini_text`, defaulting to `plugins`) contains at least one `.asi` file.
pub(super) fn has_asi_plugins(game_dir: &Path, ini_text: &str) -> bool {
    let rel = read_ini_value(ini_text, "Plugins", "Path")
        .filter(|raw| !raw.eq_ignore_ascii_case("auto"))
        .and_then(|raw| {
            let normalized = raw.replace('\\', "/");
            relative_entry_path(Path::new(&normalized))
        })
        .unwrap_or_else(|| PathBuf::from("plugins"));
    let plugins_dir = game_dir.join(rel);
    let Ok(entries) = std::fs::read_dir(&plugins_dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("asi"))
    })
}

/// Context for incremental `OptiScaler.ini` patching during updates and
/// reconfigurations.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PatchOptions<'a> {
    /// Previously persisted config for this installation, when updating or
    /// reconfiguring in place. When `Some`, only keys whose corresponding
    /// field changed from `previous` are patched so manual edits stay intact.
    pub previous: Option<&'a OptiscalerConfig>,
    /// Global default `[Menu] ShortcutKey` used on fresh installs or when a
    /// per-game shortcut override is explicitly reset back to `None`.
    pub default_shortcut_key: Option<&'a str>,
    /// Preserve `[Plugins] LoadAsiPlugins` even when `enable_optipatcher`
    /// transitions from `true` to `false` (for example when third-party `.asi`
    /// plugins still exist in the plugins folder).
    pub keep_asi_plugins: bool,
}

/// Surgically patch `OptiScaler.ini` for a fresh install of `config`:
/// - `[Plugins]` `Path=plugins` and `LoadAsiPlugins=true` when OptiPatcher is
///   enabled (leaves `LoadAsiPlugins` untouched when OptiPatcher is disabled)
/// - `[fakenvapi]` `UseFakenvapi=true|false`
/// - `[Menu]` `ShortcutKey` when configured in `config.shortcut_key`
/// - `[Upscalers]`, `[Spoofing]`, `[FrameGen]`, `[fakenvapi]`, and `[FSR]`
///   keys when non-default
pub fn patch_optiscaler_ini(input: &str, config: &OptiscalerConfig) -> String {
    patch_optiscaler_ini_with_options(
        input,
        config,
        PatchOptions {
            previous: None,
            default_shortcut_key: None,
            keep_asi_plugins: true,
        },
    )
}

pub(super) fn patch_optiscaler_ini_with_options(
    input: &str,
    config: &OptiscalerConfig,
    options: PatchOptions<'_>,
) -> String {
    let previous = options.previous;
    let should_write = |changed_from_prev: bool, non_default_for_fresh: bool| match previous {
        Some(_) => changed_from_prev,
        None => non_default_for_fresh,
    };

    let mut updates: Vec<(&str, &str, &str)> = Vec::with_capacity(12);
    match (
        previous.map(|p| p.enable_optipatcher),
        config.enable_optipatcher,
    ) {
        (None | Some(false), true) => {
            updates.push(("Plugins", "Path", "plugins"));
            updates.push(("Plugins", "LoadAsiPlugins", "true"));
        }
        (Some(true), false) if !options.keep_asi_plugins => {
            updates.push(("Plugins", "LoadAsiPlugins", "false"));
        }
        _ => {}
    }

    if should_write(
        previous.is_some_and(|p| p.gpu_driver != config.gpu_driver),
        true,
    ) {
        let use_fakenvapi = match config.gpu_driver {
            GpuDriverMode::MesaAuto => "true",
            GpuDriverMode::Nvidia => "false",
        };
        updates.push(("fakenvapi", "UseFakenvapi", use_fakenvapi));
    }

    let resolved_shortcut: Option<String> = match previous {
        None => config
            .shortcut_key
            .as_deref()
            .or(options.default_shortcut_key)
            .and_then(crate::optiscaler_keys::normalize_shortcut_key),
        Some(prev) if prev.shortcut_key != config.shortcut_key => match config.shortcut_key {
            Some(ref key) => crate::optiscaler_keys::normalize_shortcut_key(key),
            None => Some(
                options
                    .default_shortcut_key
                    .and_then(crate::optiscaler_keys::normalize_shortcut_key)
                    .unwrap_or_else(|| crate::optiscaler_keys::SHORTCUT_AUTO.to_string()),
            ),
        },
        Some(_) => None,
    };
    if let Some(ref key) = resolved_shortcut {
        updates.push(("Menu", "ShortcutKey", key.as_str()));
    }

    if should_write(
        previous.is_some_and(|p| p.dx12_upscaler != config.dx12_upscaler),
        config.dx12_upscaler != UpscalerChoice::Auto,
    ) {
        updates.push((
            "Upscalers",
            "Dx12Upscaler",
            config.dx12_upscaler.as_ini_value(),
        ));
    }
    if should_write(
        previous.is_some_and(|p| p.dx11_upscaler != config.dx11_upscaler),
        config.dx11_upscaler != UpscalerChoice::Auto,
    ) {
        let v = config.dx11_upscaler.as_dx11_vk_ini_value();
        updates.push(("Upscalers", "Dx11Upscaler", v));
        updates.push(("Upscalers", "VulkanUpscaler", v));
    }
    if should_write(
        previous.is_some_and(|p| p.spoof_dxgi != config.spoof_dxgi),
        config.spoof_dxgi.is_some(),
    ) {
        updates.push(("Spoofing", "Dxgi", opt_bool_ini_value(config.spoof_dxgi)));
    }
    if should_write(
        previous.is_some_and(|p| p.streamline_spoofing != config.streamline_spoofing),
        config.streamline_spoofing.is_some(),
    ) {
        updates.push((
            "Spoofing",
            "StreamlineSpoofing",
            opt_bool_ini_value(config.streamline_spoofing),
        ));
    }
    if config.enable_anr_fg {
        let anr_changed =
            previous.is_none_or(|p| !p.enable_anr_fg || p.fg_input != FgInput::NvngxFg);
        if anr_changed {
            updates.push(("FrameGen", "FGInput", FgInput::NvngxFg.as_ini_value()));
            updates.push(("FrameGen", "FGNvngxReplacement", ANR_FG_PROVIDER_NAME));
            updates.push(("FrameGen", "DisableHudless", "false"));
            // OptiScaler Nightly reads legacy `[NvngxFG] DisableHudless` after
            // `[FrameGen] DisableHudless` when `FGInput=nvngxfg`; neutralize it
            // if an older INI explicitly set it to true.
            if read_ini_value(input, "NvngxFG", "DisableHudless")
                .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
            {
                updates.push(("NvngxFG", "DisableHudless", "false"));
            }
        }
    } else if previous.is_some_and(|p| p.enable_anr_fg) {
        updates.push(("FrameGen", "FGNvngxReplacement", "auto"));
        updates.push(("FrameGen", "FGInput", config.fg_input.as_ini_value()));
    } else if should_write(
        previous.is_some_and(|p| p.fg_input != config.fg_input),
        config.fg_input != FgInput::Auto,
    ) {
        updates.push(("FrameGen", "FGInput", config.fg_input.as_ini_value()));
    }
    if should_write(
        previous.is_some_and(|p| p.fg_output != config.fg_output),
        config.fg_output != FgOutput::Auto,
    ) {
        updates.push(("FrameGen", "FGOutput", config.fg_output.as_ini_value()));
    }
    if should_write(
        previous.is_some_and(|p| p.force_reflex != config.force_reflex),
        config.force_reflex != 0,
    ) {
        let val = match config.force_reflex {
            1 => "1",
            2 => "2",
            _ => "0",
        };
        updates.push(("fakenvapi", "ForceReflex", val));
    }
    let eff_ll = config.effective_low_latency();
    let prev_ll = previous.map(OptiscalerConfig::effective_low_latency);
    if should_write(
        prev_ll.is_some_and(|p| p != eff_ll),
        eff_ll != LowLatencyOutput::Auto,
    ) {
        updates.push(("fakenvapi", "LowLatencyOutput", eff_ll.as_ini_value()));
    }
    let eff_lfx = config.effective_force_latency_flex();
    let prev_lfx = previous.map(OptiscalerConfig::effective_force_latency_flex);
    if should_write(prev_lfx.is_some_and(|p| p != eff_lfx), eff_lfx) {
        updates.push((
            "fakenvapi",
            "ForceLatencyFlex",
            if eff_lfx { "true" } else { "false" },
        ));
    }
    if should_write(
        previous.is_some_and(|p| p.latency_flex_mode != config.latency_flex_mode)
            || prev_lfx.is_some_and(|p| !p && eff_lfx),
        eff_lfx || config.latency_flex_mode != 0,
    ) {
        let mode = match config.latency_flex_mode {
            1 => "1",
            2 => "2",
            _ => "0",
        };
        updates.push(("fakenvapi", "LatencyFlexMode", mode));
    }
    let eff_fsr4 = config.effective_fsr4_mode();
    let prev_fsr4 = previous.map(OptiscalerConfig::effective_fsr4_mode);
    if should_write(
        prev_fsr4.is_some_and(|p| p != eff_fsr4),
        eff_fsr4 != Fsr4GpuMode::Auto,
    ) {
        updates.push(("FSR", "Fsr4GpuSupport", eff_fsr4.as_ini_value()));
    }

    patch_ini(input, &updates)
}

/// Surgically patch `fakenvapi.ini` with any requested `(section, key, value)`
/// overrides. Passing an empty slice preserves the file verbatim.
pub fn patch_fakenvapi_ini(input: &str, overrides: &[(&str, &str, &str)]) -> String {
    patch_ini(input, overrides)
}

/// Surgically patch `fakenvapi.ini` (used by standalone/stable `fakenvapi`
/// companion installs) from `config`. Leaves the file untouched when all
/// managed keys remain at their defaults (on fresh install) or unchanged from
/// `previous`.
pub fn patch_fakenvapi_ini_for_config(
    input: &str,
    previous: Option<&OptiscalerConfig>,
    config: &OptiscalerConfig,
) -> String {
    let should_write = |changed_from_prev: bool, non_default_for_fresh: bool| match previous {
        Some(_) => changed_from_prev,
        None => non_default_for_fresh,
    };
    let mut updates: Vec<(&str, &str, &str)> = Vec::with_capacity(3);
    let eff_lfx = config.effective_force_latency_flex();
    let prev_lfx = previous.map(OptiscalerConfig::effective_force_latency_flex);
    if should_write(prev_lfx.is_some_and(|p| p != eff_lfx), eff_lfx) {
        updates.push((
            "fakenvapi",
            "force_latencyflex",
            if eff_lfx { "1" } else { "0" },
        ));
    }
    if should_write(
        previous.is_some_and(|p| p.latency_flex_mode != config.latency_flex_mode)
            || prev_lfx.is_some_and(|p| !p && eff_lfx),
        eff_lfx || config.latency_flex_mode != 0,
    ) {
        let mode = match config.latency_flex_mode {
            1 => "1",
            2 => "2",
            _ => "0",
        };
        updates.push(("fakenvapi", "latencyflex_mode", mode));
    }
    if should_write(
        previous.is_some_and(|p| p.force_reflex != config.force_reflex),
        config.force_reflex != 0,
    ) {
        let val = match config.force_reflex {
            1 => "1",
            2 => "2",
            _ => "0",
        };
        updates.push(("fakenvapi", "force_reflex", val));
    }
    patch_ini(input, &updates)
}

/// Surgically patch top-level key/value pairs in a sectionless INI file such as
/// ANR FG's `nr_fg.ini`, preserving comments, spacing around `=`, line endings,
/// and all unmanaged keys (`path`, `nits_per_unit`, `build`, `model_size`, etc.).
pub fn patch_flat_ini(input: &str, updates: &[(&str, &str)]) -> String {
    if updates.is_empty() {
        return input.to_string();
    }

    let (has_bom, body) = match input.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, input),
    };
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };

    let mut applied = vec![false; updates.len()];
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_section = false;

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
        if parse_section_header(trimmed).is_some() {
            in_section = true;
            out_lines.push(raw_line.to_string());
            continue;
        }
        if !in_section && let Some((lhs, rhs)) = line_no_eol.split_once('=') {
            let key_trimmed = lhs.trim();
            if let Some((idx, &(_, new_val))) = updates
                .iter()
                .enumerate()
                .find(|(_, (k, _))| k.eq_ignore_ascii_case(key_trimmed))
            {
                let patched = replace_ini_value(lhs, rhs, new_val);
                applied[idx] = true;
                out_lines.push(format!("{patched}{line_eol}"));
                continue;
            }
        }
        out_lines.push(raw_line.to_string());
    }

    for (idx, &(key, val)) in updates.iter().enumerate() {
        if !applied[idx] {
            if let Some(last) = out_lines.last_mut()
                && !last.ends_with('\n')
            {
                last.push_str(eol);
            }
            out_lines.push(format!("{key} = {val}{eol}"));
        }
    }

    let mut result = String::with_capacity(input.len() + 32);
    if has_bom {
        result.push('\u{feff}');
    }
    for line in out_lines {
        result.push_str(&line);
    }
    result
}

/// Surgically patch ANR FG's sectionless `nr_fg.ini` from `config`. Leaves the
/// file untouched when managed keys (`max_generated`, `scene_cut`) remain at
/// package defaults on fresh installs or unchanged from `previous`.
pub fn patch_anr_fg_ini(
    input: &str,
    previous: Option<&OptiscalerConfig>,
    config: &OptiscalerConfig,
) -> String {
    let should_write = |changed_from_prev: bool, non_default_for_fresh: bool| match previous {
        Some(_) => changed_from_prev,
        None => non_default_for_fresh,
    };

    let mut updates: Vec<(&str, &str)> = Vec::with_capacity(2);
    let max_gen = if config.anr_fg_max_generated == 0 {
        5
    } else {
        config.anr_fg_max_generated.clamp(1, 5)
    };
    let max_gen_str = match max_gen {
        1 => "1",
        2 => "2",
        3 => "3",
        4 => "4",
        _ => "5",
    };
    if should_write(
        previous.is_some_and(|p| p.anr_fg_max_generated != config.anr_fg_max_generated),
        config.anr_fg_max_generated != 0 && max_gen != 5,
    ) {
        updates.push(("max_generated", max_gen_str));
    }

    let scene_cut_on = config.anr_fg_scene_cut.unwrap_or(true);
    if should_write(
        previous.is_some_and(|p| p.anr_fg_scene_cut != config.anr_fg_scene_cut),
        !scene_cut_on,
    ) {
        updates.push(("scene_cut", if scene_cut_on { "1" } else { "0" }));
    }

    patch_flat_ini(input, &updates)
}
