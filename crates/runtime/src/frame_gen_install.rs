//! One-click user-scope installer for Linux Frame Generation Vulkan implicit
//! layers (`afmf-linux` and `lsfg-vk` v2) from their official GitHub Releases.
//!
//! Installs into `~/.local/lib/<tool>/` and registers the Vulkan implicit layer
//! manifest in `${XDG_DATA_HOME:-~/.local/share}/vulkan/implicit_layer.d/`
//! with no root privileges required.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::github_releases::{self, CheckKind, GuardedFetch};
use serde::Deserialize;

use crate::env::HostEnv;

const AFMF_RELEASE_URL: &str =
    "https://api.github.com/repos/serialexperimentslainnnn/afmf-linux/releases/latest";
const LSFG_RELEASES_URL: &str =
    "https://api.github.com/repos/PancakeTAS/lsfg-vk/releases?per_page=10";

const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

/// A Linux Vulkan implicit frame generation layer installable in one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGenTool {
    LsfgVk,
    Afmf,
}

impl FrameGenTool {
    pub fn label(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "LSFG-VK",
            FrameGenTool::Afmf => "AFMF",
        }
    }

    fn subdir(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "lsfg-vk",
            FrameGenTool::Afmf => "afmf-linux",
        }
    }

    fn lib_filename(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "liblsfg-vk-layer.so",
            FrameGenTool::Afmf => "libafmf-linux.so",
        }
    }

    fn manifest_filename(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "VkLayer_LSFGVK_frame_generation.json",
            FrameGenTool::Afmf => "afmf-linux.json",
        }
    }
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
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

    let host = HostEnv::current();
    let home = crate::locations::home();
    let data_home = host
        .get("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));

    irori_core::task::spawn_blocking(move || {
        install_from_tar_xz(tool, &archive_bytes, &home, &data_home)
    })
    .await
    .context("Frame generation installer worker failed")??;

    Ok(tag)
}

async fn resolve_release_asset(tool: FrameGenTool) -> Result<(String, String)> {
    match tool {
        FrameGenTool::Afmf => {
            let body = fetch_release_body(AFMF_RELEASE_URL, "framegen:afmf-linux", "AFMF").await?;
            let release: GhRelease = irori_core::json_store::from_str(&body)
                .context("Invalid GitHub release JSON for afmf-linux")?;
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
        FrameGenTool::LsfgVk => {
            let body = fetch_release_body(LSFG_RELEASES_URL, "framegen:lsfg-vk", "LSFG-VK").await?;
            let releases: Vec<GhRelease> = irori_core::json_store::from_str(&body)
                .context("Invalid GitHub releases JSON for lsfg-vk")?;
            for release in releases {
                if let Some(asset) = release
                    .assets
                    .iter()
                    .find(|a| a.name.starts_with("lsfg-vk-2.") && a.name.ends_with("-linux.tar.xz"))
                {
                    return Ok((release.tag_name, asset.browser_download_url.clone()));
                }
            }
            bail!("No lsfg-vk v2 Linux tar.xz release archive was found on GitHub")
        }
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
    let resp = irori_core::http::client()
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
    let decoder = xz2::read::XzDecoder::new(tar_xz);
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

fn write_atomic(dest: &Path, bytes: &[u8], executable: bool) -> Result<()> {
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
    if executable {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    if let Err(e) = std::fs::rename(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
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
}
