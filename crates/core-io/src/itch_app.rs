//! Read-only discovery of the official itch desktop app's local configuration
//! directory and `butler.db` SQLite database across Linux (native + Flatpak),
//! macOS, and Windows. Never creates or modifies files.

use std::path::{Path, PathBuf};

/// Flatpak application id of the official itch desktop app.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const FLATPAK_ID: &str = "io.itch.itch";

/// Paths of one official itch desktop app installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItchAppDirs {
    /// The itch configuration directory (`~/.config/itch`,
    /// `~/Library/Application Support/itch`, `%APPDATA%\itch`, or Flatpak
    /// `~/.var/app/io.itch.itch/config/itch`).
    pub config_dir: PathBuf,
    /// Path to `butler.db` (`<config_dir>/db/butler.db`, or standalone file).
    pub db_path: PathBuf,
}

impl ItchAppDirs {
    /// Default directory where the itch desktop app installs games when an
    /// `install_locations` row is missing or uses the `"default"` location.
    pub fn default_apps_dir(&self) -> PathBuf {
        self.config_dir.join("apps")
    }

    /// Discover every local itch desktop app installation that has a readable
    /// `butler.db`.
    pub fn discover() -> Vec<Self> {
        Self::discover_with(None)
    }

    /// Like [`discover`](Self::discover), using an explicit user-selected
    /// folder or `butler.db` file when provided.
    pub fn discover_with(custom: Option<&Path>) -> Vec<Self> {
        if let Some(custom) = custom {
            return Self::from_custom(custom).into_iter().collect();
        }
        let home = dirs::home_dir();
        let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        discover_in(home.as_deref(), xdg_config.as_deref(), appdata.as_deref())
    }

    /// Resolve a user-selected itch app folder or `butler.db` file.
    /// Accepts `butler.db` directly, a `db/` folder holding `butler.db`, an
    /// itch config folder holding `db/butler.db`, a parent containing
    /// `itch/db/butler.db`, or a Flatpak sandbox root (`config/itch/db/butler.db`).
    pub fn from_custom(path: &Path) -> Option<Self> {
        if path.is_file() {
            let is_db = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("butler.db"));
            if !is_db {
                return None;
            }
            let db_dir = path.parent()?;
            let config_dir = db_dir
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| n.eq_ignore_ascii_case("db"))
                .and_then(|_| db_dir.parent())
                .unwrap_or(db_dir)
                .to_path_buf();
            return Some(Self {
                config_dir,
                db_path: path.to_path_buf(),
            });
        }
        if !path.is_dir() {
            return None;
        }
        // Direct `db/` folder containing `butler.db`.
        let direct = path.join("butler.db");
        if direct.is_file() {
            let config_dir = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| n.eq_ignore_ascii_case("db"))
                .and_then(|_| path.parent())
                .unwrap_or(path)
                .to_path_buf();
            return Some(Self {
                config_dir,
                db_path: direct,
            });
        }
        // Standard `<itch-config>/db/butler.db`.
        if let Some(found) = at_config_dir(path) {
            return Some(found);
        }
        // Parent folder containing `itch/db/butler.db` (e.g. `~/.config` or `%APPDATA%`).
        if let Some(found) = at_config_dir(&path.join("itch")) {
            return Some(found);
        }
        // Flatpak sandbox root (`~/.var/app/io.itch.itch`).
        at_config_dir(&path.join("config").join("itch"))
    }
}

fn at_config_dir(config_dir: &Path) -> Option<ItchAppDirs> {
    let db_path = config_dir.join("db").join("butler.db");
    db_path.is_file().then(|| ItchAppDirs {
        config_dir: config_dir.to_path_buf(),
        db_path,
    })
}

fn discover_in(
    home: Option<&Path>,
    _xdg_config: Option<&Path>,
    _appdata: Option<&Path>,
) -> Vec<ItchAppDirs> {
    let mut candidates = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = _appdata {
            candidates.push(appdata.join("itch"));
        }
        if let Some(home) = home {
            candidates.push(home.join("AppData").join("Roaming").join("itch"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = home {
            candidates.push(
                home.join("Library")
                    .join("Application Support")
                    .join("itch"),
            );
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = _xdg_config {
            candidates.push(xdg.join("itch"));
        }
        if let Some(home) = home {
            candidates.push(home.join(".config").join("itch"));
            candidates.push(
                home.join(".var")
                    .join("app")
                    .join(FLATPAK_ID)
                    .join("config")
                    .join("itch"),
            );
        }
    }
    collect_existing(&candidates)
}

fn collect_existing(config_dirs: &[PathBuf]) -> Vec<ItchAppDirs> {
    let mut out: Vec<ItchAppDirs> = Vec::new();
    for dir in config_dirs {
        let Some(found) = at_config_dir(dir) else {
            continue;
        };
        if !out
            .iter()
            .any(|existing| irori_core::paths::same_dir(&existing.config_dir, &found.config_dir))
        {
            out.push(found);
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit test helper or assertion")]
mod tests {
    use super::*;

    fn touch_db(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"SQLite format 3\0").unwrap();
    }

    #[test]
    fn resolves_custom_itch_paths_and_rejects_unrelated_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(ItchAppDirs::from_custom(&empty), None);

        let config = root.join("config/itch");
        let db = config.join("db/butler.db");
        touch_db(&db);

        // Accepts butler.db directly, db/, config dir, and parent dir.
        for input in [
            db.clone(),
            config.join("db"),
            config.clone(),
            root.join("config"),
        ] {
            let resolved = ItchAppDirs::from_custom(&input).unwrap();
            assert_eq!(resolved.config_dir, config);
            assert_eq!(resolved.db_path, db);
            assert_eq!(resolved.default_apps_dir(), config.join("apps"));
        }

        // Accepts Flatpak sandbox root.
        let flatpak = root.join("var/app/io.itch.itch");
        let fp_config = flatpak.join("config/itch");
        let fp_db = fp_config.join("db/butler.db");
        touch_db(&fp_db);
        let resolved = ItchAppDirs::from_custom(&flatpak).unwrap();
        assert_eq!(resolved.config_dir, fp_config);
        assert_eq!(resolved.db_path, fp_db);

        // Rejects non-butler.db files.
        let other = root.join("other.db");
        std::fs::write(&other, b"").unwrap();
        assert_eq!(ItchAppDirs::from_custom(&other), None);
    }

    #[test]
    fn discovers_and_deduplicates_native_and_flatpak_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let xdg = home.join(".config");
        let native_db = xdg.join("itch/db/butler.db");
        let flatpak_db = home.join(".var/app/io.itch.itch/config/itch/db/butler.db");
        touch_db(&native_db);
        touch_db(&flatpak_db);

        let found = collect_existing(&[
            xdg.join("itch"),
            home.join(".config/itch"),
            home.join(".var/app/io.itch.itch/config/itch"),
        ]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].db_path, native_db);
        assert_eq!(found[1].db_path, flatpak_db);
    }
}
