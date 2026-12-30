//! New versions of Irori itself. Finds out how Irori was installed, asks
//! GitHub at most once a day whether a newer release is out, and remembers
//! the version the user dismissed and the version that ran last.
//!
//! Package managers' installs are updated by their package manager: Irori
//! points at its command and, on Linux when a terminal emulator is available,
//! offers to run it in a terminal window. The installs nothing else updates
//! (the AppImage, the tarball, the macOS app, the Windows zips and setup) can
//! download and check the new release and put it in at the next restart
//! ([`crate::self_update`]); the release page stays offered too. Standalone
//! Flatpak bundles without a configured remote link directly to the release
//! page instead of suggesting `flatpak update`. Packagers who build Irori
//! themselves turn the check off by setting `IRORI_UPDATE_EXPLANATION` when
//! building (or in the environment); its text is shown instead of checking.

mod star_prompt;
pub mod terminal;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result};
use irori_core::util;
use irori_core_io::{
    github_releases::{self, CheckKind, GuardedFetch},
    json_store,
};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

/// GitHub's newest published release: never a draft or a pre-release.
pub const RELEASES_API: &str = "https://api.github.com/repos/irori-app/irori/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/irori-app/irori/releases/tag/v";
/// Seconds between two automatic checks.
const CHECK_EVERY: u64 = 24 * 60 * 60;

/// The distribution package manager that updates a Linux `/usr` install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemPackageManager {
    Pacman,
    Apt,
    Dnf,
    Zypper,
}

impl SystemPackageManager {
    /// The command that updates Irori through this package manager.
    pub fn update_command(self) -> &'static str {
        match self {
            Self::Pacman => "sudo pacman -Syu irori",
            Self::Apt => "sudo apt update && sudo apt install irori",
            Self::Dnf => "sudo dnf upgrade irori",
            Self::Zypper => "sudo zypper refresh && sudo zypper update irori",
        }
    }

    /// Short display name for the install channel indicator.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pacman => "pacman",
            Self::Apt => "apt",
            Self::Dnf => "dnf",
            Self::Zypper => "zypper",
        }
    }
}

/// How this copy of Irori was installed, which decides who updates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// Flatpak installed from a configured remote (such as Flathub).
    Flatpak,
    /// Standalone `.flatpak` bundle without a remote URL: `flatpak update`
    /// cannot fetch newer versions, so Irori links to the release page.
    FlatpakBundle,
    /// A distribution package under `/usr`: apt, dnf (Irori's repository
    /// or Fedora COPR), zypper, or pacman (Irori's repository or the AUR).
    SystemPackage(Option<SystemPackageManager>),
    Nix,
    /// Run from a Cargo `target` folder.
    Source,
    /// A packager set `IRORI_UPDATE_EXPLANATION`; their text, untranslated.
    Packaged(String),
    Homebrew,
    Scoop,
    Winget,
    /// The tarball, a disk image, a zip or the Windows setup: the user
    /// updates by hand.
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DetectCacheKey {
    exe: Option<PathBuf>,
    flatpak_id: Option<OsString>,
    explanation: Option<OsString>,
    appimage: Option<OsString>,
    appdir: Option<OsString>,
    portable: bool,
}

impl DetectCacheKey {
    fn current() -> Self {
        Self {
            exe: std::env::current_exe().ok(),
            flatpak_id: std::env::var_os("FLATPAK_ID"),
            explanation: std::env::var_os("IRORI_UPDATE_EXPLANATION"),
            appimage: std::env::var_os("APPIMAGE"),
            appdir: std::env::var_os("APPDIR"),
            portable: irori_core::paths::is_portable(),
        }
    }
}

type CachedDetect = (
    DetectCacheKey,
    InstallKind,
    Option<crate::self_update::Layout>,
);

static DETECT_CACHE: LazyLock<Mutex<Option<CachedDetect>>> = LazyLock::new(|| Mutex::new(None));

fn detect_cached_with<F>(
    cache: &Mutex<Option<CachedDetect>>,
    key: DetectCacheKey,
    compute: F,
) -> (InstallKind, Option<crate::self_update::Layout>)
where
    F: FnOnce() -> (InstallKind, Option<crate::self_update::Layout>),
{
    if let Some((cached_key, kind, layout)) = cache.lock().as_ref()
        && *cached_key == key
    {
        return (kind.clone(), layout.clone());
    }
    let (kind, layout) = compute();
    *cache.lock() = Some((key, kind.clone(), layout.clone()));
    (kind, layout)
}

fn detect_install_kind_uncached() -> InstallKind {
    let exe = std::env::current_exe()
        .ok()
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
        .unwrap_or_default();
    let is_system_usr = exe.starts_with("/usr") && !exe.starts_with("/usr/local");
    let system_pkg_manager = if cfg!(target_os = "linux") && is_system_usr {
        if Path::new("/run/ostree-booted").exists() {
            None
        } else {
            let os_release = std::fs::read_to_string("/etc/os-release").ok();
            detect_system_package_manager(os_release.as_deref(), has_system_binary)
        }
    } else {
        None
    };
    let flatpak = std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists();
    // Default Flatpak installs to `InstallKind::Flatpak` synchronously;
    // `AppUpdater::refine_environment` refines standalone bundles off the main thread.
    let probe = Probe {
        explanation: option_env!("IRORI_UPDATE_EXPLANATION")
            .map(str::to_string)
            .or_else(|| std::env::var("IRORI_UPDATE_EXPLANATION").ok())
            .filter(|s| !s.trim().is_empty()),
        flatpak,
        flatpak_bundle: false,
        source_build: exe.ancestors().any(|a| {
            a.file_name().is_some_and(|n| n == "target")
                && a.parent().is_some_and(|p| p.join("Cargo.toml").is_file())
        }),
        homebrew_cask: cfg!(target_os = "macos")
            && ["/opt/homebrew/Caskroom/irori", "/usr/local/Caskroom/irori"]
                .iter()
                .any(|p| Path::new(p).is_dir()),
        install_ini: exe
            .parent()
            .and_then(|dir| std::fs::read_to_string(dir.join("install.ini")).ok()),
        scoop_files: exe.parent().is_some_and(|dir| {
            dir.join("manifest.json").is_file() && dir.join("install.json").is_file()
        }),
        system_pkg_manager,
    };
    classify(&exe, &probe)
}

/// Detect both [`InstallKind`] and any manual self-update [`crate::self_update::Layout`],
/// cached by the active process executable and relevant environment variables so
/// startup (`AppUpdater::load` + `DiagnosticEnv::current`) probes once while
/// tests mutating `FLATPAK_ID` / `APPIMAGE` / `IRORI_UPDATE_EXPLANATION` observe
/// fresh results immediately.
pub(crate) fn detect_install_and_layout() -> (InstallKind, Option<crate::self_update::Layout>) {
    detect_cached_with(&DETECT_CACHE, DetectCacheKey::current(), || {
        let kind = detect_install_kind_uncached();
        let layout = (kind == InstallKind::Manual)
            .then(crate::self_update::detect)
            .flatten();
        (kind, layout)
    })
}

impl InstallKind {
    /// Look at this process.
    pub fn detect() -> Self {
        detect_install_and_layout().0
    }

    /// Whether Irori checks GitHub automatically and pops up update notices.
    pub fn checks(&self) -> bool {
        matches!(
            self,
            Self::Flatpak
                | Self::FlatpakBundle
                | Self::SystemPackage(_)
                | Self::Homebrew
                | Self::Scoop
                | Self::Winget
                | Self::Manual
        )
    }

    /// Whether the user can manually check GitHub for newer releases.
    pub fn can_check_manually(&self) -> bool {
        self.checks()
    }

    /// The command that updates Irori, for package managers the user runs.
    pub fn update_command(&self) -> Option<&'static str> {
        match self {
            Self::Flatpak => Some("flatpak update app.irori.Irori"),
            Self::SystemPackage(Some(pm)) => Some(pm.update_command()),
            Self::Homebrew => Some("brew upgrade --cask irori"),
            Self::Scoop => Some("scoop update irori"),
            Self::Winget => Some("winget upgrade Irori.Irori"),
            _ => None,
        }
    }
}

/// Whether `name` exists as a regular file (or symlink to one) in standard
/// Linux system binary directories.
pub fn has_system_binary(name: &str) -> bool {
    ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        .iter()
        .any(|dir| Path::new(dir).join(name).is_file())
}

/// Detect the Linux distribution's package manager from `/etc/os-release`
/// (with a fallback to checking package manager binaries on systems whose
/// `/etc/os-release` is missing or unrecognized).
pub fn detect_system_package_manager(
    os_release: Option<&str>,
    has_bin: impl Fn(&str) -> bool,
) -> Option<SystemPackageManager> {
    if let Some(content) = os_release {
        let value = |key: &str| {
            content.lines().find_map(|l| {
                let v = l.trim().strip_prefix(key)?.strip_prefix('=')?;
                Some(v.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
            })
        };
        let mut ids: Vec<String> = Vec::new();
        for v in [value("ID"), value("ID_LIKE"), value("VARIANT_ID")]
            .into_iter()
            .flatten()
        {
            for id in v.split_whitespace() {
                if !ids.iter().any(|i| i == id) {
                    ids.push(id.to_string());
                }
            }
        }
        const IMAGE_BASED: &[&str] = &[
            "steamos",
            "bazzite",
            "silverblue",
            "kinoite",
            "sericea",
            "onyx",
            "aurora",
            "bluefin",
            "nixos",
            "microos",
            "opensuse-microos",
            "aeon",
            "opensuse-aeon",
            "kalpa",
            "opensuse-kalpa",
        ];
        if ids
            .iter()
            .any(|i| IMAGE_BASED.contains(&i.as_str()) || i.ends_with("-atomic"))
        {
            return None;
        }
        // Independent distributions that use another native package manager
        // (Portage, XBPS, apk, eopkg, slackpkg, Guix, swupd, etc.) must return
        // `None` instead of falling through to binary probing, where tools such
        // as Gentoo's `eselect-java` `/usr/bin/apt` symlink or chroot helpers
        // would cause false positives.
        const OTHER_PACKAGE_MANAGERS: &[&str] = &[
            "gentoo",
            "funtoo",
            "calculate",
            "void",
            "alpine",
            "chimera",
            "postmarketos",
            "solus",
            "slackware",
            "guix",
            "clear-linux-os",
            "exherbo",
            "crux",
        ];
        if ids
            .iter()
            .any(|i| OTHER_PACKAGE_MANAGERS.contains(&i.as_str()))
        {
            return None;
        }
        if let Some(pm) = ids.iter().find_map(|id| match id.as_str() {
            "arch" | "manjaro" | "endeavouros" | "cachyos" | "garuda" => {
                Some(SystemPackageManager::Pacman)
            }
            "debian" | "ubuntu" | "pop" | "linuxmint" | "elementary" | "zorin" => {
                Some(SystemPackageManager::Apt)
            }
            "fedora" | "rhel" | "centos" | "rocky" | "almalinux" | "nobara" | "ultramarine" => {
                Some(SystemPackageManager::Dnf)
            }
            "opensuse" | "opensuse-tumbleweed" | "opensuse-leap" | "suse" => {
                Some(SystemPackageManager::Zypper)
            }
            _ => None,
        }) {
            return Some(pm);
        }
    }
    // If another distro's native package manager is present, avoid guessing
    // from secondary binaries (e.g. Gentoo's `emerge` alongside `eselect-java`
    // `/usr/bin/apt` or Debian chroot tools).
    const OTHER_PM_BINS: &[&str] = &[
        "emerge",
        "xbps-install",
        "eopkg",
        "apk",
        "slackpkg",
        "swupd",
        "guix",
    ];
    if OTHER_PM_BINS.iter().any(|bin| has_bin(bin)) {
        return None;
    }
    if has_bin("pacman") {
        Some(SystemPackageManager::Pacman)
    } else if has_bin("apt-get") && has_bin("dpkg") {
        // Require `apt-get` + `dpkg` rather than bare `apt`, which collides
        // with Java's `apt` wrapper (such as `eselect-java` on Gentoo).
        Some(SystemPackageManager::Apt)
    } else if has_bin("dnf") {
        Some(SystemPackageManager::Dnf)
    } else if has_bin("zypper") {
        Some(SystemPackageManager::Zypper)
    } else {
        None
    }
}

/// Parse `flatpak info --show-origin` and `flatpak remotes --columns=name,url`
/// to tell a remote-backed install from a standalone `.flatpak` bundle whose
/// auto-generated `*-origin` remote has no HTTP(S) URL.
#[cfg(any(target_os = "linux", test))]
pub(super) fn flatpak_origin_has_remote(origin: &str, remotes_output: &str) -> bool {
    let origin = origin.trim();
    if origin.is_empty() {
        return false;
    }
    let mut saw_any_remote = false;
    for line in remotes_output.lines() {
        let mut cols = line.split_whitespace();
        let Some(name) = cols.next() else {
            continue;
        };
        saw_any_remote = true;
        if name == origin {
            let url = cols.next().unwrap_or("");
            return url.starts_with("https://") || url.starts_with("http://");
        }
    }
    if saw_any_remote {
        return false;
    }
    !origin.ends_with("-origin")
}

/// What [`classify`] needs to know besides the executable's path.
#[derive(Debug, Default)]
struct Probe {
    explanation: Option<String>,
    flatpak: bool,
    flatpak_bundle: bool,
    source_build: bool,
    homebrew_cask: bool,
    /// `install.ini` beside the executable, written by the Windows setup.
    install_ini: Option<String>,
    /// Scoop's `manifest.json` and `install.json` beside the executable,
    /// which every Scoop app version folder has, wherever `SCOOP` puts it.
    scoop_files: bool,
    /// Detected distribution package manager on Linux (`/usr` installs).
    system_pkg_manager: Option<SystemPackageManager>,
}

fn classify(exe: &Path, probe: &Probe) -> InstallKind {
    if let Some(text) = &probe.explanation {
        return InstallKind::Packaged(text.clone());
    }
    if probe.flatpak {
        return if probe.flatpak_bundle {
            InstallKind::FlatpakBundle
        } else {
            InstallKind::Flatpak
        };
    }
    if probe.source_build {
        return InstallKind::Source;
    }
    let path = exe.to_string_lossy().replace('\\', "/").to_lowercase();
    if path.starts_with("/nix/store/") {
        return InstallKind::Nix;
    }
    if path.starts_with("/usr/") && !path.starts_with("/usr/local/") {
        return InstallKind::SystemPackage(probe.system_pkg_manager);
    }
    if probe.homebrew_cask {
        return InstallKind::Homebrew;
    }
    if path.contains("/scoop/apps/irori/") || (probe.scoop_files && path.contains("/apps/irori/")) {
        return InstallKind::Scoop;
    }
    if probe
        .install_ini
        .as_deref()
        .and_then(ini_channel)
        .is_some_and(|c| c.eq_ignore_ascii_case("winget"))
    {
        return InstallKind::Winget;
    }
    InstallKind::Manual
}

/// `Channel=` of the Windows setup's `install.ini`.
fn ini_channel(ini: &str) -> Option<&str> {
    ini.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("channel")
            .then(|| value.trim())
    })
}

/// A published version of Irori.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// `X.Y.Z`, without the tag's `v`.
    pub version: String,
    /// The release's page.
    pub url: String,
    /// Plain-text excerpt of this version's published notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Where installing an update by Irori itself stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SelfInstall {
    /// This install is updated another way, or no package is built for it.
    #[default]
    Unavailable,
    /// Irori can install the update.
    Idle,
    Downloading {
        percent: Option<u8>,
    },
    /// Checked and unpacked: it goes in at the next restart.
    Ready {
        version: String,
    },
    Failed {
        error: String,
    },
    /// The update to `version` didn't start, so this version came back.
    RolledBack {
        version: String,
    },
}

/// What the UI shows about Irori's own updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUpdateStatus {
    /// Only populated when the cached release matches the running build.
    pub current_summary: Option<String>,
    /// The running version.
    pub current: String,
    pub kind: InstallKind,
    /// Package format for self-updatable manual installs (AppImage, tarball, etc.).
    pub self_update_channel: Option<crate::self_update::SelfUpdateChannel>,
    /// A release newer than this one, from the last check.
    pub available: Option<Release>,
    /// The user closed the notice about `available`.
    pub dismissed: bool,
    /// Tell the user about `available` now: the check is on, this install
    /// checks, and they haven't dismissed it.
    pub announce: bool,
    /// Irori runs a newer version than last time.
    pub updated: bool,
    pub checking: bool,
    /// When the last check answered, in Unix seconds.
    pub checked_at: Option<u64>,
    /// Installing `available` from Irori.
    pub install: SelfInstall,
    /// Whether Irori can launch the detected package manager's update command
    /// in a system terminal window.
    pub can_run_in_terminal: bool,
}

impl AppUpdateStatus {
    /// Whether a newer release of Irori is available or staged for restart.
    pub fn has_update(&self) -> bool {
        (self.kind.can_check_manually() && self.available.is_some())
            || matches!(self.install, SelfInstall::Ready { .. })
    }
}

/// Saved in `state/app-update.json`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    checked_at: u64,
    latest: Option<Release>,
    dismissed: Option<String>,
    last_run_version: Option<String>,
    github_star_clicked: bool,
}

pub struct AppUpdater {
    endpoint: String,
    file: PathBuf,
    current: String,
    kind: RwLock<InstallKind>,
    saved: RwLock<Saved>,
    updated: bool,
    checking: AtomicBool,
    restarting: AtomicBool,
    /// How this install is laid out, when Irori can update it itself.
    layout: Option<crate::self_update::Layout>,
    install: RwLock<SelfInstall>,
    /// The staged update's record (`state/app-update-staged.json`).
    staged: PathBuf,
    /// Populated asynchronously by [`Self::refine_environment`] so startup and
    /// `status()` never probe `PATH` on the main/render thread.
    terminal_available: AtomicBool,
}

impl AppUpdater {
    /// `app` is true for the app window: only it records the version that
    /// ran, so a command without a window doesn't swallow the "updated" note.
    pub fn load(app: bool) -> Self {
        let (kind, layout) = detect_install_and_layout();
        let mut updater = Self::with(
            RELEASES_API,
            irori_core::Paths::get().state_dir().join("app-update.json"),
            env!("CARGO_PKG_VERSION"),
            kind,
            app,
        );
        updater.layout = layout;
        updater
    }

    /// Refine Flatpak remote-vs-bundle classification and system terminal
    /// availability off the main thread. Returns `true` if `status()` changed.
    pub async fn refine_environment(&self) -> bool {
        let current = self.kind();
        let need_flatpak = current == InstallKind::Flatpak;
        let need_terminal = need_flatpak || current.update_command().is_some();
        if !need_flatpak && !need_terminal {
            return false;
        }
        let (is_bundle, has_term) = irori_core::task::spawn_blocking(move || {
            let is_bundle = need_flatpak && !terminal::detect_flatpak_has_remote();
            let refined = if is_bundle {
                InstallKind::FlatpakBundle
            } else {
                current
            };
            let has_term = refined.update_command().is_some() && terminal::has_terminal();
            (is_bundle, has_term)
        })
        .await
        .unwrap_or((false, false));
        let mut changed = false;
        if is_bundle {
            let mut guard = self.kind.write();
            if *guard == InstallKind::Flatpak {
                *guard = InstallKind::FlatpakBundle;
                crate::env_info::mark_flatpak_bundle();
                tracing::info!("Install format: Flatpak (bundle)");
                changed = true;
            }
        }
        if has_term && !self.terminal_available.swap(true, Ordering::Relaxed) {
            changed = true;
        }
        changed
    }

    /// Read the saved state, and with `record_run` record this version as
    /// the one that ran.
    fn with(
        endpoint: &str,
        file: PathBuf,
        current: &str,
        kind: InstallKind,
        record_run: bool,
    ) -> Self {
        let mut saved: Saved = json_store::read_or_default(&file);
        let prev_last = saved.last_run_version.clone();
        // The first start of all has nothing to compare with, and a source
        // build has no release notes.
        let updated = record_run
            && kind != InstallKind::Source
            && prev_last
                .as_deref()
                .is_some_and(|last| newer(current, last));
        let version_changed =
            record_run && prev_last.as_deref().is_some_and(|last| last != current);
        let stale_latest = saved.latest.as_ref().is_some_and(|r| {
            newer(current, &r.version)
                || prev_last
                    .as_deref()
                    .is_some_and(|last| newer(last, &r.version))
        });
        let mut dirty = false;
        if record_run && saved.last_run_version.as_deref() != Some(current) {
            saved.last_run_version = Some(current.to_string());
            dirty = true;
        }
        if (version_changed || stale_latest) && saved.checked_at != 0 {
            saved.checked_at = 0;
            dirty = true;
        }
        if stale_latest && saved.latest.is_some() {
            saved.latest = None;
            dirty = true;
        }
        if dirty && let Err(e) = json_store::write(&file, &saved) {
            tracing::warn!("saving the update state: {e:#}");
        }
        let staged = file.with_file_name("app-update-staged.json");
        // Only the app settles what the restart left: a command without a
        // window may run beside it.
        let install = if record_run {
            settle_staged(&staged, current)
        } else {
            SelfInstall::Idle
        };
        Self {
            endpoint: endpoint.to_string(),
            file,
            current: current.to_string(),
            kind: RwLock::new(kind),
            saved: RwLock::new(saved),
            updated,
            checking: AtomicBool::new(false),
            restarting: AtomicBool::new(false),
            layout: None,
            install: RwLock::new(install),
            staged,
            terminal_available: AtomicBool::new(false),
        }
    }

    pub fn run_in_terminal(&self) -> Result<()> {
        let command = self
            .kind()
            .update_command()
            .context("This copy of Irori does not have a terminal update command")?;
        terminal::launch_update(command)
    }

    pub fn layout(&self) -> Option<&crate::self_update::Layout> {
        self.layout.as_ref()
    }

    pub fn staged_record(&self) -> &Path {
        &self.staged
    }

    pub fn current(&self) -> &str {
        &self.current
    }

    pub fn try_begin_install(&self) -> bool {
        let mut guard = self.install.write();
        if matches!(*guard, SelfInstall::Downloading { .. }) {
            return false;
        }
        *guard = SelfInstall::Downloading { percent: None };
        true
    }

    pub fn try_begin_restart(&self) -> bool {
        self.restarting
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn finish_restart_failed(&self) {
        self.restarting.store(false, Ordering::Release);
    }

    pub fn set_install(&self, state: SelfInstall) {
        *self.install.write() = state;
    }

    pub fn kind(&self) -> InstallKind {
        self.kind.read().clone()
    }

    pub fn status(&self, enabled: bool) -> AppUpdateStatus {
        let saved = self.saved.read();
        let kind = self.kind();
        let available = kind
            .can_check_manually()
            .then(|| saved.latest.clone())
            .flatten()
            .filter(|r| newer(&r.version, &self.current));
        let dismissed = available
            .as_ref()
            .is_some_and(|r| saved.dismissed.as_deref() == Some(r.version.as_str()));
        let terminal_available = self.terminal_available.load(Ordering::Relaxed);
        AppUpdateStatus {
            current_summary: saved
                .latest
                .as_ref()
                .filter(|r| r.version == self.current)
                .and_then(|r| r.summary.clone()),
            current: self.current.clone(),
            self_update_channel: self
                .layout
                .as_ref()
                .map(crate::self_update::Layout::channel),
            announce: available.is_some() && !dismissed && enabled && kind.checks(),
            available,
            dismissed,
            updated: self.updated,
            checking: self.checking.load(Ordering::Relaxed),
            checked_at: (saved.checked_at > 0).then_some(saved.checked_at),
            install: if self.layout.is_some() {
                self.install.read().clone()
            } else {
                SelfInstall::Unavailable
            },
            can_run_in_terminal: kind.update_command().is_some() && terminal_available,
            kind,
        }
    }

    /// The last check is older than a day.
    pub fn due(&self, now: u64) -> bool {
        now.saturating_sub(self.saved.read().checked_at) >= CHECK_EVERY
    }

    pub fn set_checking(&self, checking: bool) {
        self.checking.store(checking, Ordering::Relaxed);
    }

    /// Ask GitHub for the newest release and save the answer.
    pub async fn check(&self, check: CheckKind) -> Result<()> {
        let has_cached = self.saved.read().latest.is_some();
        let fetched = fetch(&self.endpoint, has_cached, check).await?;
        let mut saved = self.saved.read().clone();
        saved.checked_at = util::unix_now();
        if let Some(latest) = fetched {
            saved.latest = latest;
        }
        if let Err(e) = json_store::write(&self.file, &saved) {
            tracing::warn!("saving the update state: {e:#}");
        }
        *self.saved.write() = saved;
        Ok(())
    }

    /// Stop announcing `version`.
    pub fn dismiss(&self, version: &str) {
        let mut saved = self.saved.read().clone();
        if saved.dismissed.as_deref() == Some(version) {
            return;
        }
        saved.dismissed = Some(version.to_string());
        if let Err(e) = json_store::write(&self.file, &saved) {
            tracing::warn!("saving the update state: {e:#}");
        }
        *self.saved.write() = saved;
    }
}

#[derive(Deserialize)]
struct GhRelease {
    body: Option<String>,
    tag_name: String,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Turn a non-success GitHub API response into a clean, user-facing error
/// without leaking raw `reqwest` URL details.
pub(crate) fn github_http_error(
    status: u16,
    headers: &reqwest::header::HeaderMap,
    body: Option<&str>,
    not_found: Option<&str>,
    now_unix: u64,
) -> anyhow::Error {
    let header_str = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
    };
    let remaining_zero = header_str("x-ratelimit-remaining") == Some("0");
    let retry_after_raw = header_str("retry-after").filter(|s| !s.is_empty());
    let retry_after = retry_after_raw.and_then(|s| {
        s.parse::<u64>().ok().or_else(|| {
            chrono::DateTime::parse_from_rfc2822(s)
                .ok()
                .map(|dt| (dt.timestamp().max(0) as u64).saturating_sub(now_unix))
        })
    });
    let reset_secs = header_str("x-ratelimit-reset")
        .and_then(|s| s.parse::<u64>().ok())
        .map(|reset| reset.saturating_sub(now_unix));
    let body_mentions_rate_limit =
        body.is_some_and(|b| b.to_ascii_lowercase().contains("rate limit"));
    let is_rate_limit = status == 429
        || (status == 403
            && (remaining_zero || retry_after_raw.is_some() || body_mentions_rate_limit));
    if is_rate_limit {
        let wait_secs = retry_after
            .filter(|&s| s > 0)
            .or_else(|| reset_secs.filter(|&s| s > 0));
        if let Some(secs) = wait_secs {
            let minutes = secs.div_ceil(60).max(1);
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            return anyhow::anyhow!(
                "GitHub's rate limit was reached. Try again in about {minutes} {unit}, or download it from the release page."
            );
        }
        return anyhow::anyhow!(
            "GitHub's rate limit was reached. Try again later, or download it from the release page."
        );
    }
    match status {
        401 => anyhow::Error::new(github_releases::InvalidToken),
        404 if not_found.is_some() => anyhow::anyhow!("{}", not_found.unwrap_or_default()),
        _ => anyhow::anyhow!("GitHub returned HTTP {status}"),
    }
}

/// The newest stable release: `Ok(None)` when the shared Atom feed or ETag
/// confirmed nothing changed since the cached check, `Ok(Some(None))` while
/// there is no published release, or `Ok(Some(Some(release)))` when updated.
async fn fetch(
    endpoint: &str,
    has_cached: bool,
    check: CheckKind,
) -> Result<Option<Option<Release>>> {
    let body = if github_releases::is_github(endpoint) {
        match github_releases::fetch_guarded_json(endpoint, "app-update:irori", has_cached, check)
            .await
        {
            Ok(GuardedFetch::Unchanged) => return Ok(None),
            Ok(GuardedFetch::NotFound) => return Ok(Some(None)),
            Ok(GuardedFetch::Updated(body)) => body,
            Err(e)
                if github_releases::rate_limited(&e).is_some()
                    || github_releases::invalid_token(&e) =>
            {
                return Err(e);
            }
            Err(e) => {
                tracing::debug!("reaching GitHub ({endpoint}): {e:#}");
                if e.chain()
                    .any(|c| c.downcast_ref::<reqwest::Error>().is_some())
                {
                    return Err(anyhow::anyhow!("Could not reach GitHub"));
                }
                return Err(e);
            }
        }
    } else {
        let resp = irori_core_io::http::client()
            .get(endpoint)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| {
                tracing::debug!("reaching GitHub ({endpoint}): {e:#}");
                anyhow::anyhow!("Could not reach GitHub")
            })?;
        let status = resp.status().as_u16();
        // GitHub answers 404 while a repository has no published release.
        if status == 404 {
            return Ok(Some(None));
        }
        if !resp.status().is_success() {
            let headers = resp.headers().clone();
            let body = if status == 403 {
                resp.text().await.ok()
            } else {
                None
            };
            return Err(github_http_error(
                status,
                &headers,
                body.as_deref(),
                None,
                util::unix_now(),
            ));
        }
        resp.text().await.map_err(|e| {
            tracing::debug!("reading GitHub release response: {e:#}");
            anyhow::anyhow!("Unexpected answer from GitHub")
        })?
    };
    let release: GhRelease = irori_core_io::json_store::from_str(&body).map_err(|e| {
        tracing::debug!("parsing GitHub release JSON: {e:#}");
        anyhow::anyhow!("Unexpected answer from GitHub")
    })?;
    Ok(Some(parse(release)))
}

fn notes_excerpt(body: &str) -> Option<String> {
    let excerpt = body
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with(['#', '<', '!'])
                && !l.contains("://")
                && !l.starts_with("```")
        })
        .map(|l| l.trim_start_matches(['-', '*', ' ']).replace("**", ""))
        .filter(|l| !l.is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .join(" • ");
    if excerpt.is_empty() {
        return None;
    }
    let mut text: String = excerpt.chars().take(240).collect();
    if text.len() < excerpt.len() {
        text.push('…');
    }
    Some(text)
}

fn parse(release: GhRelease) -> Option<Release> {
    if release.draft || release.prerelease {
        return None;
    }
    let version = release.tag_name.strip_prefix('v')?;
    parse_version(version)?;
    Some(Release {
        summary: release.body.as_deref().and_then(notes_excerpt),
        version: version.to_string(),
        url: release
            .html_url
            .filter(|u| u.starts_with("https://github.com/"))
            .unwrap_or_else(|| release_page(version)),
    })
}

/// What the last restart left of a staged update: the update is in (its
/// leftovers go), it didn't start and this version came back, or it still
/// waits for a restart.
fn settle_staged(record: &Path, current: &str) -> SelfInstall {
    let Some(staged) = std::fs::read(record)
        .ok()
        .and_then(|b| serde_json::from_slice::<crate::self_update::Staged>(&b).ok())
    else {
        return SelfInstall::Idle;
    };
    let waiting = !staged.rolled_back
        && newer(&staged.version, current)
        && staged.swaps.iter().all(|s| s.new.exists())
        && staged.installer.as_ref().is_none_or(|i| i.exists())
        && (staged.installer.is_some() || !staged.swaps.is_empty());
    if waiting {
        return SelfInstall::Ready {
            version: staged.version,
        };
    }
    crate::self_update::discard_stage(&staged.stage);
    let _ = std::fs::remove_file(record);
    if staged.rolled_back {
        SelfInstall::RolledBack {
            version: staged.version,
        }
    } else {
        SelfInstall::Idle
    }
}

/// The release page of `version`, with its notes.
pub fn release_page(version: &str) -> String {
    format!("{RELEASES_PAGE}{version}")
}

/// `X.Y.Z` only: tags with anything else (`-beta.1`, `nightly`) are never
/// offered.
fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut parts = v.split('.').map(|p| {
        (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    });
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// `a` is a later version than `b`. Unreadable versions never are.
fn newer(a: &str, b: &str) -> bool {
    match (parse_version(a), parse_version(b)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
