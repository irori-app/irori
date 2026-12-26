// SPDX-License-Identifier: GPL-3.0-or-later
//! Parser for Battle.net CDN product config JSON.
//!
//! Resolves both Windows (`platform.win`) and macOS (`platform.mac` /
//! `platform.osx`) executables, `.app` bundles, launch arguments, manifest tags,
//! shared subfolders (e.g. `_retail_`), and supported locales.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result, TargetPlatform};
use crate::http::{cdn_hash_url, is_safe_url_path, validate_content_hash, verify_md5};
use crate::installer::retry::{DEFAULT_MAX_ATTEMPTS, GetRequest, get_with_retry};

/// Maximum accepted size for a CDN product config JSON document (8 MiB).
const PRODUCT_CONFIG_LIMIT: u64 = 8 * 1024 * 1024;

/// Parsed CDN product configuration for a single Battle.net product build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductConfig {
    /// Product code declared in `all.config.product`.
    pub product: String,
    /// Supported game locales (e.g. `["enUS", "ptBR", "deDE"]`).
    pub supported_locales: Vec<String>,
    /// Subfolder inside a shared install root (e.g. `_retail_`, `_classic_`).
    pub shared_subfolder: Option<PathBuf>,
    /// Default installation folder name, when safe and declared.
    pub install_dir_name: Option<String>,
    /// Relative CASC data directory (defaults to `Data`).
    pub data_dir: PathBuf,
    /// `true` when the build stores all files as plain files without CASC storage.
    pub containerless: bool,
    /// Windows-specific configuration (`platform.win.config`).
    pub windows: PlatformConfig,
    /// macOS-specific configuration (`platform.mac.config` or `platform.osx.config`).
    pub macos: PlatformConfig,
    /// Optional selectable packs (e.g. high-resolution textures).
    pub packs: Vec<Pack>,
    /// Extra arguments added when a login token is provided, if any.
    pub sso_arguments: Vec<String>,
}

/// Platform-specific subset of a product config (`Win` or `OSX`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformConfig {
    /// Manifest tags required on this platform (e.g. `["Windows", "x86_64"]` or `["OSX"]`).
    pub tags: Vec<String>,
    /// Executables keyed by role (`game`, `editor`, etc.).
    pub binaries: BTreeMap<String, Binary>,
    /// Publisher-advertised required disk space in bytes, when present.
    pub required_space: Option<u64>,
    /// Platform-specific default directory name override.
    pub install_dir_name: Option<String>,
}

/// Executable declaration inside a product config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binary {
    /// Path relative to the product folder (prefers 64-bit path when both exist).
    pub relative_path: PathBuf,
    /// Optional ARM64-specific binary path (e.g. Apple Silicon macOS builds).
    pub relative_path_arm64: Option<PathBuf>,
    /// Default launch arguments supplied by the product config.
    pub launch_arguments: Vec<String>,
}

/// Optional content pack advertised by the product config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    pub tags: Vec<String>,
    pub is_default: bool,
    pub is_licensed: bool,
    pub titles: BTreeMap<String, String>,
    pub blurbs: BTreeMap<String, String>,
}

/// Concrete executable resolution inside a local installation folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLaunch {
    /// Executable path to spawn (for macOS `.app`, the Mach-O inside
    /// `Contents/MacOS/` when discoverable, otherwise the `.app` bundle path).
    pub executable: PathBuf,
    /// Enclosing `.app` bundle path when launching a native macOS bundle.
    pub app_bundle: Option<PathBuf>,
    /// Default launch arguments from the product config.
    pub launch_arguments: Vec<String>,
}

impl Pack {
    /// Deterministic identifier slug derived from non-empty pack tags.
    pub fn id(&self) -> String {
        let mut slug = String::new();
        for raw in &self.tags {
            let trimmed = raw.trim().trim_end_matches('?');
            if trimmed.is_empty() {
                continue;
            }
            if !slug.is_empty() {
                slug.push('-');
            }
            let mut prev_dash = false;
            for ch in trimmed.chars() {
                if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                    let lower = ch.to_ascii_lowercase();
                    if lower == '-' {
                        if !prev_dash && !slug.is_empty() && !slug.ends_with('-') {
                            slug.push('-');
                            prev_dash = true;
                        }
                    } else {
                        slug.push(lower);
                        prev_dash = false;
                    }
                } else if !prev_dash && !slug.is_empty() && !slug.ends_with('-') {
                    slug.push('-');
                    prev_dash = true;
                }
            }
            while slug.ends_with('-') {
                slug.pop();
            }
        }
        slug
    }

    /// Return the localized display title for `locale`, falling back to `"enUS"`,
    /// `"default"`, the first non-empty title value, or the non-empty tags joined with `", "`.
    pub fn display_title(&self, locale: &str) -> String {
        let non_empty = |value: &String| {
            let trimmed = value.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        };
        self.titles
            .get(locale)
            .and_then(non_empty)
            .or_else(|| self.titles.get("enUS").and_then(non_empty))
            .or_else(|| self.titles.get("default").and_then(non_empty))
            .or_else(|| self.titles.values().find_map(non_empty))
            .unwrap_or_else(|| {
                self.tags
                    .iter()
                    .map(|tag| tag.trim())
                    .filter(|tag| !tag.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
    }

    /// Return the localized title for `locale`, falling back to `default` or first tag.
    pub fn title(&self, locale: &str) -> &str {
        self.titles
            .get(locale)
            .or_else(|| self.titles.get("default"))
            .map(String::as_str)
            .or_else(|| self.tags.first().map(String::as_str))
            .unwrap_or_default()
    }

    /// Return the localized description for `locale`, falling back to `default`.
    pub fn about(&self, locale: &str) -> Option<&str> {
        self.blurbs
            .get(locale)
            .or_else(|| self.blurbs.get("default"))
            .map(String::as_str)
    }
}

impl PlatformConfig {
    /// Returns `true` if this platform section declares a game binary or platform tags.
    pub fn is_available(&self) -> bool {
        self.binaries.contains_key("game") || !self.tags.is_empty()
    }

    /// Primary `game` binary entry, if declared.
    pub fn game(&self) -> Option<&Binary> {
        self.binaries.get("game")
    }
}

impl ProductConfig {
    /// Parse a CDN product config JSON payload.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let root: Value = serde_json::from_slice(bytes)?;
        let all = &root["all"]["config"];
        let win_cfg = &root["platform"]["win"]["config"];
        let mac_cfg = if !root["platform"]["mac"]["config"].is_null() {
            &root["platform"]["mac"]["config"]
        } else {
            &root["platform"]["osx"]["config"]
        };

        let product = all["product"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::format("product config", "missing all.config.product"))?
            .to_owned();

        let supported_locales = strings(&all["supported_locales"]);
        let shared_subfolder = all["shared_container_default_subfolder"]
            .as_str()
            .filter(|folder| !folder.is_empty())
            .map(safe_relative_path)
            .transpose()?;

        let data_dir = match all["data_dir"].as_str().filter(|dir| !dir.is_empty()) {
            Some(dir) => safe_relative_path(dir)?,
            None => PathBuf::from("Data"),
        };

        let method = all["update_method"].as_str().unwrap_or_default();
        let containerless = method.split_whitespace().any(|w| w == "containerless");

        let windows = parse_platform(win_cfg, TargetPlatform::Windows)?;
        let macos = parse_platform(mac_cfg, TargetPlatform::MacOs)?;

        let install_dir_name = windows
            .install_dir_name
            .clone()
            .or_else(|| macos.install_dir_name.clone())
            .or_else(|| {
                all["form"]["game_dir"]["dirname"]
                    .as_str()
                    .filter(|n| is_folder_name(n))
                    .map(str::to_owned)
            });

        let packs = parse_packs(&all["opaque_complex_data"]["tags_config_uri"]["install_packages"]);

        let sso_arguments = all["opaque_product_specific"]["sso_launch_argument"]
            .as_str()
            .filter(|s| s.starts_with('-') && s.len() > 1 && !s.contains(char::is_whitespace))
            .map(str::to_owned)
            .into_iter()
            .collect();

        Ok(Self {
            product,
            supported_locales,
            shared_subfolder,
            install_dir_name,
            data_dir,
            containerless,
            windows,
            macos,
            packs,
            sso_arguments,
        })
    }

    /// Download and verify a product config by MD5 hash across CDN servers.
    pub async fn fetch(
        client: &reqwest::Client,
        bases: &[String],
        config_path: &str,
        hash: &str,
    ) -> Result<Self> {
        let hash = validate_content_hash(hash, "ProductConfig")?;
        if !is_safe_url_path(config_path) {
            return Err(Error::UnsafePath(config_path.to_owned()));
        }
        let mut last_err = Error::format("cdns table", "no usable CDN server listed");
        for base in bases {
            let url = cdn_hash_url(base, config_path, &hash)?;
            match fetch_one_config(client, &url, &hash).await {
                Ok(bytes) => return Self::parse(&bytes),
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }

    /// Return the platform-specific config for `target`.
    pub fn platform(&self, target: TargetPlatform) -> &PlatformConfig {
        match target {
            TargetPlatform::Windows => &self.windows,
            TargetPlatform::MacOs => &self.macos,
        }
    }

    /// Returns `true` when this build supports `target`.
    pub fn supports_platform(&self, target: TargetPlatform) -> bool {
        self.platform(target).is_available()
    }

    /// Primary game binary for `target`, if declared.
    pub fn game_binary(&self, target: TargetPlatform) -> Option<&Binary> {
        self.platform(target).game()
    }

    /// Tags of packs enabled by default.
    pub fn default_pack_tags(&self) -> impl Iterator<Item = &str> {
        self.packs
            .iter()
            .filter(|pack| pack.is_default)
            .flat_map(|pack| &pack.tags)
            .map(String::as_str)
    }

    /// Resolve `wanted` against `supported_locales`, defaulting to `enUS` or first offered.
    pub fn resolve_locale(&self, wanted: &str) -> String {
        if self.supported_locales.is_empty() || self.supported_locales.iter().any(|l| l == wanted) {
            return wanted.to_owned();
        }
        self.supported_locales
            .iter()
            .find(|l| l.as_str() == "enUS")
            .or_else(|| self.supported_locales.first())
            .cloned()
            .unwrap_or_else(|| wanted.to_owned())
    }

    /// Build `.build.info` / `TagQuery` tag expression for `target`, `region_code`,
    /// `locale`, and optional explicit pack tag selection.
    ///
    /// When `selected_pack_tags` is `None`, includes [`Self::default_pack_tags`].
    /// When `selected_pack_tags` is `Some(tags)`, includes only those selected pack
    /// tags (so `Some(&[])` cleanly opts out of optional packs such as `hd`).
    pub fn tags_for_packs(
        &self,
        target: TargetPlatform,
        region_code: &str,
        locale: &str,
        selected_pack_tags: Option<&[String]>,
    ) -> String {
        let mut words = self.platform(target).tags.clone();
        if words.is_empty() {
            words.push(target.manifest_tag().to_owned());
        }
        let mut seen_packs: Vec<String> = Vec::new();
        let mut push_pack_tag = |raw: &str| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.contains([' ', ':', '|', '\n', '\r', '\t']) {
                return;
            }
            let base = trimmed.trim_end_matches('?');
            if base.is_empty() {
                return;
            }
            if !seen_packs.iter().any(|existing| existing == base) {
                seen_packs.push(base.to_owned());
                words.push(format!("{base}?"));
            }
        };
        match selected_pack_tags {
            Some(selected) => {
                for tag in selected {
                    push_pack_tag(tag);
                }
            }
            None => {
                for tag in self.default_pack_tags() {
                    push_pack_tag(tag);
                }
            }
        }
        words.push(format!("{}?", region_code.to_ascii_uppercase()));
        words.push(self.resolve_locale(locale));
        let joined = words.join(" ");
        format!("{joined} speech?:{joined} text?")
    }

    /// Build `.build.info` / `TagQuery` tag expression for `target`, `region_code`, and `locale`.
    pub fn tags_for(&self, target: TargetPlatform, region_code: &str, locale: &str) -> String {
        self.tags_for_packs(target, region_code, locale, None)
    }

    /// Path of `binary` relative to the installation root (including `shared_subfolder`).
    pub fn path_in_install(&self, binary: &Binary) -> PathBuf {
        let rel = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            binary
                .relative_path_arm64
                .as_ref()
                .unwrap_or(&binary.relative_path)
        } else {
            &binary.relative_path
        };
        match &self.shared_subfolder {
            Some(folder) => folder.join(rel),
            None => rel.clone(),
        }
    }

    /// Resolve the game executable inside `root` for `target`.
    ///
    /// Performs case-insensitive component matching on disk and, for macOS `.app`
    /// bundles, locates the inner `Contents/MacOS/<executable>` binary when present.
    pub fn resolve_launch(&self, root: &Path, target: TargetPlatform) -> Option<ResolvedLaunch> {
        let binary = self.game_binary(target)?;
        let candidate = find_case_insensitive(root, &self.path_in_install(binary));
        let (executable, app_bundle) = match target {
            TargetPlatform::MacOs => resolve_mac_executable(&candidate),
            TargetPlatform::Windows => (candidate, None),
        };
        Some(ResolvedLaunch {
            executable,
            app_bundle,
            launch_arguments: binary.launch_arguments.clone(),
        })
    }
}

async fn fetch_one_config(
    client: &reqwest::Client,
    url: &str,
    expected_hash: &str,
) -> Result<Vec<u8>> {
    let req = GetRequest {
        url,
        context: "product config",
        range: None,
        cookie: None,
        expected_status: None,
        limit: PRODUCT_CONFIG_LIMIT,
        max_attempts: DEFAULT_MAX_ATTEMPTS,
    };
    let bytes = get_with_retry(client, &req, None).await?;
    verify_md5("product config", expected_hash, bytes)
}

fn parse_platform(cfg: &Value, target: TargetPlatform) -> Result<PlatformConfig> {
    if cfg.is_null() {
        return Ok(PlatformConfig::default());
    }
    let mut tags = strings(&cfg["tags"]);
    let tags_64bit = strings(&cfg["tags_64bit"]);
    let tags_arm64 = strings(&cfg["tags_arm64"]);
    for tag in select_arch_tags(
        target,
        cfg!(target_arch = "aarch64"),
        cfg!(target_os = "windows"),
        &tags_64bit,
        &tags_arm64,
    ) {
        if !tags.contains(tag) {
            tags.push(tag.clone());
        }
    }

    let install_dir_name = cfg["form"]["game_dir"]["dirname"]
        .as_str()
        .filter(|name| is_folder_name(name))
        .map(str::to_owned);

    let space = &cfg["form"]["game_dir"]["required_space"];
    let required_space = space
        .as_u64()
        .or_else(|| space.as_f64().filter(|v| *v >= 0.0).map(|v| v as u64));

    let mut binaries = BTreeMap::new();
    if let Some(entries) = cfg["binaries"].as_object() {
        for (role, entry) in entries {
            let path = entry["relative_path_64"]
                .as_str()
                .or_else(|| entry["relative_path"].as_str())
                .or_else(|| entry["relative_path_arm64"].as_str());
            let Some(path) = path else { continue };
            let arm64 = entry["relative_path_arm64"]
                .as_str()
                .map(safe_relative_path)
                .transpose()?;
            binaries.insert(
                role.clone(),
                Binary {
                    relative_path: safe_relative_path(path)?,
                    relative_path_arm64: arm64,
                    launch_arguments: strings(&entry["launch_arguments"]),
                },
            );
        }
    }

    Ok(PlatformConfig {
        tags,
        binaries,
        required_space,
        install_dir_name,
    })
}

fn parse_packs(packages: &Value) -> Vec<Pack> {
    packages
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pkg| pkg["required"] != true && pkg["visible"] != false)
        .map(|pkg| Pack {
            tags: strings(&pkg["tags"])
                .into_iter()
                .filter(|tag| !tag.is_empty() && !tag.contains([' ', ':', '?', '|', '\n']))
                .collect(),
            is_default: pkg["default_checked"] == true,
            is_licensed: pkg["default_checked"] == "licensed",
            titles: texts(&pkg["title_string"]),
            blurbs: texts(&pkg["more_info_blurb_string"]),
        })
        .filter(|pack| !pack.tags.is_empty())
        .collect()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn texts(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}

fn is_folder_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0'])
}

/// Convert a remote path string into a safe relative [`PathBuf`] that cannot
/// escape the directory it is joined to.
pub fn safe_relative_path(raw: &str) -> Result<PathBuf> {
    let err = || Error::UnsafePath(raw.to_owned());
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(err());
    }
    let mut path = PathBuf::new();
    for component in raw.split(['/', '\\']) {
        match component {
            "" | "." => continue,
            ".." => return Err(err()),
            name if name.contains(':') || name.contains('\0') => return Err(err()),
            name => path.push(name),
        }
    }
    if path.as_os_str().is_empty() {
        return Err(err());
    }
    Ok(path)
}

/// Select only the architecture tags matching the target platform and host CPU.
///
/// Never merges both `tags_64bit` and `tags_arm64`, because `TagQuery` ORs tags
/// of the same kind and would select binaries for both architectures.
pub(crate) fn select_arch_tags<'a>(
    target: TargetPlatform,
    host_is_arm64: bool,
    host_is_windows: bool,
    tags_64bit: &'a [String],
    tags_arm64: &'a [String],
) -> &'a [String] {
    let prefer_arm64 = host_is_arm64 && (target == TargetPlatform::MacOs || host_is_windows);
    if prefer_arm64 && !tags_arm64.is_empty() {
        tags_arm64
    } else if !tags_64bit.is_empty() {
        tags_64bit
    } else {
        tags_arm64
    }
}

/// Find `rel` under `root`, falling back to case-insensitive segment matching
/// component-by-component so existing parent directory casing is preserved even
/// when a new leaf file does not exist yet.
pub(crate) fn find_case_insensitive(root: &Path, rel: &Path) -> PathBuf {
    let mut current = root.to_owned();
    for seg in rel.components() {
        let exact = current.join(seg);
        let seg_os = seg.as_os_str();
        let mut ci_match = None;
        let mut exact_match = None;
        if let Ok(entries) = std::fs::read_dir(&current) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name == seg_os {
                    exact_match = Some(entry.path());
                    break;
                }
                if ci_match.is_none() && name.eq_ignore_ascii_case(seg_os) {
                    ci_match = Some(entry.path());
                }
            }
        }
        current = exact_match.or(ci_match).unwrap_or(exact);
    }
    current
}

/// Resolve a macOS `.app` bundle path (or a path already inside a `.app` bundle)
/// to `(executable_path, Some(app_bundle_root))`.
pub fn resolve_mac_executable(candidate: &Path) -> (PathBuf, Option<PathBuf>) {
    // Check if candidate itself or an ancestor ends with `.app`.
    let bundle = candidate
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")))
        .map(Path::to_path_buf);

    let Some(bundle_root) = bundle else {
        return (candidate.to_path_buf(), None);
    };

    // If caller already pointed to a specific binary inside the bundle, keep it.
    if candidate != bundle_root {
        return (candidate.to_path_buf(), Some(bundle_root));
    }

    if let Some(exe) = mac_bundle_executable(&bundle_root) {
        return (exe, Some(bundle_root));
    }
    (bundle_root.clone(), Some(bundle_root))
}

/// Locate the Mach-O binary inside a macOS `.app` bundle by reading
/// `Contents/Info.plist` (`CFBundleExecutable`) or falling back to `Contents/MacOS/`.
pub fn mac_bundle_executable(bundle_root: &Path) -> Option<PathBuf> {
    let macos_dir = bundle_root.join("Contents").join("MacOS");
    let plist_path = bundle_root.join("Contents").join("Info.plist");
    if let Ok(plist_text) = std::fs::read_to_string(&plist_path)
        && let Some(exe_name) = extract_plist_string(&plist_text, "CFBundleExecutable")
        && is_folder_name(&exe_name)
    {
        let resolved = find_case_insensitive(&macos_dir, Path::new(&exe_name));
        if resolved.is_file() {
            return Some(resolved);
        }
    }
    if let Some(stem) = bundle_root.file_stem() {
        let by_stem = find_case_insensitive(&macos_dir, Path::new(stem));
        if by_stem.is_file() {
            return Some(by_stem);
        }
    }
    let entries = std::fs::read_dir(&macos_dir).ok()?;
    entries
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.is_file())
}

/// Minimal XML `<key>NAME</key><string>VALUE</string>` extractor for `Info.plist`.
fn extract_plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let (_, after_key) = xml.split_once(&needle)?;
    let (_, after_open) = after_key.split_once("<string>")?;
    let (value, _) = after_open.split_once("</string>")?;
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests;
