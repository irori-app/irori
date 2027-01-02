//! Lightweight managed-path and version-marker detection for Linux Vulkan
//! frame-generation implicit layers (`lsfg-vk`, `MAKO Renderer`, `afmf-linux`),
//! shared between `irori-runtime` and `irori-framegen` without coupling runtime
//! to the installer crate.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::json_store;

pub const LSFG_VERSION_FILE: &str = "version.json";
pub const LSFG_LIB_64: &str = "liblsfg-vk-layer.so";
pub const LSFG_MANIFEST_64: &str = "VkLayer_LSFGVK_frame_generation.json";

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

    pub fn subdir(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => "lsfg-vk",
            FrameGenTool::Mako => "mako-render",
            FrameGenTool::Afmf => "afmf-linux",
        }
    }

    pub fn lib_filename(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => LSFG_LIB_64,
            FrameGenTool::Mako => "libmako-render.so",
            FrameGenTool::Afmf => "libafmf-linux.so",
        }
    }

    pub fn manifest_filename(self) -> &'static str {
        match self {
            FrameGenTool::LsfgVk => LSFG_MANIFEST_64,
            FrameGenTool::Mako => "VkLayer_MAKO_render.json",
            FrameGenTool::Afmf => "afmf-linux.json",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct InstalledVersionFile {
    version: String,
}

/// Strip leading `v` / `V` prefixes from `lsfg-vk` release tags.
pub fn normalize_lsfg_version(raw: &str) -> &str {
    raw.trim().trim_start_matches(['v', 'V'])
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

/// User-scope directory where Irori installs `lsfg-vk` shared libraries and
/// `version.json`.
pub fn managed_lsfg_lib_dir(home: &Path) -> PathBuf {
    home.join(".local/lib/lsfg-vk")
}

/// Directory holding `version.json` for an Irori-managed frame-generation tool.
pub fn managed_tool_meta_dir(tool: FrameGenTool, home: &Path) -> PathBuf {
    match tool {
        FrameGenTool::LsfgVk => managed_lsfg_lib_dir(home),
        FrameGenTool::Mako => home.join(".local/lib/mako-render"),
        FrameGenTool::Afmf => home.join(".local/lib/afmf-linux"),
    }
}

/// Resolve the active `XDG_DATA_HOME` from an optional environment value.
pub fn resolve_data_home(xdg_data_home: Option<&str>, home: &Path) -> PathBuf {
    xdg_data_home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))
}

/// Read the recorded version of Irori's managed `lsfg-vk` installation, if any.
pub fn read_managed_lsfg_version(home: &Path) -> Option<String> {
    let path = managed_lsfg_lib_dir(home).join(LSFG_VERSION_FILE);
    json_store::read::<InstalledVersionFile>(&path)
        .ok()
        .flatten()
        .map(|v| normalize_lsfg_version(&v.version).to_string())
        .filter(|v| !v.is_empty())
}

/// Read the recorded installed version of an Irori-managed frame-generation tool.
pub fn read_managed_tool_version(tool: FrameGenTool, home: &Path) -> Option<String> {
    if tool == FrameGenTool::LsfgVk {
        return read_managed_lsfg_version(home);
    }
    let path = managed_tool_meta_dir(tool, home).join(LSFG_VERSION_FILE);
    json_store::read::<InstalledVersionFile>(&path)
        .ok()
        .flatten()
        .map(|v| normalize_frame_gen_version(&v.version).to_string())
        .filter(|v| !v.is_empty())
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

/// True when Irori's managed user-scope `lsfg-vk` layer is installed on disk
/// and referenced by the active user manifest.
pub fn is_managed_lsfg_manifest(manifest: &Path, home: &Path) -> bool {
    let managed_lib = managed_lsfg_lib_dir(home).join(LSFG_LIB_64);
    manifest_points_to(manifest, &managed_lib)
}

/// True when Irori's managed user-scope `lsfg-vk` layer is installed under `data_home`.
pub fn is_managed_lsfg_installed(home: &Path, data_home: &Path) -> bool {
    let manifest = data_home
        .join("vulkan/implicit_layer.d")
        .join(LSFG_MANIFEST_64);
    is_managed_lsfg_manifest(&manifest, home)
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
