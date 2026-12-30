//! Version tracking, managed-install detection, and daily update checks for
//! user-scope Linux frame-generation layers (`MAKO Renderer` and `afmf-linux`),
//! sharing the same semver comparison and 24h update-state pattern as `lsfg-vk`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Paths, util};
use irori_core_io::{
    github_releases::{self, CheckKind, GuardedFetch},
    json_store,
};
use serde::{Deserialize, Serialize};

use super::lsfg::{
    LSFG_AUTO_UPDATE_INTERVAL_SECS, LSFG_NOTES_URL, LsfgUpdateInfo, LsfgUpdateState,
    check_lsfg_update, current_data_home, current_home, is_lsfg_auto_update_due,
    is_managed_lsfg_installed, is_newer_lsfg_version, load_lsfg_update_state, managed_lsfg_lib_dir,
    normalize_lsfg_version, read_managed_lsfg_version, record_lsfg_installed,
    save_lsfg_update_state, write_managed_lsfg_version,
};
use super::{
    AFMF_RELEASE_URL, FrameGenTool, GhRelease, MAKO_RELEASES_URL, parse_afmf_release,
    parse_mako_releases, write_atomic,
};

/// Official GitHub releases pages for MAKO and AFMF.
pub const MAKO_NOTES_URL: &str = "https://github.com/eugeniosegala/MAKO/releases";
pub const AFMF_NOTES_URL: &str = "https://github.com/serialexperimentslainnnn/afmf-linux/releases";

const VERSION_FILE: &str = "version.json";
const MAKO_UPDATE_STATE_FILE: &str = "mako-update.json";
const AFMF_UPDATE_STATE_FILE: &str = "afmf-linux-update.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ToolInstalledVersion {
    version: String,
}

/// Strip leading `render-` / `v` / `V` prefixes from frame-gen release tags
/// (for example `"render-v2.3.1"` -> `"2.3.1"`, `"v1.3.1"` -> `"1.3.1"`).
pub fn normalize_frame_gen_version(raw: &str) -> &str {
    let trimmed = raw.trim();
    let without_render = trimmed
        .strip_prefix("render-")
        .or_else(|| trimmed.strip_prefix("RENDER-"))
        .unwrap_or(trimmed);
    normalize_lsfg_version(without_render)
}

/// True when `latest` is strictly newer than `installed` for any frame-gen
/// release tag (handles `render-v*`, `v*`, prereleases, and legacy `None`).
pub fn is_newer_frame_gen_version(installed: Option<&str>, latest: &str) -> bool {
    let norm_inst = installed.map(normalize_frame_gen_version);
    let norm_latest = normalize_frame_gen_version(latest);
    is_newer_lsfg_version(norm_inst, norm_latest)
}

/// Directory holding `version.json` for an Irori-managed frame-generation tool.
pub fn managed_tool_meta_dir(tool: FrameGenTool, home: &Path) -> PathBuf {
    match tool {
        FrameGenTool::LsfgVk => managed_lsfg_lib_dir(home),
        FrameGenTool::Mako => home.join(".local/lib/mako-render"),
        FrameGenTool::Afmf => home.join(".local/lib/afmf-linux"),
    }
}

/// Read the recorded installed version of an Irori-managed frame-generation tool.
pub fn read_managed_tool_version(tool: FrameGenTool, home: &Path) -> Option<String> {
    if tool == FrameGenTool::LsfgVk {
        return read_managed_lsfg_version(home);
    }
    let path = managed_tool_meta_dir(tool, home).join(VERSION_FILE);
    json_store::read::<ToolInstalledVersion>(&path)
        .ok()
        .flatten()
        .map(|v| normalize_frame_gen_version(&v.version).to_string())
        .filter(|v| !v.is_empty())
}

/// Persist the installed version marker for an Irori-managed frame-generation tool.
pub fn write_managed_tool_version(tool: FrameGenTool, home: &Path, version: &str) -> Result<()> {
    if tool == FrameGenTool::LsfgVk {
        return write_managed_lsfg_version(home, version);
    }
    let dir = managed_tool_meta_dir(tool, home);
    std::fs::create_dir_all(&dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let clean = normalize_frame_gen_version(version);
    let payload = serde_json::to_vec_pretty(&ToolInstalledVersion {
        version: clean.to_string(),
    })?;
    write_atomic(&dir.join(VERSION_FILE), &payload, false)
}

fn manifest_points_to(manifest: &Path, expected_lib: &Path) -> bool {
    if !expected_lib.is_file() {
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
        .is_some_and(|p| Path::new(p) == expected_lib)
}

/// True when `tool` is installed in user scope by Irori under `~/.local`.
pub fn is_managed_tool_installed(tool: FrameGenTool, home: &Path, data_home: &Path) -> bool {
    match tool {
        FrameGenTool::LsfgVk => is_managed_lsfg_installed(home, data_home),
        FrameGenTool::Mako => {
            let launcher = home.join(".local/bin/mako-launch");
            let lib = home.join(".local/lib/libmako-render.so");
            let manifest = data_home
                .join("vulkan/implicit_layer.d")
                .join(tool.manifest_filename());
            launcher.is_file() && manifest_points_to(&manifest, &lib)
        }
        FrameGenTool::Afmf => {
            let lib = home.join(".local/lib/afmf-linux/libafmf-linux.so");
            let manifest = data_home
                .join("vulkan/implicit_layer.d")
                .join(tool.manifest_filename());
            manifest_points_to(&manifest, &lib)
        }
    }
}

fn tool_update_state_path(tool: FrameGenTool) -> PathBuf {
    let name = match tool {
        FrameGenTool::LsfgVk => "lsfg-vk-update.json",
        FrameGenTool::Mako => MAKO_UPDATE_STATE_FILE,
        FrameGenTool::Afmf => AFMF_UPDATE_STATE_FILE,
    };
    Paths::get().state_dir().join(name)
}

/// Load persisted update-check state for `tool`.
pub fn load_tool_update_state(tool: FrameGenTool) -> LsfgUpdateState {
    if tool == FrameGenTool::LsfgVk {
        return load_lsfg_update_state();
    }
    json_store::read(&tool_update_state_path(tool))
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Persist update-check state for `tool`.
pub fn save_tool_update_state(tool: FrameGenTool, state: &LsfgUpdateState) {
    if tool == FrameGenTool::LsfgVk {
        save_lsfg_update_state(state);
        return;
    }
    if let Err(e) = json_store::write(&tool_update_state_path(tool), state) {
        tracing::warn!("saving {} update state: {e:#}", tool.label());
    }
}

/// Record that `version` of `tool` was just installed, clearing any pending update.
pub fn record_tool_installed(tool: FrameGenTool, version: &str) {
    if tool == FrameGenTool::LsfgVk {
        record_lsfg_installed(version);
        return;
    }
    let clean = normalize_frame_gen_version(version).to_string();
    let state = LsfgUpdateState {
        last_checked_at: Some(util::unix_now()),
        latest_version: (!clean.is_empty()).then_some(clean),
        available_update: None,
    };
    save_tool_update_state(tool, &state);
}

/// Stable component update id for `tool` (`"lsfg-vk"`, `"mako"`, `"afmf-linux"`).
pub fn tool_component_id(tool: FrameGenTool) -> &'static str {
    match tool {
        FrameGenTool::LsfgVk => "lsfg-vk",
        FrameGenTool::Mako => "mako",
        FrameGenTool::Afmf => "afmf-linux",
    }
}

/// Official release notes URL for `tool`.
pub fn tool_notes_url(tool: FrameGenTool) -> &'static str {
    match tool {
        FrameGenTool::LsfgVk => LSFG_NOTES_URL,
        FrameGenTool::Mako => MAKO_NOTES_URL,
        FrameGenTool::Afmf => AFMF_NOTES_URL,
    }
}

/// Check whether an Irori-managed installation of `tool` has a newer upstream
/// release. Returns `Ok(None)` with zero network traffic when `tool` is not
/// managed by Irori.
pub async fn check_frame_gen_update(
    tool: FrameGenTool,
    check: CheckKind,
) -> Result<Option<LsfgUpdateInfo>> {
    if tool == FrameGenTool::LsfgVk {
        return check_lsfg_update(check).await;
    }
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return Ok(None);
    }
    let home = current_home();
    let data_home = current_data_home(&home);
    if !is_managed_tool_installed(tool, &home, &data_home) {
        return Ok(None);
    }
    let installed = read_managed_tool_version(tool, &home);
    let now = util::unix_now();
    let mut state = load_tool_update_state(tool);

    let latest = if check == CheckKind::Automatic && !is_lsfg_auto_update_due(&state, now) {
        match state.latest_version.clone() {
            Some(v) => v,
            None => return Ok(None),
        }
    } else {
        let fetched =
            fetch_github_tool_latest_tag(tool, state.latest_version.is_some(), check).await?;
        state.last_checked_at = Some(now);
        match fetched {
            Some(tag) => {
                let norm = normalize_frame_gen_version(&tag).to_string();
                state.latest_version = Some(norm.clone());
                norm
            }
            None => match state.latest_version.clone() {
                Some(v) => v,
                None => {
                    save_tool_update_state(tool, &state);
                    return Ok(None);
                }
            },
        }
    };

    if is_newer_frame_gen_version(installed.as_deref(), &latest) {
        state.available_update = Some(latest.clone());
        save_tool_update_state(tool, &state);
        Ok(Some(LsfgUpdateInfo {
            installed: installed.unwrap_or_else(|| "?".to_string()),
            latest,
            notes_url: tool_notes_url(tool).to_string(),
        }))
    } else {
        state.available_update = None;
        save_tool_update_state(tool, &state);
        Ok(None)
    }
}

/// Fetch the latest release tag for `MAKO` or `AFMF` via `github_releases`.
/// Returns `Ok(None)` when the Atom feed or ETag reports `Unchanged`.
async fn fetch_github_tool_latest_tag(
    tool: FrameGenTool,
    has_cached: bool,
    check: CheckKind,
) -> Result<Option<String>> {
    let (url, cache_key) = match tool {
        FrameGenTool::Mako => (MAKO_RELEASES_URL, "framegen:mako"),
        FrameGenTool::Afmf => (AFMF_RELEASE_URL, "framegen:afmf-linux"),
        FrameGenTool::LsfgVk => return Ok(None),
    };
    match github_releases::fetch_guarded_json(url, cache_key, has_cached, check).await? {
        GuardedFetch::Unchanged => Ok(None),
        GuardedFetch::NotFound => bail!("No {} release was found on GitHub", tool.label()),
        GuardedFetch::Updated(body) => {
            let (tag, _) = match tool {
                FrameGenTool::Mako => {
                    let releases: Vec<GhRelease> = irori_core_io::json_store::from_str(&body)
                        .context("Invalid GitHub releases JSON for MAKO")?;
                    parse_mako_releases(releases)?
                }
                FrameGenTool::Afmf => {
                    let release: GhRelease = irori_core_io::json_store::from_str(&body)
                        .context("Invalid GitHub release JSON for afmf-linux")?;
                    parse_afmf_release(release)?
                }
                FrameGenTool::LsfgVk => return Ok(None),
            };
            Ok(Some(tag))
        }
    }
}

/// Whether `tool` should run a background automatic update check now.
pub fn should_auto_check_tool(tool: FrameGenTool, home: &Path, data_home: &Path, now: u64) -> bool {
    if !is_managed_tool_installed(tool, home, data_home) {
        return false;
    }
    let state = load_tool_update_state(tool);
    state.available_update.is_some()
        || state
            .last_checked_at
            .is_none_or(|at| now.saturating_sub(at) >= LSFG_AUTO_UPDATE_INTERVAL_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_compares_mako_and_afmf_tags() {
        assert_eq!(normalize_frame_gen_version("render-v2.3.1"), "2.3.1");
        assert_eq!(normalize_frame_gen_version("v1.3.1"), "1.3.1");
        assert!(is_newer_frame_gen_version(
            Some("render-v2.3.0"),
            "render-v2.3.1"
        ));
        assert!(!is_newer_frame_gen_version(Some("2.3.1"), "render-v2.3.1"));
        assert!(is_newer_frame_gen_version(Some("v1.3.0"), "v1.3.1"));
        assert!(!is_newer_frame_gen_version(Some("1.3.1"), "v1.3.1"));
        assert!(is_newer_frame_gen_version(None, "1.3.1"));
    }

    #[test]
    fn detects_managed_mako_and_afmf_installs_and_reads_version() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let data = home.join(".local/share");
        let layer_dir = data.join("vulkan/implicit_layer.d");
        std::fs::create_dir_all(&layer_dir).unwrap();

        // Managed MAKO
        let mako_bin = home.join(".local/bin/mako-launch");
        let mako_lib = home.join(".local/lib/libmako-render.so");
        std::fs::create_dir_all(mako_bin.parent().unwrap()).unwrap();
        std::fs::create_dir_all(mako_lib.parent().unwrap()).unwrap();
        std::fs::write(&mako_bin, "#!/bin/sh\n").unwrap();
        std::fs::write(&mako_lib, b"\x7fELF").unwrap();
        let mako_manifest = serde_json::json!({
            "file_format_version": "1.2.1",
            "layer": { "name": "VK_LAYER_MAKO_render", "library_path": mako_lib.to_string_lossy() }
        });
        std::fs::write(
            layer_dir.join("VkLayer_MAKO_render.json"),
            serde_json::to_vec(&mako_manifest).unwrap(),
        )
        .unwrap();
        assert!(is_managed_tool_installed(FrameGenTool::Mako, &home, &data));
        write_managed_tool_version(FrameGenTool::Mako, &home, "render-v2.4.0").unwrap();
        assert_eq!(
            read_managed_tool_version(FrameGenTool::Mako, &home).as_deref(),
            Some("2.4.0")
        );

        // Managed AFMF
        let afmf_lib = home.join(".local/lib/afmf-linux/libafmf-linux.so");
        std::fs::create_dir_all(afmf_lib.parent().unwrap()).unwrap();
        std::fs::write(&afmf_lib, b"\x7fELF").unwrap();
        let afmf_manifest = serde_json::json!({
            "file_format_version": "1.0.0",
            "layer": { "name": "VK_LAYER_AFMF", "library_path": afmf_lib.to_string_lossy() }
        });
        std::fs::write(
            layer_dir.join("afmf-linux.json"),
            serde_json::to_vec(&afmf_manifest).unwrap(),
        )
        .unwrap();
        assert!(is_managed_tool_installed(FrameGenTool::Afmf, &home, &data));
        write_managed_tool_version(FrameGenTool::Afmf, &home, "v1.3.1").unwrap();
        assert_eq!(
            read_managed_tool_version(FrameGenTool::Afmf, &home).as_deref(),
            Some("1.3.1")
        );
    }
}
