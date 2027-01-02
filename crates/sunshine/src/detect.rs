//! Finding Sunshine (or Apollo, its fork) on this computer: its
//! configuration folder and the port of its web UI, which is one above the
//! `port` its configuration names. On Linux Apollo uses Sunshine's folder;
//! its web API tells them apart (see `client`).

use std::path::{Path, PathBuf};

/// Sunshine's own default `port`; its web UI listens one above it.
const DEFAULT_PORT: u16 = 47989;

/// Flathub/Flatpak application ID of Sunshine on Linux.
pub const FLATPAK_ID: &str = "dev.lizardbyte.app.Sunshine";

/// Relative prefix inside a user's home for Sunshine's Flatpak sandbox.
const FLATPAK_PATH_SEGMENT: &str = "/.var/app/dev.lizardbyte.app.Sunshine/";

/// Whether `path` points inside Sunshine's Flatpak sandbox directory.
pub fn is_flatpak_path(path: &str) -> bool {
    path.contains(FLATPAK_PATH_SEGMENT)
}

/// Which streaming host it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamHost {
    #[default]
    Sunshine,
    /// Apollo, the fork with virtual displays: its web UI signs in with a
    /// session cookie and names applications by `uuid`.
    Apollo,
}

impl StreamHost {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sunshine => "Sunshine",
            Self::Apollo => "Apollo",
        }
    }
}

/// Sunshine on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SunshineInstall {
    /// As its folder shows it; the web API has the last word.
    pub host: StreamHost,
    /// The folder holding `sunshine.conf` and `apps.json`.
    pub config_dir: PathBuf,
    /// Installed from Flathub.
    pub flatpak: bool,
    /// The port of its web UI.
    pub web_port: u16,
}

/// Where Sunshine and Apollo keep their configuration, most likely first:
/// the folder, whether it is the Flatpak's, and the host it belongs to.
fn candidates_in(
    home: Option<&Path>,
    xdg_config_home: Option<&Path>,
    is_irori_flatpak: bool,
) -> Vec<(PathBuf, bool, StreamHost)> {
    let mut out = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramW6432", "ProgramFiles"] {
            if let Some(dir) = std::env::var_os(var) {
                for host in [StreamHost::Sunshine, StreamHost::Apollo] {
                    out.push((
                        PathBuf::from(&dir).join(host.name()).join("config"),
                        false,
                        host,
                    ));
                }
            }
        }
    } else if let Some(home) = home {
        // Inside an Irori Flatpak sandbox `XDG_CONFIG_HOME` points at Irori's
        // own `~/.var/app/<id>/config`, so probe the host's `~/.config` instead.
        let config = if cfg!(target_os = "linux") && is_irori_flatpak {
            home.join(".config")
        } else {
            xdg_config_home
                .filter(|p| p.is_absolute())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".config"))
        };
        out.push((config.join("sunshine"), false, StreamHost::Sunshine));
        if cfg!(target_os = "linux") {
            out.push((
                home.join(".var/app")
                    .join(FLATPAK_ID)
                    .join("config/sunshine"),
                true,
                StreamHost::Sunshine,
            ));
        }
    }
    out.dedup();
    out
}

fn candidates() -> Vec<(PathBuf, bool, StreamHost)> {
    let home = dirs::home_dir();
    let xdg_config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    candidates_in(
        home.as_deref(),
        xdg_config.as_deref(),
        irori_core_io::host::is_flatpak(),
    )
}

fn flatpak_app_installed(home: Option<&Path>) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    if Path::new("/var/lib/flatpak/app").join(FLATPAK_ID).exists() {
        return true;
    }
    home.is_some_and(|home| {
        home.join(".local/share/flatpak/app")
            .join(FLATPAK_ID)
            .exists()
    })
}

fn native_sunshine_installed() -> bool {
    if which::which("sunshine").is_ok() {
        return true;
    }
    if cfg!(target_os = "linux") {
        return Path::new("/usr/bin/sunshine").exists();
    }
    false
}

/// Pure, offline-testable core of [`detect`].
fn detect_in(
    home: Option<&Path>,
    xdg_config_home: Option<&Path>,
    is_irori_flatpak: bool,
    native_bin_present: bool,
    flatpak_app_present: bool,
) -> Option<SunshineInstall> {
    let found: Vec<SunshineInstall> = candidates_in(home, xdg_config_home, is_irori_flatpak)
        .into_iter()
        .filter_map(|(dir, flatpak, host)| {
            let conf = dir.join("sunshine.conf");
            let seen = conf.is_file() || dir.join("apps.json").is_file();
            seen.then(|| SunshineInstall {
                host,
                web_port: web_port(&std::fs::read_to_string(&conf).unwrap_or_default()),
                config_dir: dir,
                flatpak,
            })
        })
        .collect();
    // If a user migrated from native Sunshine to Flatpak and left a stale
    // `~/.config/sunshine` behind, prefer the Flatpak install when we can see
    // the host binaries (`!is_irori_flatpak`) and no native binary exists.
    if cfg!(target_os = "linux")
        && !is_irori_flatpak
        && !native_bin_present
        && flatpak_app_present
        && let Some(flatpak_install) = found.iter().find(|i| i.flatpak)
    {
        return Some(flatpak_install.clone());
    }
    found.into_iter().next()
}

/// Sunshine as its configuration shows it, if it was ever started here.
pub fn detect() -> Option<SunshineInstall> {
    let home = dirs::home_dir();
    let xdg_config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let is_flatpak = irori_core_io::host::is_flatpak();
    let native_bin = !is_flatpak && native_sunshine_installed();
    let flatpak_app = flatpak_app_installed(home.as_deref());
    detect_in(
        home.as_deref(),
        xdg_config.as_deref(),
        is_flatpak,
        native_bin,
        flatpak_app,
    )
}

/// The web UI's port for the `sunshine.conf` text `conf`.
pub fn web_port(conf: &str) -> u16 {
    conf.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim() == "port")
        .filter_map(|(_, value)| value.trim().parse::<u16>().ok())
        .next_back()
        .unwrap_or(DEFAULT_PORT)
        .saturating_add(1)
}

/// Whether Sunshine's program is installed where it is usually put, even
/// before its first start.
pub fn program_installed() -> bool {
    if native_sunshine_installed() {
        return true;
    }
    if cfg!(target_os = "macos")
        && ["/opt/homebrew/bin/sunshine", "/usr/local/bin/sunshine"]
            .iter()
            .any(|p| Path::new(p).exists())
    {
        return true;
    }
    if cfg!(windows) {
        return candidates()
            .iter()
            .any(|(config, _, _)| config.with_file_name("sunshine.exe").is_file());
    }
    flatpak_app_installed(dirs::home_dir().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_port_follows_the_configured_port() {
        assert_eq!(web_port(""), 47990);
        assert_eq!(web_port("# port = 1\nport = 50000\n"), 50001);
        assert_eq!(web_port("port=48000"), 48001);
        assert_eq!(web_port("port = nonsense"), 47990);
        assert_eq!(web_port("min_log_level = 2\nport = 47000"), 47001);
    }

    #[test]
    fn recognises_flatpak_sandbox_paths() {
        assert!(is_flatpak_path(
            "/home/ana/.var/app/dev.lizardbyte.app.Sunshine/config/sunshine/covers/irori-gog-1.png"
        ));
        assert!(!is_flatpak_path(
            "/home/ana/.config/sunshine/covers/irori-gog-1.png"
        ));
        assert!(!is_flatpak_path(
            "C:/Program Files/Apollo/config/covers/irori-gog-1.png"
        ));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detects_flatpak_irori_and_stale_native_config() {
        struct TestDir(PathBuf);
        impl Drop for TestDir {
            fn drop(&mut self) {
                let _ = irori_core_io::fs_guard::remove_dir_all(&self.0);
            }
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = TestDir(std::env::temp_dir().join(format!(
            "irori-sunshine-detect-{}-{nanos}",
            std::process::id()
        )));
        let home = &dir.0;
        let native_dir = home.join(".config/sunshine");
        let flatpak_dir = home
            .join(".var/app")
            .join(FLATPAK_ID)
            .join("config/sunshine");
        let irori_sandbox_xdg = home.join(".var/app/app.irori.Irori/config");
        std::fs::create_dir_all(&flatpak_dir).unwrap();
        std::fs::write(flatpak_dir.join("sunshine.conf"), "port = 48010\n").unwrap();

        // Only Flatpak Sunshine exists.
        let found = detect_in(Some(home), Some(&irori_sandbox_xdg), true, false, false).unwrap();
        assert!(found.flatpak);
        assert_eq!(found.web_port, 48011);

        // Stale `~/.config/sunshine` left behind while only Flatpak Sunshine is installed.
        std::fs::create_dir_all(&native_dir).unwrap();
        std::fs::write(native_dir.join("apps.json"), "{}").unwrap();
        let migrated = detect_in(Some(home), None, false, false, true).unwrap();
        assert!(migrated.flatpak);
        assert_eq!(migrated.config_dir, flatpak_dir);

        // Native Sunshine binary present: native config wins.
        let native = detect_in(Some(home), None, false, true, true).unwrap();
        assert!(!native.flatpak);
        assert_eq!(native.config_dir, native_dir);

        // Inside Flatpak Irori, sandboxed XDG_CONFIG_HOME is ignored in favour of host `~/.config`.
        let from_flatpak_irori =
            detect_in(Some(home), Some(&irori_sandbox_xdg), true, false, false).unwrap();
        assert!(!from_flatpak_irori.flatpak);
        assert_eq!(from_flatpak_irori.config_dir, native_dir);
    }
}
