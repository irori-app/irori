//! Filesystem layout. Everything lives under XDG directories; `IRORI_HOME`
//! relocates all of it (used by tests), and so does a `portable` file beside
//! `irori.exe` (the portable Windows zip).

use std::path::{Path, PathBuf};

use once_cell::sync::OnceCell;

use crate::runner::{GameId, Runner};

static PATHS: OnceCell<Paths> = OnceCell::new();

/// The file beside `irori.exe` that keeps everything in the executable's folder.
pub const PORTABLE_MARKER: &str = "portable";

#[derive(Debug, Clone)]
pub struct Paths {
    /// `~/.config/irori`: settings and store credentials.
    pub config: PathBuf,
    /// `~/.local/share/irori`: tools, Wine builds, bundled programs, logs.
    pub data: PathBuf,
    /// `~/.cache/irori`: images, store API caches.
    pub cache: PathBuf,
}

impl Paths {
    /// Process-wide paths, resolved once.
    pub fn get() -> &'static Paths {
        PATHS.get_or_init(Paths::resolve)
    }

    /// Process-wide paths if already initialised (avoids resolving real OS
    /// paths in isolated unit tests that have not called [`Paths::init`]).
    pub fn try_get() -> Option<&'static Paths> {
        PATHS.get()
    }

    /// Install explicit paths (tests). Returns false when already initialised.
    pub fn init(paths: Paths) -> bool {
        PATHS.set(paths).is_ok()
    }

    pub fn under(root: &Path) -> Paths {
        Paths {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
        }
    }

    fn resolve() -> Paths {
        if let Some(root) = std::env::var_os("IRORI_HOME") {
            return Paths::under(Path::new(&root));
        }
        if let Some(root) = portable_root() {
            return Paths::under(&root);
        }
        let home = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
        let paths = Paths {
            config: dirs::config_dir()
                .unwrap_or_else(|| home.join(".config"))
                .join("irori"),
            data: dirs::data_local_dir()
                .unwrap_or_else(|| home.join(".local/share"))
                .join("irori"),
            cache: dirs::cache_dir()
                .unwrap_or_else(|| home.join(".cache"))
                .join("irori"),
        };
        paths.adopt_legacy_dirs();
        paths
    }

    /// Irori was called Ember before its first release. Move Ember's folders
    /// over once, so settings, logins and installs survive the rename. Another
    /// program's `ember` folder (the WorldForge client has one) is left alone:
    /// only a config folder holding Ember's own `settings.json` and `state`
    /// counts.
    fn adopt_legacy_dirs(&self) {
        let legacy = |dir: &Path| dir.with_file_name("ember");
        let config = legacy(&self.config);
        if self.config.exists()
            || !config.join("settings.json").is_file()
            || !config.join("state").is_dir()
        {
            return;
        }
        for dir in [&self.config, &self.data, &self.cache] {
            let old = legacy(dir);
            if dir.exists() || !old.is_dir() {
                continue;
            }
            if let Err(e) = std::fs::rename(&old, dir) {
                tracing::warn!("could not move {} to {}: {e}", old.display(), dir.display());
            }
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    /// Sparse per-game settings file.
    pub fn game_settings_file(&self, id: &GameId) -> PathBuf {
        self.config
            .join("games")
            .join(id.runner.id())
            .join(format!("{}.json", sanitize(&id.app_name)))
    }

    /// Launcher-owned state files (download queue, playtime, favourites…).
    pub fn state_dir(&self) -> PathBuf {
        self.config.join("state")
    }

    /// A store's credentials, install records and other state.
    pub fn store_config_dir(&self, runner: Runner) -> PathBuf {
        self.config.join("stores").join(runner.id())
    }

    /// Cached store API responses.
    pub fn store_cache_dir(&self, runner: Runner) -> PathBuf {
        self.cache.join("stores").join(runner.id())
    }

    /// The store window's cookies and site data for a store's website, kept
    /// apart from Irori's own store login.
    pub fn store_window_dir(&self, runner: Runner) -> PathBuf {
        self.data.join("store-window").join(runner.id())
    }

    /// Credentials and installs of a store account other than the first
    /// (see `irori_services::accounts`).
    pub fn account_config_dir(&self, runner: Runner, slot: &str) -> PathBuf {
        self.store_config_dir(runner)
            .join("accounts")
            .join(sanitize(slot))
    }

    /// Caches of a store account other than the first. Kept apart from
    /// [`Paths::store_cache_dir`], which stores clear when logging out.
    pub fn account_cache_dir(&self, runner: Runner, slot: &str) -> PathBuf {
        self.cache
            .join("accounts")
            .join(runner.id())
            .join(sanitize(slot))
    }

    pub fn images_dir(&self) -> PathBuf {
        self.cache.join("images")
    }

    /// Where Irori's art store keeps the original image of `url`, downloaded
    /// once and shared by every screen and by shortcuts' art.
    pub fn art_original(&self, url: &str) -> PathBuf {
        self.images_dir().join("orig").join(art_digest(url))
    }

    /// Where the user's screenshots are, by folder (rebuilt when missing).
    pub fn screenshot_index_file(&self) -> PathBuf {
        self.cache.join("screenshots.json")
    }

    pub fn tools_dir(&self) -> PathBuf {
        self.data.join("tools")
    }

    /// Downloaded Wine builds.
    pub fn wine_dir(&self) -> PathBuf {
        self.tools_dir().join("wine")
    }

    /// Downloaded Proton builds.
    pub fn proton_dir(&self) -> PathBuf {
        self.tools_dir().join("proton")
    }

    /// Programs Irori places in Wine prefixes (`EpicGamesLauncher.exe`,
    /// `GalaxyCommunication.exe`).
    pub fn bin_dir(&self) -> PathBuf {
        self.data.join("bin")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.data.join("logs")
    }

    /// Directory holding Irori-generated MangoHud configuration files.
    pub fn mangohud_dir(&self) -> PathBuf {
        self.data.join("mangohud")
    }

    /// Path to an Irori-generated MangoHud configuration file (`<name>.conf`).
    pub fn mangohud_config_file(&self, name: &str) -> PathBuf {
        self.mangohud_dir().join(format!(
            "{}.conf",
            crate::hud::sanitize_game_id_for_filename(name)
        ))
    }

    /// Path to an Irori-generated MangoHud presets file (`<name>_presets.conf`).
    pub fn mangohud_presets_file(&self, name: &str) -> PathBuf {
        self.mangohud_dir().join(format!(
            "{}_presets.conf",
            crate::hud::sanitize_game_id_for_filename(name)
        ))
    }

    /// Directory holding Irori-generated SDL controller mapping files.
    pub fn controller_dir(&self) -> PathBuf {
        self.data.join("controller")
    }

    /// Path to an Irori-generated SDL controller mapping file (`<profile>.txt`)
    /// referenced by `SDL_GAMECONTROLLERCONFIG_FILE` in Steam Launch Options.
    pub fn controller_profile_file(&self, profile_id: &str) -> PathBuf {
        self.controller_dir().join(format!(
            "{}.txt",
            crate::hud::sanitize_game_id_for_filename(profile_id)
        ))
    }

    /// Directory holding Irori-generated vkBasalt configuration files and shared shaders.
    pub fn vkbasalt_dir(&self) -> PathBuf {
        self.data.join("vkbasalt")
    }

    /// Path to a generated `vkBasalt` configuration file (`<name>.conf`).
    pub fn vkbasalt_config_file(&self, name: &str) -> PathBuf {
        self.vkbasalt_dir().join(format!(
            "{}.conf",
            crate::hud::sanitize_game_id_for_filename(name)
        ))
    }

    /// Shared ReShade shader library directory used by `vkBasalt` on Linux.
    pub fn vkbasalt_shaders_dir(&self) -> PathBuf {
        self.vkbasalt_dir().join("reshade-shaders")
    }

    pub fn game_log_file(&self, id: &GameId) -> PathBuf {
        self.logs_dir().join("games").join(format!(
            "{}-{}.log",
            id.runner.id(),
            sanitize(&id.app_name)
        ))
    }

    /// Output of installs, updates and repairs of a game.
    pub fn operation_log_file(&self, id: &GameId) -> PathBuf {
        self.logs_dir().join("games").join(format!(
            "{}-{}.install.log",
            id.runner.id(),
            sanitize(&id.app_name)
        ))
    }

    pub fn launcher_log_file(&self) -> PathBuf {
        self.logs_dir().join("irori.log")
    }
}

/// The folder of a portable Irori: `irori.exe`'s own, when a [`PORTABLE_MARKER`]
/// file sits beside it. Only on Windows, where the zip is unpacked anywhere; a
/// Unix `bin` folder may hold an unrelated program called `portable`.
pub fn portable_root() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    portable_root_of(&exe)
}

fn portable_root_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join(PORTABLE_MARKER)
        .is_file()
        .then(|| dir.to_path_buf())
}

/// Whether this Irori keeps its files beside its executable, so it must leave
/// the system alone: no registry entries, Start menu shortcuts or URL handler.
pub fn is_portable() -> bool {
    static PORTABLE: OnceCell<bool> = OnceCell::new();
    *PORTABLE.get_or_init(|| portable_root().is_some())
}

/// The art store's name for the files it keeps for `url`: the first
/// 12 bytes of its SHA-256, in hex.
pub fn art_digest(url: &str) -> String {
    use sha2::{Digest as _, Sha256};
    hex::encode(&Sha256::digest(url.as_bytes())[..12])
}

/// Replace characters that are unsafe in file names. The result is always a
/// plain name: never empty, `.` or `..`, which would lead to another folder.
pub fn sanitize(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c => c,
        })
        .collect();
    if clean.chars().all(|c| matches!(c, '.' | ' ')) {
        "_".into()
    } else {
        clean
    }
}

/// Expand a leading `~` to the home directory.
pub fn expand_home(path: &str) -> PathBuf {
    if path == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

/// Heroic's config directory, for import: the native or the Flatpak one.
/// When both exist, the one Heroic wrote to last, so a native folder left
/// behind after a switch to the Flatpak doesn't hide the Flatpak's games.
pub fn heroic_config_dir() -> Option<PathBuf> {
    heroic_config_dir_with(None)
}

/// Like [`heroic_config_dir`], preferring an explicit user-configured folder
/// when set and valid. On Linux, always checks `~/.config/heroic` in addition
/// to `$XDG_CONFIG_HOME/heroic` so a Flatpak sandboxed `XDG_CONFIG_HOME` does
/// not hide a native Heroic installation.
pub fn heroic_config_dir_with(custom: Option<&Path>) -> Option<PathBuf> {
    if let Some(custom) = custom {
        return resolve_heroic_custom(custom);
    }
    let home = dirs::home_dir()?;
    heroic_config_dir_from(&home, dirs::config_dir().as_deref())
}

/// Resolve a user-selected Heroic folder or `config.json` file. Accepts the
/// Heroic config folder itself, a parent containing `heroic/config.json`, or a
/// Flatpak root containing `config/heroic/config.json`. Validates Heroic
/// markers so unrelated `config.json` files (such as Playnite's) are rejected.
pub fn resolve_heroic_custom(path: &Path) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = if path.is_file() {
        let is_config = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("config.json"));
        if is_config {
            path.parent().map(Path::to_path_buf).into_iter().collect()
        } else {
            Vec::new()
        }
    } else {
        vec![
            path.to_path_buf(),
            path.join("heroic"),
            path.join("config/heroic"),
        ]
    };
    candidates.into_iter().find(|dir| is_heroic_config_dir(dir))
}

fn is_heroic_config_dir(dir: &Path) -> bool {
    let config = dir.join("config.json");
    if !config.is_file() {
        return false;
    }
    const HEROIC_MARKERS: &[&str] = &[
        "store/config.json",
        "legendaryConfig",
        "gog_store",
        "nile_config",
        "nile_store",
        "zoom_store",
        "sideload_apps",
        "GamesConfig",
        "store_cache",
    ];
    if HEROIC_MARKERS.iter().any(|m| dir.join(m).exists()) {
        return true;
    }
    std::fs::read(&config)
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .is_some_and(|v| v.get("defaultSettings").is_some())
}

fn heroic_config_dir_from(home: &Path, config_dir: Option<&Path>) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if !candidates.contains(&path) {
            candidates.push(path);
        }
    };
    if let Some(config) = config_dir {
        push_unique(config.join("heroic"));
    }
    #[cfg(target_os = "linux")]
    {
        push_unique(home.join(".config/heroic"));
        push_unique(home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic"));
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = home;
    }
    pick_heroic_dir(&candidates)
}

/// Files Heroic changes as it is used: its settings and window state, the
/// stores' installs, logins and library caches, and added apps.
const HEROIC_ACTIVITY: &[&str] = &[
    "config.json",
    "store/config.json",
    "store_cache/gog_library.json",
    "store_cache/legendary_library.json",
    "store_cache/nile_library.json",
    "gog_store/installed.json",
    "legendaryConfig/legendary/installed.json",
    "legendaryConfig/legendary/user.json",
    "nile_config/nile/installed.json",
    "nile_config/nile/user.json",
    "sideload_apps/library.json",
];

/// The Heroic folder (one holding `config.json`) used last; the first one
/// listed on a tie.
fn pick_heroic_dir(candidates: &[PathBuf]) -> Option<PathBuf> {
    let last_used = |dir: &Path| {
        HEROIC_ACTIVITY
            .iter()
            .filter_map(|p| {
                std::fs::metadata(dir.join(p))
                    .and_then(|m| m.modified())
                    .ok()
            })
            .max()
    };
    let mut best: Option<(&PathBuf, Option<std::time::SystemTime>)> = None;
    for dir in candidates
        .iter()
        .filter(|p| p.join("config.json").is_file())
    {
        let used = last_used(dir);
        if best.as_ref().is_none_or(|(_, b)| used > *b) {
            best = Some((dir, used));
        }
    }
    best.map(|(dir, _)| dir.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_store_names_stay_stable() {
        // Files already in users' caches carry these names.
        assert_eq!(
            art_digest("https://example.com/cover.jpg"),
            "f8ebf6e202ed59a990ae6254"
        );
        let paths = Paths::under(Path::new("/r"));
        assert_eq!(
            paths.art_original("https://example.com/cover.jpg"),
            Path::new("/r/cache/images/orig/f8ebf6e202ed59a990ae6254")
        );
    }

    #[test]
    fn the_heroic_folder_used_last_wins() {
        use std::time::{Duration, SystemTime};
        let tmp = tempfile::tempdir().unwrap();
        let native = tmp.path().join("native");
        let flatpak = tmp.path().join("flatpak");
        let touch = |path: &Path, age_days: u64| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"{}").unwrap();
            let when = SystemTime::now() - Duration::from_secs(age_days * 86_400);
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(when)
                .unwrap();
        };
        let both = [native.clone(), flatpak.clone()];

        // Only the Flatpak folder is a Heroic folder.
        touch(&flatpak.join("config.json"), 1);
        assert_eq!(pick_heroic_dir(&both), Some(flatpak.clone()));

        // A stale native folder, left after the switch to the Flatpak.
        touch(&native.join("config.json"), 300);
        touch(&native.join("gog_store/installed.json"), 300);
        touch(&flatpak.join("gog_store/installed.json"), 1);
        assert_eq!(pick_heroic_dir(&both), Some(flatpak.clone()));

        // Back to the native one: its installs changed last.
        touch(&native.join("legendaryConfig/legendary/installed.json"), 0);
        assert_eq!(pick_heroic_dir(&both), Some(native.clone()));
        assert_eq!(pick_heroic_dir(&[]), None);
    }

    #[test]
    fn sanitized_names_stay_in_their_folder() {
        for name in ["", ".", "..", "...", " .. ", "  "] {
            assert_eq!(sanitize(name), "_", "{name:?}");
        }
        assert_eq!(sanitize("../a"), ".._a");
        assert_eq!(sanitize("Game: The Sequel"), "Game_ The Sequel");
        assert_eq!(sanitize(".hidden"), ".hidden");
    }

    #[test]
    fn portable_marker_keeps_everything_beside_the_executable() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("irori.exe");
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(portable_root_of(&exe), None);

        std::fs::create_dir(tmp.path().join(PORTABLE_MARKER)).unwrap();
        assert_eq!(portable_root_of(&exe), None, "a folder is not the marker");
        std::fs::remove_dir(tmp.path().join(PORTABLE_MARKER)).unwrap();

        std::fs::write(tmp.path().join(PORTABLE_MARKER), b"").unwrap();
        let root = portable_root_of(&exe).unwrap();
        assert_eq!(root, tmp.path());
        let paths = Paths::under(&root);
        assert_eq!(paths.config, tmp.path().join("config"));
        assert_eq!(paths.data, tmp.path().join("data"));
        assert_eq!(paths.cache, tmp.path().join("cache"));
    }

    #[test]
    fn expand_home_resolves_bare_tilde_and_subpaths() {
        let Some(home) = dirs::home_dir() else {
            return;
        };
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/Games"), home.join("Games"));
        assert_eq!(expand_home("/opt/games"), PathBuf::from("/opt/games"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn heroic_discovery_checks_host_dot_config_when_xdg_points_elsewhere() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let sandbox_xdg = home.join(".var/app/app.irori.Irori/config");
        let native_heroic = home.join(".config/heroic");
        std::fs::create_dir_all(&native_heroic).unwrap();
        std::fs::write(native_heroic.join("config.json"), b"{}").unwrap();

        assert_eq!(
            heroic_config_dir_from(home, Some(&sandbox_xdg)),
            Some(native_heroic)
        );
    }

    #[test]
    fn heroic_custom_path_validates_heroic_markers_and_rejects_unrelated_config() {
        let tmp = tempfile::tempdir().unwrap();
        let playnite = tmp.path().join("playnite");
        std::fs::create_dir_all(&playnite).unwrap();
        std::fs::write(
            playnite.join("config.json"),
            br#"{"DatabasePath":"library"}"#,
        )
        .unwrap();
        assert_eq!(resolve_heroic_custom(&playnite), None);

        let custom = tmp.path().join("custom-heroic");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(
            custom.join("config.json"),
            br#"{"defaultSettings":{"language":"en"}}"#,
        )
        .unwrap();
        assert_eq!(resolve_heroic_custom(&custom), Some(custom.clone()));
        assert_eq!(
            resolve_heroic_custom(&custom.join("config.json")),
            Some(custom.clone())
        );
        assert_eq!(heroic_config_dir_with(Some(&custom)), Some(custom));
    }
}
