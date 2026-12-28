//! One-click user-scope installer for Linux Frame Generation Vulkan implicit
//! layers (`afmf-linux`, `lsfg-vk` v2+, and `MAKO Renderer`) from their official
//! release channels.
//!
//! Installs into `~/.local/{bin,lib,lib32,share}/` and registers Vulkan implicit
//! layer manifests in `${XDG_DATA_HOME:-~/.local/share}/vulkan/implicit_layer.d/`
//! with no root privileges required.

#![forbid(unsafe_code)]

mod lsfg;
mod updates;

pub use lsfg::{
    LSFG_AUTO_UPDATE_INTERVAL_SECS, LSFG_BUILDS_BASE_URL, LSFG_NOTES_URL, LsfgUpdateInfo,
    LsfgUpdateState, check_lsfg_update, current_data_home, current_home, fetch_latest_lsfg_release,
    fetch_latest_lsfg_release_from, is_lsfg_auto_update_due, is_managed_lsfg_installed,
    is_managed_lsfg_manifest, is_newer_lsfg_version, load_lsfg_update_state, managed_lsfg_lib_dir,
    normalize_lsfg_version, parse_lsfg_builds_index, read_managed_lsfg_version,
    record_lsfg_installed, resolve_data_home, save_lsfg_update_state, write_managed_lsfg_version,
};
pub use updates::{
    AFMF_NOTES_URL, MAKO_NOTES_URL, check_frame_gen_update, is_managed_tool_installed,
    is_newer_frame_gen_version, load_tool_update_state, managed_tool_meta_dir,
    normalize_frame_gen_version, read_managed_tool_version, record_tool_installed,
    save_tool_update_state, should_auto_check_tool, tool_component_id, tool_notes_url,
    write_managed_tool_version,
};

use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::{
    archive_guard,
    github_releases::{self, CheckKind, GuardedFetch},
};
use serde::Deserialize;

pub(crate) const AFMF_RELEASE_URL: &str =
    "https://api.github.com/repos/serialexperimentslainnnn/afmf-linux/releases/latest";
pub(crate) const MAKO_RELEASES_URL: &str =
    "https://api.github.com/repos/eugeniosegala/MAKO/releases?per_page=15";

pub(crate) const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
const MAX_UNPACKED_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

/// Frame generation Vulkan implicit layers installable in one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGenInstallKind {
    LsfgVk,
    Afmf,
}

impl FrameGenInstallKind {
    pub fn into_tool(self) -> FrameGenTool {
        match self {
            FrameGenInstallKind::LsfgVk => FrameGenTool::LsfgVk,
            FrameGenInstallKind::Afmf => FrameGenTool::Afmf,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FrameGenInstallKind::LsfgVk => "LSFG-VK",
            FrameGenInstallKind::Afmf => "AFMF",
        }
    }
}

/// Snapshot of host frame-generation tool availability.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrameGenToolStatus {
    pub lsfg_vk_installed: bool,
    pub lsfg_vk_version: Option<String>,
    pub lsfg_vk_update_available: Option<String>,
    pub lsfg_dll_found: bool,
    pub mako_installed: bool,
    pub mako_version: Option<String>,
    pub mako_update_available: Option<String>,
    pub afmf_installed: bool,
    pub afmf_version: Option<String>,
    pub afmf_update_available: Option<String>,
    pub has_amd_gpu: bool,
    pub has_nvidia_gpu: bool,
}

/// Filter an available update string to only strictly newer versions when the
/// tool is installed and managed by Irori.
pub fn filter_managed_update(
    installed_and_managed: bool,
    current_version: Option<&str>,
    available: Option<String>,
) -> Option<String> {
    installed_and_managed
        .then_some(available)
        .flatten()
        .filter(|latest| is_newer_frame_gen_version(current_version, latest))
}

/// A Linux Vulkan implicit frame generation layer installable in one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGenTool {
    LsfgVk,
    Mako,
    Afmf,
}

impl FrameGenTool {
    pub const ALL: [FrameGenTool; 3] =
        [FrameGenTool::LsfgVk, FrameGenTool::Mako, FrameGenTool::Afmf];

    pub fn label(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "LSFG-VK",
            FrameGenTool::Mako => "MAKO",
            FrameGenTool::Afmf => "AFMF",
        }
    }

    fn subdir(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "lsfg-vk",
            FrameGenTool::Mako => "mako-render",
            FrameGenTool::Afmf => "afmf-linux",
        }
    }

    fn lib_filename(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "liblsfg-vk-layer.so",
            FrameGenTool::Mako => "libmako-render.so",
            FrameGenTool::Afmf => "libafmf-linux.so",
        }
    }

    pub(crate) fn manifest_filename(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "VkLayer_LSFGVK_frame_generation.json",
            FrameGenTool::Mako => "VkLayer_MAKO_render.json",
            FrameGenTool::Afmf => "afmf-linux.json",
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct GhAsset {
    pub(crate) name: String,
    pub(crate) browser_download_url: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GhRelease {
    #[serde(default)]
    pub(crate) tag_name: String,
    #[serde(default)]
    pub(crate) assets: Vec<GhAsset>,
}

/// Download and install the latest official Linux x86_64 release of `tool`
/// into the current user's `~/.local` Vulkan layer directories.
///
/// Returns the installed release tag (e.g. `"v1.3.1"` or `"v2.0.0-dev"`).
pub async fn install_frame_gen_layer(tool: FrameGenTool) -> Result<String> {
    if !cfg!(target_os = "linux") {
        bail!("{} can only be installed on Linux", tool.label());
    }
    if !cfg!(target_arch = "x86_64") {
        bail!(
            "Prebuilt {} binaries are only published for Linux x86_64",
            tool.label()
        );
    }

    let (tag, asset_url) = resolve_release_asset(tool).await?;
    let archive_bytes = download_bounded(&asset_url, tool.label()).await?;

    let home = current_home();
    let data_home = current_data_home(&home);
    let version = tag.clone();

    irori_core::task::spawn_blocking(move || match tool {
        FrameGenTool::Mako => {
            install_mako_from_tar_xz(&archive_bytes, &home, &data_home)?;
            write_managed_tool_version(FrameGenTool::Mako, &home, &version)
        }
        FrameGenTool::LsfgVk => {
            lsfg::install_lsfg_from_tar_xz(&archive_bytes, &version, &home, &data_home)
        }
        FrameGenTool::Afmf => {
            install_from_tar_xz(tool, &archive_bytes, &home, &data_home)?;
            write_managed_tool_version(FrameGenTool::Afmf, &home, &version)
        }
    })
    .await
    .context("Frame generation installer worker failed")??;

    record_tool_installed(tool, &tag);

    Ok(tag)
}

pub(crate) fn parse_afmf_release(release: GhRelease) -> Result<(String, String)> {
    let asset = release
        .assets
        .iter()
        .find(|a| {
            a.name.starts_with("afmf-linux-")
                && !a.name.contains("debug")
                && a.name.ends_with("-x86_64.tar.xz")
        })
        .context("No x86_64 tar.xz release archive found for afmf-linux")?;
    Ok((release.tag_name, asset.browser_download_url.clone()))
}

pub(crate) fn parse_mako_releases(releases: Vec<GhRelease>) -> Result<(String, String)> {
    for release in releases {
        if !release.tag_name.starts_with("render-v") {
            continue;
        }
        if let Some(asset) = release
            .assets
            .iter()
            .find(|a| a.name.starts_with("MAKO-Renderer-v") && a.name.ends_with("-linux.tar.xz"))
        {
            return Ok((release.tag_name, asset.browser_download_url.clone()));
        }
    }
    bail!("No MAKO Renderer Linux tar.xz release archive was found on GitHub")
}

async fn resolve_release_asset(tool: FrameGenTool) -> Result<(String, String)> {
    match tool {
        FrameGenTool::Afmf => {
            let body = fetch_release_body(AFMF_RELEASE_URL, "framegen:afmf-linux", "AFMF").await?;
            let release: GhRelease = irori_core_io::json_store::from_str(&body)
                .context("Invalid GitHub release JSON for afmf-linux")?;
            parse_afmf_release(release)
        }
        FrameGenTool::Mako => {
            let body = fetch_release_body(MAKO_RELEASES_URL, "framegen:mako", "MAKO").await?;
            let releases: Vec<GhRelease> = irori_core_io::json_store::from_str(&body)
                .context("Invalid GitHub releases JSON for MAKO")?;
            parse_mako_releases(releases)
        }
        FrameGenTool::LsfgVk => fetch_latest_lsfg_release().await,
    }
}

async fn fetch_release_body(url: &str, cache_key: &str, label: &str) -> Result<String> {
    match github_releases::fetch_guarded_json(url, cache_key, false, CheckKind::Manual).await? {
        GuardedFetch::Updated(body) => Ok(body),
        GuardedFetch::NotFound => bail!("No {label} release was found on GitHub"),
        GuardedFetch::Unchanged => bail!("Could not fetch {label} release list from GitHub"),
    }
}

async fn download_bounded(url: &str, label: &str) -> Result<Vec<u8>> {
    let resp = irori_core_io::http::client()
        .get(url)
        .send()
        .await
        .with_context(|| format!("Failed to download {label} archive"))?;
    let resp = resp
        .error_for_status()
        .with_context(|| format!("GitHub returned an error while downloading {label}"))?;
    if let Some(len) = resp.content_length()
        && len as usize > MAX_ARCHIVE_BYTES
    {
        bail!("{label} archive exceeds the 64 MiB safety limit");
    }
    let bytes = resp
        .bytes()
        .await
        .with_context(|| format!("Failed to read {label} download stream"))?;
    if bytes.len() > MAX_ARCHIVE_BYTES {
        bail!("{label} archive exceeds the 64 MiB safety limit");
    }
    Ok(bytes.to_vec())
}

/// Extract only the expected shared library and Vulkan implicit layer manifest
/// from `tar_xz`, rewrite `layer.library_path` to the installed location, and
/// write both files atomically.
fn install_from_tar_xz(
    tool: FrameGenTool,
    tar_xz: &[u8],
    home: &Path,
    data_home: &Path,
) -> Result<()> {
    let decoder =
        irori_depot::archive::decompress_reader(irori_depot::archive::Compression::Xz, tar_xz)?;
    let mut archive = tar::Archive::new(decoder);

    let mut lib_bytes: Option<Vec<u8>> = None;
    let mut manifest_bytes: Option<Vec<u8>> = None;

    for entry in archive.entries().context("Invalid tar.xz archive")? {
        let mut entry = entry.context("Corrupt tar entry")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().context("Invalid tar entry path")?;
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == tool.lib_filename() {
            let mut buf = Vec::new();
            entry
                .by_ref()
                .take((MAX_ARCHIVE_BYTES + 1) as u64)
                .read_to_end(&mut buf)?;
            if buf.len() > MAX_ARCHIVE_BYTES {
                bail!("{} library exceeds size limit", tool.label());
            }
            lib_bytes = Some(buf);
        } else if name == tool.manifest_filename() {
            let mut buf = Vec::new();
            entry
                .by_ref()
                .take((MAX_MANIFEST_BYTES + 1) as u64)
                .read_to_end(&mut buf)?;
            if buf.len() > MAX_MANIFEST_BYTES {
                bail!("{} manifest exceeds size limit", tool.label());
            }
            manifest_bytes = Some(buf);
        }
        if lib_bytes.is_some() && manifest_bytes.is_some() {
            break;
        }
    }

    let lib_bytes = lib_bytes.with_context(|| {
        format!(
            "{} archive did not contain {}",
            tool.label(),
            tool.lib_filename()
        )
    })?;
    let manifest_bytes = manifest_bytes.with_context(|| {
        format!(
            "{} archive did not contain {}",
            tool.label(),
            tool.manifest_filename()
        )
    })?;

    let lib_dir = home.join(".local/lib").join(tool.subdir());
    std::fs::create_dir_all(&lib_dir)
        .with_context(|| format!("Cannot create {}", lib_dir.display()))?;
    let lib_path = lib_dir.join(tool.lib_filename());
    write_atomic(&lib_path, &lib_bytes, true)?;

    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes)
        .with_context(|| format!("Invalid Vulkan layer JSON for {}", tool.label()))?;
    let layer = manifest
        .get_mut("layer")
        .and_then(|v| v.as_object_mut())
        .with_context(|| format!("Vulkan manifest for {} has no layer object", tool.label()))?;
    layer.insert(
        "library_path".into(),
        serde_json::Value::String(lib_path.to_string_lossy().into_owned()),
    );
    let manifest_out = serde_json::to_vec_pretty(&manifest)?;

    let layer_dir = data_home.join("vulkan/implicit_layer.d");
    std::fs::create_dir_all(&layer_dir)
        .with_context(|| format!("Cannot create {}", layer_dir.display()))?;
    let manifest_path = layer_dir.join(tool.manifest_filename());
    write_atomic(&manifest_path, &manifest_out, false)?;

    Ok(())
}

/// Safe `~/.local` subtrees installed from `MAKO-Renderer-v*-linux.tar.xz`.
/// Omits desktop shortcuts (`share/applications`, `share/icons`) and shell
/// installer entrypoints to keep the installation scoped to the runtime.
fn is_allowed_mako_entry(rel: &Path) -> bool {
    rel.starts_with("bin")
        || rel.starts_with("lib")
        || rel.starts_with("lib32")
        || rel.starts_with("share/vulkan/implicit_layer.d")
        || rel.starts_with("share/mako-render")
        || rel.starts_with("share/doc/mako-render")
}

/// Resolve a relative `layer.library_path` inside a Vulkan manifest against
/// `manifest_dir` while ensuring it stays strictly inside `prefix`.
fn resolve_manifest_library_path(
    prefix: &Path,
    manifest_rel: &Path,
    raw_lib_path: &str,
) -> Option<PathBuf> {
    let lib_p = Path::new(raw_lib_path);
    if lib_p.is_absolute() {
        return None;
    }
    let mut resolved = manifest_rel.parent().unwrap_or(Path::new("")).to_path_buf();
    for part in lib_p.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(seg) => resolved.push(seg),
            Component::ParentDir => {
                if !resolved.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!resolved.as_os_str().is_empty()).then(|| prefix.join(resolved))
}

fn rewrite_mako_manifest(prefix: &Path, manifest_rel: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    let mut manifest: serde_json::Value = serde_json::from_slice(bytes)
        .with_context(|| format!("Invalid Vulkan layer JSON at {}", manifest_rel.display()))?;
    if let Some(layer) = manifest.get_mut("layer").and_then(|v| v.as_object_mut())
        && let Some(raw_path) = layer.get("library_path").and_then(|v| v.as_str())
        && let Some(abs_path) = resolve_manifest_library_path(prefix, manifest_rel, raw_path)
    {
        layer.insert(
            "library_path".into(),
            serde_json::Value::String(abs_path.to_string_lossy().into_owned()),
        );
    }
    Ok(serde_json::to_vec_pretty(&manifest)?)
}

/// Extract the official `MAKO-Renderer-v*-linux.tar.xz` package safely into
/// `~/.local` without executing bundled shell installers, rewriting Vulkan
/// layer manifests to absolute paths and mirroring implicit layers into
/// `data_home/vulkan/implicit_layer.d` when `XDG_DATA_HOME` differs from
/// `~/.local/share`.
fn install_mako_from_tar_xz(tar_xz: &[u8], home: &Path, data_home: &Path) -> Result<()> {
    let decoder =
        irori_depot::archive::decompress_reader(irori_depot::archive::Compression::Xz, tar_xz)?;
    let mut archive = tar::Archive::new(decoder);
    let local_root = home.join(".local");
    let default_share = local_root.join("share");
    let mirror_implicit_layers = data_home != default_share;

    let mut total_bytes = 0usize;
    let mut has_launcher = false;
    let mut has_layer_lib = false;

    for entry in archive.entries().context("Invalid MAKO tar.xz archive")? {
        let mut entry = entry.context("Corrupt MAKO tar entry")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let raw_path = entry.path().context("Invalid MAKO tar entry path")?;
        let Some(rel) = archive_guard::relative_entry_path(&raw_path) else {
            continue;
        };
        if !is_allowed_mako_entry(&rel) {
            continue;
        }
        archive_guard::ensure_no_symlinks(&local_root, &rel)?;

        let mode = entry.header().mode().unwrap_or(0o644);
        let executable = (mode & 0o111) != 0 || rel.starts_with("bin");

        let mut buf = Vec::new();
        entry
            .by_ref()
            .take((MAX_ARCHIVE_BYTES + 1) as u64)
            .read_to_end(&mut buf)?;
        if buf.len() > MAX_ARCHIVE_BYTES {
            bail!("MAKO archive entry {} exceeds size limit", rel.display());
        }
        total_bytes = total_bytes.saturating_add(buf.len());
        if total_bytes > MAX_UNPACKED_BYTES {
            bail!("MAKO archive exceeds the 128 MiB unpacked safety limit");
        }

        let is_implicit_manifest = rel.starts_with("share/vulkan/implicit_layer.d")
            && rel.extension().is_some_and(|ext| ext == "json");
        let is_mako_vulkan_manifest = rel.starts_with("share/mako-render/vulkan")
            && rel.extension().is_some_and(|ext| ext == "json");

        let out_bytes = if is_implicit_manifest || is_mako_vulkan_manifest {
            rewrite_mako_manifest(&local_root, &rel, &buf)?
        } else {
            buf
        };

        let dest = local_root.join(&rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Cannot create {}", parent.display()))?;
        }
        write_atomic(&dest, &out_bytes, executable)?;

        if is_implicit_manifest
            && mirror_implicit_layers
            && let Some(file_name) = rel.file_name()
        {
            let xdg_layer_dir = data_home.join("vulkan/implicit_layer.d");
            std::fs::create_dir_all(&xdg_layer_dir)
                .with_context(|| format!("Cannot create {}", xdg_layer_dir.display()))?;
            write_atomic(&xdg_layer_dir.join(file_name), &out_bytes, false)?;
        }

        if rel == Path::new("bin/mako-launch") {
            has_launcher = true;
        } else if rel == Path::new("lib/libmako-render.so") {
            has_layer_lib = true;
        }
    }

    if !has_launcher || !has_layer_lib {
        bail!(
            "MAKO archive is missing required runtime files (bin/mako-launch or lib/libmako-render.so)"
        );
    }
    Ok(())
}

pub(crate) fn write_atomic(dest: &Path, bytes: &[u8], _executable: bool) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent = dest.parent().context("Missing parent directory")?;
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{}.{}.{}.tmp",
        dest.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id(),
        seq,
    ));
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    if _executable {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    if let Err(e) = std::fs::rename(&tmp, dest) {
        if let Err(rm_err) = std::fs::remove_file(&tmp) {
            tracing::debug!(?rm_err, path = %tmp.display(), "cleanup of temp framegen file failed");
        }
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn build_tar_xz(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            for (path, data) in files {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                builder.append_data(&mut header, path, *data).unwrap();
            }
            builder.finish().unwrap();
        }
        let mut encoder = xz2::write::XzEncoder::new(Vec::new(), 1);
        encoder.write_all(&tar_buf).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn installs_afmf_and_rewrites_manifest_library_path() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let data = home.join(".local/share");
        let manifest = br#"{"file_format_version":"1.0.0","layer":{"name":"VK_LAYER_AFMF","library_path":"libafmf-linux.so"}}"#;
        let archive = build_tar_xz(&[
            ("afmf-linux-1.3.1/libafmf-linux.so", b"\x7fELFfake"),
            ("afmf-linux-1.3.1/afmf-linux.json", manifest),
        ]);

        install_from_tar_xz(FrameGenTool::Afmf, &archive, &home, &data).unwrap();

        let expected_lib = home
            .join(".local/lib")
            .join("afmf-linux")
            .join("libafmf-linux.so");
        assert!(expected_lib.is_file());
        let installed_manifest = data.join("vulkan/implicit_layer.d/afmf-linux.json");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&installed_manifest).unwrap()).unwrap();
        assert_eq!(
            json["layer"]["library_path"]
                .as_str()
                .map(std::path::Path::new),
            Some(expected_lib.as_path())
        );
    }

    #[test]
    fn installs_lsfg_vk_v2_and_rewrites_manifest_library_path() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let data = home.join(".local/share");
        let manifest = br#"{"file_format_version":"1.1.0","layer":{"name":"VK_LAYER_LSFGVK_frame_generation","library_path":"../../../lib/liblsfg-vk-layer.so"}}"#;
        let archive = build_tar_xz(&[
            ("./lib/liblsfg-vk-layer.so", b"\x7fELFfake"),
            (
                "./share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.json",
                manifest,
            ),
        ]);

        install_from_tar_xz(FrameGenTool::LsfgVk, &archive, &home, &data).unwrap();

        let expected_lib = home
            .join(".local/lib")
            .join("lsfg-vk")
            .join("liblsfg-vk-layer.so");
        assert!(expected_lib.is_file());
        let installed_manifest =
            data.join("vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.json");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&installed_manifest).unwrap()).unwrap();
        assert_eq!(
            json["layer"]["library_path"]
                .as_str()
                .map(std::path::Path::new),
            Some(expected_lib.as_path())
        );
    }

    #[test]
    fn installs_mako_renderer_layers_and_rewrites_manifest_paths() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let custom_data = dir.path().join("xdg-data");
        let manifest_64 = br#"{"file_format_version":"1.2.1","layer":{"name":"VK_LAYER_MAKO_render","library_path":"../../../lib/libmako-render.so"}}"#;
        let manifest_32 = br#"{"file_format_version":"1.2.1","layer":{"name":"VK_LAYER_MAKO_render","library_path":"../../../lib32/libmako-render.so"}}"#;
        let archive = build_tar_xz(&[
            ("./bin/mako-launch", b"#!/bin/sh\nexec \"$@\"\n"),
            ("./lib/libmako-render.so", b"\x7fELF64"),
            ("./lib32/libmako-render.so", b"\x7fELF32"),
            ("./lib/mako-fg/version.json", br#"{"version":"1.30"}"#),
            (
                "./share/vulkan/implicit_layer.d/VkLayer_MAKO_render.json",
                manifest_64,
            ),
            (
                "./share/vulkan/implicit_layer.d/VkLayer_MAKO_render.x86.json",
                manifest_32,
            ),
            (
                "./share/applications/io.github.eugeniosegala.mako.desktop",
                b"[Desktop Entry]",
            ),
        ]);

        install_mako_from_tar_xz(&archive, &home, &custom_data).unwrap();

        let launcher = home.join(".local/bin/mako-launch");
        assert!(launcher.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_ne!(
                std::fs::metadata(&launcher).unwrap().permissions().mode() & 0o111,
                0
            );
        }
        assert!(home.join(".local/lib/mako-fg/version.json").is_file());
        assert!(
            !home
                .join(".local/share/applications/io.github.eugeniosegala.mako.desktop")
                .exists()
        );

        let expected_64 = home.join(".local/lib/libmako-render.so");
        let expected_32 = home.join(".local/lib32/libmako-render.so");
        for manifest_path in [
            home.join(".local/share/vulkan/implicit_layer.d/VkLayer_MAKO_render.json"),
            custom_data.join("vulkan/implicit_layer.d/VkLayer_MAKO_render.json"),
        ] {
            let json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
            assert_eq!(
                json["layer"]["library_path"]
                    .as_str()
                    .map(std::path::Path::new),
                Some(expected_64.as_path())
            );
        }
        let json32: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                custom_data.join("vulkan/implicit_layer.d/VkLayer_MAKO_render.x86.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            json32["layer"]["library_path"]
                .as_str()
                .map(std::path::Path::new),
            Some(expected_32.as_path())
        );
    }
}
