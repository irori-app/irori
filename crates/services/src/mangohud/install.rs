//! MangoHud installation detection and actions for the Linux HUD settings
//! panel: silent 1-click Flatpak extension install when running inside Flatpak,
//! and interactive system-terminal install on mutable native Linux distros.

use std::sync::OnceLock;

use anyhow::{Result, bail};

use crate::app_update::SystemPackageManager;

/// Flatpak VulkanLayer extension ID providing MangoHud inside the sandbox.
pub const FLATPAK_MANGOHUD_EXTENSION: &str = "org.freedesktop.Platform.VulkanLayer.MangoHud";

/// Fallback Freedesktop runtime branch matching `packaging/flatpak/app.irori.Irori.yml`
/// when `/.flatpak-info` does not expose a recognizable branch.
pub const DEFAULT_FLATPAK_BRANCH: &str = "26.08";

/// How MangoHud can be installed on this Linux system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MangoHudInstallMethod {
    /// Running inside Flatpak: silent 1-click host `flatpak install` of the
    /// matching Freedesktop VulkanLayer extension.
    FlatpakExtension {
        /// Freedesktop runtime branch, e.g. `"26.08"`.
        branch: String,
        /// Whether Irori itself appears to be installed in `--user` scope.
        prefer_user: bool,
    },
    /// Mutable native Linux distribution: run the package-manager command in
    /// the user's interactive terminal.
    NativeTerminal {
        package_manager: SystemPackageManager,
        has_terminal: bool,
    },
}

/// Installation command and action strategy for the missing-MangoHud banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MangoHudInstallPlan {
    /// Human-readable shell command shown in the clickable copy bar.
    pub command: String,
    /// Action strategy used by the primary install button.
    pub method: MangoHudInstallMethod,
}

static INSTALL_PLAN: OnceLock<Option<MangoHudInstallPlan>> = OnceLock::new();

/// Return the already-detected MangoHud install plan without performing I/O.
pub fn cached_install_plan() -> Option<&'static Option<MangoHudInstallPlan>> {
    INSTALL_PLAN.get()
}

/// Detect and cache how MangoHud should be installed on this host.
pub fn detect_install_plan() -> &'static Option<MangoHudInstallPlan> {
    INSTALL_PLAN.get_or_init(detect_install_plan_uncached)
}

/// Build the user-facing Flatpak install command for `branch`.
#[cfg(any(target_os = "linux", test))]
fn flatpak_install_command(branch: &str) -> String {
    format!("flatpak install flathub {FLATPAK_MANGOHUD_EXTENSION}//{branch}")
}

/// Static package-manager command to install MangoHud on a native Linux distro.
#[cfg(any(target_os = "linux", test))]
fn native_install_command(pm: SystemPackageManager, has_multilib: bool) -> &'static str {
    match pm {
        SystemPackageManager::Pacman if has_multilib => {
            "sudo pacman -S --needed mangohud lib32-mangohud"
        }
        SystemPackageManager::Pacman => "sudo pacman -S --needed mangohud",
        SystemPackageManager::Apt => "sudo apt install mangohud",
        SystemPackageManager::Dnf => "sudo dnf install mangohud",
        SystemPackageManager::Zypper => "sudo zypper install mangohud",
    }
}

/// Validate `branch` (`YY.MM` digits) and build the full Flatpak extension ref.
fn flatpak_extension_ref(branch: &str) -> Result<String> {
    let valid = extract_freedesktop_branch(branch).filter(|b| b == branch);
    let Some(clean) = valid else {
        bail!("Invalid Flatpak runtime branch: {branch}");
    };
    Ok(format!("{FLATPAK_MANGOHUD_EXTENSION}//{clean}"))
}

/// Extract a Freedesktop `YY.MM` runtime branch (stripping suffixes such as
/// `-extra`) from an extension `version=` or `runtime=` field.
fn extract_freedesktop_branch(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let base = trimmed.split('-').next()?;
    let (major, minor) = base.split_once('.')?;
    if !major.is_empty()
        && !minor.is_empty()
        && major.bytes().all(|b| b.is_ascii_digit())
        && minor.bytes().all(|b| b.is_ascii_digit())
    {
        Some(format!("{major}.{minor}"))
    } else {
        None
    }
}

/// Parse `/.flatpak-info` to discover the Freedesktop runtime branch and
/// whether Irori was installed in `--user` scope (`true`) or `--system` scope (`false`).
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_flatpak_info(content: &str) -> (String, bool) {
    let mut section = "";
    let mut compat_branch: Option<String> = None;
    let mut gl_branch: Option<String> = None;
    let mut runtime_branch: Option<String> = None;
    let mut prefer_user: Option<bool> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name.trim();
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match (section, key) {
            ("Extension org.freedesktop.Platform.Compat.i386", "version") => {
                if let Some(b) = extract_freedesktop_branch(val) {
                    compat_branch = Some(b);
                }
            }
            ("Extension org.freedesktop.Platform.GL.default", "version") => {
                if let Some(b) = extract_freedesktop_branch(val) {
                    gl_branch = Some(b);
                }
            }
            ("Application", "runtime") => {
                if let Some(rest) = val.strip_prefix("runtime/org.freedesktop.Platform/")
                    && let Some(ver) = rest.rsplit('/').next()
                    && let Some(b) = extract_freedesktop_branch(ver)
                {
                    runtime_branch = Some(b);
                }
            }
            ("Instance", "app-path") => {
                if val.starts_with("/var/lib/flatpak/") {
                    prefer_user = Some(false);
                } else if val.contains("/.local/share/flatpak/") || val.starts_with("/home/") {
                    prefer_user = Some(true);
                }
            }
            _ => {}
        }
    }

    let branch = compat_branch
        .or(gl_branch)
        .or(runtime_branch)
        .unwrap_or_else(|| DEFAULT_FLATPAK_BRANCH.to_string());
    (branch, prefer_user.unwrap_or(true))
}

/// Whether `/etc/pacman.conf` has an uncommented `[multilib]` repository section.
#[cfg(any(target_os = "linux", test))]
fn pacman_has_multilib(pacman_conf: &str) -> bool {
    pacman_conf.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.starts_with('#') && trimmed == "[multilib]"
    })
}

/// Pure planner used by [`detect_install_plan_uncached`] and unit tests.
#[cfg(any(target_os = "linux", test))]
fn build_install_plan(
    is_flatpak: bool,
    flatpak_info: Option<&str>,
    is_ostree: bool,
    os_release: Option<&str>,
    pacman_conf: Option<&str>,
    has_bin: impl Fn(&str) -> bool,
    has_terminal: bool,
) -> Option<MangoHudInstallPlan> {
    if is_flatpak {
        let (branch, prefer_user) = flatpak_info
            .map(parse_flatpak_info)
            .unwrap_or_else(|| (DEFAULT_FLATPAK_BRANCH.to_string(), true));
        return Some(MangoHudInstallPlan {
            command: flatpak_install_command(&branch),
            method: MangoHudInstallMethod::FlatpakExtension {
                branch,
                prefer_user,
            },
        });
    }
    if is_ostree {
        return None;
    }
    let pm = crate::app_update::detect_system_package_manager(os_release, has_bin)?;
    let has_multilib =
        pm == SystemPackageManager::Pacman && pacman_conf.is_some_and(pacman_has_multilib);
    let command = native_install_command(pm, has_multilib).to_string();
    Some(MangoHudInstallPlan {
        command,
        method: MangoHudInstallMethod::NativeTerminal {
            package_manager: pm,
            has_terminal,
        },
    })
}

#[cfg(target_os = "linux")]
fn detect_install_plan_uncached() -> Option<MangoHudInstallPlan> {
    use std::path::Path;

    let is_flatpak = irori_core_io::host::is_flatpak();
    let flatpak_info = is_flatpak
        .then(|| std::fs::read_to_string("/.flatpak-info").ok())
        .flatten();
    if is_flatpak {
        return build_install_plan(
            true,
            flatpak_info.as_deref(),
            false,
            None,
            None,
            |_| false,
            false,
        );
    }
    let is_ostree = Path::new("/run/ostree-booted").exists();
    if is_ostree {
        return None;
    }
    let os_release = std::fs::read_to_string("/etc/os-release").ok();
    let pacman_conf = std::fs::read_to_string("/etc/pacman.conf").ok();
    let has_terminal = crate::app_update::terminal::has_terminal();
    build_install_plan(
        false,
        None,
        false,
        os_release.as_deref(),
        pacman_conf.as_deref(),
        crate::app_update::has_system_binary,
        has_terminal,
    )
}

#[cfg(not(target_os = "linux"))]
fn detect_install_plan_uncached() -> Option<MangoHudInstallPlan> {
    None
}

/// Allowed native install commands accepted by [`launch_native_terminal`].
const ALLOWED_NATIVE_COMMANDS: &[&str] = &[
    "sudo pacman -S --needed mangohud lib32-mangohud",
    "sudo pacman -S --needed mangohud",
    "sudo apt install mangohud",
    "sudo dnf install mangohud",
    "sudo zypper install mangohud",
];

/// Launch an allowlisted native Linux MangoHud install command in the user's
/// interactive terminal emulator.
pub fn launch_native_terminal(command: &str) -> Result<()> {
    let Some(&static_cmd) = ALLOWED_NATIVE_COMMANDS.iter().find(|&&c| c == command) else {
        bail!("Unsupported MangoHud install command");
    };
    crate::app_update::terminal::launch_command(
        "Install MangoHud",
        static_cmd,
        "MangoHud installed. Click Check again in Irori to enable it.",
        "MangoHud installation",
    )
}

/// POSIX shell helper executed on the host via `flatpak-spawn --host` to pick
/// the scope (`--user` or `--system`) where `flathub` is configured, preferring
/// Irori's own install scope, and install the VulkanLayer extension silently
/// (`-y` answers prompts while still allowing desktop Polkit dialogs for
/// `--system` installations).
#[cfg(target_os = "linux")]
const FLATPAK_INSTALL_SCRIPT: &str = r#"
ref="$1"
pref="$2"
has_flathub() {
  flatpak remotes "$1" --columns=name 2>/dev/null | grep -Fxq flathub
}
if [ "$pref" = "user" ]; then
  first="--user"; second="--system"
else
  first="--system"; second="--user"
fi
if has_flathub "$first"; then
  exec flatpak install "$first" -y flathub "$ref"
elif has_flathub "$second"; then
  exec flatpak install "$second" -y flathub "$ref"
else
  exec flatpak install -y flathub "$ref"
fi
"#;

/// Silently install the Flatpak MangoHud VulkanLayer extension on the host via
/// `flatpak-spawn --host`. After success, Irori must be restarted so the
/// sandbox mounts the newly installed extension.
pub async fn install_flatpak_extension(branch: &str, prefer_user: bool) -> Result<()> {
    let ext_ref = flatpak_extension_ref(branch)?;
    #[cfg(target_os = "linux")]
    {
        use anyhow::Context as _;
        use irori_core::CommandSpec;
        use irori_core_io::process::{self, RunOptions};

        let pref = if prefer_user { "user" } else { "system" };
        let spec = irori_core_io::host::command(CommandSpec::new("sh").args([
            "-c",
            FLATPAK_INSTALL_SCRIPT,
            "sh",
            &ext_ref,
            pref,
        ]));
        let out = process::run(&spec, RunOptions::default())
            .await
            .context("Couldn't run flatpak install on the host")?;
        if out.success() {
            return Ok(());
        }
        let detail = out
            .stderr
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .or_else(|| {
                out.stdout
                    .lines()
                    .rev()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
            })
            .unwrap_or("flatpak install failed");
        bail!("{detail}");
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (ext_ref, prefer_user);
        bail!("Flatpak extensions are only supported on Linux");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flatpak_info_compat_branch_and_user_scope() {
        let info = "\
[Application]
name=app.irori.Irori
runtime=runtime/org.gnome.Platform/x86_64/50

[Instance]
app-path=/home/edward/.local/share/flatpak/app/app.irori.Irori/x86_64/stable/abc/files

[Extension org.freedesktop.Platform.Compat.i386]
directory=lib/i386-linux-gnu
version=25.08
";
        assert_eq!(parse_flatpak_info(info), ("25.08".into(), true));
    }

    #[test]
    fn parses_flatpak_info_gl_extra_branch_and_system_scope() {
        let info = "\
[Application]
name=app.irori.Irori
runtime=runtime/org.gnome.Platform/x86_64/48

[Instance]
app-path=/var/lib/flatpak/app/app.irori.Irori/x86_64/stable/abc/files

[Extension org.freedesktop.Platform.GL.default]
version=24.08-extra
";
        assert_eq!(parse_flatpak_info(info), ("24.08".into(), false));
    }

    #[test]
    fn parses_flatpak_info_falls_back_to_default_branch() {
        assert_eq!(
            parse_flatpak_info("[Application]\nname=app.irori.Irori\n"),
            (DEFAULT_FLATPAK_BRANCH.into(), true)
        );
    }

    #[test]
    fn flatpak_extension_ref_rejects_shell_metacharacters() {
        assert_eq!(
            flatpak_extension_ref("25.08").unwrap(),
            "org.freedesktop.Platform.VulkanLayer.MangoHud//25.08"
        );
        assert!(flatpak_extension_ref("25.08; rm -rf /").is_err());
        assert!(flatpak_extension_ref("").is_err());
        assert!(flatpak_extension_ref("25.08-extra").is_err());
    }

    #[test]
    fn detects_multilib_in_pacman_conf_ignoring_comments() {
        assert!(pacman_has_multilib(
            "[core]\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n"
        ));
        assert!(!pacman_has_multilib(
            "#[multilib]\n#Include = /etc/pacman.d/mirrorlist\n"
        ));
    }

    #[test]
    fn builds_flatpak_plan_with_matching_branch() {
        let info = "[Instance]\napp-path=/var/lib/flatpak/app/app.irori.Irori/x86_64/stable/x/files\n\
                    [Extension org.freedesktop.Platform.Compat.i386]\nversion=25.08\n";
        let plan = build_install_plan(true, Some(info), false, None, None, |_| false, false)
            .expect("flatpak plan");
        assert_eq!(
            plan.command,
            "flatpak install flathub org.freedesktop.Platform.VulkanLayer.MangoHud//25.08"
        );
        assert_eq!(
            plan.method,
            MangoHudInstallMethod::FlatpakExtension {
                branch: "25.08".into(),
                prefer_user: false,
            }
        );
    }

    #[test]
    fn builds_native_plans_for_supported_distros_and_skips_immutable() {
        let cachy = build_install_plan(
            false,
            None,
            false,
            Some("ID=cachyos\nID_LIKE=arch\n"),
            Some("[core]\n[multilib]\n"),
            |_| false,
            true,
        )
        .expect("cachyos plan");
        assert_eq!(
            cachy.command,
            "sudo pacman -S --needed mangohud lib32-mangohud"
        );
        assert_eq!(
            cachy.method,
            MangoHudInstallMethod::NativeTerminal {
                package_manager: SystemPackageManager::Pacman,
                has_terminal: true,
            }
        );

        let arch_no_multilib = build_install_plan(
            false,
            None,
            false,
            Some("ID=arch\n"),
            Some("#[multilib]\n"),
            |_| false,
            false,
        )
        .expect("arch without multilib");
        assert_eq!(arch_no_multilib.command, "sudo pacman -S --needed mangohud");
        assert_eq!(
            arch_no_multilib.method,
            MangoHudInstallMethod::NativeTerminal {
                package_manager: SystemPackageManager::Pacman,
                has_terminal: false,
            }
        );

        let ubuntu = build_install_plan(
            false,
            None,
            false,
            Some("ID=ubuntu\nID_LIKE=debian\n"),
            None,
            |_| false,
            true,
        )
        .expect("ubuntu");
        assert_eq!(ubuntu.command, "sudo apt install mangohud");

        let fedora = build_install_plan(
            false,
            None,
            false,
            Some("ID=fedora\n"),
            None,
            |_| false,
            true,
        )
        .expect("fedora");
        assert_eq!(fedora.command, "sudo dnf install mangohud");

        let suse = build_install_plan(
            false,
            None,
            false,
            Some("ID=opensuse-tumbleweed\n"),
            None,
            |_| false,
            true,
        )
        .expect("opensuse");
        assert_eq!(suse.command, "sudo zypper install mangohud");

        assert!(
            build_install_plan(false, None, true, Some("ID=fedora\n"), None, |_| true, true,)
                .is_none()
        );
        assert!(
            build_install_plan(
                false,
                None,
                false,
                Some("ID=steamos\nID_LIKE=arch\n"),
                None,
                |_| true,
                true,
            )
            .is_none()
        );
        assert!(
            build_install_plan(
                false,
                None,
                false,
                Some("NAME=Gentoo\nID=gentoo\n"),
                None,
                |b| b == "apt",
                true,
            )
            .is_none()
        );
    }

    #[test]
    fn launch_native_terminal_rejects_unlisted_commands() {
        assert!(launch_native_terminal("sudo pacman -S mangohud && rm -rf /").is_err());
    }
}
