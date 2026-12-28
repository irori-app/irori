//! Non-destructive opt-in DSU/cemuhook motion client configuration for
//! installed emulators (`dolphin`, `azahar`).
//!
//! Points each installed emulator strictly at Irori's loopback DSU UDP server
//! (`127.0.0.1:<port>`) while preserving all unrelated emulator settings.
//! Emulators whose DSU client settings are per-controller XML profiles
//! (`cemu`) or that do not ship a DSU client (`pcsx2`, `rpcs3`) are left
//! untouched so Irori never writes unsupported config keys.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core_io::json_store;
use irori_settings_schema::controller_prefs::clamp_dsu_port;

use crate::cheevos::{Roots, set_ini};
use crate::discovery::{Installation, Origin};
use crate::host::Os;

/// Loopback host advertised to emulators (never bound to a non-loopback address).
pub const DSU_HOST: &str = "127.0.0.1";

/// Engines supported by one-click DSU motion auto-configuration.
pub const SUPPORTED: [&str; 2] = ["dolphin", "azahar"];

/// One emulator whose motion config was updated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DsuConfigOutcome {
    pub engine: String,
    pub path: PathBuf,
}

fn isolated_home(engine: &str, install: &Installation, roots: &Roots) -> Option<PathBuf> {
    if install.origin != Origin::Managed {
        return None;
    }
    let manifest = crate::engine(engine)?;
    crate::portable::active_layout(&manifest, roots.os)?;
    Some(roots.engine_home(engine))
}

fn portable_dir(install: &Installation, roots: &Roots) -> Option<PathBuf> {
    if install.origin == Origin::ExternalPortable {
        return install.dir.clone();
    }
    (roots.os == Os::Windows && install.origin == Origin::Managed)
        .then(|| install.dir.clone())
        .flatten()
}

fn flatpak_config(roots: &Roots, app: &str) -> PathBuf {
    roots.home.join(".var/app").join(app).join("config")
}

fn dolphin_dsu_ini(install: &Installation, roots: &Roots) -> PathBuf {
    let dir = if let Some(dir) = isolated_home("dolphin", install, roots) {
        dir.join("Config")
    } else if let Some(dir) = portable_dir(install, roots) {
        dir.join("User").join("Config")
    } else {
        match (roots.os, install.origin) {
            (Os::Linux, Origin::Flatpak) => {
                flatpak_config(roots, "org.DolphinEmu.dolphin-emu").join("dolphin-emu")
            }
            (Os::Linux, _) => roots.xdg_config.join("dolphin-emu"),
            (Os::Macos, _) => roots
                .home
                .join("Library/Application Support/Dolphin/Config"),
            (Os::Windows, _) => roots.documents.join("Dolphin Emulator").join("Config"),
        }
    };
    dir.join("DSUClient.ini")
}

fn azahar_qt_config(install: &Installation, roots: &Roots) -> PathBuf {
    let dir = if let Some(dir) = isolated_home("azahar", install, roots) {
        dir.join("user").join("config")
    } else if let Some(dir) = portable_dir(install, roots) {
        dir.join("user").join("config")
    } else {
        match (roots.os, install.origin) {
            (Os::Linux, Origin::Flatpak) => {
                flatpak_config(roots, "org.azahar_emu.Azahar").join("azahar-emu")
            }
            (Os::Linux, _) => roots.xdg_config.join("azahar-emu"),
            (Os::Macos, _) => roots.home.join("Library/Application Support/Azahar/config"),
            (Os::Windows, _) => roots.home.join("AppData/Roaming/Azahar/config"),
        }
    };
    dir.join("qt-config.ini")
}

fn write_text_atomic(path: &Path, body: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    json_store::write_bytes(path, body.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

/// Extract an existing INI value for `(section, key)` (ASCII case-insensitive key, trimmed).
fn read_ini_value(ini: &str, target_section: &str, target_key: &str) -> Option<String> {
    let mut in_section = false;
    for raw_line in ini.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_section = sec.trim() == target_section;
            continue;
        }
        if in_section
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case(target_key)
        {
            return Some(v.trim().to_owned());
        }
    }
    None
}

/// Merge Irori's `127.0.0.1:<port>` server into Dolphin's `DSUClient.ini`
/// `[Server]` (`Enabled = True`, `Entries = Name:IP:Port;`) without removing
/// unrelated user entries or duplicating Irori's entry when the port changes.
pub fn update_dolphin_dsu_ini(existing: &str, port: u16) -> String {
    let irori_entry = format!("Irori DSU:{DSU_HOST}:{port}");
    let mut entries: Vec<String> = read_ini_value(existing, "Server", "Entries")
        .unwrap_or_default()
        .split(';')
        .map(str::trim)
        .filter(|e| !e.is_empty() && !e.starts_with("Irori DSU:"))
        .map(str::to_owned)
        .collect();
    entries.push(irori_entry);
    let mut joined = entries.join(";");
    joined.push(';');
    set_ini(
        existing,
        "Server",
        &[("Enabled", "True".to_owned()), ("Entries", joined)],
    )
}

/// Update Azahar's Qt `QSettings` `qt-config.ini` `[Controls]` section to point
/// the active input profile at Irori's loopback DSU server and select the
/// `cemuhookudp` motion provider.
///
/// Azahar stores input profiles in a 1-based `QSettings` array (`profiles\size`,
/// `profiles\1\...`, `profiles\2\...`) indexed by 0-based `profile` (or `0`
/// when `profile\default = true`). When no profiles exist yet (`profiles\size`
/// absent or `0`), Azahar migrates top-level `[Controls]` keys into profile 0
/// on first launch.
pub fn update_azahar_qt_config(existing: &str, port: u16) -> String {
    let port_str = port.to_string();
    let profile_count = read_ini_value(existing, "Controls", "profiles\\size")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let prefix = if profile_count > 0 {
        let profile_uses_default = read_ini_value(existing, "Controls", "profile\\default")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let active_zero_based = if profile_uses_default {
            0
        } else {
            read_ini_value(existing, "Controls", "profile")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                .min(profile_count - 1)
        };
        format!("profiles\\{}\\", active_zero_based + 1)
    } else {
        String::new()
    };

    let addr_default = format!("{prefix}udp_input_address\\default");
    let addr = format!("{prefix}udp_input_address");
    let port_default = format!("{prefix}udp_input_port\\default");
    let port_key = format!("{prefix}udp_input_port");
    let motion_default = format!("{prefix}motion_device\\default");
    let motion = format!("{prefix}motion_device");
    set_ini(
        existing,
        "Controls",
        &[
            (addr_default.as_str(), "false".to_owned()),
            (addr.as_str(), DSU_HOST.to_owned()),
            (port_default.as_str(), "false".to_owned()),
            (port_key.as_str(), port_str),
            (motion_default.as_str(), "false".to_owned()),
            (motion.as_str(), "engine:cemuhookudp".to_owned()),
        ],
    )
}

/// Configure one supported emulator installation for Irori's loopback DSU server.
pub fn configure_engine(
    engine: &str,
    install: &Installation,
    port: u16,
    roots: &Roots,
) -> Result<Option<DsuConfigOutcome>> {
    let port = clamp_dsu_port(port);
    match engine {
        "dolphin" => {
            let path = dolphin_dsu_ini(install, roots);
            let existing = std::fs::read_to_string(&path).unwrap_or_default();
            let updated = update_dolphin_dsu_ini(&existing, port);
            write_text_atomic(&path, &updated)?;
            Ok(Some(DsuConfigOutcome {
                engine: "Dolphin".to_owned(),
                path,
            }))
        }
        "azahar" => {
            let path = azahar_qt_config(install, roots);
            let existing = std::fs::read_to_string(&path).unwrap_or_default();
            let updated = update_azahar_qt_config(&existing, port);
            write_text_atomic(&path, &updated)?;
            Ok(Some(DsuConfigOutcome {
                engine: "Azahar".to_owned(),
                path,
            }))
        }
        _ => Ok(None),
    }
}

/// Configure all installed supported emulators and return each result.
pub fn configure_installed(
    installs: &[(String, Installation)],
    port: u16,
    roots: &Roots,
) -> Vec<Result<DsuConfigOutcome>> {
    let mut out = Vec::new();
    for (id, install) in installs {
        if !SUPPORTED.contains(&id.as_str()) {
            continue;
        }
        match configure_engine(id, install, port, roots) {
            Ok(Some(outcome)) => out.push(Ok(outcome)),
            Ok(None) => {}
            Err(err) => out.push(Err(err)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_roots(tmp: &Path) -> Roots {
        Roots {
            os: Os::Linux,
            home: tmp.join("home"),
            xdg_config: tmp.join("config"),
            documents: tmp.join("docs"),
            retroarch_home: tmp.join("ra"),
            engine_homes: tmp.join("engine_homes"),
        }
    }

    fn system_install(id: &str) -> Installation {
        Installation {
            engine: id.to_owned(),
            origin: Origin::System,
            version: None,
            program: PathBuf::from(format!("/usr/bin/{id}")),
            flatpak: None,
            dir: None,
            size: 0,
        }
    }

    #[test]
    fn configures_supported_emulators_non_destructively_in_temp_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());

        // Pre-populate existing user settings to guarantee nothing unrelated is clobbered.
        let dolphin_path = roots.xdg_config.join("dolphin-emu/DSUClient.ini");
        std::fs::create_dir_all(dolphin_path.parent().unwrap()).unwrap();
        std::fs::write(
            &dolphin_path,
            "[General]\nCustomFlag = True\n[Server]\nEntries = Phone:192.168.1.50:26760;\n",
        )
        .unwrap();

        let azahar_path = roots.xdg_config.join("azahar-emu/qt-config.ini");
        std::fs::create_dir_all(azahar_path.parent().unwrap()).unwrap();
        std::fs::write(
            &azahar_path,
            concat!(
                "[Controls]\n",
                "profile\\default=false\n",
                "profile=2\n",
                "profiles\\size=3\n",
                "profiles\\1\\udp_input_port\\default=true\n",
                "profiles\\1\\udp_input_port=26760\n",
                "profiles\\3\\udp_input_address\\default=true\n",
                "profiles\\3\\udp_input_address=127.0.0.1\n",
                "profiles\\3\\udp_input_port\\default=true\n",
                "profiles\\3\\udp_input_port=26760\n",
                "profiles\\3\\motion_device\\default=true\n",
                "profiles\\3\\motion_device=\"engine:motion_emu,update_period:100,sensitivity:0.01,tilt_clamp:90.0\"\n",
            ),
        )
        .unwrap();

        let installs: Vec<_> = SUPPORTED
            .iter()
            .map(|&id| (id.to_owned(), system_install(id)))
            .collect();
        let results = configure_installed(&installs, 26765, &roots);
        assert_eq!(results.len(), 2);
        for r in &results {
            assert!(r.is_ok(), "unexpected error: {r:?}");
        }

        let dolphin_txt = std::fs::read_to_string(&dolphin_path).unwrap();
        assert!(dolphin_txt.contains("CustomFlag = True"));
        assert!(dolphin_txt.contains("[Server]"));
        assert!(dolphin_txt.contains("Enabled = True"));
        assert!(
            dolphin_txt.contains("Entries = Phone:192.168.1.50:26760;Irori DSU:127.0.0.1:26765;")
        );
        // Re-running with a different port updates Irori's entry in place without duplicating it.
        let dolphin_updated = update_dolphin_dsu_ini(&dolphin_txt, 26770);
        assert_eq!(dolphin_updated.matches("Irori DSU:").count(), 1);
        assert!(
            dolphin_updated
                .contains("Entries = Phone:192.168.1.50:26760;Irori DSU:127.0.0.1:26770;")
        );

        let azahar_txt = std::fs::read_to_string(&azahar_path).unwrap();
        assert!(azahar_txt.contains("profile=2"));
        assert!(azahar_txt.contains("profiles\\size=3"));
        // Unselected profile 1 stays untouched.
        assert!(azahar_txt.contains("profiles\\1\\udp_input_port=26760"));
        // Active profile 2 (1-based index 3) is updated in place without duplicating keys.
        assert_eq!(
            azahar_txt.matches("profiles\\3\\udp_input_port =").count(),
            1
        );
        assert!(azahar_txt.contains("profiles\\3\\udp_input_address\\default = false"));
        assert!(azahar_txt.contains("profiles\\3\\udp_input_address = 127.0.0.1"));
        assert!(azahar_txt.contains("profiles\\3\\udp_input_port\\default = false"));
        assert!(azahar_txt.contains("profiles\\3\\udp_input_port = 26765"));
        assert!(azahar_txt.contains("profiles\\3\\motion_device\\default = false"));
        assert!(azahar_txt.contains("profiles\\3\\motion_device = engine:cemuhookudp"));
        // Must not pollute [Controls] with ignored top-level keys when profiles\size >= 1.
        assert!(!azahar_txt.contains("\nudp_input_address"));
        assert!(!azahar_txt.contains("\nudp_input_port"));
        assert!(!azahar_txt.contains("enable_udp_controller"));

        // Emulators without flat global DSU config files must not receive unsupported keys.
        for unsupported in ["cemu", "pcsx2", "rpcs3"] {
            assert_eq!(
                configure_engine(unsupported, &system_install(unsupported), 26765, &roots).unwrap(),
                None
            );
        }
        assert!(!roots.xdg_config.join("Cemu/settings.xml").exists());
        assert!(!roots.xdg_config.join("PCSX2/inis/PCSX2.ini").exists());
        assert!(
            !roots
                .xdg_config
                .join("rpcs3/pad_profiles/irori_dsu.yml")
                .exists()
        );
    }

    #[test]
    fn azahar_config_respects_default_profile_flag_clamping_and_fresh_configs() {
        // When `profile\default = true`, Azahar ignores `profile` and uses index 0 (`profiles\1`).
        let with_default_flag = concat!(
            "[Controls]\n",
            "profile\\default = true\n",
            "profile = 2\n",
            "profiles\\size = 3\n",
        );
        let updated_default = update_azahar_qt_config(with_default_flag, 26765);
        assert!(updated_default.contains("profiles\\1\\udp_input_port = 26765"));
        assert!(updated_default.contains("profiles\\1\\motion_device = engine:cemuhookudp"));
        assert!(!updated_default.contains("profiles\\3\\"));

        // Out-of-range profile index clamps to `profiles\size`.
        let out_of_range = "[Controls]\nprofile = 9\nprofiles\\size = 2\n";
        let updated_clamped = update_azahar_qt_config(out_of_range, 26766);
        assert!(updated_clamped.contains("profiles\\2\\udp_input_port = 26766"));
        assert!(updated_clamped.contains("profiles\\2\\motion_device = engine:cemuhookudp"));

        // Fresh/empty config without `profiles\size` writes top-level keys migrated on first boot.
        let fresh = update_azahar_qt_config("", 26767);
        assert!(fresh.contains("[Controls]"));
        assert!(fresh.contains("udp_input_address\\default = false"));
        assert!(fresh.contains("udp_input_address = 127.0.0.1"));
        assert!(fresh.contains("udp_input_port\\default = false"));
        assert!(fresh.contains("udp_input_port = 26767"));
        assert!(fresh.contains("motion_device\\default = false"));
        assert!(fresh.contains("motion_device = engine:cemuhookudp"));
    }
}
