//! Cached diagnostic environment summary (Irori version, exact install format,
//! OS/distro, architecture, kernel, and Linux desktop environment + session).
//!
//! Computed once with local reads and zero subprocesses so startup logs,
//! game launch logs, crash reports (panic hook), Log Viewer Share/Upload,
//! and GitHub bug reports all report the same facts without blocking the UI
//! thread or acquiring locks inside a panic hook.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app_update::{InstallKind, SystemPackageManager};
use crate::self_update::{self, SelfUpdateChannel};

/// Immutable startup facts cached in a lock-free [`OnceLock`].
#[derive(Debug, Clone)]
struct BaseEnv {
    version: &'static str,
    install_kind: InstallKind,
    self_update_channel: Option<SelfUpdateChannel>,
    portable: bool,
    os: String,
    arch: &'static str,
    kernel: Option<String>,
    desktop: Option<String>,
}

static BASE_ENV: OnceLock<BaseEnv> = OnceLock::new();
/// Set asynchronously by `AppUpdater::refine_environment` when a Flatpak
/// install turns out to be a standalone `.flatpak` bundle without a remote.
static REFINED_FLATPAK_BUNDLE: AtomicBool = AtomicBool::new(false);

/// Canonical, privacy-safe environment snapshot for logs and diagnostic reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticEnv {
    pub version: &'static str,
    pub install_format: &'static str,
    pub os: String,
    pub arch: &'static str,
    pub kernel: Option<String>,
    pub desktop: Option<String>,
}

impl DiagnosticEnv {
    /// Cached environment for this process (probed once, zero subprocesses).
    pub fn current() -> Self {
        materialize(BASE_ENV.get_or_init(probe_current))
    }

    /// Already-cached environment without probing, safe inside panic hooks.
    pub fn try_current() -> Option<Self> {
        BASE_ENV.get().map(materialize)
    }

    /// Concise OS summary, e.g. `CachyOS Linux (x86_64, kernel 6.14.2)` or
    /// `Windows 11 (26100) (x86_64)`.
    pub fn system_summary(&self) -> String {
        match self.kernel.as_deref().filter(|k| !k.trim().is_empty()) {
            Some(kernel) => format!("{} ({}, kernel {kernel})", self.os, self.arch),
            None => format!("{} ({})", self.os, self.arch),
        }
    }

    /// Comment header block prepended to truncated or headerless log uploads.
    pub fn header_comment_block(&self) -> String {
        let mut out = format!(
            "# Irori {} ({})\n# OS: {}\n",
            self.version,
            self.install_format,
            self.system_summary()
        );
        if let Some(desktop) = self.desktop.as_deref().filter(|d| !d.trim().is_empty()) {
            out.push_str(&format!("# Desktop: {desktop}\n"));
        }
        out.push('\n');
        out
    }

    /// Prepend [`Self::header_comment_block`] when an uploaded log was
    /// truncated past the tail limit or lacks an opening Irori header.
    pub fn ensure_upload_header(&self, content: &str, truncated: bool) -> String {
        let has_header = !truncated
            && content
                .lines()
                .filter(|l| !l.trim().is_empty())
                .take(5)
                .any(|l| {
                    let trimmed = l.trim_start();
                    trimmed.starts_with("Irori ")
                        || trimmed.starts_with("# Irori ")
                        || trimmed.contains("INFO irori: Irori ")
                });
        if has_header {
            content.to_string()
        } else {
            format!("{}{content}", self.header_comment_block())
        }
    }

    /// Opening lines for a per-game launch log header.
    pub fn format_game_log_preamble(&self, title: &str, id: &str, started: &str) -> String {
        let mut header = format!(
            "Irori {} ({}) — {} ({})\nSystem: {}\n",
            self.version,
            self.install_format,
            title,
            id,
            self.system_summary(),
        );
        if let Some(desktop) = self.desktop.as_deref().filter(|d| !d.trim().is_empty()) {
            header.push_str(&format!("Desktop: {desktop}\n"));
        }
        header.push_str(&format!("Started: {started}\n"));
        header
    }

    /// Format a full crash report body, falling back to `std::env::consts`
    /// when `env` has not been initialized yet.
    pub fn format_crash_report(
        env: Option<&Self>,
        thread_name: &str,
        message: &str,
        location: Option<&str>,
        backtrace: &str,
    ) -> String {
        let version = env.map_or(env!("CARGO_PKG_VERSION"), |e| e.version);
        let mut out = format!("Irori {version} crashed\n");
        if let Some(env) = env {
            out.push_str(&format!("Install: {}\n", env.install_format));
            out.push_str(&format!("OS: {}\n", env.system_summary()));
            if let Some(desktop) = env.desktop.as_deref().filter(|d| !d.trim().is_empty()) {
                out.push_str(&format!("Desktop: {desktop}\n"));
            }
        } else {
            out.push_str(&format!(
                "OS: {} {}\n",
                std::env::consts::OS,
                std::env::consts::ARCH
            ));
        }
        out.push_str(&format!(
            "Thread: {thread_name}\n\
             Location: {location}\n\
             Message: {message}\n\
             \n\
             Backtrace:\n{backtrace}\n",
            location = location.unwrap_or("unknown"),
        ));
        out
    }

    /// Annotate a formatted `sysinfo::format` block with the install format.
    pub fn annotate_sysinfo(&self, text: &mut String, irori_version: &str) {
        let irori_line = format!("  Irori: {irori_version}\n");
        let irori_with_format = format!("  Irori: {irori_version} ({})\n", self.install_format);
        if text.contains(&irori_line) {
            *text = text.replacen(&irori_line, &irori_with_format, 1);
        } else {
            text.push_str(&format!("\nInstall format: {}\n", self.install_format));
        }
    }

    /// Single-line startup system summary for `irori.log`.
    pub fn startup_system_line(&self) -> String {
        match &self.desktop {
            Some(desktop) => format!("System: {} | Desktop: {desktop}", self.system_summary()),
            None => format!("System: {}", self.system_summary()),
        }
    }

    /// Markdown header section for a diagnostic report bundle.
    pub fn format_issue_header(
        &self,
        title: Option<&str>,
        runtime: Option<&str>,
        findings_summary: &[String],
    ) -> String {
        let mut out = format!(
            "### Irori diagnostic report\n- Irori: {} ({})\n- OS: {}\n",
            self.version,
            self.install_format,
            self.system_summary()
        );
        if let Some(desktop) = self.desktop.as_deref().filter(|d| !d.trim().is_empty()) {
            out.push_str(&format!("- Desktop: {desktop}\n"));
        }
        if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
            out.push_str(&format!("- Game: {t}\n"));
        }
        if let Some(rt) = runtime.filter(|s| !s.trim().is_empty()) {
            out.push_str(&format!("- Runtime: {rt}\n"));
        }
        if !findings_summary.is_empty() {
            out.push_str("- Detected issues:\n");
            for item in findings_summary {
                out.push_str(&format!("  - {item}\n"));
            }
        }
        out
    }
}

/// Record that this Flatpak install was refined to a standalone `.flatpak`
/// bundle off the main thread.
pub fn mark_flatpak_bundle() {
    REFINED_FLATPAK_BUNDLE.store(true, Ordering::Release);
}

/// Canonical display label for how Irori was installed. Never leaks local paths
/// or custom `IRORI_UPDATE_EXPLANATION` strings.
pub fn install_format_label(
    kind: &InstallKind,
    channel: Option<SelfUpdateChannel>,
    portable: bool,
) -> &'static str {
    match kind {
        InstallKind::Flatpak => "Flatpak",
        InstallKind::FlatpakBundle => "Flatpak (bundle)",
        InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)) => "system package (pacman)",
        InstallKind::SystemPackage(Some(SystemPackageManager::Apt)) => "system package (apt)",
        InstallKind::SystemPackage(Some(SystemPackageManager::Dnf)) => "system package (dnf)",
        InstallKind::SystemPackage(Some(SystemPackageManager::Zypper)) => "system package (zypper)",
        InstallKind::SystemPackage(None) => "system package",
        InstallKind::Nix => "Nix",
        InstallKind::Source => "source build",
        InstallKind::Packaged(_) => "distribution package",
        InstallKind::Homebrew => "Homebrew",
        InstallKind::Scoop => "Scoop",
        InstallKind::Winget => "winget (.exe)",
        InstallKind::Manual => match channel {
            Some(SelfUpdateChannel::AppImage) if portable => "AppImage (portable)",
            Some(SelfUpdateChannel::AppImage) => "AppImage",
            Some(SelfUpdateChannel::Tarball) => "Linux tarball",
            Some(SelfUpdateChannel::MacApp) => "macOS .app",
            Some(SelfUpdateChannel::WindowsSetup) => "Windows setup (.exe)",
            Some(SelfUpdateChannel::WindowsPortable) => "Windows portable (.zip)",
            Some(SelfUpdateChannel::WindowsZip) => "Windows (.zip)",
            None => "manual install",
        },
    }
}

/// Combine an OS/distro name and optional version without repeating a version
/// string already present in the name.
pub fn format_os_display(name: &str, version: Option<&str>) -> String {
    let name = name.trim();
    let version = version.map(str::trim).filter(|v| !v.is_empty());
    match (name.is_empty(), version) {
        (true, Some(v)) => format!("{} {v}", std::env::consts::OS),
        (true, None) => std::env::consts::OS.to_string(),
        (false, Some(v)) if !name.contains(v) => format!("{name} {v}"),
        (false, _) => name.to_string(),
    }
}

/// Format the Linux desktop environment and display session from standard XDG
/// and display environment variables.
pub fn detect_desktop_from_env(
    xdg_current_desktop: Option<&str>,
    xdg_session_desktop: Option<&str>,
    desktop_session: Option<&str>,
    xdg_session_type: Option<&str>,
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    standalone_session: bool,
) -> String {
    fn non_empty(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|s| !s.is_empty())
    }
    let desktop = non_empty(xdg_current_desktop)
        .or_else(|| non_empty(xdg_session_desktop))
        .or_else(|| non_empty(desktop_session));
    let session = non_empty(xdg_session_type)
        .or_else(|| non_empty(wayland_display).map(|_| "wayland"))
        .or_else(|| non_empty(x11_display).map(|_| "x11"));
    let suffix = match (session, standalone_session) {
        (Some(s), true) => Some(format!("{s}, standalone")),
        (Some(s), false) => Some(s.to_string()),
        (None, true) => Some("standalone".to_string()),
        (None, false) => None,
    };
    match (desktop, suffix) {
        (Some(d), Some(s)) => format!("{d} ({s})"),
        (Some(d), None) => d.to_string(),
        (None, Some(s)) => format!("unknown ({s})"),
        (None, None) => "unknown".to_string(),
    }
}

fn materialize(base: &BaseEnv) -> DiagnosticEnv {
    let kind = if base.install_kind == InstallKind::Flatpak
        && REFINED_FLATPAK_BUNDLE.load(Ordering::Acquire)
    {
        InstallKind::FlatpakBundle
    } else {
        base.install_kind.clone()
    };
    DiagnosticEnv {
        version: base.version,
        install_format: install_format_label(&kind, base.self_update_channel, base.portable),
        os: base.os.clone(),
        arch: base.arch,
        kernel: base.kernel.clone(),
        desktop: base.desktop.clone(),
    }
}

fn probe_current() -> BaseEnv {
    let install_kind = InstallKind::detect();
    let self_update_channel = (install_kind == InstallKind::Manual)
        .then(self_update::detect)
        .flatten()
        .map(|layout| layout.channel());
    let portable = irori_core::paths::is_portable();
    let (os, kernel, desktop) = probe_os_and_desktop();
    BaseEnv {
        version: env!("CARGO_PKG_VERSION"),
        install_kind,
        self_update_channel,
        portable,
        os,
        arch: std::env::consts::ARCH,
        kernel,
        desktop,
    }
}

#[cfg(target_os = "linux")]
fn probe_os_and_desktop() -> (String, Option<String>, Option<String>) {
    let os_release = irori_core::platform::read_linux_os_release();
    let parsed = irori_runtime::sysinfo::parse_os_release(os_release.as_deref());
    let os = format_os_display(&parsed.name, parsed.version.as_deref());
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let env_var = |name: &str| std::env::var(name).ok();
    let desktop = detect_desktop_from_env(
        env_var("XDG_CURRENT_DESKTOP").as_deref(),
        env_var("XDG_SESSION_DESKTOP").as_deref(),
        env_var("DESKTOP_SESSION").as_deref(),
        env_var("XDG_SESSION_TYPE").as_deref(),
        env_var("WAYLAND_DISPLAY").as_deref(),
        env_var("DISPLAY").as_deref(),
        irori_core::platform::in_standalone_session(),
    );
    (os, kernel, Some(desktop))
}

#[cfg(not(target_os = "linux"))]
fn probe_os_and_desktop() -> (String, Option<String>, Option<String>) {
    let name = if cfg!(target_os = "macos") {
        "macOS".to_string()
    } else {
        sysinfo::System::name()
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| std::env::consts::OS.to_string())
    };
    let version = sysinfo::System::os_version().ok();
    let os = format_os_display(&name, version.as_deref());
    (os, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_format_labels_cover_every_channel_and_hide_packager_text() {
        assert_eq!(
            install_format_label(&InstallKind::Flatpak, None, false),
            "Flatpak"
        );
        assert_eq!(
            install_format_label(&InstallKind::FlatpakBundle, None, false),
            "Flatpak (bundle)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
                None,
                false
            ),
            "system package (pacman)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::SystemPackage(Some(SystemPackageManager::Apt)),
                None,
                false
            ),
            "system package (apt)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::SystemPackage(Some(SystemPackageManager::Dnf)),
                None,
                false
            ),
            "system package (dnf)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::SystemPackage(Some(SystemPackageManager::Zypper)),
                None,
                false
            ),
            "system package (zypper)"
        );
        assert_eq!(
            install_format_label(&InstallKind::SystemPackage(None), None, false),
            "system package"
        );
        assert_eq!(install_format_label(&InstallKind::Nix, None, false), "Nix");
        assert_eq!(
            install_format_label(&InstallKind::Source, None, false),
            "source build"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::Packaged("/home/me/secret".into()),
                None,
                false
            ),
            "distribution package"
        );
        assert_eq!(
            install_format_label(&InstallKind::Homebrew, None, false),
            "Homebrew"
        );
        assert_eq!(
            install_format_label(&InstallKind::Scoop, None, false),
            "Scoop"
        );
        assert_eq!(
            install_format_label(&InstallKind::Winget, None, false),
            "winget (.exe)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::Manual,
                Some(SelfUpdateChannel::AppImage),
                false
            ),
            "AppImage"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::Manual,
                Some(SelfUpdateChannel::AppImage),
                true
            ),
            "AppImage (portable)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::Manual,
                Some(SelfUpdateChannel::Tarball),
                false
            ),
            "Linux tarball"
        );
        assert_eq!(
            install_format_label(&InstallKind::Manual, Some(SelfUpdateChannel::MacApp), false),
            "macOS .app"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::Manual,
                Some(SelfUpdateChannel::WindowsSetup),
                false
            ),
            "Windows setup (.exe)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::Manual,
                Some(SelfUpdateChannel::WindowsPortable),
                true
            ),
            "Windows portable (.zip)"
        );
        assert_eq!(
            install_format_label(
                &InstallKind::Manual,
                Some(SelfUpdateChannel::WindowsZip),
                false
            ),
            "Windows (.zip)"
        );
        assert_eq!(
            install_format_label(&InstallKind::Manual, None, false),
            "manual install"
        );
    }

    #[test]
    fn desktop_detection_handles_fallbacks_and_standalone_session() {
        assert_eq!(
            detect_desktop_from_env(Some("KDE"), None, None, Some("wayland"), None, None, false),
            "KDE (wayland)"
        );
        assert_eq!(
            detect_desktop_from_env(
                Some(""),
                Some("hyprland"),
                None,
                None,
                Some("wayland-0"),
                None,
                false
            ),
            "hyprland (wayland)"
        );
        assert_eq!(
            detect_desktop_from_env(None, None, Some("cinnamon"), None, None, Some(":0"), false),
            "cinnamon (x11)"
        );
        assert_eq!(
            detect_desktop_from_env(
                Some("Irori:gamescope"),
                None,
                None,
                Some("wayland"),
                None,
                None,
                true
            ),
            "Irori:gamescope (wayland, standalone)"
        );
        assert_eq!(
            detect_desktop_from_env(None, None, None, None, None, Some(":0"), false),
            "unknown (x11)"
        );
        assert_eq!(
            detect_desktop_from_env(None, None, None, None, None, None, false),
            "unknown"
        );
    }

    #[test]
    fn os_display_and_headers_format_cleanly() {
        assert_eq!(format_os_display("Arch Linux", None), "Arch Linux");
        assert_eq!(
            format_os_display("Fedora Linux", Some("42 (Workstation Edition)")),
            "Fedora Linux 42 (Workstation Edition)"
        );
        assert_eq!(format_os_display("Bazzite 42", Some("42")), "Bazzite 42");

        let linux = DiagnosticEnv {
            version: "1.8.0",
            install_format: "AppImage",
            os: "CachyOS Linux".into(),
            arch: "x86_64",
            kernel: Some("6.14.2".into()),
            desktop: Some("KDE (wayland)".into()),
        };
        assert_eq!(
            linux.system_summary(),
            "CachyOS Linux (x86_64, kernel 6.14.2)"
        );
        assert_eq!(
            linux.header_comment_block(),
            "# Irori 1.8.0 (AppImage)\n# OS: CachyOS Linux (x86_64, kernel 6.14.2)\n# Desktop: KDE (wayland)\n\n"
        );

        let windows = DiagnosticEnv {
            version: "1.8.0",
            install_format: "Windows setup (.exe)",
            os: "Windows 11 (26100)".into(),
            arch: "x86_64",
            kernel: None,
            desktop: None,
        };
        assert_eq!(windows.system_summary(), "Windows 11 (26100) (x86_64)");
        assert_eq!(
            windows.header_comment_block(),
            "# Irori 1.8.0 (Windows setup (.exe))\n# OS: Windows 11 (26100) (x86_64)\n\n"
        );

        let linux_log =
            linux.format_game_log_preamble("Hades II", "sideload:hades2", "2026-12-23T00:00:00Z");
        assert!(linux_log.starts_with("Irori 1.8.0 (AppImage) — Hades II (sideload:hades2)\n"));
        assert!(linux_log.contains("System: CachyOS Linux (x86_64, kernel 6.14.2)\n"));
        assert!(linux_log.contains("Desktop: KDE (wayland)\n"));
        assert!(linux_log.contains("Started: 2026-12-23T00:00:00Z\n"));

        let win_log =
            windows.format_game_log_preamble("Hades II", "sideload:hades2", "2026-12-23T00:00:00Z");
        assert!(win_log.starts_with("Irori 1.8.0 (Windows setup (.exe)) — Hades II"));
        assert!(win_log.contains("System: Windows 11 (26100) (x86_64)\n"));
        assert!(!win_log.contains("Desktop:"));
    }
}
