//! Filesystem layout. Everything lives under XDG directories; `IRORI_HOME`
//! relocates all of it (used by tests), a `portable` file beside `irori.exe`
//! keeps the Windows zip self-contained, and Linux AppImage `.home`/`.config`
//! folders isolate portable AppImage runs.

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
        if let Some(root) = std::env::var_os("IRORI_HOME").filter(|v| !v.is_empty()) {
            return Paths::under(Path::new(&root));
        }
        if let Some(root) = portable_root() {
            return Paths::under(&root);
        }
        if let Some(home) = appimage_portable_home() {
            return resolve_appimage_portable_paths(
                &home,
                appimage_portable_config().as_deref(),
                dirs::config_dir().as_deref(),
                dirs::data_local_dir().as_deref(),
                dirs::cache_dir().as_deref(),
            );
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

    /// Native Valve Steam Controller profile and focus configuration.
    pub fn steam_controller_config(&self) -> PathBuf {
        self.config.join("steam-controller.json")
    }

    /// Managed Wine/Proton prefixes registry (`prefixes.json`).
    pub fn prefixes_file(&self) -> PathBuf {
        self.config.join("prefixes.json")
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
    pub fn store_config_dir(&self, runner: impl std::borrow::Borrow<Runner>) -> PathBuf {
        self.config.join("stores").join(runner.borrow().id())
    }

    /// Cached store API responses.
    pub fn store_cache_dir(&self, runner: &Runner) -> PathBuf {
        self.cache.join("stores").join(runner.id())
    }

    /// The store window's cookies and site data for a store's website, kept
    /// apart from Irori's own store login.
    pub fn store_window_dir(&self, runner: &Runner) -> PathBuf {
        self.data.join("store-window").join(runner.id())
    }

    /// Credentials and installs of a store account other than the first
    /// (see `irori_services::accounts`).
    pub fn account_config_dir(&self, runner: &Runner, slot: &str) -> PathBuf {
        self.store_config_dir(runner)
            .join("accounts")
            .join(sanitize(slot))
    }

    /// Caches of a store account other than the first. Kept apart from
    /// [`Paths::store_cache_dir`], which stores clear when logging out.
    pub fn account_cache_dir(&self, runner: &Runner, slot: &str) -> PathBuf {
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

    /// Videos and artwork downloaded from ScreenScraper (separate from user overrides).
    pub fn screenscraper_media_dir(&self) -> PathBuf {
        self.data.join("media").join("screenscraper")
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

    /// Machine-local external RTSS state file (excluded from cloud sync).
    pub fn rtss_install_state_file(&self) -> PathBuf {
        self.state_dir().join("rtss-install.json")
    }

    /// Default directory for Windows RTSS benchmark CSV logs.
    pub fn benchmarks_dir(&self) -> PathBuf {
        self.data.join("benchmarks")
    }

    /// Directory holding Irori-generated MangoHud configuration files.
    pub fn mangohud_dir(&self) -> PathBuf {
        self.data.join("mangohud")
    }

    /// Path to an Irori-generated MangoHud configuration file (`<name>.conf`).
    pub fn mangohud_config_file(&self, name: &str) -> PathBuf {
        self.mangohud_dir()
            .join(format!("{}.conf", sanitize_game_id_for_filename(name)))
    }

    /// Path to an Irori-generated MangoHud presets file (`<name>_presets.conf`).
    pub fn mangohud_presets_file(&self, name: &str) -> PathBuf {
        self.mangohud_dir().join(format!(
            "{}_presets.conf",
            sanitize_game_id_for_filename(name)
        ))
    }

    /// Directory holding Irori-generated SDL controller mapping files.
    pub fn controller_dir(&self) -> PathBuf {
        self.data.join("controller")
    }

    /// Path to an Irori-generated SDL controller mapping file (`<profile>.txt`)
    /// referenced by `SDL_GAMECONTROLLERCONFIG_FILE` in Steam Launch Options.
    pub fn controller_profile_file(&self, profile_id: &str) -> PathBuf {
        self.controller_dir()
            .join(format!("{}.txt", sanitize_game_id_for_filename(profile_id)))
    }

    /// Directory holding Irori-generated vkBasalt configuration files and shared shaders.
    pub fn vkbasalt_dir(&self) -> PathBuf {
        self.data.join("vkbasalt")
    }

    /// Path to a generated `vkBasalt` configuration file (`<name>.conf`).
    pub fn vkbasalt_config_file(&self, name: &str) -> PathBuf {
        self.vkbasalt_dir()
            .join(format!("{}.conf", sanitize_game_id_for_filename(name)))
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

/// Keep Irori's XDG folders inside an AppImage portable `.home` even when the
/// host exports `XDG_*` pointing at the user's real home directory.
fn resolve_appimage_portable_paths(
    home: &Path,
    portable_config: Option<&Path>,
    xdg_config: Option<&Path>,
    xdg_data: Option<&Path>,
    xdg_cache: Option<&Path>,
) -> Paths {
    let config_base = portable_config
        .or_else(|| xdg_config.filter(|p| p.starts_with(home)))
        .map_or_else(|| home.join(".config"), Path::to_path_buf);
    let data_base = xdg_data
        .filter(|p| p.starts_with(home))
        .map_or_else(|| home.join(".local/share"), Path::to_path_buf);
    let cache_base = xdg_cache
        .filter(|p| p.starts_with(home))
        .map_or_else(|| home.join(".cache"), Path::to_path_buf);
    Paths {
        config: config_base.join("irori"),
        data: data_base.join("irori"),
        cache: cache_base.join("irori"),
    }
}

fn append_appimage_suffix(appimage: &Path, suffix: &str) -> PathBuf {
    let mut os = appimage.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn same_existing_dir(a: &Path, b: &Path) -> bool {
    if !a.is_dir() || !b.is_dir() {
        return false;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

/// Pure check for Linux AppImage portable `.home` mode: `$APPIMAGE` is set,
/// `<APPIMAGE>.home` exists as a directory, and `home` points at it.
pub(crate) fn appimage_portable_home_from(
    appimage: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    let appimage = appimage.filter(|p| !p.as_os_str().is_empty())?;
    let home = home.filter(|p| !p.as_os_str().is_empty())?;
    let candidate = append_appimage_suffix(appimage, ".home");
    same_existing_dir(&candidate, home).then(|| home.to_path_buf())
}

/// Pure check for Linux AppImage portable `.config` mode: `$APPIMAGE` is set,
/// `<APPIMAGE>.config` exists as a directory, and `xdg_config` points at it.
pub(crate) fn appimage_portable_config_from(
    appimage: Option<&Path>,
    xdg_config: Option<&Path>,
) -> Option<PathBuf> {
    let appimage = appimage.filter(|p| !p.as_os_str().is_empty())?;
    let xdg_config = xdg_config.filter(|p| !p.as_os_str().is_empty())?;
    let candidate = append_appimage_suffix(appimage, ".config");
    same_existing_dir(&candidate, xdg_config).then(|| xdg_config.to_path_buf())
}

/// The `<APPIMAGE>.home` folder when running as a Linux AppImage in portable
/// home mode.
pub fn appimage_portable_home() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let home = dirs::home_dir();
    appimage_portable_home_from(appimage.as_deref(), home.as_deref())
}

/// The `<APPIMAGE>.config` folder when running as a Linux AppImage in portable
/// config mode.
pub fn appimage_portable_config() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let xdg_config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    appimage_portable_config_from(appimage.as_deref(), xdg_config.as_deref())
}

/// Root folder of a portable install across platforms: the executable's folder
/// on Windows, or the active `<APPIMAGE>.home` / `<APPIMAGE>.config` directory
/// on Linux.
pub fn portable_base() -> Option<PathBuf> {
    portable_root()
        .or_else(appimage_portable_home)
        .or_else(appimage_portable_config)
}

/// Whether this Irori runs in portable mode, so it must leave the host system
/// alone: no registry entries, Start/app menu shortcuts, URL handler or host
/// MIME associations.
pub fn is_portable() -> bool {
    static PORTABLE: OnceCell<bool> = OnceCell::new();
    *PORTABLE.get_or_init(|| portable_base().is_some())
}

/// The art store's name for the files it keeps for `url`: the first
/// 12 bytes of its SHA-256, in hex.
pub fn art_digest(url: &str) -> String {
    use sha2::{Digest as _, Sha256};
    hex::encode(&Sha256::digest(url.as_bytes())[..12])
}

/// Read-only view of configured root directories used by deletion guards
/// (`irori_core_io::fs_guard`) and store install path resolution
/// (`irori_core_io::store_helpers`) without coupling `irori-core-io` to the
/// full settings schema.
pub trait ProtectedDirs {
    /// Configured library, prefix, compat-tools, and download roots that must
    /// never be deleted recursively.
    fn protected_root_paths(&self) -> [&str; 4];

    /// Default install directory for `runner` (before `~` expansion).
    fn install_folder_for(&self, runner: &Runner) -> String;
}

impl<T: ProtectedDirs + ?Sized> ProtectedDirs for std::sync::Arc<T> {
    fn protected_root_paths(&self) -> [&str; 4] {
        (**self).protected_root_paths()
    }

    fn install_folder_for(&self, runner: &Runner) -> String {
        (**self).install_folder_for(runner)
    }
}

/// Sanitize a game identifier for safe use as a flat filename under
/// `<irori_data_dir>/mangohud/`, `controller/`, or `vkbasalt/`. Any character
/// outside `[a-zA-Z0-9_-]` becomes `_`.
pub fn sanitize_game_id_for_filename(id: &str) -> String {
    let sanitized: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "game".into()
    } else {
        sanitized
    }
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

/// Decode the URL path portion of an `irori://wine-prefix/<path>` deep link,
/// preserving Unix leading `/` and Windows drive prefixes while rejecting `..`,
/// NUL bytes, UNC paths, and bare drive roots.
pub fn parse_prefix_deep_link(decoded_url_path: &str) -> Option<PathBuf> {
    if decoded_url_path.contains('\0') {
        return None;
    }
    let trimmed = decoded_url_path.trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.starts_with('\\')
        || trimmed.split(['/', '\\']).any(|s| s == "..")
    {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let is_win = bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':');
    if is_win {
        let rest = trimmed.get(2..)?;
        if rest.trim_start_matches(['/', '\\']).is_empty() {
            return None;
        }
        return Some(PathBuf::from(trimmed));
    }
    Some(PathBuf::from(format!("/{trimmed}")))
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

/// Abbreviate a leading user home directory to `~` (or `~/...`) for display
/// and portable serialization without touching paths outside home.
pub fn shorten_home(path: impl AsRef<Path>) -> String {
    let home = dirs::home_dir();
    shorten_home_with(path.as_ref(), home.as_deref())
}

fn is_windows_path_str(s: &str) -> bool {
    matches!(
        s.as_bytes(),
        [drive, b':', ..] if drive.is_ascii_alphabetic()
    ) || s.starts_with(r"\\")
}

fn is_root_home(trimmed_home: &str) -> bool {
    if trimmed_home.is_empty() {
        return true;
    }
    if matches!(
        trimmed_home.as_bytes(),
        [drive, b':'] if drive.is_ascii_alphabetic()
    ) {
        return true;
    }
    // Reject bare UNC host (`\\server`) with no share/user component.
    if let Some(after_unc) = trimmed_home.strip_prefix(r"\\") {
        let mut segments = after_unc.split(['/', '\\']).filter(|seg| !seg.is_empty());
        return segments.next().is_none() || segments.next().is_none();
    }
    false
}

fn strip_windows_home_prefix<'a>(path: &'a str, trimmed_home: &str) -> Option<&'a str> {
    let (head, tail) = path.split_at_checked(trimmed_home.len())?;
    let matches = head.bytes().zip(trimmed_home.bytes()).all(|(a, b)| {
        (matches!(a, b'/' | b'\\') && matches!(b, b'/' | b'\\')) || a.eq_ignore_ascii_case(&b)
    });
    matches.then_some(tail)
}

/// Pure variant of [`shorten_home`] accepting an explicit home directory.
///
/// Works identically for Unix (`/home/alice/...`) and Windows
/// (`C:\Users\Alice\...`, `C:/Users/Alice/...`, `\\server\users\alice\...`)
/// paths regardless of host OS, refuses to shorten root directories (`/` or
/// `C:\`), collapses redundant separators after home, and never matches sibling
/// prefixes such as `/home/alice2` against `/home/alice`.
pub fn shorten_home_with(path: &Path, home: Option<&Path>) -> String {
    let path_str = path.to_string_lossy();
    let Some(home) = home.filter(|h| !h.as_os_str().is_empty()) else {
        return path_str.into_owned();
    };
    let home_str = home.to_string_lossy();
    let trimmed_home = home_str.trim_end_matches(['/', '\\']);
    if is_root_home(trimmed_home) {
        return path_str.into_owned();
    }
    let rest = if let Some(rest) = path_str.strip_prefix(trimmed_home) {
        Some(rest)
    } else if is_windows_path_str(trimmed_home) {
        strip_windows_home_prefix(&path_str, trimmed_home)
    } else {
        None
    };
    if let Some(rest) = rest {
        if rest.is_empty() {
            return "~".to_string();
        }
        if rest.starts_with(['/', '\\']) {
            let after_sep = rest.trim_start_matches(['/', '\\']);
            if after_sep.is_empty() {
                return "~".to_string();
            }
            return format!("~/{after_sep}");
        }
    }
    path_str.into_owned()
}

/// Normalized equality between two directory paths (case-insensitive on Windows).
pub fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.components().collect::<PathBuf>();
    let (a, b) = (norm(a), norm(b));
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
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
mod tests;
