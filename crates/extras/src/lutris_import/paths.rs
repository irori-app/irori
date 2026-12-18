//! Where a Lutris installation keeps its data: the native XDG folders and the
//! Flatpak sandbox (`net.lutris.Lutris`). Discovery only looks at the
//! filesystem and never creates anything.

use std::path::{Path, PathBuf};

/// Flatpak application id of Lutris.
const FLATPAK_ID: &str = "net.lutris.Lutris";

/// The folders of one Lutris installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LutrisDirs {
    /// True for the Flatpak's sandboxed folders.
    pub flatpak: bool,
    /// The user's home folder, used to expand `~` in Lutris paths.
    pub home: PathBuf,
    /// `DATA_DIR`: `<data>/lutris` (banners, cover art, default `pga.db`).
    pub data_dir: PathBuf,
    /// `CONFIG_DIR`: `<config>/lutris` when that folder exists, else
    /// `data_dir`, as Lutris decides. Holds `lutris.conf` and the YAML files.
    pub config_dir: PathBuf,
    /// `CACHE_DIR`: `<cache>/lutris` (newer Lutris versions keep cover art
    /// here).
    pub cache_dir: PathBuf,
    /// The game database: `pga_path` from `lutris.conf`, else
    /// `data_dir/pga.db`.
    pub pga_path: PathBuf,
}

/// The three XDG base folders of one root.
struct XdgRoots {
    data: PathBuf,
    config: PathBuf,
    cache: PathBuf,
}

impl LutrisDirs {
    /// Every Lutris installation of the current user that has a game
    /// database: the native one first (honouring `XDG_DATA_HOME`,
    /// `XDG_CONFIG_HOME` and `XDG_CACHE_HOME`, plus the default host `~/.local/share`
    /// and `~/.config` when XDG vars point elsewhere, such as inside Flatpak),
    /// then the Flatpak.
    pub fn discover() -> Vec<LutrisDirs> {
        Self::discover_with(None)
    }

    /// Like [`discover`](Self::discover), using an explicit user-selected
    /// folder or `pga.db` file when provided.
    pub fn discover_with(custom: Option<&Path>) -> Vec<LutrisDirs> {
        if let Some(custom) = custom {
            return Self::from_custom(custom).into_iter().collect();
        }
        let Some(home) = dirs::home_dir() else {
            return Vec::new();
        };
        let xdg = |var: &str, default: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(default))
        };
        let native = XdgRoots {
            data: xdg("XDG_DATA_HOME", ".local/share"),
            config: xdg("XDG_CONFIG_HOME", ".config"),
            cache: xdg("XDG_CACHE_HOME", ".cache"),
        };
        candidates(&home, native)
    }

    /// Resolve a user-selected Lutris folder or `pga.db` database file.
    /// Accepts `pga.db` directly, a Lutris data folder holding `pga.db`, a
    /// config folder holding `lutris.conf` (with `pga_path`), a parent
    /// containing `lutris/pga.db`, or a Flatpak root (`data/lutris/pga.db`).
    pub fn from_custom(path: &Path) -> Option<LutrisDirs> {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        Self::from_custom_with_home(path, &home)
    }

    pub(crate) fn from_custom_with_home(path: &Path, home: &Path) -> Option<LutrisDirs> {
        if path.is_file() {
            let name = path.file_name().and_then(|n| n.to_str())?;
            if name.eq_ignore_ascii_case("pga.db") {
                let data_dir = path.parent()?.to_path_buf();
                return Some(LutrisDirs {
                    flatpak: false,
                    home: home.to_path_buf(),
                    config_dir: data_dir.clone(),
                    cache_dir: data_dir.clone(),
                    data_dir,
                    pga_path: path.to_path_buf(),
                });
            }
            if name.eq_ignore_ascii_case("lutris.conf") {
                let config_dir = path.parent()?.to_path_buf();
                let pga_path = std::fs::read_to_string(path)
                    .ok()
                    .and_then(|text| ini_value(&text, "lutris", "pga_path"))
                    .map(|p| expand_home(&p, home))?;
                if pga_path.is_file() {
                    let data_dir = pga_path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| config_dir.clone());
                    return Some(LutrisDirs {
                        flatpak: false,
                        home: home.to_path_buf(),
                        cache_dir: data_dir.clone(),
                        data_dir,
                        config_dir,
                        pga_path,
                    });
                }
            }
            return None;
        }
        if !path.is_dir() {
            return None;
        }
        // Flatpak sandbox root (`~/.var/app/net.lutris.Lutris`).
        let flatpak_roots = XdgRoots {
            data: path.join("data"),
            config: path.join("config"),
            cache: path.join("cache"),
        };
        let fp = resolve(home, true, flatpak_roots);
        if fp.pga_path.is_file() {
            return Some(fp);
        }
        // Direct Lutris folder or parent containing `lutris/`.
        for candidate in [path.to_path_buf(), path.join("lutris")] {
            let pga_from_conf = std::fs::read_to_string(candidate.join("lutris.conf"))
                .ok()
                .and_then(|text| ini_value(&text, "lutris", "pga_path"))
                .map(|p| expand_home(&p, home))
                .filter(|p| p.is_file());
            let pga_path = pga_from_conf.or_else(|| {
                let p = candidate.join("pga.db");
                p.is_file().then_some(p)
            });
            if let Some(pga_path) = pga_path {
                let data_dir = pga_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| candidate.clone());
                return Some(LutrisDirs {
                    flatpak: false,
                    home: home.to_path_buf(),
                    cache_dir: data_dir.clone(),
                    data_dir,
                    config_dir: candidate,
                    pga_path,
                });
            }
        }
        None
    }

    /// Like [`discover`](Self::discover), with the default XDG folders
    /// under `home`.
    pub fn from_home(home: &Path) -> Vec<LutrisDirs> {
        let native = XdgRoots {
            data: home.join(".local/share"),
            config: home.join(".config"),
            cache: home.join(".cache"),
        };
        candidates(home, native)
    }

    /// Folders that may hold Lutris's YAML files, most likely first. Lutris
    /// reads only `config_dir`, but which folder that is depends on whether
    /// `~/.config/lutris` existed when it ran, so both are checked.
    pub fn yaml_dirs(&self) -> Vec<&Path> {
        let mut out = vec![self.config_dir.as_path()];
        if self.data_dir != self.config_dir {
            out.push(self.data_dir.as_path());
        }
        out
    }
}

fn candidates(home: &Path, native: XdgRoots) -> Vec<LutrisDirs> {
    let host_default = XdgRoots {
        data: home.join(".local/share"),
        config: home.join(".config"),
        cache: home.join(".cache"),
    };
    let sandbox = home.join(".var/app").join(FLATPAK_ID);
    let flatpak = XdgRoots {
        data: sandbox.join("data"),
        config: sandbox.join("config"),
        cache: sandbox.join("cache"),
    };
    let mut out: Vec<LutrisDirs> = Vec::new();
    for (is_flatpak, roots) in [(false, native), (false, host_default), (true, flatpak)] {
        let resolved = resolve(home, is_flatpak, roots);
        if resolved.pga_path.is_file() && !out.iter().any(|d| d.pga_path == resolved.pga_path) {
            out.push(resolved);
        }
    }
    out
}

fn resolve(home: &Path, flatpak: bool, roots: XdgRoots) -> LutrisDirs {
    let data_dir = roots.data.join("lutris");
    let config = roots.config.join("lutris");
    let config_dir = if config.is_dir() {
        config
    } else {
        data_dir.clone()
    };
    let pga_path = std::fs::read_to_string(config_dir.join("lutris.conf"))
        .ok()
        .and_then(|text| ini_value(&text, "lutris", "pga_path"))
        .map(|p| expand_home(&p, home))
        .unwrap_or_else(|| data_dir.join("pga.db"));
    LutrisDirs {
        flatpak,
        home: home.to_path_buf(),
        data_dir,
        config_dir,
        cache_dir: roots.cache.join("lutris"),
        pga_path,
    }
}

/// Expand a leading `~` the way Python's `os.path.expanduser` does.
pub(crate) fn expand_home(raw: &str, home: &Path) -> PathBuf {
    if raw == "~" {
        home.to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(raw)
    }
}

/// Read `key` from `[section]` of a Python `configparser` file: `key = value`
/// or `key: value`, `#` and `;` comments, case-insensitive keys. Empty values
/// count as unset.
pub(crate) fn ini_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_section = name.trim() == section;
            continue;
        }
        if !in_section {
            continue;
        }
        let Some(split) = line.find(['=', ':']) else {
            continue;
        };
        let (k, v) = line.split_at(split);
        if k.trim().eq_ignore_ascii_case(key) {
            let v = v[1..].trim();
            return (!v.is_empty()).then(|| v.to_string());
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit test helper or assertion")]
mod tests {
    use super::*;

    #[test]
    fn discovers_host_default_when_xdg_points_elsewhere() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let pga = home.join(".local/share/lutris/pga.db");
        std::fs::create_dir_all(pga.parent().unwrap()).unwrap();
        std::fs::write(&pga, b"").unwrap();

        let sandbox = XdgRoots {
            data: home.join(".var/app/app.irori.Irori/data"),
            config: home.join(".var/app/app.irori.Irori/config"),
            cache: home.join(".var/app/app.irori.Irori/cache"),
        };
        let found = candidates(home, sandbox);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pga_path, pga);
    }

    #[test]
    fn resolves_custom_folder_pga_db_and_lutris_conf() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let db_dir = home.join("disk2/lutris-data");
        let pga = db_dir.join("pga.db");
        std::fs::create_dir_all(&db_dir).unwrap();
        std::fs::write(&pga, b"").unwrap();

        assert_eq!(
            LutrisDirs::from_custom_with_home(&db_dir, home).map(|d| d.pga_path),
            Some(pga.clone())
        );
        assert_eq!(
            LutrisDirs::from_custom_with_home(&pga, home).map(|d| d.pga_path),
            Some(pga.clone())
        );

        let cfg_dir = home.join("disk2/lutris-cfg");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::write(
            cfg_dir.join("lutris.conf"),
            format!("[lutris]\npga_path = {}\n", pga.display()),
        )
        .unwrap();
        let resolved = LutrisDirs::from_custom_with_home(&cfg_dir, home).unwrap();
        assert_eq!(resolved.pga_path, pga);
        assert_eq!(resolved.config_dir, cfg_dir);
    }
}
