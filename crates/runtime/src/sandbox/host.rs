//! Host filesystem, device, resolver, display socket, and environment
//! inspection for [`super::HostLayout`] and [`super::bwrap_args`].

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use super::{DEVICE_DIRS, HostLayout, RootEntry, is_system_path};
use crate::locations;

static EXCLUDED_HIDRAW: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Update the list of host `/dev/hidraw*` nodes temporarily omitted from Linux
/// bubblewrap sandboxes (used when Irori's native Steam Controller driver owns
/// a Valve `0x28de` device so in-game SDL HIDAPI cannot fight over reports).
pub fn set_excluded_hidraw_devices(paths: Vec<PathBuf>) {
    if let Ok(mut guard) = EXCLUDED_HIDRAW.write() {
        *guard = paths;
    }
}

/// Snapshot of `/dev/hidraw*` nodes currently excluded from bubblewrap binds.
pub fn excluded_hidraw_devices() -> Vec<PathBuf> {
    EXCLUDED_HIDRAW
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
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
                irori_core::cmd_spec::host_mangohud(),
            ),
            env_program,
            xauthority,
            devices: devices_excluding(Path::new("/dev"), &excluded_hidraw_devices()),
            resolver_dirs: resolver_dirs(Path::new("/etc/resolv.conf")),
            overlay: (major, minor) >= (0, 10),
            disable_userns: (major, minor) >= (0, 8),
        }
    }
}

pub(super) fn read_root(root: &Path) -> Vec<RootEntry> {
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

pub(super) fn root_name(e: &RootEntry) -> &str {
    match e {
        RootEntry::Dir(n) | RootEntry::Symlink(n, _) => n,
    }
}

/// The GPU, controller and sound devices this computer has. NVIDIA's are
/// single nodes (`nvidia0`, `nvidiactl`, `nvidia-uvm`) plus `nvidia-caps`.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn devices(dev: &Path) -> Vec<PathBuf> {
    devices_excluding(dev, &[])
}

/// Lists host GPU, audio, input, and hidraw devices, omitting any `/dev/hidraw*`
/// nodes listed in `excluded` while leaving every other device intact.
pub(super) fn devices_excluding(dev: &Path, excluded: &[PathBuf]) -> Vec<PathBuf> {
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
            .filter(|p| {
                let name = p.file_name();
                !excluded
                    .iter()
                    .any(|ex| ex == p || (name.is_some() && ex.file_name() == name))
            })
            .collect();
        nodes.sort();
        out.extend(nodes);
    }
    out
}

/// Where the DNS configuration really is when `/etc/resolv.conf` links out
/// of the read-only system folders (systemd-resolved, NetworkManager).
pub(super) fn resolver_dirs(resolv: &Path) -> Vec<PathBuf> {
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
pub(super) const HOST_ENV_PREFIXES: &[&str] = &[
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

pub(super) fn host_env_with_saved_mangohud(
    vars: impl IntoIterator<Item = (String, String)>,
    saved_mangohud: Option<&std::ffi::OsStr>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vars
        .into_iter()
        .filter(|(k, _)| {
            HOST_ENV.contains(&k.as_str())
                || (HOST_ENV_PREFIXES.iter().any(|p| k.starts_with(p))
                    && !irori_core::cmd_spec::is_secret_var(k))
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
