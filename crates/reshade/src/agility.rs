//! DirectX 12 Agility SDK detection and proxy DLL safety checks.
//!
//! Games shipping Microsoft's DirectX 12 Agility SDK (`D3D12/D3D12Core.dll` or
//! `D3D12Core.dll`, and/or exporting `D3D12SDKVersion` / `D3D12SDKPath`) can
//! freeze or crash when OptiScaler is installed as `d3d12.dll` because the
//! proxy interferes with Agility SDK version negotiation.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::journal::DISABLED_SUFFIX;
use crate::optiscaler::ProxyDll;
use crate::pe::{self, Machine};

/// Result of inspecting a game's target directory and executable for the
/// DirectX 12 Agility SDK.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgilitySdkInfo {
    /// True when `D3D12Core.dll` was found or the executable exports Agility
    /// SDK symbols (`D3D12SDKVersion` / `D3D12SDKPath`).
    pub detected: bool,
    /// Path to the detected `D3D12Core.dll`, when present on disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core_dll: Option<PathBuf>,
    /// File version extracted from `D3D12Core.dll`'s PE version resource.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk_version: Option<String>,
    /// True when the game executable exports `D3D12SDKVersion` or `D3D12SDKPath`.
    pub exe_exports_sdk: bool,
}

fn inside(canonical_root: &Path, path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path)
        .ok()
        .filter(|p| p.starts_with(canonical_root))
}

fn find_child_ci(dir: &Path, expected_lower: &str, canonical: &str) -> Option<PathBuf> {
    let direct = dir.join(canonical);
    if std::fs::symlink_metadata(&direct).is_ok() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(expected_lower))
        {
            return Some(entry.path());
        }
    }
    None
}

fn find_d3d12_core(canonical_root: &Path, target_dir: &Path) -> Option<PathBuf> {
    if let Some(d3d12_dir) = find_child_ci(target_dir, "d3d12", "D3D12")
        && let Some(canon_dir) = inside(canonical_root, &d3d12_dir).filter(|p| p.is_dir())
        && let Some(core) = find_child_ci(&canon_dir, "d3d12core.dll", "D3D12Core.dll")
        && let Some(canon_core) = inside(canonical_root, &core).filter(|p| p.is_file())
    {
        return Some(canon_core);
    }
    if let Some(core) = find_child_ci(target_dir, "d3d12core.dll", "D3D12Core.dll")
        && let Some(canon_core) = inside(canonical_root, &core).filter(|p| p.is_file())
    {
        return Some(canon_core);
    }
    None
}

/// Detect whether the game at `game_root` (running `exe` in `target_dir`) uses
/// the DirectX 12 Agility SDK. Blocking, bounded, and strictly local.
pub fn detect_agility_sdk(game_root: &Path, exe: &Path, target_dir: &Path) -> AgilitySdkInfo {
    let canonical_root =
        std::fs::canonicalize(game_root).unwrap_or_else(|_| game_root.to_path_buf());
    let core_dll = find_d3d12_core(&canonical_root, target_dir).filter(|path| {
        pe::read_file(path)
            .map(|info| info.machine == Machine::X64 && info.is_dll)
            .unwrap_or(false)
    });
    let sdk_version = core_dll
        .as_deref()
        .and_then(pe::read_file_version)
        .map(|v| v.to_string());
    let exe_exports_sdk =
        !pe::has_named_exports(exe, &["D3D12SDKVersion", "D3D12SDKPath"]).is_empty();
    AgilitySdkInfo {
        detected: core_dll.is_some() || exe_exports_sdk,
        core_dll,
        sdk_version,
        exe_exports_sdk,
    }
}

/// Whether `proxy` conflicts with a detected DX12 Agility SDK installation.
pub fn agility_proxy_conflict(agility: &AgilitySdkInfo, proxy: ProxyDll) -> bool {
    agility.detected && proxy == ProxyDll::D3d12
}

/// Recommend a non-`d3d12.dll` proxy DLL for `target_dir`, preferring `dxgi.dll`
/// when unoccupied, else `version.dll`, else `winmm.dll`.
pub fn recommended_safe_proxy(target_dir: &Path) -> ProxyDll {
    let is_free = |proxy: ProxyDll| {
        let name = proxy.file_name();
        let active = target_dir.join(name);
        let disabled = target_dir.join(format!("{name}{DISABLED_SUFFIX}"));
        std::fs::symlink_metadata(&active).is_err() && std::fs::symlink_metadata(&disabled).is_err()
    };
    for candidate in [ProxyDll::Dxgi, ProxyDll::Version, ProxyDll::Winmm] {
        if is_free(candidate) {
            return candidate;
        }
    }
    ProxyDll::Version
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::tests::build_pe_ex;

    fn write_file(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn detects_d3d12_subdir_core_dll_and_version() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Game.exe");
        let core = dir.path().join("D3D12/D3D12Core.dll");
        write_file(
            &exe,
            &build_pe_ex(0x8664, false, &["d3d12.dll"], &[], None, &[]),
        );
        write_file(
            &core,
            &build_pe_ex(
                0x8664,
                true,
                &["kernel32.dll"],
                &[],
                Some((1, 614, 1, 0)),
                &[],
            ),
        );

        let info = detect_agility_sdk(dir.path(), &exe, dir.path());
        assert!(info.detected);
        assert!(!info.exe_exports_sdk);
        assert_eq!(info.sdk_version.as_deref(), Some("1.614.1.0"));
        assert!(agility_proxy_conflict(&info, ProxyDll::D3d12));
        assert!(!agility_proxy_conflict(&info, ProxyDll::Dxgi));
        assert!(!agility_proxy_conflict(&info, ProxyDll::Version));
    }

    #[test]
    fn detects_lowercase_root_core_dll_and_exe_exports() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Game.exe");
        write_file(
            &exe,
            &build_pe_ex(
                0x8664,
                false,
                &["d3d12.dll"],
                &[],
                None,
                &["D3D12SDKVersion", "D3D12SDKPath"],
            ),
        );

        let exports_only = detect_agility_sdk(dir.path(), &exe, dir.path());
        assert!(exports_only.detected);
        assert!(exports_only.exe_exports_sdk);
        assert!(exports_only.core_dll.is_none());

        let core = dir.path().join("d3d12core.dll");
        write_file(
            &core,
            &build_pe_ex(0x8664, true, &[], &[], Some((1, 615, 0, 0)), &[]),
        );
        let both = detect_agility_sdk(dir.path(), &exe, dir.path());
        assert!(both.detected);
        assert_eq!(both.sdk_version.as_deref(), Some("1.615.0.0"));
    }

    #[test]
    fn safe_proxy_skips_occupied_slots() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(recommended_safe_proxy(dir.path()), ProxyDll::Dxgi);
        std::fs::write(dir.path().join("dxgi.dll"), b"reshade").unwrap();
        assert_eq!(recommended_safe_proxy(dir.path()), ProxyDll::Version);
        std::fs::write(dir.path().join("version.dll.irori-disabled"), b"mod").unwrap();
        assert_eq!(recommended_safe_proxy(dir.path()), ProxyDll::Winmm);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_core_dll_outside_game_root() {
        use std::os::unix::fs::symlink;

        let game = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let ext_core = outside.path().join("D3D12Core.dll");
        write_file(
            &ext_core,
            &build_pe_ex(0x8664, true, &[], &[], Some((1, 614, 0, 0)), &[]),
        );
        let exe = game.path().join("Game.exe");
        write_file(
            &exe,
            &build_pe_ex(0x8664, false, &["d3d12.dll"], &[], None, &[]),
        );
        std::fs::create_dir_all(game.path().join("D3D12")).unwrap();
        symlink(&ext_core, game.path().join("D3D12/D3D12Core.dll")).unwrap();

        let info = detect_agility_sdk(game.path(), &exe, game.path());
        assert!(!info.detected);
        assert!(info.core_dll.is_none());
    }
}
