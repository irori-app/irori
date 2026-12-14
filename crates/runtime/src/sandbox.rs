//! Running a game in a bubblewrap (`bwrap`) sandbox on Linux.
//!
//! The sandbox is one more wrapper in front of the game: gamescope and
//! gamemoderun stay outside it (they are the user's tools and talk to the
//! compositor and D-Bus), everything after them runs inside. Inside, the game
//! sees an empty root holding only what it needs: read-only system folders,
//! its install folder and Wine prefix, the Wine or Proton build, the GPU,
//! controllers, sound and display sockets, and a private `/tmp`, `/run` and
//! `/proc`. "No home folder" replaces the home folder with one of the game's
//! own and hides every other drive; "No network" gives it a network namespace
//! with nothing but loopback.
//!
//! The game also starts from an empty environment: bubblewrap itself runs
//! under `env -i`, and inside it gets only the display, sound, locale and
//! runtime variables of Irori's environment ([`host_env`]) and the variables
//! its launch sets ([`LAUNCH_ENV`]), so tokens and API keys of the user's
//! session stay out. Only the X socket of the display `DISPLAY` names is
//! bound. IPC stays shared: X11 clients use shared memory with the server.
//!
//! The same outer sandbox serves every runner. umu runs Proton in
//! pressure-vessel, which is itself bubblewrap; it nests inside ours (its
//! user namespace is a child of ours) and only ever sees what ours exposes.
//! pressure-vessel's own options are not a sandbox: it shares the home folder,
//! D-Bus and sockets by design and doesn't apply to direct Proton, plain Wine
//! or native games, so it is the wrong layer to restrict a game with.
//!
//! [`bwrap_args`] is pure: it turns a [`HostLayout`] (what this computer has)
//! and a [`SandboxPlan`] (what this game needs) into the wrapper's argv, so
//! tests cover every mode and runner without a sandbox. [`wrapper`] gathers
//! both and checks that bubblewrap can run at all.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::process::{CommandSpec, LAUNCH_ENV};
use irori_core::{GameId, Paths, SandboxProblem, SandboxSettings, SandboxUnavailable};

use crate::locations;

/// Top-level host folders bound read-only: the system itself, including
/// `/.host-etc` where NixOS's `buildFHSEnv` mounts the host's `/etc` so
/// `/etc/*` symlinks resolve.
const SYSTEM_DIRS: [&str; 11] = [
    "usr",
    "etc",
    "opt",
    "bin",
    "sbin",
    "lib",
    "lib32",
    "lib64",
    "libx32",
    "nix",
    ".host-etc",
];

/// Top-level host folders the sandbox builds itself or never shows: kernel
/// filesystems, private scratch space, the home folders and the boot files.
const SPECIAL_DIRS: [&str; 11] = [
    "proc",
    "dev",
    "sys",
    "tmp",
    "run",
    "var",
    "home",
    "root",
    "boot",
    "efi",
    "lost+found",
];

/// Device nodes the game may use, when the host has them: the GPU, sound and
/// controllers. `/dev/uinput` is left out on purpose: it injects input into
/// every other program.
const DEVICE_DIRS: [&str; 3] = ["/dev/dri", "/dev/input", "/dev/snd"];

/// Folders under `/run` that games read: udev's device database (controller
/// hot-plug) and the GPU drivers and system profile NixOS links there.
const RUN_DIRS: [&str; 4] = [
    "/run/udev",
    "/run/opengl-driver",
    "/run/opengl-driver-32",
    "/run/current-system",
];

/// Whether `path` lies inside one of [`SYSTEM_DIRS`], which is already bound
/// read-only from the host.
fn is_system_path(path: &Path) -> bool {
    let mut comps = path.components();
    matches!(comps.next(), Some(std::path::Component::RootDir))
        && matches!(
            comps.next(),
            Some(std::path::Component::Normal(name))
                if name.to_str().is_some_and(|n| SYSTEM_DIRS.contains(&n))
        )
}

/// One entry at the root of the host filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootEntry {
    Dir(String),
    /// A symlink and where it points (`bin` → `usr/bin`).
    Symlink(String, String),
}

/// What this computer offers a sandbox. [`HostLayout::detect`] reads it;
/// tests write it by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostLayout {
    pub root: Vec<RootEntry>,
    pub home: PathBuf,
    /// `$XDG_RUNTIME_DIR`.
    pub runtime_dir: Option<PathBuf>,
    /// Wayland, PipeWire and PulseAudio sockets, by absolute path.
    pub sockets: Vec<PathBuf>,
    /// The socket of the X display `DISPLAY` names (`/tmp/.X11-unix/X0`).
    pub x11_socket: Option<PathBuf>,
    /// The variables of Irori's environment the game keeps ([`host_env`]);
    /// everything else stays outside.
    pub env: Vec<(String, String)>,
    /// `env`, which starts bubblewrap itself with an empty environment, so
    /// not even the sandbox's first process (its `/proc/1/environ`) holds
    /// Irori's variables.
    pub env_program: Option<PathBuf>,
    /// The X cookie file.
    pub xauthority: Option<PathBuf>,
    /// Device nodes and folders to pass through (`/dev/dri`, `/dev/nvidia0`…).
    pub devices: Vec<PathBuf>,
    /// Folders holding the DNS configuration `/etc/resolv.conf` points to
    /// (`/run/systemd/resolve`).
    pub resolver_dirs: Vec<PathBuf>,
    /// bubblewrap knows `--overlay-src`/`--tmp-overlay` (0.10 and later).
    pub overlay: bool,
    /// bubblewrap knows `--disable-userns` (0.8 and later).
    pub disable_userns: bool,
}

/// How the game is started inside, which decides how the sandbox ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxKind {
    /// A native program.
    Native,
    /// Plain Wine. The sandbox's processes all end with its first one, so it
    /// waits for the prefix's wineserver, as a launcher that starts the game
    /// and exits would otherwise take the game with it.
    Wine { wineserver: Option<PathBuf> },
    /// Proton run directly; `waitforexitandrun` already waits.
    Proton,
    /// umu (Proton) or umu's Steam runtime for native games: pressure-vessel
    /// nests its own bubblewrap, so the sandbox must allow user namespaces.
    PressureVessel,
}

/// What one game needs from the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPlan {
    pub settings: SandboxSettings,
    pub kind: SandboxKind,
    /// Writable: the install folder, the Wine prefix.
    pub game_dirs: Vec<PathBuf>,
    /// Read-only: the Wine or Proton build, umu-run, anticheat runtimes, an
    /// installer the user picked (files work too).
    pub tool_dirs: Vec<PathBuf>,
    /// Read-only with a throwaway writable layer (umu's Steam runtime, which
    /// umu and pressure-vessel write lock and state files into). Without
    /// overlay support they are writable.
    pub overlay_dirs: Vec<PathBuf>,
    /// The game's own home folder, shown in place of the user's with
    /// `no_home`.
    pub home: PathBuf,
    /// gamescope runs outside and opens its own Wayland socket for the game.
    pub gamescope: bool,
}

/// One bind mount, sorted so parents are mounted before their children.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mount {
    flag: &'static str,
    src: PathBuf,
    dest: PathBuf,
}

impl Mount {
    fn new(flag: &'static str, src: impl Into<PathBuf>, dest: impl Into<PathBuf>) -> Self {
        Self {
            flag,
            src: src.into(),
            dest: dest.into(),
        }
    }

    fn same(flag: &'static str, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self::new(flag, path.clone(), path)
    }
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Shell run inside the sandbox for plain Wine: run the command, then wait
/// for the prefix's wineserver, then end with the command's status.
const WAIT_FOR_WINESERVER: &str = r#"w=$1; shift; "$@"; s=$?; "$w" -w; exit $s"#;

/// The wrapper argv: `bwrap`, its options, `--`, and for plain Wine the shell
/// that waits for the wineserver. The game's command follows it.
pub fn bwrap_args(bwrap: &str, host: &HostLayout, plan: &SandboxPlan) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    if let Some(env) = &host.env_program {
        a.extend([s(env), "-i".into()]);
    }
    a.push(bwrap.to_string());
    let mut push = |args: &[&str]| a.extend(args.iter().map(|x| x.to_string()));
    let no_home = plan.settings.no_home;
    let no_network = plan.settings.no_network;

    push(&["--die-with-parent", "--new-session", "--unshare-pid"]);
    push(&["--unshare-uts", "--unshare-cgroup-try"]);
    if no_network {
        push(&["--unshare-net"]);
    }
    // A game that can't create namespaces of its own can't reach the
    // kernel's namespace code; pressure-vessel needs them.
    if host.disable_userns && plan.kind != SandboxKind::PressureVessel {
        push(&["--unshare-user", "--disable-userns"]);
    }
    // An empty environment: the game gets the display, sound, locale and
    // runtime variables it needs from Irori's ([`host_env`]), then every
    // variable its launch sets ([`LAUNCH_ENV`]), and no launcher token or API
    // key the user's session holds. The session bus stays out too (it could
    // start programs outside the sandbox); a variable still naming it would
    // make pressure-vessel try to bind it.
    push(&["--clearenv"]);
    for (k, v) in &host.env {
        push(&["--setenv", k, v]);
    }
    push(&[LAUNCH_ENV]);
    push(&["--setenv", "IRORI_SANDBOX", "1"]);
    if plan.kind == SandboxKind::PressureVessel {
        // Updates would land in the throwaway layer; Irori's own launches
        // keep the runtime current.
        push(&["--setenv", "UMU_RUNTIME_UPDATE", "0"]);
    }

    let mut user_dirs: Vec<String> = Vec::new();
    for entry in &host.root {
        match entry {
            RootEntry::Symlink(name, target) => {
                a.extend(["--symlink".into(), target.clone(), format!("/{name}")]);
            }
            RootEntry::Dir(name) if SYSTEM_DIRS.contains(&name.as_str()) => {
                let p = format!("/{name}");
                a.extend(["--ro-bind".into(), p.clone(), p]);
            }
            RootEntry::Dir(name) if SPECIAL_DIRS.contains(&name.as_str()) => {}
            // `/mnt`, `/media`, `/srv`, a games drive at `/games`.
            RootEntry::Dir(name) => user_dirs.push(format!("/{name}")),
        }
    }

    let mut push = |args: &[&str]| a.extend(args.iter().map(|x| x.to_string()));
    push(&[
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--ro-bind",
        "/sys",
        "/sys",
    ]);
    for dev in &host.devices {
        let d = s(dev);
        push(&["--dev-bind-try", &d, &d]);
    }
    push(&["--tmpfs", "/tmp", "--tmpfs", "/var/tmp"]);
    push(&["--symlink", "../run", "/var/run"]);
    push(&[
        "--ro-bind-try",
        "/var/cache/fontconfig",
        "/var/cache/fontconfig",
    ]);
    push(&["--ro-bind-try", "/var/lib/dbus", "/var/lib/dbus"]);
    push(&["--tmpfs", "/run"]);
    for dir in RUN_DIRS {
        push(&["--ro-bind-try", dir, dir]);
    }
    if !no_network {
        for dir in &host.resolver_dirs {
            let d = s(dir);
            push(&["--ro-bind-try", &d, &d]);
        }
    }
    if let Some(runtime) = &host.runtime_dir {
        let r = s(runtime);
        push(&["--perms", "0700", "--dir", &r]);
        let mut sockets = host.sockets.clone();
        if plan.gamescope {
            // gamescope opens it just before starting the sandbox.
            sockets.push(runtime.join("gamescope-0"));
        }
        for socket in sockets {
            let p = s(&socket);
            push(&["--ro-bind-try", &p, &p]);
        }
    }
    if let Some(socket) = &host.x11_socket {
        // In a network namespace of their own, X11 clients can't reach the
        // abstract socket and fall back to this one. Only the display the
        // game uses: another X server's (a second session, a nested one)
        // stays out.
        let p = s(socket);
        push(&["--ro-bind", &p, &p]);
    }

    let mut mounts: Vec<Mount> = Vec::new();
    // Often in the home folder, so mounted after it.
    if let Some(auth) = &host.xauthority {
        mounts.push(Mount::same("--ro-bind-try", auth));
    }
    if no_home {
        mounts.push(Mount::new("--bind", &plan.home, &host.home));
    } else {
        mounts.push(Mount::same("--bind", &host.home));
        mounts.push(Mount::same("--bind-try", "/run/media"));
        for dir in user_dirs {
            mounts.push(Mount::same("--bind", dir));
        }
    }
    for dir in &plan.tool_dirs {
        mounts.push(Mount::same("--ro-bind", dir));
    }
    for dir in &plan.overlay_dirs {
        if !no_home && dir.starts_with(&host.home) {
            continue;
        }
        mounts.push(Mount::same(
            if host.overlay { "--overlay" } else { "--bind" },
            dir,
        ));
    }
    for dir in &plan.game_dirs {
        mounts.push(Mount::same("--bind", dir));
    }
    // A shallower mount first, so a deeper one isn't hidden under it.
    irori_core::util::sort_by_key(&mut mounts, |m| m.dest.components().count());
    let mut seen = std::collections::HashSet::new();
    mounts.retain(|m| seen.insert(m.dest.clone()));
    for m in mounts {
        let (src, dest) = (s(&m.src), s(&m.dest));
        if m.flag == "--overlay" {
            a.extend(["--overlay-src".into(), src, "--tmp-overlay".into(), dest]);
        } else {
            a.extend([m.flag.into(), src, dest]);
        }
    }

    a.push("--".into());
    if let SandboxKind::Wine {
        wineserver: Some(server),
    } = &plan.kind
    {
        a.extend([
            "/bin/sh".into(),
            "-c".into(),
            WAIT_FOR_WINESERVER.into(),
            "irori-sandbox".into(),
            s(server),
        ]);
    }
    a
}

impl HostLayout {
    /// Read the host: the root folder, display and sound sockets, devices,
    /// DNS configuration and what this bubblewrap supports.
    pub fn detect(bwrap_version: Option<(u32, u32)>) -> Self {
        let home = locations::home();
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let mut sockets = Vec::new();
        if let Some(r) = &runtime_dir {
            let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
            sockets.push(r.join(wayland));
            sockets.push(r.join("pipewire-0"));
            sockets.push(r.join("pulse/native"));
        }
        if let Some(pulse) = std::env::var("PULSE_SERVER")
            .ok()
            .and_then(|v| v.strip_prefix("unix:").map(PathBuf::from))
        {
            sockets.push(pulse);
        }
        sockets.retain(|p| p.exists());
        sockets.dedup();
        let xauthority = std::env::var_os("XAUTHORITY")
            .map(PathBuf::from)
            .or_else(|| Some(home.join(".Xauthority")))
            .filter(|p| p.is_file());
        let (major, minor) = bwrap_version.unwrap_or((0, 0));
        let x11_socket = std::env::var("DISPLAY")
            .ok()
            .and_then(|d| x11_socket(&d))
            .filter(|p| p.exists());
        let env_program = ["/usr/bin/env", "/bin/env"]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
            .or_else(|| which::which("env").ok());
        Self {
            root: read_root(Path::new("/")),
            home,
            runtime_dir,
            sockets,
            x11_socket,
            env: host_env_with_saved_mangohud(
                std::env::vars(),
                irori_core::process::host_mangohud(),
            ),
            env_program,
            xauthority,
            devices: devices(Path::new("/dev")),
            resolver_dirs: resolver_dirs(Path::new("/etc/resolv.conf")),
            overlay: (major, minor) >= (0, 10),
            disable_userns: (major, minor) >= (0, 8),
        }
    }
}

fn read_root(root: &Path) -> Vec<RootEntry> {
    let Ok(dir) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<RootEntry> = dir
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            if meta.file_type().is_symlink() {
                let target = std::fs::read_link(e.path()).ok()?;
                Some(RootEntry::Symlink(name, target.to_str()?.to_string()))
            } else {
                meta.is_dir().then_some(RootEntry::Dir(name))
            }
        })
        .collect();
    irori_core::util::sort_by(&mut out, |a, b| root_name(a).cmp(root_name(b)));
    out
}

fn root_name(e: &RootEntry) -> &str {
    match e {
        RootEntry::Dir(n) | RootEntry::Symlink(n, _) => n,
    }
}

/// The GPU, controller and sound devices this computer has. NVIDIA's are
/// single nodes (`nvidia0`, `nvidiactl`, `nvidia-uvm`) plus `nvidia-caps`.
fn devices(dev: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = DEVICE_DIRS
        .iter()
        .map(|d| dev.join(Path::new(d).strip_prefix("/dev").unwrap_or(Path::new(d))))
        .filter(|p| p.exists())
        .collect();
    if let Ok(dir) = std::fs::read_dir(dev) {
        let mut nodes: Vec<PathBuf> = dir
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with("nvidia") || n.starts_with("hidraw"))
            })
            .map(|e| e.path())
            .collect();
        nodes.sort();
        out.extend(nodes);
    }
    out
}

/// Where the DNS configuration really is when `/etc/resolv.conf` links out
/// of the read-only system folders (systemd-resolved, NetworkManager).
fn resolver_dirs(resolv: &Path) -> Vec<PathBuf> {
    std::fs::canonicalize(resolv)
        .ok()
        .filter(|p| !is_system_path(p))
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .into_iter()
        .collect()
}

/// Variables of Irori's environment a sandboxed game keeps, by name: the
/// session's basics, display, sound, locale and the XDG folders.
const HOST_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TERM",
    "LANG",
    "LANGUAGE",
    "TZ",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_SESSION_DESKTOP",
    "XDG_CURRENT_DESKTOP",
    "DESKTOP_SESSION",
    "XDG_DATA_DIRS",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XCURSOR_THEME",
    "XCURSOR_SIZE",
    "XCURSOR_PATH",
    "XMODIFIERS",
    "GTK_IM_MODULE",
    "QT_IM_MODULE",
    "LD_LIBRARY_PATH",
    "LIBVA_DRIVER_NAME",
    "VDPAU_DRIVER",
    "DRI_PRIME",
];

/// Prefixes of the variables a sandboxed game keeps: locale, SDL, graphics
/// drivers and Vulkan, sound, keyboard layout, and Wine, Proton, Steam
/// runtime, umu and overlay settings the user set for every game.
const HOST_ENV_PREFIXES: &[&str] = &[
    "LC_",
    "SDL_",
    "__GL_",
    "__NV_",
    "__EGL_",
    "__VK_",
    "VK_",
    "MESA_",
    "RADV_",
    "AMD_",
    "GALLIUM_",
    "LIBGL_",
    "DXVK_",
    "VKD3D_",
    "PROTON_",
    "WINE",
    "STEAM_",
    "UMU_",
    "PRESSURE_VESSEL_",
    "MANGOHUD",
    "ENABLE_",
    "GAMESCOPE",
    "PULSE_",
    "PIPEWIRE_",
    "ALSA_",
    "XKB_",
];

/// The variables of `vars` (Irori's environment) a sandboxed game keeps:
/// [`HOST_ENV`] by name, [`HOST_ENV_PREFIXES`] by prefix unless the name
/// looks like a secret (`…_TOKEN`, `…_KEY`). Sorted, so the arguments stay
/// the same from launch to launch.
pub fn host_env(vars: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    host_env_with_saved_mangohud(vars, None)
}

fn host_env_with_saved_mangohud(
    vars: impl IntoIterator<Item = (String, String)>,
    saved_mangohud: Option<&std::ffi::OsStr>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vars
        .into_iter()
        .filter(|(k, _)| {
            HOST_ENV.contains(&k.as_str())
                || (HOST_ENV_PREFIXES.iter().any(|p| k.starts_with(p))
                    && !irori_core::process::is_secret_var(k))
        })
        .collect();
    if let Some(value) = saved_mangohud.and_then(|v| v.to_str())
        && !out.iter().any(|(k, _)| k == "MANGOHUD")
    {
        out.push(("MANGOHUD".to_string(), value.to_string()));
    }
    out.sort();
    out
}

/// The socket of the X display `display` names: `:0`, `:1.0` and `unix:0`
/// are `/tmp/.X11-unix/X0`, `X1` and `X0`. A display on another host (TCP)
/// has none.
pub fn x11_socket(display: &str) -> Option<PathBuf> {
    let (host, rest) = display.rsplit_once(':')?;
    if !(host.is_empty() || host == "unix") {
        return None;
    }
    let number = rest.split('.').next()?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(PathBuf::from(format!("/tmp/.X11-unix/X{number}")))
}

/// `bubblewrap 0.11.0` → `(0, 11)`.
pub fn parse_version(output: &str) -> Option<(u32, u32)> {
    let version = output.split_whitespace().nth(1)?;
    let mut parts = version.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// Whether games of `runner` can run sandboxed on `host`: Linux (bubblewrap)
/// and Windows (restricted local user) for managed stores Irori starts itself,
/// excluding Emulation whose emulators may be Flatpaks or external wrappers.
pub fn applies_to_on(host: irori_core::HostPlatform, runner: irori_core::Runner) -> bool {
    matches!(
        host,
        irori_core::HostPlatform::Linux | irori_core::HostPlatform::Windows
    ) && runner.manages_installs()
        && runner != irori_core::Runner::Emulation
}

/// Whether games of `runner` can run sandboxed on this host.
pub fn applies_to(runner: irori_core::Runner) -> bool {
    applies_to_on(irori_core::HostPlatform::current(), runner)
}

/// Placeholder wrapper shown by [`crate::preview_launch`] when sandboxing is
/// enabled on `host`.
pub fn preview_wrapper_on(host: irori_core::HostPlatform) -> Vec<String> {
    match host {
        irori_core::HostPlatform::Linux => vec!["bwrap".into(), "…".into()],
        irori_core::HostPlatform::Windows => vec!["irori-sandbox".into(), "…".into()],
        irori_core::HostPlatform::Mac => Vec::new(),
    }
}

/// The game's own home folder: `<data>/sandbox/<runner>/<app>`. Its saves
/// and settings stay there while "No home folder" is on.
pub fn sandbox_home(id: &GameId) -> PathBuf {
    Paths::get()
        .data
        .join("sandbox")
        .join(id.runner.id())
        .join(irori_core::paths::sanitize(&id.app_name))
}

/// A path and its real location, when they differ, so the game finds its
/// folders under either name.
pub fn with_real_paths(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        if p.as_os_str().is_empty() || !p.is_absolute() {
            continue;
        }
        let real = std::fs::canonicalize(&p).ok();
        out.push(p);
        out.extend(real);
    }
    out.sort();
    out.dedup();
    out
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Host folders already bound into the sandbox at their real path, where
/// mounting a symlink child onto itself would fail in bubblewrap with
/// `Can't mount on symlink destination`.
fn host_bound_roots(host: &HostLayout, no_home: bool) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if !no_home {
        if !host.home.as_os_str().is_empty() {
            if let Ok(real) = std::fs::canonicalize(&host.home) {
                roots.push(real);
            }
            roots.push(host.home.clone());
        }
        roots.push(PathBuf::from("/run/media"));
        for entry in &host.root {
            if let RootEntry::Dir(name) = entry
                && !SYSTEM_DIRS.contains(&name.as_str())
                && !SPECIAL_DIRS.contains(&name.as_str())
            {
                roots.push(PathBuf::from(format!("/{name}")));
            }
        }
    }
    roots
}

/// Resolve each plan folder's real path and drop entries already covered by
/// [`SYSTEM_DIRS`] or symlinks sitting inside an already-bound host folder.
fn prepare_plan(host: &HostLayout, plan: &mut SandboxPlan) {
    plan.game_dirs = with_real_paths(std::mem::take(&mut plan.game_dirs));
    plan.tool_dirs = with_real_paths(std::mem::take(&mut plan.tool_dirs));
    plan.overlay_dirs = with_real_paths(std::mem::take(&mut plan.overlay_dirs));
    plan.tool_dirs.retain(|d| d.exists() && !is_system_path(d));
    plan.overlay_dirs.retain(|d| d.is_dir());
    plan.game_dirs.retain(|d| d.is_dir());

    let roots = host_bound_roots(host, plan.settings.no_home);
    let all_plan_dirs: Vec<PathBuf> = plan
        .game_dirs
        .iter()
        .chain(&plan.tool_dirs)
        .chain(&plan.overlay_dirs)
        .cloned()
        .collect();
    let keep = |d: &PathBuf| {
        if !is_symlink(d) {
            return true;
        }
        let under_bound_root = is_system_path(d)
            || roots.iter().any(|r| d.starts_with(r))
            || all_plan_dirs
                .iter()
                .any(|anc| anc != d && d.starts_with(anc));
        !under_bound_root
    };
    plan.game_dirs.retain(keep);
    plan.tool_dirs.retain(keep);
    plan.overlay_dirs.retain(keep);
}

/// Build the sandbox wrapper for a launch of `id` that needs `plan`'s
/// folders: checks bubblewrap, creates the game's own home folder, reads the
/// host and returns the argv to put in front of the game.
pub async fn wrapper(id: &GameId, mut plan: SandboxPlan) -> Result<Vec<String>> {
    let (bwrap, version) = check().await?;
    if plan.settings.no_home {
        tokio::fs::create_dir_all(&plan.home)
            .await
            .with_context(|| format!("Could not create {}", plan.home.display()))?;
    }
    let host = irori_core::task::spawn_blocking(move || {
        let host = HostLayout::detect(version);
        prepare_plan(&host, &mut plan);
        (host, plan)
    })
    .await
    .context("Could not look at this system for the sandbox")?;
    let (host, plan) = host;
    if plan.settings.no_home && !plan.overlay_dirs.is_empty() && !host.overlay {
        tracing::warn!(
            "bubblewrap {version:?} has no overlays; {id} can write to the Steam runtime"
        );
    }
    Ok(bwrap_args(&bwrap.to_string_lossy(), &host, &plan))
}

/// Probe command used by [`check`] to verify `bwrap` can create a sandbox.
///
/// Uses `/bin/sh -c ""` instead of `/bin/true` because NixOS provides `/bin/sh`
/// (and `/usr/bin/env`) at standard paths, not `/bin/true`.
pub(crate) fn probe_args(bwrap: &Path) -> CommandSpec {
    CommandSpec::new(bwrap).args([
        "--unshare-pid",
        "--unshare-net",
        "--die-with-parent",
        "--ro-bind",
        "/",
        "/",
        "--proc",
        "/proc",
        "--",
        "/bin/sh",
        "-c",
        "",
    ])
}

/// Find bubblewrap and check that it can make a sandbox here. Refuses with a
/// typed [`SandboxUnavailable`] instead of letting the game run without it.
pub async fn check() -> Result<(PathBuf, Option<(u32, u32)>)> {
    let unavailable = |problem| anyhow::Error::from(SandboxUnavailable { problem });
    if !cfg!(target_os = "linux") {
        return Err(unavailable(SandboxProblem::Unsupported));
    }
    let flatpak = locations::is_flatpak();
    let Ok(bwrap) = which::which("bwrap") else {
        return Err(unavailable(if flatpak {
            SandboxProblem::Flatpak
        } else {
            SandboxProblem::Missing
        }));
    };
    let version = crate::discovery::run_with_timeout(
        &CommandSpec::new(&bwrap).arg("--version"),
        std::time::Duration::from_secs(5),
    )
    .await
    .and_then(|r| parse_version(&r.stdout));
    let probe = probe_args(&bwrap);
    match crate::discovery::run_with_timeout(&probe, std::time::Duration::from_secs(10)).await {
        Some(r) if r.success() => Ok((bwrap, version)),
        _ if flatpak => Err(unavailable(SandboxProblem::Flatpak)),
        Some(r) => Err(unavailable(SandboxProblem::Refused {
            detail: r
                .stderr
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("bwrap failed")
                .trim()
                .to_string(),
        })),
        None => Err(unavailable(SandboxProblem::Refused {
            detail: "bwrap did not answer".into(),
        })),
    }
}

#[cfg(test)]
mod env_tests {
    use super::*;

    #[test]
    fn only_the_games_variables_pass_into_the_sandbox() {
        let vars = [
            ("LANG", "de_DE.UTF-8"),
            ("LC_TIME", "de_DE.UTF-8"),
            ("DISPLAY", ":0"),
            ("XAUTHORITY", "/run/user/1000/xauth"),
            ("DXVK_HUD", "fps"),
            ("WINEDEBUG", "-all"),
            ("GITHUB_TOKEN", "ghp_x"),
            ("AWS_SECRET_ACCESS_KEY", "x"),
            ("STEAM_API_KEY", "x"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("SSH_AUTH_SOCK", "/run/user/1000/ssh"),
            ("EDITOR", "vim"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()));
        let kept: Vec<String> = host_env(vars).into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            kept,
            [
                "DISPLAY",
                "DXVK_HUD",
                "LANG",
                "LC_TIME",
                "WINEDEBUG",
                "XAUTHORITY"
            ]
        );
    }

    #[test]
    fn finds_the_x_displays_socket() {
        let x = |n: &str| Some(PathBuf::from(format!("/tmp/.X11-unix/X{n}")));
        assert_eq!(x11_socket(":0"), x("0"));
        assert_eq!(x11_socket(":1.0"), x("1"));
        assert_eq!(x11_socket("unix:12"), x("12"));
        assert_eq!(x11_socket("otherhost:0"), None);
        assert_eq!(x11_socket(":"), None);
        assert_eq!(x11_socket(""), None);
        assert_eq!(x11_socket(":0/../../etc"), None);
    }

    #[test]
    fn host_env_reinjects_saved_mangohud_and_respects_explicit_value() {
        let vars = [("DISPLAY", ":0"), ("LANG", "en_US.UTF-8")]
            .map(|(k, v)| (k.to_string(), v.to_string()));
        let kept = host_env_with_saved_mangohud(vars.clone(), Some(std::ffi::OsStr::new("1")));
        assert!(kept.contains(&("MANGOHUD".to_string(), "1".to_string())));

        // If the environment already carries MANGOHUD, do not duplicate or overwrite it.
        let with_existing =
            [("DISPLAY", ":0"), ("MANGOHUD", "0")].map(|(k, v)| (k.to_string(), v.to_string()));
        let kept_existing =
            host_env_with_saved_mangohud(with_existing, Some(std::ffi::OsStr::new("1")));
        assert_eq!(
            kept_existing
                .iter()
                .filter(|(k, _)| k == "MANGOHUD")
                .collect::<Vec<_>>(),
            vec![&("MANGOHUD".to_string(), "0".to_string())]
        );

        // No duplicate entries in HOST_ENV_PREFIXES.
        let mut prefixes: Vec<&str> = HOST_ENV_PREFIXES.to_vec();
        prefixes.sort_unstable();
        let before = prefixes.len();
        prefixes.dedup();
        assert_eq!(before, prefixes.len());
    }

    #[test]
    fn bwrap_launch_env_overrides_saved_host_mangohud() {
        let host = HostLayout {
            root: Vec::new(),
            home: PathBuf::from("/home/u"),
            runtime_dir: None,
            sockets: Vec::new(),
            x11_socket: None,
            env: host_env_with_saved_mangohud(
                [("DISPLAY".to_string(), ":0".to_string())],
                Some(std::ffi::OsStr::new("1")),
            ),
            env_program: None,
            xauthority: None,
            devices: Vec::new(),
            resolver_dirs: Vec::new(),
            overlay: false,
            disable_userns: false,
        };
        let plan = SandboxPlan {
            settings: irori_core::SandboxSettings::default(),
            kind: SandboxKind::Native,
            home: PathBuf::from("/home/u/.sandbox"),
            game_dirs: Vec::new(),
            tool_dirs: Vec::new(),
            overlay_dirs: Vec::new(),
            gamescope: false,
        };
        let wrapper = bwrap_args("/usr/bin/bwrap", &host, &plan);
        let spec_override = CommandSpec::new("/game")
            .env("MANGOHUD", "0")
            .wrapped(std::slice::from_ref(&wrapper));
        let expanded = spec_override.expanded_args();
        let host_pos = expanded
            .windows(3)
            .position(|w| w == ["--setenv", "MANGOHUD", "1"])
            .expect("host MANGOHUD forwarded");
        let override_pos = expanded
            .windows(3)
            .position(|w| w == ["--setenv", "MANGOHUD", "0"])
            .expect("spec MANGOHUD override expanded");
        assert!(override_pos > host_pos);

        let spec_remove = CommandSpec::new("/game")
            .env_remove("MANGOHUD")
            .wrapped(&[wrapper]);
        let expanded_remove = spec_remove.expanded_args();
        let host_pos = expanded_remove
            .windows(3)
            .position(|w| w == ["--setenv", "MANGOHUD", "1"])
            .expect("host MANGOHUD forwarded");
        let unset_pos = expanded_remove
            .windows(2)
            .position(|w| w == ["--unsetenv", "MANGOHUD"])
            .expect("spec MANGOHUD unset expanded");
        assert!(unset_pos > host_pos);
    }

    #[test]
    fn applies_to_managed_non_emulation_stores_on_linux_and_windows() {
        use irori_core::{HostPlatform, Runner};

        let managed = [
            Runner::Legendary,
            Runner::Gog,
            Runner::Nile,
            Runner::Zoom,
            Runner::Itch,
            Runner::GameJolt,
            Runner::Xbox,
            Runner::Sideload,
            Runner::Recomp,
        ];
        let excluded = [Runner::Steam, Runner::Launchers, Runner::Emulation];

        for host in [HostPlatform::Linux, HostPlatform::Windows] {
            for r in managed {
                assert!(applies_to_on(host, r), "{r:?} should apply on {host:?}");
            }
            for r in excluded {
                assert!(
                    !applies_to_on(host, r),
                    "{r:?} should be excluded on {host:?}"
                );
            }
        }
        for r in managed.into_iter().chain(excluded) {
            assert!(
                !applies_to_on(HostPlatform::Mac, r),
                "{r:?} should be excluded on macOS"
            );
        }
    }

    #[test]
    fn preview_wrapper_matches_host_platform() {
        use irori_core::HostPlatform;
        assert_eq!(
            preview_wrapper_on(HostPlatform::Linux),
            vec!["bwrap".to_string(), "…".to_string()]
        );
        assert_eq!(
            preview_wrapper_on(HostPlatform::Windows),
            vec!["irori-sandbox".to_string(), "…".to_string()]
        );
        assert!(preview_wrapper_on(HostPlatform::Mac).is_empty());
    }
}

// The sandbox exists only on Linux, and the expected arguments are Linux paths.
#[cfg(all(test, target_os = "linux"))]
mod tests;
