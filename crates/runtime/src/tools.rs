//! Prefix tools: DXVK, VKD3D-Proton and DXVK-NVAPI (download and per-prefix
//! install/remove), winetricks, winecfg, regedit, running an exe and opening
//! the prefix folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Paths, WineKind};
use irori_core_io::github_releases::{self, CheckKind, GuardedFetch};
use irori_core_io::json_store;
use irori_settings_schema::{AppSettings, GameSettings, OpContext};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::download;
use crate::locations;
use crate::prefix::{self, WineCommand, WineContext};
use crate::sysinfo;

mod prefix_profile;
mod winetricks;

pub use winetricks::{
    ensure_winetricks, launch_in_prefix, open_prefix_folder, parse_winetricks_list,
    refresh_winetricks, run_winetricks, seven_zip_shim, winetricks_installed,
    winetricks_missing_dependencies, winetricks_search_path,
};

pub(crate) use prefix_profile::apply_configured_prefix_profile_steps;
pub use prefix_profile::{
    PrefixProfileReport, VerbOutcome, apply_configured_prefix_profile,
    apply_prefix_profile_to_prefix, apply_protontricks_profile, build_marker,
    checked_winetricks_log, has_prefix_profile_marker, parse_winetricks_log,
    read_prefix_profile_marker, read_winetricks_log, read_winetricks_log_sync,
    validate_winetricks_arg, write_prefix_profile_marker, write_prefix_profile_marker_async,
};

/// A DLL-replacement tool installed into Wine prefixes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DxTool {
    Dxvk,
    Vkd3d,
    DxvkNvapi,
}

impl DxTool {
    pub const ALL: [DxTool; 3] = [DxTool::Dxvk, DxTool::Vkd3d, DxTool::DxvkNvapi];

    /// Directory and marker name (`dxvk`, `vkd3d`, `dxvk-nvapi`).
    pub fn id(self) -> &'static str {
        match self {
            DxTool::Dxvk => "dxvk",
            DxTool::Vkd3d => "vkd3d",
            DxTool::DxvkNvapi => "dxvk-nvapi",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DxTool::Dxvk => "DXVK",
            DxTool::Vkd3d => "VKD3D-Proton",
            DxTool::DxvkNvapi => "DXVK-NVAPI",
        }
    }

    /// Folder holding the 32-bit DLLs.
    fn dir32(self) -> &'static str {
        match self {
            DxTool::Vkd3d => "x86",
            _ => "x32",
        }
    }

    /// Leading path components to drop when extracting.
    fn strip(self) -> usize {
        match self {
            DxTool::DxvkNvapi => 0,
            _ => 1,
        }
    }

    /// The GitHub repository publishing the tool.
    fn repo(self) -> &'static str {
        match self {
            DxTool::Dxvk => "doitsujin/dxvk",
            DxTool::Vkd3d => "Heroic-Games-Launcher/vkd3d-proton",
            DxTool::DxvkNvapi => "jp7677/dxvk-nvapi",
        }
    }

    /// Whether choosing the release endpoint depends on the host Vulkan API version.
    fn needs_vulkan_version(self) -> bool {
        !matches!(self, DxTool::DxvkNvapi)
    }

    /// Release endpoint; old Vulkan drivers (1.1/1.2) get the last builds
    /// that support them.
    fn url(self, vulkan: Option<(u32, u32)>) -> &'static str {
        let legacy = matches!(vulkan, Some((1, minor)) if minor < 3);
        match (self, legacy) {
            (DxTool::Dxvk, false) => "https://api.github.com/repos/doitsujin/dxvk/releases/latest",
            (DxTool::Dxvk, true) => {
                "https://api.github.com/repos/doitsujin/dxvk/releases/tags/v1.10.3"
            }
            (DxTool::Vkd3d, false) => {
                "https://api.github.com/repos/Heroic-Games-Launcher/vkd3d-proton/releases/latest"
            }
            (DxTool::Vkd3d, true) => {
                "https://api.github.com/repos/Heroic-Games-Launcher/vkd3d-proton/releases/tags/v2.6"
            }
            (DxTool::DxvkNvapi, _) => {
                "https://api.github.com/repos/jp7677/dxvk-nvapi/releases/latest"
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

/// Cached latest release metadata for a [`DxTool`] so unchanged Atom feeds or
/// `304 Not Modified` answers consume zero `api.github.com` quota.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedToolRelease {
    url: String,
    release: GhRelease,
}

fn tool_release_cache_path(tool: DxTool) -> PathBuf {
    Paths::get()
        .state_dir()
        .join("tool-releases")
        .join(format!("{}.json", tool.id()))
}

fn read_cached_tool_release(path: &Path, expected_url: &str) -> Option<GhRelease> {
    json_store::read::<CachedToolRelease>(path)
        .ok()
        .flatten()
        .filter(|c| c.url == expected_url)
        .map(|c| c.release)
}

async fn fetch_tool_release(tool: DxTool, url: &str, check: CheckKind) -> Result<GhRelease> {
    let cache_path = tool_release_cache_path(tool);
    let cached = read_cached_tool_release(&cache_path, url);
    let cache_key = format!("tool:{}", tool.id());
    match github_releases::fetch_guarded_json(url, &cache_key, cached.is_some(), check).await? {
        GuardedFetch::Unchanged => cached.with_context(|| {
            format!(
                "missing cached {} release after unchanged feed check",
                tool.label()
            )
        }),
        GuardedFetch::Updated(body) => {
            let release: GhRelease = irori_core_io::json_store::from_str(&body)
                .with_context(|| format!("unexpected answer for {} release", tool.label()))?;
            let entry = CachedToolRelease {
                url: url.to_string(),
                release: release.clone(),
            };
            if let Err(e) = json_store::write(&cache_path, &entry) {
                tracing::warn!("caching {} release metadata: {e:#}", tool.label());
            }
            Ok(release)
        }
        GuardedFetch::NotFound => bail!("no {} release was found on GitHub", tool.label()),
    }
}

fn is_archive(name: &str) -> bool {
    name.ends_with(".tar.gz") || name.ends_with(".tar.xz") || name.ends_with(".tar.zst")
}

impl GhRelease {
    fn archive(&self, tool: DxTool) -> Result<&GhAsset> {
        self.assets
            .iter()
            .find(|a| is_archive(&a.name))
            .with_context(|| format!("the {} release has no archive", tool.label()))
    }
}

/// Tags of the finished releases that can be installed, newest first.
fn installable_tags(releases: &[GhRelease]) -> Vec<String> {
    releases
        .iter()
        .filter(|r| {
            !r.prerelease && !r.tag_name.is_empty() && r.assets.iter().any(|a| is_archive(&a.name))
        })
        .map(|r| r.tag_name.clone())
        .collect()
}

/// A tag goes into an address and a file name, and settings can be edited
/// by hand.
fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && !tag.starts_with('.')
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn strip_archive_ext(name: &str) -> &str {
    name.strip_suffix(".tar.gz")
        .or_else(|| name.strip_suffix(".tar.xz"))
        .or_else(|| name.strip_suffix(".tar.zst"))
        .unwrap_or(name)
}

fn marker(dir: &Path, tool: DxTool) -> Option<String> {
    std::fs::read_to_string(dir.join(format!("latest_{}", tool.id())))
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .filter(|s| !s.is_empty())
}

/// Irori's directory for a tool.
pub fn tool_dir(tool: DxTool) -> PathBuf {
    locations::tools_dir().join(tool.id())
}

/// The downloaded build to install from: Irori's, else Heroic's.
/// Returns `(version, version_dir)`.
pub fn tool_source(tool: DxTool) -> Option<(String, PathBuf)> {
    let mut roots = vec![tool_dir(tool)];
    if let Some(h) = locations::heroic_tools_dir() {
        roots.push(h.join(tool.id()));
    }
    roots.into_iter().find_map(|root| {
        let version = marker(&root, tool)?;
        let dir = root.join(&version);
        dir.is_dir().then_some((version, dir))
    })
}

/// Tags of `tool`'s releases, newest first, for choosing a version. Each
/// list is fetched once per run: GitHub limits anonymous requests.
pub async fn tool_versions(tool: DxTool) -> Result<Vec<String>> {
    static CACHE: Lazy<Mutex<HashMap<DxTool, Vec<String>>>> = Lazy::new(Default::default);
    if let Some(tags) = CACHE.lock().get(&tool) {
        return Ok(tags.clone());
    }
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=50",
        tool.repo()
    );
    let cache_key = format!("tool-versions:{}", tool.id());
    let body = match github_releases::fetch_guarded_json(&url, &cache_key, false, CheckKind::Manual)
        .await
        .with_context(|| format!("could not list {} versions", tool.label()))?
    {
        GuardedFetch::Updated(body) => body,
        GuardedFetch::NotFound => bail!("no {} versions found on GitHub", tool.label()),
        GuardedFetch::Unchanged => unreachable!("has_cached is false"),
    };
    let releases: Vec<GhRelease> = irori_core_io::json_store::from_str(&body)
        .with_context(|| format!("could not list {} versions", tool.label()))?;
    let tags = installable_tags(&releases);
    CACHE.lock().insert(tool, tags.clone());
    Ok(tags)
}

/// The release tag `settings` asks for, if any.
fn chosen_tag(settings: &GameSettings, tool: DxTool) -> Option<&str> {
    match tool {
        DxTool::Dxvk => Some(settings.dxvk_version.trim()),
        DxTool::Vkd3d => Some(settings.vkd3d_version.trim()),
        DxTool::DxvkNvapi => None,
    }
    .filter(|t| !t.is_empty())
}

/// Download the build of a chosen release once, next to the newest build.
/// Returns `(version, version_dir)`.
async fn chosen_source(tool: DxTool, tag: &str, ctx: &OpContext) -> Result<(String, PathBuf)> {
    anyhow::ensure!(
        valid_tag(tag),
        "\"{tag}\" is not a {} version",
        tool.label()
    );
    let root = tool_dir(tool);
    let record = root.join(format!("tag_{tag}"));
    if let Ok(version) = tokio::fs::read_to_string(&record).await {
        let version = version.trim().to_string();
        let dir = root.join(&version);
        if !version.is_empty() && dir.is_dir() {
            return Ok((version, dir));
        }
    }
    let url = format!(
        "https://api.github.com/repos/{}/releases/tags/{tag}",
        tool.repo()
    );
    let cache_key = format!("tool-tag:{}:{tag}", tool.id());
    let body = match github_releases::fetch_guarded_json(&url, &cache_key, false, CheckKind::Manual)
        .await
        .with_context(|| format!("could not find {} {tag}", tool.label()))?
    {
        GuardedFetch::Updated(body) => body,
        GuardedFetch::NotFound => bail!("could not find {} {tag}", tool.label()),
        GuardedFetch::Unchanged => unreachable!("has_cached is false"),
    };
    let release: GhRelease = irori_core_io::json_store::from_str(&body)
        .with_context(|| format!("could not find {} {tag}", tool.label()))?;
    let asset = release.archive(tool)?;
    let version = strip_archive_ext(&asset.name).to_string();
    let dir = root.join(&version);
    if !dir.is_dir() {
        download_build(tool, asset, &version, ctx).await?;
    }
    tokio::fs::write(&record, &version).await?;
    Ok((version, dir))
}

/// Download the newest build of `tool` unless it is already current
/// (Heroic's `installOrUpdateTool`). Returns the installed version.
pub async fn update_tool(tool: DxTool, ctx: &OpContext) -> Result<String> {
    let vulkan = if tool.needs_vulkan_version() {
        let ver = sysinfo::vulkan_api_version().await;
        if ver.is_none() {
            tracing::debug!("Vulkan version unknown; using the latest {}", tool.label());
        }
        ver
    } else {
        None
    };
    let release = fetch_tool_release(tool, tool.url(vulkan), CheckKind::Manual)
        .await
        .with_context(|| format!("could not check for {} updates", tool.label()))?;
    let asset = release.archive(tool)?;
    let version = strip_archive_ext(&asset.name).to_string();
    let root = tool_dir(tool);
    let dest = root.join(&version);
    if marker(&root, tool).as_deref() == Some(version.as_str()) && dest.is_dir() {
        return Ok(version);
    }
    download_build(tool, asset, &version, ctx).await?;
    tokio::fs::write(root.join(format!("latest_{}", tool.id())), &version).await?;
    Ok(version)
}

/// Download and unpack one build into the tool's folder.
async fn download_build(
    tool: DxTool,
    asset: &GhAsset,
    version: &str,
    ctx: &OpContext,
) -> Result<()> {
    let root = tool_dir(tool);
    let dest = root.join(version);
    tokio::fs::create_dir_all(&root)
        .await
        .with_context(|| format!("creating {}", root.display()))?;
    (ctx.step)(&format!("Downloading {}", tool.label()));
    let archive = root.join(&asset.name);
    download::download(
        &asset.browser_download_url,
        &archive,
        &ctx.progress,
        &ctx.cancel,
    )
    .await
    .with_context(|| format!("Error installing {}! Check your connection!", tool.label()))?;
    let staging = root.join(format!(".{version}.extracting"));
    let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
    let (a, s, strip, cancel, progress) = (
        archive.clone(),
        staging.clone(),
        tool.strip(),
        ctx.cancel.clone(),
        ctx.progress.clone(),
    );
    let res = irori_core::task::spawn_blocking(move || {
        download::extract_tar(&a, &s, strip, progress, &cancel)
    })
    .await
    .context("extraction task failed")
    .and_then(|r| r);
    let _ = tokio::fs::remove_file(&archive).await;
    if let Err(e) = res {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        return Err(e).with_context(|| format!("extracting {}", tool.label()));
    }
    let _ = irori_core_io::fs_guard::remove_dir_all_async(&dest).await;
    tokio::fs::rename(&staging, &dest).await?;
    Ok(())
}

/// Update DXVK, VKD3D-Proton and DXVK-NVAPI concurrently (startup task).
/// Errors of single tools are logged.
pub async fn update_all_tools(ctx: &OpContext) {
    let results = futures::future::join_all(DxTool::ALL.iter().map(|t| update_tool(*t, ctx))).await;
    for (tool, res) in DxTool::ALL.iter().zip(results) {
        if let Err(e) = res {
            tracing::warn!("{}: {e:#}", tool.label());
        }
    }
}

/// The downloaded build of `tool` and the newest release's, when they
/// differ. Nothing for a tool never downloaded: it arrives on first use.
pub async fn tool_update(tool: DxTool) -> Result<Option<(String, String)>> {
    tool_update_with_kind(tool, CheckKind::Manual).await
}

/// Like [`tool_update`], respecting `check` (`Automatic` keeps GitHub's
/// [`github_releases::RESERVE`] calls for manual user actions).
pub async fn tool_update_with_kind(
    tool: DxTool,
    check: CheckKind,
) -> Result<Option<(String, String)>> {
    let Some((installed, _)) = tool_source(tool) else {
        return Ok(None);
    };
    let vulkan = if tool.needs_vulkan_version() {
        sysinfo::vulkan_api_version().await
    } else {
        None
    };
    let release = fetch_tool_release(tool, tool.url(vulkan), check)
        .await
        .with_context(|| format!("could not check for {} updates", tool.label()))?;
    let latest = release
        .assets
        .iter()
        .map(|a| a.name.as_str())
        .find(|n| {
            [".tar.gz", ".tar.xz", ".tar.zst"]
                .iter()
                .any(|e| n.ends_with(e))
        })
        .map(strip_archive_ext)
        .with_context(|| format!("the {} release has no archive", tool.label()))?;
    Ok((latest != installed).then(|| (installed, latest.to_string())))
}

async fn dll_names(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(mut rd) = tokio::fs::read_dir(dir).await else {
        return out;
    };
    while let Ok(Some(e)) = rd.next_entry().await {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.to_ascii_lowercase().ends_with(".dll") {
            out.push(name);
        }
    }
    out.sort();
    out
}

fn dll_stem(name: &str) -> &str {
    if let Some(split) = name.len().checked_sub(4)
        && split > 0
        && let Some((stem, ext)) = name.split_at_checked(split)
        && ext.eq_ignore_ascii_case(".dll")
    {
        stem
    } else {
        name
    }
}

/// Escape a value for a REGEDIT4 string.
fn reg_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// A `.reg` document setting (`Some`) or deleting (`None`) DLL overrides,
/// plus extra `(key, name, value)` entries.
pub fn dll_override_reg(
    overrides: &[(String, Option<String>)],
    extra: &[(String, String, String)],
) -> String {
    let mut out = String::from("REGEDIT4\n\n[HKEY_CURRENT_USER\\Software\\Wine\\DllOverrides]\n");
    for (dll, mode) in overrides {
        match mode {
            Some(mode) => out.push_str(&format!(
                "\"{}\"=\"{}\"\n",
                reg_escape(dll),
                reg_escape(mode)
            )),
            None => out.push_str(&format!("\"{}\"=-\n", reg_escape(dll))),
        }
    }
    for (key, name, value) in extra {
        out.push_str(&format!(
            "\n[{key}]\n\"{}\"=\"{}\"\n",
            reg_escape(name),
            reg_escape(value)
        ));
    }
    out
}

/// Import a `.reg` document into the prefix with `regedit /S`, waiting for
/// the registry to be written.
pub(crate) async fn import_reg(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    content: &str,
    ctx: &OpContext,
) -> Result<()> {
    let temp = wc.wine_prefix_dir().join("drive_c/windows/temp");
    tokio::fs::create_dir_all(&temp).await?;
    let name = format!("irori-{}.reg", std::process::id());
    let file = temp.join(&name);
    tokio::fs::write(&file, content).await?;
    let mut cmd = WineCommand::new(["regedit", "/S", &format!("C:\\windows\\temp\\{name}")]);
    cmd.wait = true;
    cmd.skip_prefix_check = true;
    let res = prefix::run_wine(app, settings, wc, cmd, ctx).await;
    let _ = tokio::fs::remove_file(&file).await;
    let res = res?;
    if res.aborted {
        return Err(download::Cancelled.into());
    }
    if !res.success() {
        bail!("regedit failed: {}", res.error_summary());
    }
    Ok(())
}

/// Locations of NVIDIA's `nvngx.dll` (DLSS) shipped with the driver.
fn nvngx_dir() -> Option<PathBuf> {
    [
        "/usr/lib/nvidia/wine",
        "/usr/lib64/nvidia/wine",
        "/usr/lib/x86_64-linux-gnu/nvidia/wine",
        "/usr/lib/x86_64-linux-gnu/nvidia/current/wine",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|d| d.join("nvngx.dll").is_file())
}

/// Whether DLL tools can be installed into this prefix: a plain Wine prefix
/// (Proton manages its own DXVK/VKD3D).
fn supports_dll_tools(wc: &WineContext) -> bool {
    if wc.wine.bin.contains("toolkit") || wc.wine.kind == WineKind::Proton {
        return false;
    }
    if !wc.prefix.join(".update-timestamp").exists() {
        tracing::warn!("DXVK cannot be installed on a Proton or a invalid prefix!");
        return false;
    }
    true
}

/// Ensure the requested DXVK/VKD3D/NVAPI archives are cached locally without
/// creating or modifying any Wine prefix (for install-time offline prefetch).
pub async fn prefetch_tools(
    settings: &GameSettings,
    tools: &[DxTool],
    ctx: &OpContext,
) -> Result<()> {
    for &tool in tools {
        match (chosen_tag(settings, tool), tool_source(tool)) {
            (Some(tag), _) => {
                let _ = chosen_source(tool, tag, ctx).await?;
            }
            (None, Some(_)) => {}
            (None, None) => {
                update_tool(tool, ctx).await?;
            }
        }
    }
    Ok(())
}

/// Install `tools` into a Wine prefix: copy their DLLs and register
/// `native,builtin` overrides, all awaited (Heroic fires these off without
/// waiting). Tools already at the current version are skipped.
pub async fn install_tools(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    tools: &[DxTool],
    ctx: &OpContext,
) -> Result<()> {
    if tools.is_empty() || !supports_dll_tools(wc) {
        return Ok(());
    }
    let prefix = &wc.prefix;
    let system32 = prefix.join("drive_c/windows/system32");
    let syswow64 = prefix.join("drive_c/windows/syswow64");
    let is64 = syswow64.is_dir();
    if !is64 {
        tracing::warn!("32-bit prefix detected!");
    }
    let mut overrides: Vec<(String, Option<String>)> = Vec::new();
    let mut extra = Vec::new();
    let mut done: Vec<(DxTool, String)> = Vec::new();
    for &tool in tools {
        let source = match (chosen_tag(settings, tool), tool_source(tool)) {
            (Some(tag), _) => chosen_source(tool, tag, ctx).await?,
            (None, Some(s)) => s,
            (None, None) => {
                update_tool(tool, ctx).await?;
                tool_source(tool).with_context(|| format!("{} is not available", tool.label()))?
            }
        };
        let (version, dir) = source;
        let current = tokio::fs::read_to_string(prefix.join(format!("current_{}", tool.id())))
            .await
            .ok()
            .and_then(|s| s.lines().next().map(|l| l.trim().to_string()));
        if current.as_deref() == Some(version.as_str()) {
            tracing::debug!("{} already installed!", tool.id());
            continue;
        }
        (ctx.step)(&format!("Installing {}", tool.label()));
        let dlls32 = dll_names(&dir.join(tool.dir32())).await;
        let dlls64 = dll_names(&dir.join("x64")).await;
        if dlls32.is_empty() && dlls64.is_empty() {
            bail!("{} {version} contains no DLLs", tool.label());
        }
        tokio::fs::create_dir_all(&system32).await?;
        let copies: Vec<(PathBuf, PathBuf)> = if is64 {
            dlls32
                .iter()
                .map(|d| (dir.join(tool.dir32()).join(d), syswow64.join(d)))
                .chain(
                    dlls64
                        .iter()
                        .map(|d| (dir.join("x64").join(d), system32.join(d))),
                )
                .collect()
        } else {
            dlls32
                .iter()
                .map(|d| (dir.join(tool.dir32()).join(d), system32.join(d)))
                .collect()
        };
        for (from, to) in copies {
            let _ = tokio::fs::remove_file(&to).await;
            tokio::fs::copy(&from, &to)
                .await
                .with_context(|| format!("copying {} into the prefix", from.display()))?;
        }
        let names = if is64 {
            dlls64.iter().chain(dlls32.iter()).collect::<Vec<_>>()
        } else {
            dlls32.iter().collect()
        };
        for name in names {
            let stem = dll_stem(name).to_string();
            if !overrides.iter().any(|(d, _)| *d == stem) {
                overrides.push((stem, Some("native,builtin".into())));
            }
        }
        if tool == DxTool::DxvkNvapi {
            match nvngx_dir() {
                Some(nv) => {
                    for f in ["nvngx.dll", "_nvngx.dll"] {
                        let from = nv.join(f);
                        if from.is_file() {
                            let _ = tokio::fs::copy(&from, system32.join(f)).await;
                        }
                    }
                    extra.push((
                        "HKEY_LOCAL_MACHINE\\SOFTWARE\\NVIDIA Corporation\\Global\\NGXCore"
                            .to_string(),
                        "FullPath".to_string(),
                        "C:\\windows\\system32".to_string(),
                    ));
                }
                None => tracing::debug!("Could not find nvngx.dll for DLSS!"),
            }
        }
        done.push((tool, version));
    }
    if done.is_empty() {
        return Ok(());
    }
    import_reg(
        app,
        settings,
        wc,
        &dll_override_reg(&overrides, &extra),
        ctx,
    )
    .await?;
    for (tool, version) in done {
        tokio::fs::write(prefix.join(format!("current_{}", tool.id())), version).await?;
    }
    Ok(())
}

/// Remove a tool from a Wine prefix: delete its overrides and DLLs (from
/// both `system32` and `syswow64`, which Heroic forgets) and restore Wine's
/// builtin DLLs with `wineboot -u`.
pub async fn remove_tool(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    tool: DxTool,
    ctx: &OpContext,
) -> Result<()> {
    if !supports_dll_tools(wc) {
        return Ok(());
    }
    let prefix = &wc.prefix;
    let _ = tokio::fs::remove_file(prefix.join(format!("current_{}", tool.id()))).await;
    let Some((_, dir)) = tool_source(tool) else {
        return Ok(());
    };
    (ctx.step)(&format!("Removing {}", tool.label()));
    let dlls32 = dll_names(&dir.join(tool.dir32())).await;
    let dlls64 = dll_names(&dir.join("x64")).await;
    let system32 = prefix.join("drive_c/windows/system32");
    let syswow64 = prefix.join("drive_c/windows/syswow64");
    let is64 = syswow64.is_dir();
    let overrides: Vec<(String, Option<String>)> = dlls64
        .iter()
        .filter(|_| is64)
        .chain(dlls32.iter())
        .map(|d| (dll_stem(d).to_string(), None))
        .collect();
    import_reg(app, settings, wc, &dll_override_reg(&overrides, &[]), ctx).await?;
    if is64 {
        for d in &dlls64 {
            let _ = tokio::fs::remove_file(system32.join(d)).await;
        }
        for d in &dlls32 {
            let _ = tokio::fs::remove_file(syswow64.join(d)).await;
        }
    } else {
        for d in &dlls32 {
            let _ = tokio::fs::remove_file(system32.join(d)).await;
        }
    }
    let mut cmd = WineCommand::new(["wineboot", "-u"]);
    cmd.wait = true;
    cmd.skip_prefix_check = true;
    prefix::run_wine(app, settings, wc, cmd, ctx).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
