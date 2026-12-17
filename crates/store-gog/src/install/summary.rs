//! Pure GOG build-summary, language selection, and local import scanning helpers.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use irori_core::{BuildInfo, DlcInfo, InstallInfo, InstallPlatform, LanguageSize};
use irori_gog_api::content::{BuildItem, BuildMeta, Builds, Repository, id_string};

/// Download and disk size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SizePair {
    pub download_size: u64,
    pub disk_size: u64,
}

/// An owned DLC offered with a build.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DlcSizes {
    pub title: String,
    pub id: String,
    /// Language code (`*` for every language) → size.
    pub size: HashMap<String, SizePair>,
}

/// What the install dialog needs to know about a build.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildSummary {
    /// Language code (`*` for every language) → size of the base game.
    pub size: HashMap<String, SizePair>,
    /// Totals that do not depend on the language (Linux installers).
    pub download_size: Option<u64>,
    pub disk_size: Option<u64>,
    pub languages: Vec<String>,
    pub dlcs: Vec<DlcSizes>,
    pub build_id: String,
    pub version_name: String,
    pub version_etag: String,
    pub folder_name: String,
    pub branches: Vec<String>,
    pub builds: Builds,
    pub dependencies: Vec<String>,
    /// The game predates the content system (nothing to install).
    pub legacy: bool,
}

impl BuildSummary {
    fn lang_size(sizes: &HashMap<String, SizePair>, lang: &str) -> SizePair {
        let all = sizes.get("*").copied().unwrap_or_default();
        let l = sizes.get(lang).copied().unwrap_or_default();
        SizePair {
            download_size: all.download_size + l.download_size,
            disk_size: all.disk_size + l.disk_size,
        }
    }

    /// Base game plus every DLC for `lang` (fixed totals win when given).
    pub fn total_for(&self, lang: &str) -> SizePair {
        let mut t = Self::lang_size(&self.size, lang);
        for d in &self.dlcs {
            let s = Self::lang_size(&d.size, lang);
            t.download_size += s.download_size;
            t.disk_size += s.disk_size;
        }
        SizePair {
            download_size: self.download_size.unwrap_or(t.download_size),
            disk_size: self.disk_size.unwrap_or(t.disk_size),
        }
    }
}

/// Sizes of `product`'s depots by language.
pub fn size_map(meta: &BuildMeta, product: &str) -> HashMap<String, SizePair> {
    let mut out: HashMap<String, SizePair> = HashMap::new();
    out.insert("*".into(), SizePair::default());
    let bits = if cfg!(target_pointer_width = "64") {
        "64"
    } else {
        "32"
    };
    for d in meta
        .depots
        .iter()
        .filter(|d| d.product_id == product)
        .filter(|d| d.bitness.is_empty() || d.bitness.iter().any(|b| b == bits))
    {
        for l in &d.languages {
            let key = if l == "*" || l.eq_ignore_ascii_case("neutral") {
                "*"
            } else {
                irori_gog_api::languages::code(l).unwrap_or(l)
            };
            if let Some(e) = out.get_mut(key) {
                e.download_size += d.compressed_size;
                e.disk_size += d.size;
            } else {
                out.insert(
                    key.to_string(),
                    SizePair {
                        download_size: d.compressed_size,
                        disk_size: d.size,
                    },
                );
            }
        }
    }
    out
}

/// Summarise a content-system build. `owned` lists owned product ids;
/// `repo` adds the redistributables installed into the game folder.
pub fn summarize(
    builds: Builds,
    build: &BuildItem,
    meta: &BuildMeta,
    etag: Option<&str>,
    owned: &[String],
    repo: Option<&Repository>,
) -> BuildSummary {
    let mut size = size_map(meta, &meta.base_product);
    if let Some(repo) = repo {
        let all = size.entry("*".into()).or_default();
        for d in repo
            .depots
            .iter()
            .filter(|d| meta.dependencies.contains(&d.dependency_id) && !d.is_global())
        {
            all.download_size += d.compressed_size;
            all.disk_size += d.size;
        }
    }
    let dlcs = meta
        .products
        .iter()
        .filter(|p| p.id != meta.base_product && owned.contains(&p.id))
        .map(|p| DlcSizes {
            title: p.name.clone(),
            id: p.id.clone(),
            size: size_map(meta, &p.id),
        })
        .collect();
    let branches = builds.branches();
    BuildSummary {
        size,
        download_size: None,
        disk_size: None,
        languages: meta.languages(),
        dlcs,
        build_id: build.build_id.clone(),
        version_name: build.version_name.clone(),
        version_etag: etag.unwrap_or_default().to_string(),
        folder_name: meta.install_directory.clone(),
        branches,
        builds,
        dependencies: meta.dependencies.clone(),
        legacy: false,
    }
}

/// Linux installers of a product (product API with `downloads`).
pub fn linux_installers(product: &Value) -> Vec<&Value> {
    product
        .pointer("/downloads/installers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|i| i.get("os").and_then(Value::as_str) == Some("linux"))
        .collect()
}

/// The installer for `language`: the only one, the one in that language,
/// else the English one (they are multilingual).
pub fn pick_installer<'a>(installers: &[&'a Value], language: &str) -> Option<&'a Value> {
    if installers.len() == 1 {
        return installers.first().copied();
    }
    let lang = |i: &Value| {
        i.get("language")
            .and_then(Value::as_str)
            .and_then(irori_gog_api::languages::code)
    };
    let wanted = irori_gog_api::languages::code(language);
    installers
        .iter()
        .find(|i| wanted.is_some() && lang(i) == wanted)
        .or_else(|| installers.iter().find(|i| lang(i) == Some("en-US")))
        .copied()
}

pub(super) fn installer_downlink(installer: &Value) -> Option<String> {
    installer
        .pointer("/files/0/downlink")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// Pick the install language: the requested one when offered, then one
/// matching the UI language, then English, then the first offered.
pub fn choose_language(available: &[String], requested: Option<&str>, ui: &str) -> Option<String> {
    let requested = requested.filter(|r| !r.is_empty() && *r != "undefined");
    if let Some(r) = requested
        && (available.is_empty() || available.iter().any(|a| a.eq_ignore_ascii_case(r)))
    {
        return Some(r.to_string());
    }
    let ui_norm: Cow<'_, str> = if ui.contains('_') {
        Cow::Owned(ui.replace('_', "-"))
    } else {
        Cow::Borrowed(ui)
    };
    if !ui_norm.is_empty()
        && let Some(a) = available
            .iter()
            .find(|a| a.eq_ignore_ascii_case(&ui_norm))
            .or_else(|| {
                available.iter().find(|a| {
                    a.get(..ui_norm.len())
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&ui_norm))
                })
            })
    {
        return Some(a.clone());
    }
    available
        .iter()
        .find(|a| *a == "en-US")
        .or_else(|| available.iter().find(|a| a.starts_with("en")))
        .or_else(|| available.first())
        .cloned()
}

/// Map a [`BuildSummary`] to the install dialog's [`InstallInfo`].
pub fn map_install_info(
    app_name: &str,
    title: &str,
    platform: InstallPlatform,
    raw: &BuildSummary,
    language: Option<&str>,
    installed_dlcs: &[String],
) -> InstallInfo {
    let lang = language.unwrap_or("");
    let total = raw.total_for(lang);
    let mut builds: Vec<BuildInfo> = raw
        .builds
        .items
        .iter()
        .filter(|b| b.os.is_empty() || b.os == platform.as_str())
        .map(|b| BuildInfo {
            build_id: b.build_id.clone(),
            version_name: b.version_name.clone(),
            date: b.date_published.clone(),
            branch: b.branch.clone().filter(|s| !s.is_empty()),
        })
        .collect();
    irori_core::util::sort_by(&mut builds, |a, b| b.date.cmp(&a.date));
    InstallInfo {
        app_name: app_name.to_string(),
        title: title.to_string(),
        platform,
        download_size: total.download_size,
        disk_size: total.disk_size,
        version: (!raw.version_name.is_empty()).then(|| raw.version_name.clone()),
        languages: raw.languages.clone(),
        language_sizes: raw
            .languages
            .iter()
            .map(|l| {
                let s = raw.total_for(l);
                LanguageSize {
                    language: l.clone(),
                    download_size: s.download_size,
                    disk_size: s.disk_size,
                }
            })
            .collect(),
        dlcs: raw
            .dlcs
            .iter()
            .map(|d| DlcInfo {
                app_name: d.id.clone(),
                title: d.title.clone(),
                is_installed: installed_dlcs.contains(&d.id),
                owned: true,
            })
            .collect(),
        sdl: Vec::new(),
        branches: raw.branches.clone(),
        builds,
        dependencies: raw.dependencies.clone(),
        third_party_managed_app: None,
        is_native: platform == InstallPlatform::Linux,
        resumable: false,
        default_install_dir: None,
    }
}

/// GOG's spelling of a platform.
pub fn platform_arg(p: InstallPlatform) -> Result<&'static str> {
    match p {
        InstallPlatform::Windows => Ok("windows"),
        InstallPlatform::Linux => Ok("linux"),
        InstallPlatform::Mac => Ok("osx"),
        InstallPlatform::Browser => bail!("GOG games cannot be installed as browser games"),
    }
}

/// `[InstallSettings] productID` of an Inno Setup uninstaller `.ini`.
pub fn ini_product_id(text: &str) -> Option<String> {
    let mut in_section = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line.eq_ignore_ascii_case("[InstallSettings]");
            continue;
        }
        if in_section
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("productID")
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct CachedInfo {
    pub(super) at: u64,
    pub(super) info: BuildSummary,
}

pub(super) fn info_cache_key(
    app: &str,
    platform: &str,
    branch: Option<&str>,
    build: Option<&str>,
    password: &str,
) -> String {
    use sha2::Digest as _;
    let pw = if password.is_empty() {
        String::new()
    } else {
        let digest = sha2::Sha256::digest(password.as_bytes());
        hex::encode(digest.get(..8).unwrap_or(&digest))
    };
    format!(
        "{app}_{platform}_{}_{}_{pw}",
        branch.unwrap_or("null"),
        build.unwrap_or("")
    )
}

/// A GOG game found in a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportScan {
    pub app_name: String,
    pub build_id: String,
    pub title: String,
    pub language: Option<String>,
    pub dlcs: Vec<String>,
    pub platform: InstallPlatform,
    /// Linux installers record their version in `gameinfo`.
    pub version_name: Option<String>,
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Find the GOG game in `path`: `goggame-*.info` files in the folder
/// (Windows), `Contents/Resources` (macOS) or `game` (Linux), or the
/// `gameinfo` file of a Linux installer.
pub fn scan_import(path: &Path) -> Option<ImportScan> {
    let candidates = [
        (path.to_path_buf(), InstallPlatform::Windows),
        (
            path.join("Contents").join("Resources"),
            InstallPlatform::Mac,
        ),
        (path.join("game"), InstallPlatform::Linux),
    ];
    let mut found: Option<(PathBuf, InstallPlatform, Vec<PathBuf>)> = None;
    for (dir, platform) in candidates {
        let mut infos: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("goggame-") && n.ends_with(".info"))
            })
            .collect();
        if !infos.is_empty() {
            infos.sort();
            found = Some((dir, platform, infos));
            break;
        }
    }
    let mut scan = ImportScan::default();
    if let Some((dir, platform, infos)) = &found {
        scan.platform = *platform;
        let mut root: Option<String> = None;
        let mut root_info = None;
        for p in infos {
            let Some(v) = read_json(p) else { continue };
            let id = v.get("gameId").map(id_string).unwrap_or_default();
            let r = root
                .get_or_insert_with(|| v.get("rootGameId").map(id_string).unwrap_or_default())
                .clone();
            if id == r {
                root_info = Some(v);
            } else if !id.is_empty() {
                scan.dlcs.push(id);
            }
        }
        scan.app_name = root.unwrap_or_default();
        if let Some(info) = root_info.filter(|_| *platform != InstallPlatform::Linux) {
            scan.title = info
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            scan.build_id = info.get("buildId").map(id_string).unwrap_or_default();
            scan.language = info
                .pointer("/languages/0")
                .or_else(|| info.get("language"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(id) = read_json(&dir.join(format!("goggame-{}.id", scan.app_name)))
                .and_then(|v| v.get("buildId").map(id_string))
                .filter(|b| !b.is_empty())
            {
                scan.build_id = id;
            }
        }
    }
    if found
        .as_ref()
        .is_none_or(|(_, p, _)| *p == InstallPlatform::Linux)
        && let Ok(text) = std::fs::read_to_string(path.join("gameinfo"))
    {
        let lines: Vec<&str> = text.lines().collect();
        scan.platform = InstallPlatform::Linux;
        scan.title = lines.first().unwrap_or(&"").to_string();
        scan.version_name = lines.get(1).map(|s| s.to_string());
        if scan.language.is_none() {
            scan.language = lines
                .get(3)
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty());
        }
        if let Some(app) = lines.get(4) {
            scan.app_name = app.trim().to_string();
            scan.build_id = lines.get(6).unwrap_or(&"").trim().to_string();
        }
    }
    scan.dlcs.sort();
    (!scan.app_name.is_empty()).then_some(scan)
}

/// Whether GOG's `latest` build is an update of the `installed` one, decided
/// by the build ids when both are known (`None` otherwise). The ids, not the
/// meta's ETag, say which build is installed: an ETag changes when the CDN
/// recompresses, weakens or drops it, and named a new version that wasn't
/// (Heroic #6000).
pub(super) fn build_update(installed: Option<&str>, latest: &str) -> Option<bool> {
    let installed = installed.filter(|b| !b.is_empty())?;
    (!latest.is_empty()).then(|| installed != latest)
}
