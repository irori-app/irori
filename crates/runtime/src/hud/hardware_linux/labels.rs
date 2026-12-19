//! Pure CPU and GPU display-name shortening and discrete/integrated GPU
//! classification helpers for Linux HUD hardware detection.

use super::clean_sysfs_hex;

/// Shorten a full CPU model name toward <= 14 characters for the HUD label.
pub fn shorten_cpu_label(raw: &str) -> String {
    let before_at = raw.split('@').next().unwrap_or(raw);
    let cleaned = before_at
        .replace("(R)", "")
        .replace("(r)", "")
        .replace("(TM)", "")
        .replace("(tm)", "");

    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    let mut kept: Vec<&str> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        let lower = t.to_ascii_lowercase();

        // Drop trailing "with Radeon Graphics" / "w/ Radeon Graphics" suffixes.
        if lower == "with" || lower == "w/" {
            break;
        }
        // Drop generation prefix like "13th Gen".
        if i + 1 < tokens.len()
            && tokens[i + 1].eq_ignore_ascii_case("gen")
            && is_ordinal_token(&lower)
        {
            i += 2;
            continue;
        }
        // Drop "CPU", "Processor", and "<N>-Core" tokens.
        if lower == "cpu" || lower == "processor" || is_core_count_token(&lower) {
            i += 1;
            continue;
        }
        kept.push(t);
        i += 1;
    }

    let joined = kept.join(" ");
    let stripped = strip_cpu_brand_prefix(&joined);
    if stripped.is_empty() {
        "CPU".to_string()
    } else {
        abbreviate_ryzen_tier(stripped)
    }
}

fn is_ordinal_token(lower: &str) -> bool {
    for suffix in ["st", "nd", "rd", "th"] {
        if let Some(num) = lower.strip_suffix(suffix)
            && !num.is_empty()
            && num.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

fn is_core_count_token(lower: &str) -> bool {
    lower
        .strip_suffix("-core")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn strip_cpu_brand_prefix(s: &str) -> &str {
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = strip_prefix_ci(s, &lower, "intel core ultra ") {
        // Preserve "Ultra ..." so Core Ultra models stay recognizable.
        if !rest.is_empty()
            && let Some(ultra) = s.get("intel core ".len()..)
        {
            return ultra;
        }
    }
    for prefix in ["intel core ", "intel ", "amd ", "qualcomm "] {
        if let Some(rest) = strip_prefix_ci(s, &lower, prefix)
            && !rest.is_empty()
        {
            return rest;
        }
    }
    s
}

fn strip_prefix_ci<'a>(orig: &'a str, lower: &str, prefix_lower: &str) -> Option<&'a str> {
    lower
        .starts_with(prefix_lower)
        .then(|| orig.get(prefix_lower.len()..).map(str::trim))
        .flatten()
}

/// Abbreviate `"Ryzen <3|5|7|9> <model>"` to `"R<tier> <model>"` so the model
/// number fits inside MangoHud's column 1 without being cut off by truncation.
fn abbreviate_ryzen_tier(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    if let Some(after_ryzen) = strip_prefix_ci(s, &lower, "ryzen ") {
        let mut parts = after_ryzen.splitn(2, char::is_whitespace);
        if let (Some(tier), Some(rest)) = (parts.next(), parts.next()) {
            let rest = rest.trim();
            if matches!(tier, "3" | "5" | "7" | "9") && !rest.is_empty() {
                return format!("R{tier} {rest}");
            }
        }
    }
    s.to_string()
}

/// Shorten a GPU model name by stripping redundant vendor/series prefixes.
pub fn shorten_gpu_label(raw: &str) -> String {
    let cleaned = raw
        .replace("(R)", "")
        .replace("(r)", "")
        .replace("(TM)", "")
        .replace("(tm)", "");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return "GPU".to_string();
    }

    let lower = trimmed.to_ascii_lowercase();
    // Preserve short vendor fallback names ("AMD GPU", "NVIDIA GPU", "Intel GPU").
    if matches!(lower.as_str(), "amd gpu" | "nvidia gpu" | "intel gpu") {
        return trimmed.to_string();
    }

    let mut cur = trimmed;
    for prefix in [
        "nvidia corporation ",
        "nvidia geforce ",
        "geforce ",
        "nvidia ",
        "amd radeon ",
        "advanced micro devices ",
        "amd ",
        "intel corporation ",
        "intel ",
    ] {
        let cur_lower = cur.to_ascii_lowercase();
        if let Some(rest) = strip_prefix_ci(cur, &cur_lower, prefix)
            && !rest.is_empty()
            && !rest.eq_ignore_ascii_case("gpu")
            && !rest.eq_ignore_ascii_case("graphics")
        {
            cur = rest;
        }
    }

    // Also strip a leading "Radeon " when followed by a specific series token
    // (e.g., "Radeon RX 9070 XT" -> "RX 9070 XT", while keeping "Radeon Graphics").
    let cur_lower = cur.to_ascii_lowercase();
    if let Some(rest) = strip_prefix_ci(cur, &cur_lower, "radeon ") {
        let rest_lower = rest.to_ascii_lowercase();
        if !rest.is_empty()
            && !rest_lower.starts_with("graphics")
            && !rest_lower.eq_ignore_ascii_case("gpu")
        {
            cur = rest;
        }
    }

    let normalized = cur.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        "GPU".to_string()
    } else {
        normalized
    }
}

/// Friendly fallback GPU name when `pci.ids` is absent or lacks the device ID.
pub fn vendor_fallback_name(vendor_id: &str) -> &'static str {
    match clean_sysfs_hex(vendor_id).as_deref() {
        Some("1002") => "AMD GPU",
        Some("10de") => "NVIDIA GPU",
        Some("8086") => "Intel GPU",
        _ => "GPU",
    }
}

/// Classify a GPU as dedicated vs integrated without relying on `boot_vga`.
pub fn classify_gpu_dedicated(
    vendor_id: &str,
    slot: &str,
    vram_bytes: Option<u64>,
    name: &str,
) -> bool {
    const THREE_GIB: u64 = 3 * 1024 * 1024 * 1024;
    const FOUR_GIB: u64 = 4 * 1024 * 1024 * 1024;

    let vendor =
        clean_sysfs_hex(vendor_id).unwrap_or_else(|| vendor_id.trim().to_ascii_lowercase());
    let name_lower = name.to_ascii_lowercase();

    // (a) NVIDIA is always treated as discrete on desktop/laptop Linux.
    if vendor == "10de" {
        return true;
    }

    // (b) Dedicated VRAM heuristic from sysfs `mem_info_vram_total`.
    if let Some(vram) = vram_bytes {
        if vram >= FOUR_GIB {
            return true;
        }
        if vram < THREE_GIB {
            return false;
        }
    }

    // (c) Intel iGPU vs Intel Arc dGPU.
    if vendor == "8086" {
        if slot.to_ascii_lowercase().starts_with("0000:00:02.")
            || name_lower.contains("uhd")
            || name_lower.contains("iris")
            || name_lower.contains("hd graphics")
        {
            return false;
        }
        if name_lower.contains("arc") {
            return true;
        }
        let non_root_bus = slot
            .split(':')
            .nth(1)
            .is_some_and(|bus| !bus.eq_ignore_ascii_case("00"));
        if non_root_bus && vram_bytes.is_some_and(|v| v > 0) {
            return true;
        }
        return false;
    }

    // (d) Explicit AMD discrete series naming fallback when VRAM size is absent.
    name_lower.contains("radeon rx") || name_lower.contains("radeon pro")
}

/// Extract the marketing name from a `pci.ids` device line: prefer the text
/// inside `[...]` when non-empty, otherwise return the trimmed device name.
pub(super) fn extract_device_display_name(raw_name: &str) -> String {
    let trimmed = raw_name.trim();
    if let Some((_, after_open)) = trimmed.split_once('[')
        && let Some((inside, _)) = after_open.split_once(']')
    {
        let inside = inside.trim();
        if !inside.is_empty() {
            return inside.to_string();
        }
    }
    trimmed.to_string()
}
