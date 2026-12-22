//! Non-destructive opt-in DSU/cemuhook motion client configuration for
//! installed emulators (`dolphin`, `cemu`, `azahar`, `pcsx2`, `rpcs3`).
//!
//! Points each installed emulator strictly at Irori's loopback DSU UDP server
//! (`127.0.0.1:<port>`) while preserving all unrelated emulator settings.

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
pub const SUPPORTED: [&str; 5] = ["dolphin", "cemu", "azahar", "pcsx2", "rpcs3"];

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

fn cemu_settings_xml(install: &Installation, roots: &Roots) -> PathBuf {
    let dir = if let Some(dir) = isolated_home("cemu", install, roots) {
        dir
    } else if let Some(dir) = portable_dir(install, roots) {
        dir
    } else {
        match (roots.os, install.origin) {
            (Os::Linux, Origin::Flatpak) => flatpak_config(roots, "info.cemu.Cemu").join("Cemu"),
            (Os::Linux, _) => roots.xdg_config.join("Cemu"),
            (Os::Macos, _) => roots.home.join("Library/Application Support/Cemu"),
            (Os::Windows, _) => roots.home.join("AppData/Roaming/Cemu"),
        }
    };
    dir.join("settings.xml")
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

fn pcsx2_ini(install: &Installation, roots: &Roots) -> PathBuf {
    let root = if let Some(dir) = isolated_home("pcsx2", install, roots) {
        dir
    } else if let Some(dir) = portable_dir(install, roots) {
        dir
    } else {
        match (roots.os, install.origin) {
            (Os::Linux, Origin::Flatpak) => flatpak_config(roots, "net.pcsx2.PCSX2").join("PCSX2"),
            (Os::Linux, _) => roots.xdg_config.join("PCSX2"),
            (Os::Macos, _) => roots.home.join("Library/Application Support/PCSX2"),
            (Os::Windows, _) => roots.documents.join("PCSX2"),
        }
    };
    root.join("inis").join("PCSX2.ini")
}

fn rpcs3_dsu_profile(install: &Installation, roots: &Roots) -> PathBuf {
    let dir = if let Some(dir) = isolated_home("rpcs3", install, roots) {
        dir.join("config")
    } else if let Some(dir) = portable_dir(install, roots) {
        dir.join("config")
    } else {
        match (roots.os, install.origin) {
            (Os::Linux, Origin::Flatpak) => flatpak_config(roots, "net.rpcs3.RPCS3").join("rpcs3"),
            (Os::Linux, _) => roots.xdg_config.join("rpcs3"),
            (Os::Macos, _) => roots.home.join("Library/Application Support/rpcs3"),
            (Os::Windows, _) => roots.home.join("AppData/Roaming/rpcs3"),
        }
    };
    dir.join("pad_profiles").join("irori_dsu.yml")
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

/// Non-destructively insert or update a `<DSUClient>` block inside Cemu's `settings.xml`.
pub fn update_cemu_xml(xml: &str, port: u16) -> String {
    let block = format!(
        "    <DSUClient>\n        <ip>{DSU_HOST}</ip>\n        <port>{port}</port>\n    </DSUClient>"
    );
    if let Some(start) = xml.find("<DSUClient>")
        && let Some(end_rel) = xml.get(start..).and_then(|s| s.find("</DSUClient>"))
    {
        let end = start + end_rel + "</DSUClient>".len();
        let line_start = xml
            .get(..start)
            .and_then(|s| s.rfind('\n').map(|i| i + 1))
            .unwrap_or(0);
        let mut out = String::with_capacity(xml.len() + block.len());
        if let Some(prefix) = xml.get(..line_start) {
            out.push_str(prefix);
        }
        out.push_str(&block);
        if let Some(suffix) = xml.get(end..) {
            out.push_str(suffix);
        }
        return out;
    }
    if let Some(close) = xml.rfind("</content>") {
        let mut out = String::with_capacity(xml.len() + block.len() + 2);
        if let Some(prefix) = xml.get(..close) {
            out.push_str(prefix);
            if !prefix.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str(&block);
        out.push('\n');
        if let Some(suffix) = xml.get(close..) {
            out.push_str(suffix);
        }
        return out;
    }
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<content>\n{block}\n</content>\n")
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
            update_ini_file(
                &path,
                "Servers",
                &[
                    ("Server0/Description", "Irori DSU".to_owned()),
                    ("Server0/IP", DSU_HOST.to_owned()),
                    ("Server0/Port", port_str),
                ],
            )?;
            Ok(Some(DsuConfigOutcome {
                engine: "Dolphin".to_owned(),
                path,
            }))
        }
        "cemu" => {
            let path = cemu_settings_xml(install, roots);
            let existing = std::fs::read_to_string(&path).unwrap_or_default();
            let updated = update_cemu_xml(&existing, port);
            write_text_atomic(&path, &updated)?;
            Ok(Some(DsuConfigOutcome {
                engine: "Cemu".to_owned(),
                path,
            }))
        }
        "azahar" => {
            let path = azahar_qt_config(install, roots);
            update_ini_file(
                &path,
                "Controls",
                &[
                    ("enable_udp_controller", "true".to_owned()),
                    ("udp_input_address", DSU_HOST.to_owned()),
                    ("udp_input_port", port_str),
                ],
            )?;
            Ok(Some(DsuConfigOutcome {
                engine: "Azahar".to_owned(),
                path,
            }))
        }
        "pcsx2" => {
            let path = pcsx2_ini(install, roots);
            update_ini_file(
                &path,
                "InputSources",
                &[
                    ("SDL", "true".to_owned()),
                    ("DSU", "true".to_owned()),
                    ("DsuServerHost", DSU_HOST.to_owned()),
                    ("DsuServerPort", port_str),
                ],
            )?;
            Ok(Some(DsuConfigOutcome {
                engine: "PCSX2".to_owned(),
                path,
            }))
        }
        "rpcs3" => {
            let path = rpcs3_dsu_profile(install, roots);
            let body = format!(
                "# Generated by Irori DSU motion setup (non-destructive profile)\nDSU Server Host: {DSU_HOST}\nDSU Server Port: {port}\n"
            );
            write_text_atomic(&path, &body)?;
            Ok(Some(DsuConfigOutcome {
                engine: "RPCS3".to_owned(),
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
    fn configures_all_five_emulators_non_destructively_in_temp_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());

        // Pre-populate existing user settings to guarantee nothing unrelated is clobbered.
        let dolphin_path = roots.xdg_config.join("dolphin-emu/DSUClient.ini");
        std::fs::create_dir_all(dolphin_path.parent().unwrap()).unwrap();
        std::fs::write(&dolphin_path, "[General]\nCustomFlag = True\n").unwrap();

        let cemu_path = roots.xdg_config.join("Cemu/settings.xml");
        std::fs::create_dir_all(cemu_path.parent().unwrap()).unwrap();
        std::fs::write(
            &cemu_path,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<content>\n    <check_update>false</check_update>\n</content>\n",
        )
        .unwrap();

        let azahar_path = roots.xdg_config.join("azahar-emu/qt-config.ini");
        std::fs::create_dir_all(azahar_path.parent().unwrap()).unwrap();
        std::fs::write(&azahar_path, "[Controls]\nprofile = 2\n").unwrap();

        let pcsx2_path = roots.xdg_config.join("PCSX2/inis/PCSX2.ini");
        std::fs::create_dir_all(pcsx2_path.parent().unwrap()).unwrap();
        std::fs::write(
            &pcsx2_path,
            "[UI]\nTheme = dark\n[InputSources]\nXInput = true\n",
        )
        .unwrap();

        let installs: Vec<_> = SUPPORTED
            .iter()
            .map(|&id| (id.to_owned(), system_install(id)))
            .collect();
        let results = configure_installed(&installs, 26765, &roots);
        assert_eq!(results.len(), 5);
        for r in &results {
            assert!(r.is_ok(), "unexpected error: {r:?}");
        }

        let dolphin_txt = std::fs::read_to_string(&dolphin_path).unwrap();
        assert!(dolphin_txt.contains("CustomFlag = True"));
        assert!(dolphin_txt.contains("Server0/IP = 127.0.0.1"));
        assert!(dolphin_txt.contains("Server0/Port = 26765"));

        let cemu_txt = std::fs::read_to_string(&cemu_path).unwrap();
        assert!(cemu_txt.contains("<check_update>false</check_update>"));
        assert!(cemu_txt.contains("<ip>127.0.0.1</ip>"));
        assert!(cemu_txt.contains("<port>26765</port>"));

        // Second run updates port cleanly without duplicating <DSUClient>.
        let updated_cemu = update_cemu_xml(&cemu_txt, 26770);
        assert_eq!(updated_cemu.matches("<DSUClient>").count(), 1);
        assert!(updated_cemu.contains("<port>26770</port>"));

        let azahar_txt = std::fs::read_to_string(&azahar_path).unwrap();
        assert!(azahar_txt.contains("profile = 2"));
        assert!(azahar_txt.contains("udp_input_address = 127.0.0.1"));
        assert!(azahar_txt.contains("udp_input_port = 26765"));

        let pcsx2_txt = std::fs::read_to_string(&pcsx2_path).unwrap();
        assert!(pcsx2_txt.contains("Theme = dark"));
        assert!(pcsx2_txt.contains("XInput = true"));
        assert!(pcsx2_txt.contains("DsuServerHost = 127.0.0.1"));
        assert!(pcsx2_txt.contains("DsuServerPort = 26765"));

        let rpcs3_txt =
            std::fs::read_to_string(roots.xdg_config.join("rpcs3/pad_profiles/irori_dsu.yml"))
                .unwrap();
        assert!(rpcs3_txt.contains("DSU Server Host: 127.0.0.1"));
        assert!(rpcs3_txt.contains("DSU Server Port: 26765"));
    }
}
