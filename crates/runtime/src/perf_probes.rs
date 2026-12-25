//! Cached host binary and Vulkan layer probes shared by Desktop settings,
//! Steam Launch Options composition, and Big Picture Performance Studio.

use std::sync::OnceLock;

/// Cached host binary check for `mangohud` on Linux.
pub fn has_mangohud_bin() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| cfg!(target_os = "linux") && which::which("mangohud").is_ok())
}

static HOST_GAMESCOPE: OnceLock<bool> = OnceLock::new();

pub(crate) fn record_gamescope_bin(found: bool) {
    HOST_GAMESCOPE.get_or_init(|| found);
}

#[cfg(any(target_os = "linux", test))]
fn has_command_v_path(stdout: &str) -> bool {
    stdout
        .lines()
        .map(str::trim)
        .any(|line| line.starts_with('/'))
}

/// Cached host binary check for `gamescope` on Linux (including host
/// `gamescope` via `flatpak-spawn --host` when running inside a Flatpak with
/// host-spawn access).
pub fn has_gamescope_bin() -> bool {
    static LOCAL: OnceLock<bool> = OnceLock::new();
    let local =
        *LOCAL.get_or_init(|| cfg!(target_os = "linux") && which::which("gamescope").is_ok());
    if local || !cfg!(target_os = "linux") || !irori_core::host::is_flatpak() {
        return local;
    }
    *HOST_GAMESCOPE.get_or_init(|| {
        std::process::Command::new("flatpak-spawn")
            .args([
                "--host",
                "sh",
                "-c",
                r#"command -v "$1""#,
                "sh",
                "gamescope",
            ])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .is_some_and(|out| has_command_v_path(&String::from_utf8_lossy(&out.stdout)))
    })
}

/// Async probe for `gamescope` availability on Linux, matching
/// [`crate::wrappers::find_gamescope`].
pub async fn has_gamescope_bin_async() -> bool {
    cfg!(target_os = "linux") && crate::wrappers::find_gamescope().await.is_some()
}

/// Cached host binary check for Feral GameMode's `gamemoderun` on Linux.
pub fn cached_has_gamemode_bin() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(crate::has_gamemode_bin)
}

/// Cached filesystem check for Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer
/// manifest on Linux (zero subprocesses, evaluated once per process).
pub fn has_mesa_anti_lag_layer() -> bool {
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
    #[cfg(target_os = "linux")]
    {
        use std::path::PathBuf;

        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(|| {
            let mut dirs = vec![
                PathBuf::from("/usr/share/vulkan/implicit_layer.d"),
                PathBuf::from("/usr/share/vulkan/explicit_layer.d"),
                PathBuf::from("/etc/vulkan/implicit_layer.d"),
                PathBuf::from("/etc/vulkan/explicit_layer.d"),
                PathBuf::from("/usr/local/share/vulkan/implicit_layer.d"),
                PathBuf::from("/usr/local/share/vulkan/explicit_layer.d"),
                PathBuf::from("/run/host/usr/share/vulkan/implicit_layer.d"),
            ];
            if let Some(home) = std::env::var_os("HOME") {
                let h = PathBuf::from(home);
                dirs.push(h.join(".local/share/vulkan/implicit_layer.d"));
                dirs.push(h.join(".local/share/vulkan/explicit_layer.d"));
            }
            dirs.iter().any(|dir| dir_contains_anti_lag_manifest(dir))
        })
    }
}

#[cfg(any(target_os = "linux", test))]
fn dir_contains_anti_lag_manifest(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let lower = name.to_string_lossy().to_ascii_lowercase();
        if lower.contains("anti_lag") && lower.ends_with(".json") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_contains_anti_lag_manifest_matches_json_only() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert!(!dir_contains_anti_lag_manifest(tmp.path()));

        std::fs::write(tmp.path().join("VkLayer_MESA_anti_lag.txt"), "{}").expect("write txt");
        assert!(!dir_contains_anti_lag_manifest(tmp.path()));

        std::fs::write(tmp.path().join("VkLayer_MESA_anti_lag.json"), "{}").expect("write json");
        assert!(dir_contains_anti_lag_manifest(tmp.path()));
    }

    #[test]
    fn probe_calls_are_idempotent() {
        assert_eq!(has_mangohud_bin(), has_mangohud_bin());
        assert_eq!(has_gamescope_bin(), has_gamescope_bin());
        assert_eq!(cached_has_gamemode_bin(), cached_has_gamemode_bin());
        assert_eq!(has_mesa_anti_lag_layer(), has_mesa_anti_lag_layer());
    }

    #[test]
    fn command_v_path_requires_absolute_executable_path() {
        assert!(has_command_v_path("/usr/bin/gamescope\n"));
        assert!(has_command_v_path("  /usr/local/bin/gamescope \n"));
        assert!(!has_command_v_path(""));
        assert!(!has_command_v_path("gamescope\n"));
    }
}
