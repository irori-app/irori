//! Cached host binary and Vulkan layer probes for Performance Studio.

/// Cached host binary check for `mangohud` on Linux.
pub(crate) fn has_mangohud_bin() -> bool {
    #[cfg(test)]
    {
        cfg!(target_os = "linux")
    }
    #[cfg(not(test))]
    {
        static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *HAS.get_or_init(|| cfg!(target_os = "linux") && which::which("mangohud").is_ok())
    }
}

/// Cached host binary check for `gamescope` on Linux.
pub(crate) fn has_gamescope_bin() -> bool {
    #[cfg(test)]
    {
        cfg!(target_os = "linux")
    }
    #[cfg(not(test))]
    {
        static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *HAS.get_or_init(|| cfg!(target_os = "linux") && which::which("gamescope").is_ok())
    }
}

/// Cached filesystem check for Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer
/// manifest on Linux (zero subprocesses, evaluated once per process).
pub(crate) fn has_mesa_anti_lag_layer() -> bool {
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
    #[cfg(target_os = "linux")]
    {
        use std::path::PathBuf;
        use std::sync::OnceLock;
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
            for dir in dirs {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let lower = name.to_string_lossy().to_ascii_lowercase();
                    if lower.contains("anti_lag") && lower.ends_with(".json") {
                        return true;
                    }
                }
            }
            false
        })
    }
}
