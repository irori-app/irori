//! On-demand Windows `aria2c.exe` downloader, mirroring `media/ffmpeg_download.rs`.
//!
//! Only offered on Windows (`x86_64` and `aarch64`, where ARM64 executes the
//! official 64-bit release transparently via Prism). Linux and macOS use their
//! native package managers or Flatpak host discovery instead.
//!
//! Downloads `aria2-1.37.0-win-64bit-build1.zip` from the official `aria2/aria2`
//! GitHub release, verifies it against the pinned SHA-256 constant before
//! unpacking, and extracts ONLY `aria2c.exe` into `<data>/tools/aria2/aria2c.exe`.

use std::io::{BufReader, Read as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::install::ignore_progress;
use irori_core::process::CancellationToken;
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
use irori_core::process::CommandSpec;
use irori_core::{Paths, host};
use irori_runtime::download::{self, DigestKind};

use super::model::Aria2Status;

/// Official upstream release version.
pub const VERSION: &str = "1.37.0";
/// Release download base URL.
pub const SOURCE_BASE: &str = "https://github.com/aria2/aria2/releases/download/release-1.37.0";
/// Human-facing project release page shown before downloading.
pub const SOURCE_PAGE: &str = "https://github.com/aria2/aria2/releases/tag/release-1.37.0";
/// Official Windows 64-bit archive filename (used on both `x86_64` and `aarch64`).
pub const ARCHIVE_NAME: &str = "aria2-1.37.0-win-64bit-build1.zip";
/// Verified SHA-256 of `aria2-1.37.0-win-64bit-build1.zip` from `aria2/aria2` `release-1.37.0`.
pub const ARCHIVE_SHA256: &str = "67d015301eef0b612191212d564c5bb0a14b5b9c4796b76454276a4d28d9b288";
/// Sidecar marker storing the installed managed `aria2c.exe` version.
pub const VERSION_FILE: &str = "version.txt";

/// Directory holding Irori's downloaded `aria2c` binary.
pub fn managed_dir() -> PathBuf {
    Paths::get().tools_dir().join("aria2")
}

/// Archive filename for a Windows machine of `arch` (Rust's `ARCH` names).
pub fn archive_name(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" | "aarch64" => Some(ARCHIVE_NAME),
        _ => None,
    }
}

/// Whether Irori offers one-click `aria2c` installation on this machine.
pub fn offered() -> bool {
    cfg!(windows) && archive_name(std::env::consts::ARCH).is_some()
}

/// Download and verify the official Windows `aria2c.exe` into [`managed_dir`].
pub async fn install(cancel: &CancellationToken) -> Result<PathBuf> {
    if !offered() {
        bail!("Automatic aria2 installation is only available on Windows");
    }
    let file = archive_name(std::env::consts::ARCH)
        .context("No official aria2 build is available for this architecture")?;
    install_from(
        SOURCE_BASE,
        file,
        ARCHIVE_SHA256,
        VERSION,
        &managed_dir(),
        cancel,
    )
    .await
}

/// Download `file` from `base`, verify it against `expected_sha256`, unpack
/// only `aria2c.exe` into `dest/aria2c.exe`, and record `version` in
/// `dest/version.txt`. Cleans up temporary files on error.
pub(crate) async fn install_from(
    base: &str,
    file: &str,
    expected_sha256: &str,
    version: &str,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let base = base.trim_end_matches('/');
    let staging = dest.join(".download");
    let archive = staging.join(file);
    let download_result = download::download_hashed(
        &format!("{base}/{file}"),
        &archive,
        &ignore_progress(),
        cancel,
        DigestKind::Sha256,
    )
    .await
    .context("Couldn't download aria2");

    let program = dest.join("aria2c.exe");
    let version_owned = version.trim().to_string();
    let result = match download_result {
        Ok(got) if download::checksum_matches(expected_sha256, &got.digest) => {
            let (archive_path, target_path, dest_dir) =
                (archive.clone(), program.clone(), dest.to_path_buf());
            tokio::task::spawn_blocking(move || -> Result<()> {
                extract_program(&archive_path, &target_path)?;
                write_version_marker(&dest_dir, &version_owned)
            })
            .await
            .context("aria2 extraction task failed")?
        }
        Ok(_) => Err(anyhow::anyhow!(
            "The downloaded aria2 archive does not match its expected SHA-256 checksum, so it was rejected"
        )),
        Err(err) => Err(err),
    };
    let _ = tokio::fs::remove_dir_all(&staging).await;
    result.map(|()| program)
}

fn write_version_marker(dest: &Path, version: &str) -> Result<()> {
    let marker = dest.join(VERSION_FILE);
    let partial = dest.join(format!("{VERSION_FILE}.part"));
    let written = (|| -> Result<()> {
        let mut out = std::fs::File::create(&partial)
            .with_context(|| format!("creating {}", partial.display()))?;
        std::io::Write::write_all(&mut out, format!("{version}\n").as_bytes())?;
        out.sync_all()?;
        Ok(())
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_file(&partial);
        return Err(err).context("Couldn't write aria2 version marker");
    }
    if let Err(err) = irori_core::fs_part::finalize_part(&partial, &marker) {
        let _ = std::fs::remove_file(&partial);
        return Err(err).context("Couldn't finalize aria2 version marker");
    }
    Ok(())
}

/// Whether `dir/version.txt` matches `expected_version`.
pub(crate) fn managed_version_is_current(dir: &Path, expected_version: &str) -> bool {
    std::fs::read_to_string(dir.join(VERSION_FILE))
        .ok()
        .is_some_and(|raw| raw.trim() == expected_version.trim())
}

/// Inspect Irori's managed `aria2` directory and flag updates when the stored
/// version marker is missing or older than `expected_version`.
pub(crate) fn discover_managed_aria2(
    dir: &Path,
    bin: &str,
    expected_version: &str,
    can_auto_update: bool,
) -> Option<Aria2Status> {
    let managed = dir.join(bin);
    if !is_program(&managed) {
        return None;
    }
    Some(Aria2Status::Ready {
        path: managed,
        on_host: false,
        update_available: can_auto_update && !managed_version_is_current(dir, expected_version),
    })
}

/// Extract ONLY `aria2c.exe` out of `archive` into `program`.
/// The zip entry's own path never controls the output location.
fn extract_program(archive: &Path, program: &Path) -> Result<()> {
    let file =
        std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip =
        zip::ZipArchive::new(BufReader::new(file)).context("The aria2 download is damaged")?;
    let is_program = |name: &str| {
        let normalized = name.replace('\\', "/");
        normalized.eq_ignore_ascii_case("aria2c.exe")
            || normalized
                .rsplit('/')
                .next()
                .is_some_and(|base| base.eq_ignore_ascii_case("aria2c.exe"))
    };
    let index = (0..zip.len())
        .find(|&i| {
            zip.by_index(i)
                .is_ok_and(|e| e.is_file() && e.name().is_ok_and(|n| is_program(&n)))
        })
        .context("The aria2 archive does not contain aria2c.exe")?;
    let mut entry = zip
        .by_index(index)
        .context("The aria2 download is damaged")?;
    if let Some(dir) = program.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let partial = program.with_extension("exe.part");
    let copied = (|| -> Result<()> {
        let mut out = std::fs::File::create(&partial)
            .with_context(|| format!("creating {}", partial.display()))?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            std::io::Write::write_all(&mut out, &buf[..n])?;
        }
        out.sync_all()?;
        Ok(())
    })();
    if let Err(err) = copied {
        let _ = std::fs::remove_file(&partial);
        return Err(err).context("Couldn't unpack aria2c.exe");
    }
    if let Err(err) = irori_core::fs_part::finalize_part(&partial, program) {
        let _ = std::fs::remove_file(&partial);
        return Err(err).context("Couldn't finalize aria2c.exe");
    }
    Ok(())
}

/// Locate a bundled `aria2c` sitting directly next to the `irori` executable
/// (AppImage `usr/bin/aria2c`, macOS `Irori.app/Contents/MacOS/aria2c`,
/// Flatpak `/app/bin/aria2c`, or portable Windows `aria2c.exe`).
pub(crate) fn adjacent_aria2_path(current_exe: Option<&Path>, bin: &str) -> Option<PathBuf> {
    let dir = current_exe?.parent()?;
    let candidate = dir.join(bin);
    is_program(&candidate).then_some(candidate)
}

/// Discover `aria2c` using user override, managed tools dir, adjacent bundled
/// binary, Flatpak `/app/bin`, `PATH`, platform package directories, and
/// Flatpak host discovery.
pub async fn discover_aria2(custom_path: &str) -> Aria2Status {
    let bin = program_name();
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() {
        let candidate = irori_core::paths::expand_home(trimmed);
        if is_program(&candidate) {
            return Aria2Status::Ready {
                path: candidate,
                on_host: false,
                update_available: false,
            };
        }
        let nested = candidate.join(bin);
        if is_program(&nested) {
            return Aria2Status::Ready {
                path: nested,
                on_host: false,
                update_available: false,
            };
        }
    }

    if let Some(status) = discover_managed_aria2(&managed_dir(), bin, VERSION, offered()) {
        return status;
    }

    if let Some(adjacent) = adjacent_aria2_path(std::env::current_exe().ok().as_deref(), bin) {
        return Aria2Status::Ready {
            path: adjacent,
            on_host: false,
            update_available: false,
        };
    }

    if host::is_flatpak() {
        let bundled = PathBuf::from("/app/bin/aria2c");
        if is_program(&bundled) {
            return Aria2Status::Ready {
                path: bundled,
                on_host: false,
                update_available: false,
            };
        }
    }

    if let Ok(found) = which::which("aria2c")
        && is_program(&found)
    {
        return Aria2Status::Ready {
            path: found,
            on_host: false,
            update_available: false,
        };
    }

    if let Some(found) = extra_candidate_paths(bin)
        .into_iter()
        .find(|p| is_program(p))
    {
        return Aria2Status::Ready {
            path: found,
            on_host: false,
            update_available: false,
        };
    }

    if host::is_flatpak()
        && let Some(host_path) = host::find_program("aria2c").await
    {
        return Aria2Status::Ready {
            path: host_path,
            on_host: true,
            update_available: false,
        };
    }

    let guidance = platform_install_guidance();
    let can_open_terminal = guidance.command.is_some() && can_open_in_terminal();
    Aria2Status::Missing {
        can_auto_install: offered(),
        install_command: guidance.command,
        install_hint: guidance.hint,
        can_open_terminal,
    }
}

fn program_name() -> &'static str {
    if cfg!(windows) {
        "aria2c.exe"
    } else {
        "aria2c"
    }
}

fn is_program(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Default English hint paired with a standard Linux package-manager command.
/// UI layers translate this via `manage.downloads.add.bt.aria2_manual_body`.
pub const GENERIC_LINUX_INSTALL_HINT: &str =
    "Install aria2c using your system package manager, then check again:";

/// Static allowlist of install commands that [`open_command_in_terminal`] will execute.
const ALLOWED_INSTALL_COMMANDS: &[&str] = &[
    "brew install aria2",
    "rpm-ostree install aria2",
    "sudo transactional-update pkg install aria2",
    "nix-shell -p aria2",
    "sudo pacman -S aria2",
    "sudo apt install aria2",
    "sudo apt-get install aria2",
    "sudo dnf install aria2",
    "sudo zypper install aria2",
    "sudo xbps-install -S aria2",
    "sudo eopkg install aria2",
    "sudo emerge net-misc/aria2",
    "sudo apk add aria2",
];

/// Whether `command` is one of Irori's built-in static `aria2` install commands.
pub(crate) fn is_allowed_install_command(command: &str) -> bool {
    ALLOWED_INSTALL_COMMANDS.contains(&command.trim())
}

fn has_linuxbrew_bin(name: &str) -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        name == "brew"
            && linuxbrew_bin_dirs()
                .iter()
                .any(|dir| is_program(&dir.join("brew")))
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = name;
        false
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linuxbrew_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/home/linuxbrew/.linuxbrew/bin")];
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".linuxbrew").join("bin"));
    }
    dirs
}

fn extra_candidate_paths(bin: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        if let Some(home) = dirs::home_dir() {
            out.push(home.join("scoop").join("shims").join(bin));
            out.push(
                home.join("scoop")
                    .join("apps")
                    .join("aria2")
                    .join("current")
                    .join(bin),
            );
        }
        if let Some(local) = dirs::data_local_dir() {
            let winget = local.join("Microsoft").join("WinGet");
            out.push(winget.join("Links").join(bin));
            if let Ok(entries) = std::fs::read_dir(winget.join("Packages")) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.starts_with("aria2.aria2") {
                        out.push(entry.path().join(bin));
                        if let Ok(sub) = std::fs::read_dir(entry.path()) {
                            for child in sub.flatten() {
                                out.push(child.path().join(bin));
                            }
                        }
                    }
                }
            }
        }
        out.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin").join(bin));
    } else if cfg!(target_os = "macos") {
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
            out.push(Path::new(dir).join(bin));
        }
    } else {
        for dir in [
            "/usr/bin",
            "/usr/local/bin",
            "/home/linuxbrew/.linuxbrew/bin",
            "/run/current-system/sw/bin",
        ] {
            out.push(Path::new(dir).join(bin));
        }
        if let Some(home) = dirs::home_dir() {
            out.push(home.join(".linuxbrew").join("bin").join(bin));
            out.push(home.join(".nix-profile").join("bin").join(bin));
        }
    }
    out
}

/// Raw shell command plus plain-language fallback guidance for installing `aria2c`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallGuidance {
    pub command: Option<String>,
    pub hint: String,
}

/// Host Linux environment inputs used to resolve the right `aria2` install command.
pub(crate) struct LinuxEnv<'a> {
    pub os_release: Option<&'a str>,
    pub ostree_booted: bool,
    pub has_bin: &'a dyn Fn(&str) -> bool,
}

fn platform_install_guidance() -> InstallGuidance {
    if cfg!(windows) {
        InstallGuidance {
            command: Some("winget install aria2.aria2".into()),
            hint: "Install aria2 from Irori or run winget install aria2.aria2".into(),
        }
    } else if cfg!(target_os = "macos") {
        InstallGuidance {
            command: Some("brew install aria2".into()),
            hint: "Install aria2 with Homebrew, then check again.".into(),
        }
    } else {
        let is_flatpak = host::is_flatpak();
        let paths: &[&str] = if is_flatpak {
            &["/run/host/etc/os-release", "/run/host/usr/lib/os-release"]
        } else {
            &["/etc/os-release", "/usr/lib/os-release"]
        };
        let os_release = paths.iter().find_map(|p| std::fs::read_to_string(p).ok());
        let ostree_booted = if is_flatpak {
            Path::new("/run/host/run/ostree-booted").exists()
        } else {
            Path::new("/run/ostree-booted").exists()
        };
        let has_bin =
            |name: &str| !is_flatpak && (which::which(name).is_ok() || has_linuxbrew_bin(name));
        linux_aria2_guidance(&LinuxEnv {
            os_release: os_release.as_deref(),
            ostree_booted,
            has_bin: &has_bin,
        })
    }
}

/// Resolve the distro-appropriate `aria2` install command and fallback hint
/// from `os-release`, ostree state, and available package managers in `PATH`.
pub(crate) fn linux_aria2_guidance(env: &LinuxEnv<'_>) -> InstallGuidance {
    let field = |raw: &str, key: &str| -> Option<String> {
        raw.lines().find_map(|line| {
            let value = line.strip_prefix(key)?.strip_prefix('=')?;
            Some(value.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
        })
    };
    let id = env
        .os_release
        .and_then(|raw| field(raw, "ID"))
        .unwrap_or_default();
    let variant = env
        .os_release
        .and_then(|raw| field(raw, "VARIANT_ID"))
        .unwrap_or_default();
    let likes = env
        .os_release
        .and_then(|raw| field(raw, "ID_LIKE"))
        .unwrap_or_default();

    // SteamOS and ChimeraOS use immutable root filesystems where `pacman`
    // changes are blocked or wiped across OS updates.
    if matches!(id.as_str(), "steamos" | "chimeraos") {
        if (env.has_bin)("brew") {
            return InstallGuidance {
                command: Some("brew install aria2".into()),
                hint: "Install aria2 with Homebrew, or use the official Irori Flatpak (bundles aria2c)."
                    .into(),
            };
        }
        return InstallGuidance {
            command: None,
            hint: "Use the official Irori Flatpak (bundles aria2c), or install Homebrew and run: brew install aria2"
                .into(),
        };
    }

    // Universal Blue & Fedora Atomic / Silverblue / Kinoite / ostree desktops.
    let is_ublue = matches!(id.as_str(), "bazzite" | "aurora" | "bluefin")
        || matches!(variant.as_str(), "bazzite" | "aurora" | "bluefin");
    let is_fedora_atomic = is_ublue
        || matches!(
            variant.as_str(),
            "silverblue"
                | "kinoite"
                | "sericea"
                | "onyx"
                | "sway-atomic"
                | "budgie-atomic"
                | "cosmic-atomic"
                | "iot"
        )
        || env.ostree_booted;
    if is_fedora_atomic {
        if is_ublue || (env.has_bin)("brew") {
            return InstallGuidance {
                command: Some("brew install aria2".into()),
                hint: "Install aria2 with Homebrew (or layer it with rpm-ostree install aria2 and reboot)."
                    .into(),
            };
        }
        return InstallGuidance {
            command: Some("rpm-ostree install aria2".into()),
            hint: "Layer aria2 with rpm-ostree and reboot, or install with Homebrew (brew install aria2)."
                .into(),
        };
    }

    // openSUSE MicroOS / Aeon / Kalpa transactional desktops.
    if matches!(
        id.as_str(),
        "opensuse-microos" | "opensuse-aeon" | "opensuse-kalpa"
    ) || matches!(variant.as_str(), "microos" | "aeon" | "kalpa")
    {
        return InstallGuidance {
            command: Some("sudo transactional-update pkg install aria2".into()),
            hint: "Install aria2 with transactional-update and reboot, then check again.".into(),
        };
    }

    // NixOS declarative systems.
    if id == "nixos" {
        return InstallGuidance {
            command: Some("nix-shell -p aria2".into()),
            hint: "Add pkgs.aria2 to environment.systemPackages in configuration.nix, or run temporarily:"
                .into(),
        };
    }

    // Direct ID match, then ID_LIKE match.
    let from_id = |name: &str| -> Option<&'static str> {
        Some(match name {
            "arch" | "cachyos" | "endeavouros" | "manjaro" | "garuda" => "sudo pacman -S aria2",
            "debian" | "ubuntu" | "linuxmint" | "pop" | "elementary" | "zorin" | "kali"
            | "raspbian" => "sudo apt install aria2",
            "fedora" | "rhel" | "centos" | "rocky" | "almalinux" | "nobara" | "mageia" => {
                "sudo dnf install aria2"
            }
            "opensuse" | "suse" | "opensuse-tumbleweed" | "opensuse-leap" => {
                "sudo zypper install aria2"
            }
            "void" => "sudo xbps-install -S aria2",
            "solus" => "sudo eopkg install aria2",
            "gentoo" => "sudo emerge net-misc/aria2",
            "alpine" => "sudo apk add aria2",
            _ => return None,
        })
    };
    let os_cmd = from_id(id.as_str()).or_else(|| likes.split_whitespace().find_map(from_id));
    if let Some(cmd) = os_cmd {
        return InstallGuidance {
            command: Some(cmd.into()),
            hint: GENERIC_LINUX_INSTALL_HINT.into(),
        };
    }

    // Fallback: inspect available package managers in PATH.
    if let Some(cmd) = detect_package_manager_command(env.has_bin) {
        return InstallGuidance {
            command: Some(cmd.into()),
            hint: GENERIC_LINUX_INSTALL_HINT.into(),
        };
    }

    InstallGuidance {
        command: None,
        hint: "Install aria2 with your package manager (e.g. apt, dnf, or pacman install aria2)"
            .into(),
    }
}

fn detect_package_manager_command(has_bin: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    if has_bin("rpm-ostree") {
        return Some(if has_bin("brew") {
            "brew install aria2"
        } else {
            "rpm-ostree install aria2"
        });
    }
    if has_bin("transactional-update") {
        return Some("sudo transactional-update pkg install aria2");
    }
    for (bin, cmd) in [
        ("brew", "brew install aria2"),
        ("apt", "sudo apt install aria2"),
        ("apt-get", "sudo apt-get install aria2"),
        ("dnf", "sudo dnf install aria2"),
        ("pacman", "sudo pacman -S aria2"),
        ("zypper", "sudo zypper install aria2"),
        ("xbps-install", "sudo xbps-install -S aria2"),
        ("eopkg", "sudo eopkg install aria2"),
        ("apk", "sudo apk add aria2"),
        ("emerge", "sudo emerge net-misc/aria2"),
        ("nix-shell", "nix-shell -p aria2"),
    ] {
        if has_bin(bin) {
            return Some(cmd);
        }
    }
    None
}

/// Supported Linux terminal emulators searched in preference order.
pub(crate) const LINUX_TERMINALS: &[&str] = &[
    "xdg-terminal-exec",
    "konsole",
    "ptyxis",
    "kgx",
    "gnome-terminal",
    "xfce4-terminal",
    "cosmic-term",
    "kitty",
    "alacritty",
    "ghostty",
    "wezterm",
    "foot",
    "x-terminal-emulator",
];

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
const TERMINAL_WRAPPER_SCRIPT: &str = r#"for d in /home/linuxbrew/.linuxbrew/bin "$HOME/.linuxbrew/bin"; do [ -d "$d" ] && case ":$PATH:" in *":$d:"*) ;; *) PATH="$d:$PATH" ;; esac; done; export PATH; printf '$ %s\n\n' "$1"; sh -c "$1"; status=$?; printf '\nDone (exit %s). Press Enter to close... ' "$status"; read -r _"#;

/// Whether Irori can launch an interactive terminal to run an install command.
pub fn can_open_in_terminal() -> bool {
    if host::is_flatpak() || cfg!(windows) {
        return false;
    }
    if cfg!(target_os = "macos") {
        return true;
    }
    detect_linux_terminal().is_some()
}

fn detect_linux_terminal() -> Option<(&'static str, PathBuf)> {
    LINUX_TERMINALS
        .iter()
        .find_map(|&name| which::which(name).ok().map(|path| (name, path)))
}

/// Build the [`CommandSpec`] that opens `terminal_name` (at `terminal_path`)
/// and executes `command` interactively, pausing before closing.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
pub(crate) fn build_linux_terminal_spec(
    terminal_name: &str,
    terminal_path: &Path,
    command: &str,
) -> CommandSpec {
    let tail = ["sh", "-c", TERMINAL_WRAPPER_SCRIPT, "--", command];
    match terminal_name {
        "xdg-terminal-exec" | "foot" => CommandSpec::new(terminal_path).args(tail),
        "ptyxis" | "kgx" | "gnome-terminal" | "kitty" => {
            CommandSpec::new(terminal_path).arg("--").args(tail)
        }
        "xfce4-terminal" => CommandSpec::new(terminal_path).arg("-x").args(tail),
        "wezterm" => CommandSpec::new(terminal_path)
            .args(["start", "--"])
            .args(tail),
        // konsole, cosmic-term, alacritty, ghostty, x-terminal-emulator
        _ => CommandSpec::new(terminal_path).arg("-e").args(tail),
    }
}

/// Open a user-visible terminal window running one of Irori's static `aria2`
/// install commands (outside Flatpak).
pub fn open_command_in_terminal(command: &str) -> Result<()> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        bail!("No install command is available to run in a terminal");
    }
    if !is_allowed_install_command(trimmed) {
        bail!("Refusing to run an unrecognized install command in a terminal");
    }
    if host::is_flatpak() {
        bail!("Opening a host terminal is not supported inside Flatpak; copy the command instead");
    }
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "tell application \"Terminal\"",
                "-e",
                "activate",
                "-e",
                "do script (item 1 of argv)",
                "-e",
                "end tell",
                "-e",
                "end run",
                "--",
                trimmed,
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("Could not open Terminal.app")?;
        drop(status);
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let (name, path) = detect_linux_terminal()
            .context("No supported terminal emulator was found on this system")?;
        let spec = build_linux_terminal_spec(name, &path, trimmed);
        let mut cmd = std::process::Command::new(&spec.program);
        cmd.args(&spec.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd.spawn()
            .with_context(|| format!("Could not launch {name}"))?;
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = trimmed;
        bail!("Opening a terminal is not used on Windows; use Install aria2c instead");
    }
}
