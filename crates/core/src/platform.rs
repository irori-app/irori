//! Host capabilities. A game's build platform is independent of its host.
use crate::{InstallPlatform, WineKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static STANDALONE_SESSION: AtomicBool = AtomicBool::new(false);

/// The desktop operating systems supported by Irori.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPlatform {
    Linux,
    Mac,
    Windows,
}

impl HostPlatform {
    /// Host selected at compile time; never inferred from a game's metadata.
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Linux
        }
    }
    pub const fn native(self) -> InstallPlatform {
        match self {
            Self::Linux => InstallPlatform::Linux,
            Self::Mac => InstallPlatform::Mac,
            Self::Windows => InstallPlatform::Windows,
        }
    }
    pub fn supports(self, build: InstallPlatform) -> bool {
        build == self.native()
            || matches!(build, InstallPlatform::Windows | InstallPlatform::Browser)
    }
    pub fn needs_wine(self, build: InstallPlatform) -> bool {
        build == InstallPlatform::Windows && self != Self::Windows
    }
    pub const fn supports_wine(self, kind: WineKind) -> bool {
        match self {
            Self::Linux => matches!(kind, WineKind::Wine | WineKind::Proton),
            Self::Mac => matches!(
                kind,
                WineKind::Wine | WineKind::Crossover | WineKind::Toolkit
            ),
            Self::Windows => false,
        }
    }
}

/// Steam's default installation location. User overrides take precedence.
pub fn steam_dir() -> PathBuf {
    let home = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
    match HostPlatform::current() {
        HostPlatform::Mac => home.join("Library/Application Support/Steam"),
        HostPlatform::Windows => windows_steam_dir(),
        HostPlatform::Linux => home.join(".steam/steam"),
    }
}

/// Normalize a raw Windows Steam directory path (from the registry or
/// settings): trim whitespace/quotes, turn `/` into `\`, strip redundant
/// trailing backslashes except for a drive root (`D:\`), and anchor bare
/// drives (`D:`) to `D:\`.
pub fn normalize_windows_steam_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut normalized = trimmed.replace('/', "\\");
    while normalized.ends_with('\\')
        && !matches!(
            normalized.as_bytes(),
            [drive, b':', b'\\'] if drive.is_ascii_alphabetic()
        )
    {
        normalized.pop();
    }
    if matches!(
        normalized.as_bytes(),
        [drive, b':'] if drive.is_ascii_alphabetic()
    ) {
        normalized.push('\\');
    }
    if normalized.trim_matches('\\').is_empty() {
        return None;
    }
    Some(normalized)
}

/// Pick the best Windows Steam directory from registry candidates (preferred
/// order) and environment-derived fallback candidates (`ProgramFiles(x86)` /
/// `ProgramFiles`).
pub fn select_windows_steam_dir(
    registry_candidates: &[Option<String>],
    env_candidates: &[PathBuf],
    has_library_vdf: impl Fn(&Path) -> bool,
    has_steamapps: impl Fn(&Path) -> bool,
    dir_exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let reg_paths: Vec<PathBuf> = registry_candidates
        .iter()
        .filter_map(|raw| raw.as_deref().and_then(normalize_windows_steam_path))
        .map(PathBuf::from)
        .collect();

    reg_paths
        .iter()
        .chain(env_candidates.iter())
        .find(|p| has_library_vdf(p))
        .or_else(|| {
            reg_paths
                .iter()
                .chain(env_candidates.iter())
                .find(|p| has_steamapps(p))
        })
        .or_else(|| reg_paths.iter().find(|p| dir_exists(p)))
        .or_else(|| reg_paths.first())
        .or_else(|| env_candidates.iter().find(|p| dir_exists(p)))
        .or_else(|| env_candidates.first())
        .cloned()
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)\Steam"))
}

#[cfg(windows)]
fn read_registry_string(
    root: windows_sys::Win32::System::Registry::HKEY,
    subkey: &str,
    value: &str,
) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};

    const MAX_REG_PATH_BYTES: u32 = 64 * 1024;

    let subkey_wide: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
    let value_wide: Vec<u16> = OsStr::new(value).encode_wide().chain(Some(0)).collect();

    let mut bytes: u32 = 0;
    // SAFETY: `root` is a predefined Windows registry root handle; `subkey_wide`
    // and `value_wide` are NUL-terminated UTF-16 strings alive for this call;
    // `pvData` is null so `RegGetValueW` only writes the required byte count
    // into the aligned `bytes` out-pointer.
    #[expect(unsafe_code, reason = "Win32 OS version query FFI")]
    let status = unsafe {
        RegGetValueW(
            root,
            subkey_wide.as_ptr(),
            value_wide.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS || bytes == 0 || bytes > MAX_REG_PATH_BYTES {
        return None;
    }

    let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
    let mut buf_bytes = u32::try_from(buf.len().saturating_mul(2)).ok()?;
    // SAFETY: `buf` is a writable UTF-16 buffer of `buf_bytes` bytes;
    // `subkey_wide` and `value_wide` remain valid NUL-terminated UTF-16 strings
    // for the duration of this synchronous Win32 call.
    #[expect(unsafe_code, reason = "Win32 OS version query FFI")]
    let status = unsafe {
        RegGetValueW(
            root,
            subkey_wide.as_ptr(),
            value_wide.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast::<core::ffi::c_void>(),
            &mut buf_bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }

    let units = (buf_bytes as usize / 2).min(buf.len());
    let slice = buf.get(..units)?;
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let text = String::from_utf16_lossy(slice.get(..end)?);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(windows)]
fn windows_steam_registry_candidates() -> [Option<String>; 3] {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    [
        read_registry_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        read_registry_string(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
        read_registry_string(HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ]
}

#[cfg(not(windows))]
fn windows_steam_registry_candidates() -> [Option<String>; 3] {
    [None, None, None]
}

fn windows_steam_dir() -> PathBuf {
    let registry_candidates = windows_steam_registry_candidates();
    let mut env_candidates = Vec::new();
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        env_candidates.push(PathBuf::from(pf86).join("Steam"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let candidate = PathBuf::from(pf).join("Steam");
        if !env_candidates.contains(&candidate) {
            env_candidates.push(candidate);
        }
    }
    if env_candidates.is_empty() {
        env_candidates.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
    }
    select_windows_steam_dir(
        &registry_candidates,
        &env_candidates,
        |p| {
            p.join("config").join("libraryfolders.vdf").is_file()
                || p.join("steamapps").join("libraryfolders.vdf").is_file()
        },
        |p| p.join("steamapps").is_dir(),
        |p| p.is_dir(),
    )
}

/// Where Steam keeps its files on Linux under `home`, most common first:
/// native, Flatpak (old and new layouts) and Snap.
pub fn linux_steam_dirs(home: &Path) -> Vec<PathBuf> {
    let flatpak = home.join(".var/app/com.valvesoftware.Steam");
    vec![
        home.join(".steam/steam"),
        home.join(".local/share/Steam"),
        home.join(".steam/debian-installation"),
        flatpak.join(".steam/steam"),
        flatpak.join(".local/share/Steam"),
        flatpak.join("data/Steam"),
        home.join("snap/steam/common/.local/share/Steam"),
    ]
}

/// The Linux Steam under `home` whose files have `marker` (`steamapps`,
/// `userdata`). One that lists its libraries wins over one that doesn't:
/// a native Steam that was removed for the Flatpak often leaves an empty
/// `~/.steam/steam/steamapps` behind.
pub fn find_linux_steam(home: &Path, marker: &str) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = linux_steam_dirs(home)
        .into_iter()
        .filter(|d| d.join(marker).is_dir())
        .collect();
    dirs.iter()
        .find(|d| {
            d.join("config/libraryfolders.vdf").is_file()
                || d.join("steamapps/libraryfolders.vdf").is_file()
        })
        .or_else(|| dirs.first())
        .cloned()
}

/// Mark this process as running inside Irori's own standalone display-manager
/// session (`irori --session`).
pub fn enable_standalone_session() {
    STANDALONE_SESSION.store(true, Ordering::Relaxed);
}

/// Whether this process runs inside Irori's own standalone Linux session
/// (`irori --session` or `IRORI_SESSION=1`).
pub fn in_standalone_session() -> bool {
    STANDALONE_SESSION.load(Ordering::Relaxed)
        || standalone_session_from(|key| std::env::var(key).ok())
}

/// [`in_standalone_session`] over an environment lookup.
pub fn standalone_session_from(var: impl Fn(&str) -> Option<String>) -> bool {
    var("IRORI_SESSION").is_some_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
}

/// Whether the outer Wayland/X11 session compositor is `gamescope` (either
/// SteamOS Game Mode or Irori's standalone session with the gamescope
/// fallback), so per-game gamescope wrappers must not be nested.
pub fn in_gamescope_session() -> bool {
    gamescope_session_from(|key| std::env::var(key).ok())
}

/// [`in_gamescope_session`] over an environment lookup.
pub fn gamescope_session_from(var: impl Fn(&str) -> Option<String>) -> bool {
    var("XDG_CURRENT_DESKTOP").is_some_and(|v| {
        v.split(':')
            .any(|part| part.trim().eq_ignore_ascii_case("gamescope"))
    })
}

/// Whether Irori runs inside Steam's controller interface: the Steam Deck's
/// Game Mode (a gamescope session owned by Steam) or Steam Big Picture, which
/// marks the programs it starts with `SteamGamepadUI=1`.
///
/// An Irori standalone session (`--session` / `IRORI_SESSION=1`) running on
/// gamescope without `SteamGamepadUI=1` is not owned by Steam.
pub fn in_steam_gamepad_ui() -> bool {
    let standalone = STANDALONE_SESSION.load(Ordering::Relaxed);
    steam_gamepad_ui_with(|key| std::env::var(key).ok(), standalone)
}

/// [`in_steam_gamepad_ui`] over an environment lookup.
pub fn steam_gamepad_ui_from(var: impl Fn(&str) -> Option<String>) -> bool {
    steam_gamepad_ui_with(var, false)
}

fn steam_gamepad_ui_with(var: impl Fn(&str) -> Option<String>, standalone_flag: bool) -> bool {
    var("SteamGamepadUI").is_some_and(|v| v.trim() == "1")
        || (gamescope_session_from(&var) && !standalone_flag && !standalone_session_from(&var))
}

/// Whether Irori was launched directly inside Steam's Game Mode or Big Picture
/// (`SteamGamepadUI=1`).
///
/// Unlike [`in_steam_gamepad_ui`], this returns `false` for generic desktop
/// `gamescope -- irori` sessions where Steam does not own the shell.
pub fn in_steam_game_mode() -> bool {
    in_steam_game_mode_from(|key| std::env::var(key).ok())
}

/// [`in_steam_game_mode`] over an environment lookup.
pub fn in_steam_game_mode_from(var: impl Fn(&str) -> Option<String>) -> bool {
    var("SteamGamepadUI").is_some_and(|v| v.trim() == "1")
}

pub fn null_device() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

/// Read the first available Linux `os-release` file (checking Flatpak host
/// paths before container paths).
pub fn read_linux_os_release() -> Option<String> {
    [
        "/run/host/os-release",
        "/run/host/etc/os-release",
        "/etc/os-release",
        "/usr/lib/os-release",
    ]
    .iter()
    .find_map(|p| std::fs::read_to_string(p).ok())
}

/// Detect the active Linux desktop environment and display session type
/// (`wayland` / `x11`) from standard XDG and display environment variables.
pub fn detect_linux_desktop_env() -> (Option<String>, Option<String>) {
    let non_empty = |k: &str| std::env::var(k).ok().filter(|s| !s.trim().is_empty());
    let desktop = [
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
        "DESKTOP_SESSION",
    ]
    .into_iter()
    .find_map(non_empty);
    let session = non_empty("XDG_SESSION_TYPE")
        .or_else(|| non_empty("WAYLAND_DISPLAY").map(|_| "wayland".into()))
        .or_else(|| non_empty("DISPLAY").map(|_| "x11".into()));
    (desktop, session)
}

/// Resolve a macOS app bundle to its declared executable, preserving process
/// tracking, arguments and environment rather than detaching via `open -a`.
pub fn bundle_executable(bundle: &Path) -> anyhow::Result<PathBuf> {
    use anyhow::{Context as _, ensure};
    let info = plist::Value::from_file(bundle.join("Contents/Info.plist"))
        .context("Could not read the application's Info.plist")?;
    let name = info
        .as_dictionary()
        .and_then(|d| d.get("CFBundleExecutable"))
        .and_then(plist::Value::as_string)
        .context("The app has no CFBundleExecutable")?;
    ensure!(
        !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\']),
        "Invalid bundle executable name"
    );
    let exe = bundle.join("Contents/MacOS").join(name);
    ensure!(
        crate::util::is_executable(&exe),
        "The app executable was not found or is not executable: {}",
        exe.display()
    );
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_steam_gamepad_ui() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert!(steam_gamepad_ui_from(env(&[(
            "XDG_CURRENT_DESKTOP",
            "gamescope"
        )])));
        assert!(steam_gamepad_ui_from(env(&[("SteamGamepadUI", "1")])));
        assert!(!steam_gamepad_ui_from(env(&[("SteamGamepadUI", "0")])));
        assert!(in_steam_game_mode_from(env(&[("SteamGamepadUI", "1")])));
        assert!(!in_steam_game_mode_from(env(&[("SteamGamepadUI", "0")])));
        assert!(!in_steam_game_mode_from(env(&[(
            "XDG_CURRENT_DESKTOP",
            "gamescope",
        )])));
        assert!(!steam_gamepad_ui_from(env(&[(
            "XDG_CURRENT_DESKTOP",
            "KDE"
        )])));
        assert!(!steam_gamepad_ui_from(env(&[])));

        // Standalone Irori session on gamescope is still a gamescope session
        // (no nested gamescope) but is not Steam's Game Mode.
        let standalone_gs = env(&[
            ("XDG_CURRENT_DESKTOP", "Irori:gamescope"),
            ("IRORI_SESSION", "1"),
        ]);
        assert!(standalone_session_from(standalone_gs));
        assert!(gamescope_session_from(standalone_gs));
        assert!(!steam_gamepad_ui_from(standalone_gs));
        assert!(!steam_gamepad_ui_with(
            env(&[("XDG_CURRENT_DESKTOP", "gamescope")]),
            true
        ));
        assert!(steam_gamepad_ui_from(env(&[
            ("XDG_CURRENT_DESKTOP", "gamescope"),
            ("IRORI_SESSION", "1"),
            ("SteamGamepadUI", "1"),
        ])));
    }
    #[test]
    fn host_build_matrix() {
        for host in [
            HostPlatform::Linux,
            HostPlatform::Mac,
            HostPlatform::Windows,
        ] {
            assert!(host.supports(host.native()));
            assert!(host.supports(InstallPlatform::Windows));
            assert!(host.supports(InstallPlatform::Browser));
            assert!(!host.needs_wine(host.native()));
        }
        assert!(HostPlatform::Mac.needs_wine(InstallPlatform::Windows));
        assert!(HostPlatform::Linux.needs_wine(InstallPlatform::Windows));
        assert!(!HostPlatform::Windows.supports(InstallPlatform::Linux));
        assert!(!HostPlatform::Linux.supports(InstallPlatform::Mac));
        assert!(!HostPlatform::Mac.supports_wine(WineKind::Proton));
        assert!(!HostPlatform::Windows.supports_wine(WineKind::Wine));
    }
    #[test]
    fn bundle_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Contents")).unwrap();
        let mut dict = plist::Dictionary::new();
        dict.insert(
            "CFBundleExecutable".into(),
            plist::Value::String("../outside".into()),
        );
        plist::Value::Dictionary(dict)
            .to_file_binary(dir.path().join("Contents/Info.plist"))
            .unwrap();
        assert!(
            bundle_executable(dir.path())
                .unwrap_err()
                .to_string()
                .contains("Invalid")
        );
    }

    #[test]
    fn normalizes_windows_steam_paths() {
        assert_eq!(
            normalize_windows_steam_path("D:/Steam"),
            Some(r"D:\Steam".to_string())
        );
        assert_eq!(
            normalize_windows_steam_path("  \"D:/Games/Steam/\"  "),
            Some(r"D:\Games\Steam".to_string())
        );
        assert_eq!(normalize_windows_steam_path("D:"), Some(r"D:\".to_string()));
        assert_eq!(
            normalize_windows_steam_path("D:///"),
            Some(r"D:\".to_string())
        );
        assert_eq!(
            normalize_windows_steam_path(r"\\nas\Steam\"),
            Some(r"\\nas\Steam".to_string())
        );
        assert_eq!(normalize_windows_steam_path(""), None);
        assert_eq!(normalize_windows_steam_path("   "), None);
        assert_eq!(normalize_windows_steam_path("///"), None);
    }

    #[test]
    fn selects_windows_steam_dir_with_registry_priority() {
        let env = vec![
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"C:\Program Files\Steam"),
        ];

        // HKCU forward-slash path with libraryfolders.vdf wins over default ProgramFiles.
        let picked = select_windows_steam_dir(
            &[Some("D:/Steam".to_string()), None, None],
            &env,
            |p| p == Path::new(r"D:\Steam") || p == Path::new(r"C:\Program Files (x86)\Steam"),
            |_| true,
            |_| true,
        );
        assert_eq!(picked, PathBuf::from(r"D:\Steam"));

        // Stale HKCU entry falls through to HKLM WOW6432Node entry that has Steam files.
        let picked = select_windows_steam_dir(
            &[
                Some(r"C:\OldSteam".to_string()),
                Some(r"E:\Steam\".to_string()),
                None,
            ],
            &env,
            |p| p == Path::new(r"E:\Steam"),
            |p| p == Path::new(r"E:\Steam"),
            |p| p == Path::new(r"E:\Steam"),
        );
        assert_eq!(picked, PathBuf::from(r"E:\Steam"));

        // Existing registry install beats non-existent fallback even before steamapps exists.
        let picked = select_windows_steam_dir(
            &[None, None, Some("F:/Steam".to_string())],
            &env,
            |_| false,
            |_| false,
            |p| p == Path::new(r"F:\Steam"),
        );
        assert_eq!(picked, PathBuf::from(r"F:\Steam"));

        // Empty registry falls back to existing ProgramFiles candidate.
        let picked = select_windows_steam_dir(
            &[None, Some("   ".to_string()), None],
            &env,
            |_| false,
            |_| false,
            |p| p == Path::new(r"C:\Program Files\Steam"),
        );
        assert_eq!(picked, PathBuf::from(r"C:\Program Files\Steam"));

        // Completely empty candidates fall back to Program Files (x86)\Steam.
        let picked =
            select_windows_steam_dir(&[None, None, None], &[], |_| false, |_| false, |_| false);
        assert_eq!(picked, PathBuf::from(r"C:\Program Files (x86)\Steam"));
    }
}
