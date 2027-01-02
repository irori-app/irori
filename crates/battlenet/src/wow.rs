// SPDX-License-Identifier: GPL-3.0-or-later
//! World of Warcraft variant definitions, `.flavor.info` parsing, and
//! per-variant subfolder / executable discovery inside shared `World of Warcraft/`
//! installations (`_retail_`, `_classic_`, `_classic_era_`, `_anniversary_`,
//! `_forever_`, `_ptr_`, `_xptr_`, `_beta_`, `_classic_ptr_`, `_classic_beta_`,
//! `_classic_era_ptr_`, `_classic_era_beta_`, and custom `_<slug>_` folders).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use irori_tact::bpsv::Table;

use crate::compat;
use crate::detect::{DetectedInstall, DetectionSource};
use crate::error::TargetPlatform;
use crate::product_config::{find_case_insensitive, mac_bundle_executable};
use crate::ribbit;

/// Maximum accepted size for a subfolder `.flavor.info` file (16 KiB).
const FLAVOR_INFO_MAX_BYTES: u64 = 16 * 1024;

/// Standard executable preference order when resolving an unknown WoW subfolder.
const FALLBACK_WINDOWS_EXES: &[&str] = &[
    "WowClassic.exe",
    "Wow.exe",
    "WowT.exe",
    "WowClassicT.exe",
    "WowB.exe",
    "WowClassicB.exe",
];

/// Declarative descriptor for a known World of Warcraft client variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WowVariant {
    pub(crate) product_code: &'static str,
    pub(crate) uid: &'static str,
    pub(crate) subfolder: &'static str,
    pub(crate) title: &'static str,
    pub(crate) launch_code: &'static str,
    pub(crate) windows_exes: &'static [&'static str],
    pub(crate) is_classic_family: bool,
}

const fn variant(
    product_code: &'static str,
    uid: &'static str,
    subfolder: &'static str,
    title: &'static str,
    launch_code: &'static str,
    windows_exes: &'static [&'static str],
    is_classic_family: bool,
) -> WowVariant {
    WowVariant {
        product_code,
        uid,
        subfolder,
        title,
        launch_code,
        windows_exes,
        is_classic_family,
    }
}

/// The four main playable World of Warcraft variants exposed as downloadable
/// library entries whenever a signed-in Battle.net account owns WoW.
/// PTR, Beta, `_forever_`, and custom subfolders remain strictly installed-only.
pub const MAIN_PLAYABLE_PRODUCTS: &[&str] =
    &["wow", "wow_classic", "wow_classic_era", "wow_anniversary"];

/// Known World of Warcraft variants sharing a `World of Warcraft/` install root.
pub(crate) const VARIANTS: &[WowVariant] = &[
    variant(
        "wow",
        "wow",
        "_retail_",
        "World of Warcraft",
        "WoW",
        &["Wow.exe"],
        false,
    ),
    variant(
        "wow_classic",
        "wow_classic",
        "_classic_",
        "World of Warcraft Classic",
        "WoW_wow_classic",
        &["WowClassic.exe", "Wow.exe"],
        true,
    ),
    variant(
        "wow_classic_era",
        "wow_classic_era",
        "_classic_era_",
        "World of Warcraft Classic Era",
        "WoW_wow_classic_era",
        &["WowClassic.exe", "Wow.exe"],
        true,
    ),
    variant(
        "wow_anniversary",
        "wow_classic_anniversary",
        "_anniversary_",
        "World of Warcraft Anniversary",
        "WoW_wow_classic_era",
        &["WowClassic.exe", "Wow.exe"],
        true,
    ),
    variant(
        "wowf",
        "wowf",
        "_forever_",
        "World of Warcraft Forever",
        "WoW_wowf",
        &["WowClassic.exe", "Wow.exe"],
        true,
    ),
    variant(
        "wowt",
        "wow_ptr",
        "_ptr_",
        "World of Warcraft PTR",
        "WoW_ptr",
        &["WowT.exe", "Wow.exe"],
        false,
    ),
    variant(
        "wowxptr",
        "wow_ptr_x",
        "_xptr_",
        "World of Warcraft PTR 2",
        "WoW_ptr_x",
        &["WowT.exe", "Wow.exe"],
        false,
    ),
    variant(
        "wow_beta",
        "wow_beta",
        "_beta_",
        "World of Warcraft Beta",
        "WoW_beta",
        &["WowB.exe", "Wow.exe"],
        false,
    ),
    variant(
        "wow_classic_ptr",
        "wow_classic_ptr",
        "_classic_ptr_",
        "World of Warcraft Classic PTR",
        "WoW_wow_classic_ptr",
        &["WowClassicT.exe", "WowClassic.exe"],
        true,
    ),
    variant(
        "wow_classic_beta",
        "wow_classic_beta",
        "_classic_beta_",
        "World of Warcraft Classic Beta",
        "WoW_wow_classic_beta",
        &["WowClassicB.exe", "WowClassic.exe"],
        true,
    ),
    variant(
        "wow_classic_era_ptr",
        "wow_classic_era_ptr",
        "_classic_era_ptr_",
        "World of Warcraft Classic Era PTR",
        "WoW_wow_classic_era_ptr",
        &["WowClassicT.exe", "WowClassic.exe"],
        true,
    ),
    variant(
        "wow_classic_era_beta",
        "wow_classic_era_beta",
        "_classic_era_beta_",
        "World of Warcraft Classic Era Beta",
        "WoW_wow_classic_era_beta",
        &["WowClassicB.exe", "WowClassic.exe"],
        true,
    ),
];

/// Whether `code_or_uid` belongs to the World of Warcraft product family.
pub fn is_wow_product(code_or_uid: &str) -> bool {
    let trimmed = code_or_uid.trim();
    !trimmed.is_empty() && compat::bgs_program_code(trimmed).eq_ignore_ascii_case("WoW")
}

/// Whether `code_or_uid` belongs to the Classic branch of World of Warcraft
/// (`_classic_`, `_classic_era_`, `_anniversary_`, `_forever_`, Classic PTR/Beta).
pub fn is_classic_family(code_or_uid: &str) -> bool {
    if let Some(v) = by_product(code_or_uid) {
        return v.is_classic_family;
    }
    let lower = code_or_uid.trim().to_ascii_lowercase();
    is_wow_product(&lower)
        && (lower.contains("classic") || lower.contains("forever") || lower.contains("anniversary"))
}

/// Look up a known WoW variant by TACT product code or install UID (case-insensitive).
pub(crate) fn by_product(code_or_uid: &str) -> Option<&'static WowVariant> {
    let key = code_or_uid.trim();
    if key.is_empty() {
        return None;
    }
    VARIANTS
        .iter()
        .find(|v| v.product_code.eq_ignore_ascii_case(key) || v.uid.eq_ignore_ascii_case(key))
}

/// Look up a known WoW variant by subfolder name (e.g. `"_classic_era_"`).
pub(crate) fn by_subfolder(subfolder: &str) -> Option<&'static WowVariant> {
    let key = subfolder.trim();
    if key.is_empty() {
        return None;
    }
    VARIANTS
        .iter()
        .find(|v| v.subfolder.eq_ignore_ascii_case(key))
}

/// Human-readable display title for a World of Warcraft product code (known or synthesized).
pub fn title_for(product_code: &str) -> String {
    if let Some(v) = by_product(product_code) {
        return v.title.to_owned();
    }
    if let Some(known) = compat::lookup(product_code) {
        return known.title.to_owned();
    }
    let lower = product_code.trim().to_ascii_lowercase();
    let suffix = lower
        .strip_prefix("wow_")
        .or_else(|| lower.strip_prefix("wow-"))
        .unwrap_or(lower.as_str());
    let words: Vec<String> = suffix
        .split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(format_variant_word)
        .collect();
    if words.is_empty() || suffix == "wow" {
        "World of Warcraft".to_owned()
    } else {
        format!("World of Warcraft ({})", words.join(" "))
    }
}

fn format_variant_word(word: &str) -> String {
    match word {
        "ptr" => "PTR".to_owned(),
        "xptr" => "XPTR".to_owned(),
        _ => {
            let mut chars = word.chars();
            let Some(first) = chars.next() else {
                return String::new();
            };
            let mut out = String::with_capacity(word.len());
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
            out
        }
    }
}

/// Whether `name` matches Battle.net's `_<flavor>_` subfolder naming convention.
pub(crate) fn is_variant_subfolder_name(name: &str) -> bool {
    let Some(inner) = name.strip_prefix('_').and_then(|s| s.strip_suffix('_')) else {
        return false;
    };
    !inner.is_empty()
        && inner.len() <= 48
        && inner.bytes().any(|b| b.is_ascii_alphanumeric())
        && inner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Synthesize a safe lowercase TACT-style product code for an unknown `_<slug>_` subfolder.
fn synthesized_product_code(subfolder: &str) -> String {
    let slug = subfolder
        .trim_matches('_')
        .to_ascii_lowercase()
        .replace('-', "_");
    if slug.starts_with("wow") {
        slug
    } else {
        format!("wow_{slug}")
    }
}

/// Parse `<subfolder>/.flavor.info` (BPSV `Product Flavor` table) and return a
/// validated lowercase WoW product code when present.
pub(crate) fn read_flavor_info(subfolder_dir: &Path) -> Option<String> {
    let path = find_case_insensitive(subfolder_dir, Path::new(".flavor.info"));
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > FLAVOR_INFO_MAX_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let raw = Table::parse(&text)
        .ok()
        .and_then(|table| {
            table
                .rows()
                .next()
                .and_then(|row| row.get("Product Flavor"))
                .map(str::to_owned)
        })
        .or_else(|| {
            let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
            let first = lines.next()?;
            if first.contains('!') {
                lines.next().map(str::to_owned)
            } else {
                Some(first.to_owned())
            }
        })?;
    let code = raw.trim().to_ascii_lowercase();
    (ribbit::is_valid_product(&code) && is_wow_product(&code)).then_some(code)
}

/// Resolve the launch executable for a single WoW variant inside `root`, scoped
/// strictly to that variant's subfolder so sibling flavors never collide.
pub fn find_variant_executable(
    root: &Path,
    product_code: &str,
    platform: TargetPlatform,
) -> Option<PathBuf> {
    let code = product_code.trim().to_ascii_lowercase();
    if !is_wow_product(&code) || !root.is_dir() {
        return None;
    }

    let known = by_product(&code);
    if let Some(variant) = known {
        let sub_dir = find_case_insensitive(root, Path::new(variant.subfolder));
        if sub_dir.is_dir()
            && let Some(exe) = find_exe_in_subfolder(&sub_dir, Some(variant), platform)
        {
            return Some(exe);
        }
    }

    for (name, sub_dir) in variant_subfolders(root) {
        let flavor_matches = read_flavor_info(&sub_dir)
            .as_deref()
            .is_some_and(|flavor| flavor == code);
        let synth_matches =
            by_subfolder(&name).is_none() && synthesized_product_code(&name) == code;
        if (flavor_matches || synth_matches)
            && let Some(exe) = find_exe_in_subfolder(&sub_dir, known, platform)
        {
            return Some(exe);
        }
    }

    // Legacy pre-8.1 flat installation fallback (`World of Warcraft/Wow.exe`)
    // only when `_retail_/` is absent.
    if code == "wow" {
        let retail_dir = find_case_insensitive(root, Path::new("_retail_"));
        if !retail_dir.is_dir() {
            return find_exe_in_subfolder(root, known, platform);
        }
    }

    None
}

/// Scan `root` for every installed `_<variant>_/` subfolder containing a runnable
/// WoW executable (ignoring empty or leftover `WTF/`/`Interface/`-only folders).
pub(crate) fn detect_subfolders(
    root: &Path,
    preferred_platform: Option<TargetPlatform>,
) -> Vec<DetectedInstall> {
    if !root.is_dir() {
        return Vec::new();
    }

    let mut candidates: Vec<(String, PathBuf, TargetPlatform, PathBuf)> = Vec::new();
    for (name, sub_dir) in variant_subfolders(root) {
        let variant = by_subfolder(&name);
        if let Some((platform, exe)) =
            detect_exe_and_platform(&sub_dir, variant, preferred_platform)
        {
            candidates.push((name, sub_dir, platform, exe));
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }

    let canonical_claims: HashSet<String> = candidates
        .iter()
        .filter_map(|(name, _, _, _)| by_subfolder(name).map(|v| v.product_code.to_owned()))
        .collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (name, sub_dir, platform, exe) in candidates {
        let fallback_code = by_subfolder(&name)
            .map(|v| v.product_code.to_owned())
            .unwrap_or_else(|| synthesized_product_code(&name));
        let product_code = match read_flavor_info(&sub_dir) {
            Some(flavor) if flavor == fallback_code || !canonical_claims.contains(&flavor) => {
                flavor
            }
            _ => fallback_code,
        };
        if !seen.insert(product_code.clone()) {
            continue;
        }
        let uid = compat::install_uid(&product_code);
        let title = title_for(&product_code);
        out.push(DetectedInstall {
            product_code,
            uid,
            title,
            install_dir: root.to_path_buf(),
            version: String::new(),
            build_key: String::new(),
            cdn_key: String::new(),
            tags: String::new(),
            region: String::new(),
            platform,
            source: DetectionSource::WowSubfolder,
            executable: Some(exe),
        });
    }
    out
}

/// Enrich WoW entries pointing at `root` with scoped per-variant executables and
/// append any additional installed `_<variant>_/` subfolders discovered on disk.
pub(crate) fn merge_wow_subfolders(root: &Path, existing: &mut Vec<DetectedInstall>) {
    if !root.is_dir() {
        return;
    }

    let mut preferred_platform = None;
    let mut inherited_region = String::new();
    for item in existing.iter_mut() {
        if item.install_dir != root || !is_wow_product(&item.product_code) {
            continue;
        }
        if preferred_platform.is_none() {
            preferred_platform = Some(item.platform);
        }
        if inherited_region.is_empty() && !item.region.is_empty() {
            inherited_region = item.region.clone();
        }
        if item.executable.is_none() {
            item.executable = find_variant_executable(root, &item.product_code, item.platform);
        }
    }

    for mut found in detect_subfolders(root, preferred_platform) {
        if existing
            .iter()
            .any(|item| item.product_code.eq_ignore_ascii_case(&found.product_code))
        {
            continue;
        }
        if found.region.is_empty() && !inherited_region.is_empty() {
            found.region = inherited_region.clone();
        }
        existing.push(found);
    }
}

fn variant_subfolders(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut folders: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let name = entry.file_name().to_str()?.to_owned();
            is_variant_subfolder_name(&name).then_some((name, path))
        })
        .collect();
    folders.sort_by_key(|(a, _)| a.to_ascii_lowercase());
    folders
}

fn detect_exe_and_platform(
    sub_dir: &Path,
    variant: Option<&WowVariant>,
    preferred: Option<TargetPlatform>,
) -> Option<(TargetPlatform, PathBuf)> {
    let order = match preferred {
        Some(TargetPlatform::MacOs) => [TargetPlatform::MacOs, TargetPlatform::Windows],
        Some(TargetPlatform::Windows) => [TargetPlatform::Windows, TargetPlatform::MacOs],
        None if cfg!(target_os = "macos") => [TargetPlatform::MacOs, TargetPlatform::Windows],
        None => [TargetPlatform::Windows, TargetPlatform::MacOs],
    };
    for platform in order {
        if let Some(exe) = find_exe_in_subfolder(sub_dir, variant, platform) {
            return Some((platform, exe));
        }
    }
    None
}

fn find_exe_in_subfolder(
    sub_dir: &Path,
    variant: Option<&WowVariant>,
    platform: TargetPlatform,
) -> Option<PathBuf> {
    match platform {
        TargetPlatform::MacOs => find_mac_wow_bundle(sub_dir),
        TargetPlatform::Windows => find_windows_wow_exe(sub_dir, variant),
    }
}

fn find_mac_wow_bundle(sub_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(sub_dir).ok()?;
    let mut bundles: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        })
        .collect();
    bundles.sort_by_key(|p| {
        let lower = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let is_wow = lower.starts_with("world of warcraft") || lower.starts_with("wow");
        (!is_wow, lower)
    });
    let bundle = bundles.into_iter().next()?;
    Some(mac_bundle_executable(&bundle).unwrap_or(bundle))
}

fn find_windows_wow_exe(sub_dir: &Path, variant: Option<&WowVariant>) -> Option<PathBuf> {
    let preferred = variant.map_or(FALLBACK_WINDOWS_EXES, |v| v.windows_exes);
    for name in preferred {
        let candidate = find_case_insensitive(sub_dir, Path::new(name));
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let entries = std::fs::read_dir(sub_dir).ok()?;
    let mut fallback: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            if !path.is_file() {
                return false;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".exe")
                && lower.starts_with("wow")
                && lower != "wowvoiceproxy.exe"
                && !lower.contains("crash")
                && !lower.contains("uninst")
                && !lower.contains("error")
                && !lower.contains("setup")
                && !lower.contains("updater")
                && !lower.contains("launcher")
        })
        .collect();
    fallback.sort();
    fallback.into_iter().next()
}

#[cfg(test)]
#[path = "wow_tests.rs"]
mod tests;
