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
use irori_core::controller_prefs::clamp_dsu_port;
use irori_core::json_store;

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

fn update_ini_file(path: &Path, section: &str, pairs: &[(&str, String)]) -> Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let updated = set_ini(&existing, section, pairs);
    write_text_atomic(path, &updated)
}

/// Extract an existing INI value for `(section, key)` (case-sensitive key, trimmed).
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
            && k.trim() == target_key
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

/// Configure one supported emulator installation for Irori's loopback DSU server.
pub fn configure_engine(
    engine: &str,
    install: &Installation,
    port: u16,
    roots: &Roots,
) -> Result<Option<DsuConfigOutcome>> {
    let port = clamp_dsu_port(port);
    let port_str = port.to_string();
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
            update_ini_file(
                &path,
                "Controls",
                &[
                    ("udp_input_address\\default", "false".to_owned()),
                    ("udp_input_address", DSU_HOST.to_owned()),
                    ("udp_input_port\\default", "false".to_owned()),
                    ("udp_input_port", port_str),
                ],
            )?;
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
            "[Controls]\nprofile = 2\nudp_input_address\\default = true\nudp_input_port\\default = true\n",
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
        assert!(azahar_txt.contains("profile = 2"));
        assert!(azahar_txt.contains("udp_input_address\\default = false"));
        assert!(azahar_txt.contains("udp_input_address = 127.0.0.1"));
        assert!(azahar_txt.contains("udp_input_port\\default = false"));
        assert!(azahar_txt.contains("udp_input_port = 26765"));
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
}
