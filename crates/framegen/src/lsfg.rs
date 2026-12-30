//! `lsfg-vk` v2+ release discovery (`builds.lsfg-vk.dev`), 64-bit + 32-bit
//! user-scope installation, installed-version tracking, and daily automatic
//! update checks.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Paths, util};
use irori_core_io::{github_releases::CheckKind, json_store};
use lazy_regex::lazy_regex;
use serde::{Deserialize, Serialize};

use super::{MAX_ARCHIVE_BYTES, MAX_MANIFEST_BYTES, write_atomic};

/// Official `lsfg-vk` prebuilt archive index (project migrated off GitHub after
/// `v2.0.0-dev`).
pub const LSFG_BUILDS_BASE_URL: &str = "https://builds.lsfg-vk.dev/";
/// Official `lsfg-vk` website / release documentation URL.
pub const LSFG_NOTES_URL: &str = "https://lsfg-vk.dev/";
/// Minimum interval between automatic background `lsfg-vk` update checks (24h).
pub const LSFG_AUTO_UPDATE_INTERVAL_SECS: u64 = 24 * 60 * 60;

const MAX_INDEX_BYTES: usize = 2 * 1024 * 1024;
const LSFG_VERSION_FILE: &str = "version.json";
const LSFG_UPDATE_STATE_FILE: &str = "lsfg-vk-update.json";
const LSFG_LIB_64: &str = "liblsfg-vk-layer.so";
const LSFG_LIB_32: &str = "liblsfg-vk-layer.x86.so";
const LSFG_MANIFEST_64: &str = "VkLayer_LSFGVK_frame_generation.json";
const LSFG_MANIFEST_32: &str = "VkLayer_LSFGVK_frame_generation.x86.json";

/// Metadata stored alongside Irori's managed `~/.local/lib/lsfg-vk/liblsfg-vk-layer.so`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LsfgInstalledVersion {
    version: String,
}

/// Persisted background update-check cache (`state/lsfg-vk-update.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LsfgUpdateState {
    pub last_checked_at: Option<u64>,
    pub latest_version: Option<String>,
    pub available_update: Option<String>,
}

/// Summary of an available update for an Irori-managed `lsfg-vk` installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LsfgUpdateInfo {
    pub installed: String,
    pub latest: String,
    pub notes_url: String,
}

/// User-scope directory where Irori installs `lsfg-vk` shared libraries and
/// `version.json`.
pub fn managed_lsfg_lib_dir(home: &Path) -> PathBuf {
    home.join(".local/lib/lsfg-vk")
}

/// Active user home directory (`dirs::home_dir()`, defaulting to `/`).
pub fn current_home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Resolve the active `XDG_DATA_HOME` from an optional environment value.
pub fn resolve_data_home(xdg_data_home: Option<&str>, home: &Path) -> PathBuf {
    xdg_data_home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))
}

/// Resolve `XDG_DATA_HOME` from the current process environment.
pub fn current_data_home(home: &Path) -> PathBuf {
    let env_val = std::env::var("XDG_DATA_HOME").ok();
    resolve_data_home(env_val.as_deref(), home)
}

/// Read the recorded version of Irori's managed `lsfg-vk` installation, if any.
pub fn read_managed_lsfg_version(home: &Path) -> Option<String> {
    let path = managed_lsfg_lib_dir(home).join(LSFG_VERSION_FILE);
    json_store::read::<LsfgInstalledVersion>(&path)
        .ok()
        .flatten()
        .map(|v| normalize_lsfg_version(&v.version).to_string())
        .filter(|v| !v.is_empty())
}

/// Persist the installed version marker alongside `~/.local/lib/lsfg-vk/`.
pub fn write_managed_lsfg_version(home: &Path, version: &str) -> Result<()> {
    let dir = managed_lsfg_lib_dir(home);
    std::fs::create_dir_all(&dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let clean = normalize_lsfg_version(version);
    let payload = serde_json::to_vec_pretty(&LsfgInstalledVersion {
        version: clean.to_string(),
    })?;
    write_atomic(&dir.join(LSFG_VERSION_FILE), &payload, false)
}

/// True when Irori's managed user-scope `lsfg-vk` layer is installed on disk
/// and referenced by the active user manifest.
pub fn is_managed_lsfg_manifest(manifest: &Path, home: &Path) -> bool {
    let managed_lib = managed_lsfg_lib_dir(home).join(LSFG_LIB_64);
    if !managed_lib.is_file() {
        return false;
    }
    let Ok(bytes) = std::fs::read(manifest) else {
        return false;
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    json.get("layer")
        .and_then(|l| l.get("library_path"))
        .and_then(|v| v.as_str())
        .is_some_and(|p| Path::new(p) == managed_lib)
}

/// True when Irori's managed user-scope `lsfg-vk` layer is installed in `home`
/// and registered in `data_home/vulkan/implicit_layer.d`.
pub fn is_managed_lsfg_installed(home: &Path, data_home: &Path) -> bool {
    let manifest = data_home
        .join("vulkan/implicit_layer.d")
        .join(LSFG_MANIFEST_64);
    is_managed_lsfg_manifest(&manifest, home)
}

fn update_state_path() -> PathBuf {
    Paths::get().state_dir().join(LSFG_UPDATE_STATE_FILE)
}

/// Load persisted `lsfg-vk` update-check state (defaults cleanly on missing/corrupt).
pub fn load_lsfg_update_state() -> LsfgUpdateState {
    json_store::read(&update_state_path())
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Persist `lsfg-vk` update-check state atomically.
pub fn save_lsfg_update_state(state: &LsfgUpdateState) {
    if let Err(e) = json_store::write(&update_state_path(), state) {
        tracing::warn!("saving lsfg-vk update state: {e:#}");
    }
}

/// Record that `version` was just installed, clearing any pending update notice.
pub fn record_lsfg_installed(version: &str) {
    let clean = normalize_lsfg_version(version).to_string();
    let state = LsfgUpdateState {
        last_checked_at: Some(util::unix_now()),
        latest_version: (!clean.is_empty()).then_some(clean),
        available_update: None,
    };
    save_lsfg_update_state(&state);
}

/// Whether an automatic background update check should run now.
pub fn is_lsfg_auto_update_due(state: &LsfgUpdateState, now: u64) -> bool {
    state.available_update.is_some()
        || state
            .last_checked_at
            .is_none_or(|at| now.saturating_sub(at) >= LSFG_AUTO_UPDATE_INTERVAL_SECS)
}

/// Strip leading `v`/`V` and surrounding whitespace from a release version.
pub fn normalize_lsfg_version(raw: &str) -> &str {
    raw.trim().trim_start_matches(['v', 'V'])
}

/// Parse `(major, minor, patch, is_stable)` from a version tag such as
/// `"2.1.0"`, `"v2.0.0-dev"`, or `"2.1.0-rc1"`.
fn parse_version_key(raw: &str) -> Option<(u32, u32, u32, bool)> {
    let s = normalize_lsfg_version(raw);
    if s.is_empty() {
        return None;
    }
    let (core, is_stable) = match s.find(['-', '+']) {
        Some(idx) => (s.get(..idx)?, false),
        None => (s, true),
    };
    let mut parts = core.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u32 = parts.next().unwrap_or("0").parse().ok()?;
    // Reject git snapshot suffixes like `2.0.0.r40.g19719c9` as unstable.
    let extra = parts.next().is_some();
    Some((major, minor, patch, is_stable && !extra))
}

/// True when `latest` is strictly newer than `installed`.
///
/// Legacy Irori-managed v2 installs that predate `version.json` pass
/// `installed = None` and always return `true` so they upgrade seamlessly.
pub fn is_newer_lsfg_version(installed: Option<&str>, latest: &str) -> bool {
    let latest_clean = normalize_lsfg_version(latest);
    if latest_clean.is_empty() {
        return false;
    }
    let Some(cur) = installed
        .map(normalize_lsfg_version)
        .filter(|v| !v.is_empty())
    else {
        return true;
    };
    if cur.eq_ignore_ascii_case(latest_clean) {
        return false;
    }
    match (parse_version_key(cur), parse_version_key(latest_clean)) {
        (Some((c_maj, c_min, c_pat, c_st)), Some((l_maj, l_min, l_pat, l_st))) => {
            (l_maj, l_min, l_pat, l_st) > (c_maj, c_min, c_pat, c_st)
        }
        _ => cur != latest_clean,
    }
}

/// Validate a relative `.tar.xz` filename extracted from `builds.lsfg-vk.dev`.
fn is_safe_lsfg_archive_href(href: &str) -> bool {
    !href.is_empty()
        && href.starts_with("lsfg-vk-")
        && href.ends_with(".tar.xz")
        && !href.contains('/')
        && !href.contains('\\')
        && !href.contains("..")
        && !href.contains(':')
        && !href.chars().any(char::is_whitespace)
}

/// Parse the `builds.lsfg-vk.dev` HTML index and return `(version, download_url)`
/// for the latest stable `lsfg-vk` v2+ release.
pub fn parse_lsfg_builds_index(html: &str, base_url: &str) -> Result<(String, String)> {
    let base = base_url.trim_end_matches('/');

    // Primary: explicit ">> Latest release (X.Y.Z) <<" row on builds.lsfg-vk.dev.
    let latest_re = lazy_regex!(r#"(?i)href="([^"]+)"[^>]*>[^<]*Latest\s+release\s*\(([^)]+)\)"#);
    if let Some(caps) = latest_re.captures(html)
        && let (Some(href_m), Some(ver_m)) = (caps.get(1), caps.get(2))
    {
        let href = href_m.as_str().trim();
        let ver = normalize_lsfg_version(ver_m.as_str());
        if is_safe_lsfg_archive_href(href) && !ver.is_empty() {
            return Ok((ver.to_string(), format!("{base}/{href}")));
        }
    }

    // Fallback: highest stable semver archive `lsfg-vk-2.Y.Z.tar.xz`.
    let archive_re = lazy_regex!(r#"href="(lsfg-vk-(2\.[0-9]+\.[0-9]+)\.tar\.xz)""#);
    let mut best: Option<((u32, u32, u32), String, String)> = None;
    for caps in archive_re.captures_iter(html) {
        let (Some(href_m), Some(ver_m)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        let href = href_m.as_str();
        let ver = ver_m.as_str();
        if !is_safe_lsfg_archive_href(href) {
            continue;
        }
        let Some((maj, min, pat, true)) = parse_version_key(ver) else {
            continue;
        };
        let key = (maj, min, pat);
        if best.as_ref().is_none_or(|(b_key, _, _)| key > *b_key) {
            best = Some((key, ver.to_string(), format!("{base}/{href}")));
        }
    }
    if let Some((_, ver, url)) = best {
        return Ok((ver, url));
    }

    bail!("No stable lsfg-vk v2 tar.xz release was found at {base}")
}

/// Fetch and resolve the latest stable `lsfg-vk` release from `base_url`.
pub async fn fetch_latest_lsfg_release_from(base_url: &str) -> Result<(String, String)> {
    let resp = irori_core_io::http::client()
        .get(base_url)
        .send()
        .await
        .map_err(|e| anyhow::Error::new(e.without_url()))
        .context("Failed to fetch lsfg-vk release index")?;
    let resp = resp
        .error_for_status()
        .map_err(|e| anyhow::Error::new(e.without_url()))
        .context("lsfg-vk release server returned an error")?;
    if let Some(len) = resp.content_length()
        && len as usize > MAX_INDEX_BYTES
    {
        bail!("lsfg-vk release index exceeds size limit");
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| anyhow::Error::new(e.without_url()))
        .context("Failed to read lsfg-vk release index")?;
    if bytes.len() > MAX_INDEX_BYTES {
        bail!("lsfg-vk release index exceeds size limit");
    }
    let html = String::from_utf8_lossy(&bytes);
    parse_lsfg_builds_index(&html, base_url)
}

/// Fetch and resolve the latest stable `lsfg-vk` release from `builds.lsfg-vk.dev`.
pub async fn fetch_latest_lsfg_release() -> Result<(String, String)> {
    fetch_latest_lsfg_release_from(LSFG_BUILDS_BASE_URL).await
}

/// Check whether an Irori-managed `lsfg-vk` installation has a newer upstream
/// release available. Returns `Ok(None)` immediately when `lsfg-vk` is not
/// managed by Irori (zero network traffic).
pub async fn check_lsfg_update(check: CheckKind) -> Result<Option<LsfgUpdateInfo>> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return Ok(None);
    }
    let home = current_home();
    let data_home = current_data_home(&home);
    if !is_managed_lsfg_installed(&home, &data_home) {
        return Ok(None);
    }
    let installed = read_managed_lsfg_version(&home);
    let now = util::unix_now();
    let mut state = load_lsfg_update_state();

    let latest = if check == CheckKind::Automatic && !is_lsfg_auto_update_due(&state, now) {
        match state.latest_version.clone() {
            Some(v) => v,
            None => return Ok(None),
        }
    } else {
        let (ver, _) = fetch_latest_lsfg_release().await?;
        state.last_checked_at = Some(now);
        state.latest_version = Some(ver.clone());
        ver
    };

    if is_newer_lsfg_version(installed.as_deref(), &latest) {
        state.available_update = Some(latest.clone());
        save_lsfg_update_state(&state);
        Ok(Some(LsfgUpdateInfo {
            installed: installed.unwrap_or_else(|| "2.0".to_string()),
            latest,
            notes_url: LSFG_NOTES_URL.to_string(),
        }))
    } else {
        state.available_update = None;
        save_lsfg_update_state(&state);
        Ok(None)
    }
}

/// Extract 64-bit (required) and 32-bit (optional) `lsfg-vk` shared libraries
/// and Vulkan implicit layer manifests from `tar_xz`, rewrite each manifest's
/// `layer.library_path` to the installed absolute path, and record `version`.
pub(super) fn install_lsfg_from_tar_xz(
    tar_xz: &[u8],
    version: &str,
    home: &Path,
    data_home: &Path,
) -> Result<()> {
    let decoder =
        irori_depot::archive::decompress_reader(irori_depot::archive::Compression::Xz, tar_xz)?;
    let mut archive = tar::Archive::new(decoder);

    let mut lib64: Option<Vec<u8>> = None;
    let mut manifest64: Option<Vec<u8>> = None;
    let mut lib32: Option<Vec<u8>> = None;
    let mut manifest32: Option<Vec<u8>> = None;

    for entry in archive
        .entries()
        .context("Invalid lsfg-vk tar.xz archive")?
    {
        let mut entry = entry.context("Corrupt lsfg-vk tar entry")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().context("Invalid lsfg-vk tar entry path")?;
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let (slot, limit, kind) = match name {
            LSFG_LIB_64 => (&mut lib64, MAX_ARCHIVE_BYTES, "library"),
            LSFG_LIB_32 => (&mut lib32, MAX_ARCHIVE_BYTES, "32-bit library"),
            LSFG_MANIFEST_64 => (&mut manifest64, MAX_MANIFEST_BYTES, "manifest"),
            LSFG_MANIFEST_32 => (&mut manifest32, MAX_MANIFEST_BYTES, "32-bit manifest"),
            _ => continue,
        };
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take((limit + 1) as u64)
            .read_to_end(&mut buf)?;
        if buf.len() > limit {
            bail!("LSFG-VK {kind} exceeds size limit");
        }
        *slot = Some(buf);
        if lib64.is_some() && manifest64.is_some() && lib32.is_some() && manifest32.is_some() {
            break;
        }
    }

    let lib64 = lib64.with_context(|| format!("LSFG-VK archive did not contain {LSFG_LIB_64}"))?;
    let manifest64 = manifest64
        .with_context(|| format!("LSFG-VK archive did not contain {LSFG_MANIFEST_64}"))?;

    let lib_dir = managed_lsfg_lib_dir(home);
    std::fs::create_dir_all(&lib_dir)
        .with_context(|| format!("Cannot create {}", lib_dir.display()))?;
    let layer_dir = data_home.join("vulkan/implicit_layer.d");
    std::fs::create_dir_all(&layer_dir)
        .with_context(|| format!("Cannot create {}", layer_dir.display()))?;

    install_layer_pair(
        &lib_dir.join(LSFG_LIB_64),
        &lib64,
        &layer_dir.join(LSFG_MANIFEST_64),
        &manifest64,
    )?;

    if let (Some(bytes32), Some(man32)) = (lib32, manifest32) {
        install_layer_pair(
            &lib_dir.join(LSFG_LIB_32),
            &bytes32,
            &layer_dir.join(LSFG_MANIFEST_32),
            &man32,
        )?;
    }

    write_managed_lsfg_version(home, version)?;
    Ok(())
}

fn install_layer_pair(
    lib_path: &Path,
    lib_bytes: &[u8],
    manifest_path: &Path,
    manifest_bytes: &[u8],
) -> Result<()> {
    write_atomic(lib_path, lib_bytes, true)?;
    let mut manifest: serde_json::Value =
        serde_json::from_slice(manifest_bytes).context("Invalid Vulkan layer JSON for LSFG-VK")?;
    let layer = manifest
        .get_mut("layer")
        .and_then(|v| v.as_object_mut())
        .context("Vulkan manifest for LSFG-VK has no layer object")?;
    layer.insert(
        "library_path".into(),
        serde_json::Value::String(lib_path.to_string_lossy().into_owned()),
    );
    let manifest_out = serde_json::to_vec_pretty(&manifest)?;
    write_atomic(manifest_path, &manifest_out, false)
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
    fn parses_builds_index_latest_release_row() {
        let html = r#"
<table>
<tr><td><a href="lsfg-vk-2.1.0.r3.gabc1234.tar.xz">&gt;&gt; Latest git version (2.1.0.r3.gabc1234) &lt;&lt;</a></td><td>22-Dec-2026 10:00</td></tr>
<tr><td><a href="lsfg-vk-2.1.0-rc1.tar.xz">&gt;&gt; Latest release candidate (2.1.0-rc1) &lt;&lt;</a></td><td>21-Dec-2026 12:00</td></tr>
<tr><td><a href="lsfg-vk-2.1.0.tar.xz">&gt;&gt; Latest release (2.1.0) &lt;&lt;</a></td><td>21-Dec-2026 15:20</td></tr>
<tr><td><a href="lsfg-vk-2.0.0.tar.xz">lsfg-vk-2.0.0.tar.xz</a></td><td>05-Sep-2026 16:57</td></tr>
</table>
"#;
        let (ver, url) = parse_lsfg_builds_index(html, "https://builds.lsfg-vk.dev/").unwrap();
        assert_eq!(ver, "2.1.0");
        assert_eq!(url, "https://builds.lsfg-vk.dev/lsfg-vk-2.1.0.tar.xz");
    }

    #[test]
    fn parses_builds_index_fallback_highest_stable_semver() {
        let html = r#"
<a href="lsfg-vk-2.0.0-rc1.tar.xz">rc</a>
<a href="lsfg-vk-2.0.0.tar.xz">2.0.0</a>
<a href="lsfg-vk-2.0.0.r40.g19719c9.tar.xz">git</a>
<a href="lsfg-vk-2.1.0.tar.xz">2.1.0</a>
<a href="lsfg-vk-2.2.0-rc1.tar.xz">2.2.0-rc1</a>
"#;
        let (ver, url) = parse_lsfg_builds_index(html, "https://builds.lsfg-vk.dev").unwrap();
        assert_eq!(ver, "2.1.0");
        assert_eq!(url, "https://builds.lsfg-vk.dev/lsfg-vk-2.1.0.tar.xz");
    }

    #[test]
    fn rejects_traversal_href_in_builds_index() {
        let html = r#"<a href="../evil.tar.xz">&gt;&gt; Latest release (2.9.9) &lt;&lt;</a>"#;
        assert!(parse_lsfg_builds_index(html, "https://builds.lsfg-vk.dev").is_err());
    }

    #[test]
    fn version_comparison_handles_prerelease_and_legacy_unknown() {
        assert!(is_newer_lsfg_version(None, "2.1.0"));
        assert!(is_newer_lsfg_version(Some(""), "2.1.0"));
        assert!(is_newer_lsfg_version(Some("v2.0.0-dev"), "2.1.0"));
        assert!(is_newer_lsfg_version(Some("2.0.0"), "2.1.0"));
        assert!(is_newer_lsfg_version(Some("2.1.0-rc1"), "2.1.0"));
        assert!(!is_newer_lsfg_version(Some("2.1.0"), "2.1.0"));
        assert!(!is_newer_lsfg_version(Some("v2.1.0"), "2.1.0"));
        assert!(!is_newer_lsfg_version(Some("2.2.0"), "2.1.0"));
    }

    #[test]
    fn installs_64bit_and_32bit_layers_and_writes_version_marker() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let data = home.join(".local/share");
        let man64 = br#"{"file_format_version":"1.1.0","layer":{"name":"VK_LAYER_LSFGVK_frame_generation","library_path":"liblsfg-vk-layer.so"}}"#;
        let man32 = br#"{"file_format_version":"1.1.0","layer":{"name":"VK_LAYER_LSFGVK_frame_generation_x86","library_path":"liblsfg-vk-layer.x86.so"}}"#;
        let archive = build_tar_xz(&[
            ("./lib/liblsfg-vk-layer.so", b"\x7fELF64"),
            ("./lib/liblsfg-vk-layer.x86.so", b"\x7fELF32"),
            (
                "./share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.json",
                man64,
            ),
            (
                "./share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.x86.json",
                man32,
            ),
        ]);

        install_lsfg_from_tar_xz(&archive, "2.1.0", &home, &data).unwrap();

        let expected64 = home.join(".local/lib/lsfg-vk/liblsfg-vk-layer.so");
        let expected32 = home.join(".local/lib/lsfg-vk/liblsfg-vk-layer.x86.so");
        assert!(expected64.is_file());
        assert!(expected32.is_file());
        assert_eq!(read_managed_lsfg_version(&home).as_deref(), Some("2.1.0"));
        assert!(is_managed_lsfg_installed(&home, &data));

        let j64: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                data.join("vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            j64["layer"]["library_path"].as_str().map(Path::new),
            Some(expected64.as_path())
        );

        let j32: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                data.join("vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.x86.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            j32["layer"]["library_path"].as_str().map(Path::new),
            Some(expected32.as_path())
        );
    }

    #[test]
    fn auto_update_due_respects_24h_interval_and_pending_update() {
        let now = 1_000_000;
        let fresh = LsfgUpdateState {
            last_checked_at: Some(now - 60),
            latest_version: Some("2.1.0".into()),
            available_update: None,
        };
        assert!(!is_lsfg_auto_update_due(&fresh, now));

        let stale = LsfgUpdateState {
            last_checked_at: Some(now - LSFG_AUTO_UPDATE_INTERVAL_SECS),
            latest_version: Some("2.1.0".into()),
            available_update: None,
        };
        assert!(is_lsfg_auto_update_due(&stale, now));

        let pending = LsfgUpdateState {
            last_checked_at: Some(now - 60),
            latest_version: Some("2.1.0".into()),
            available_update: Some("2.1.0".into()),
        };
        assert!(is_lsfg_auto_update_due(&pending, now));
    }
}
