//! Compositor discovery, Wayland session environment, Sway config generation,
//! and Gamescope argument construction for `irori-session`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Supported Wayland compositors for Irori's standalone Linux session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compositor {
    Kwin,
    Sway,
    Gamescope,
}

impl Compositor {
    /// Preferred auto-detection order: KWin first (full portal, kscreen, and
    /// KWin D-Bus parity without `plasmashell`), Sway second (lightweight
    /// wlroots with layer-shell, `swaymsg`, `wlr-randr`, `grim`), Gamescope
    /// last (direct KMS fallback).
    pub const AUTO_ORDER: [Self; 3] = [Self::Kwin, Self::Sway, Self::Gamescope];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Kwin => "kwin",
            Self::Sway => "sway",
            Self::Gamescope => "gamescope",
        }
    }

    pub const fn binary(self) -> &'static str {
        match self {
            Self::Kwin => "kwin_wayland",
            Self::Sway => "sway",
            Self::Gamescope => "gamescope",
        }
    }

    /// `XDG_CURRENT_DESKTOP` exported for this compositor so
    /// `xdg-desktop-portal` and Irori's display/capture/screen modules select
    /// the matching backend.
    pub const fn xdg_current_desktop(self) -> &'static str {
        match self {
            Self::Kwin => "Irori:KDE",
            Self::Sway => "Irori:sway",
            Self::Gamescope => "Irori:gamescope",
        }
    }

    /// Parse `IRORI_SESSION_COMPOSITOR`. `None` means automatic selection.
    pub fn parse_override(raw: &str) -> Result<Option<Self>, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Ok(None),
            "kwin" | "kwin_wayland" | "kde" => Ok(Some(Self::Kwin)),
            "sway" => Ok(Some(Self::Sway)),
            "gamescope" => Ok(Some(Self::Gamescope)),
            other => Err(format!(
                "unknown IRORI_SESSION_COMPOSITOR '{other}' (expected auto, kwin, sway, or gamescope)"
            )),
        }
    }
}

/// Resolve the compositor to launch given an optional override and a lookup
/// function returning the binary path when installed.
#[cfg(test)]
pub fn resolve_compositor(
    override_raw: Option<&str>,
    find_bin: impl Fn(&str) -> Option<PathBuf>,
) -> Result<(Compositor, PathBuf), String> {
    resolve_compositor_with_gamescope_bin(override_raw, None, find_bin)
}

/// Validate `IRORI_GAMESCOPE_BIN` against control characters and leading `-`.
pub fn is_valid_gamescope_bin(raw: &str) -> bool {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return false;
    }
    let trimmed = raw.trim();
    !trimmed.is_empty() && trimmed.len() <= 4096 && !trimmed.starts_with('-')
}

/// Resolve the compositor to launch, honoring an optional `IRORI_GAMESCOPE_BIN`
/// override when `Compositor::Gamescope` is selected.
pub fn resolve_compositor_with_gamescope_bin(
    override_raw: Option<&str>,
    custom_gamescope_bin: Option<&str>,
    find_bin: impl Fn(&str) -> Option<PathBuf>,
) -> Result<(Compositor, PathBuf), String> {
    let custom_gs = custom_gamescope_bin
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let resolve_gs = || -> Result<PathBuf, String> {
        if let Some(custom) = custom_gs {
            if !is_valid_gamescope_bin(custom) {
                return Err(format!("invalid IRORI_GAMESCOPE_BIN '{custom}'"));
            }
            return find_bin(custom).ok_or_else(|| {
                format!("IRORI_GAMESCOPE_BIN '{custom}' is not an executable file")
            });
        }
        find_bin(Compositor::Gamescope.binary()).ok_or_else(|| {
            "requested compositor 'gamescope' (gamescope) was not found on PATH".to_string()
        })
    };
    if let Some(raw) = override_raw
        && let Some(explicit) = Compositor::parse_override(raw)?
    {
        if explicit == Compositor::Gamescope {
            return resolve_gs().map(|p| (Compositor::Gamescope, p));
        }
        return find_bin(explicit.binary())
            .map(|path| (explicit, path))
            .ok_or_else(|| {
                format!(
                    "requested compositor '{}' ({}) was not found on PATH",
                    explicit.name(),
                    explicit.binary()
                )
            });
    }
    for candidate in Compositor::AUTO_ORDER {
        if candidate == Compositor::Gamescope {
            if let Ok(path) = resolve_gs() {
                return Ok((Compositor::Gamescope, path));
            }
            if custom_gs.is_some() {
                return resolve_gs().map(|p| (Compositor::Gamescope, p));
            }
        } else if let Some(path) = find_bin(candidate.binary()) {
            return Ok((candidate, path));
        }
    }
    Err(
        "no supported Wayland compositor found on PATH (install kwin_wayland, sway, or gamescope)"
            .to_string(),
    )
}

/// Search `path_env` (colon-separated) for an executable named `program`.
pub fn find_in_path(program: &str, path_env: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let candidate = PathBuf::from(program);
        return is_executable_file(&candidate).then_some(candidate);
    }
    for dir in path_env.split(':').filter(|d| !d.is_empty()) {
        let candidate = Path::new(dir).join(program);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata()
        .is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
}

/// POSIX single-quote escaping for shell commands passed to `kwin_wayland` or
/// Sway `exec`.
pub fn shell_quote(word: &str) -> String {
    let mut out = String::with_capacity(word.len() + 2);
    out.push('\'');
    for ch in word.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Check whether `output` is a safe DRM connector identifier (e.g. `DP-1`,
/// `HDMI-A-1`) before placing it into compositor configs or arguments.
pub fn valid_output_connector(output: &str) -> bool {
    !output.is_empty()
        && output.len() <= 128
        && output
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

/// Build the minimal transient Sway configuration for Irori's standalone
/// session, including cursor auto-hide, optional preferred output routing,
/// and hardware media/volume bindings.
pub fn sway_config(
    self_exe: &Path,
    suspend_on_power_key: bool,
    preferred_output: Option<&str>,
) -> String {
    let client = format!("{} --run-client", shell_quote(&self_exe.to_string_lossy()));
    let mut config = String::from(
        "# Generated by irori-session; removed on exit.\n\
         xwayland enable\n\
         default_border none\n\
         default_floating_border none\n\
         seat * hide_cursor 3000\n\
         seat * hide_cursor when-typing enable\n\
         bindsym --locked XF86AudioRaiseVolume exec pactl set-sink-volume @DEFAULT_SINK@ +5%\n\
         bindsym --locked XF86AudioLowerVolume exec pactl set-sink-volume @DEFAULT_SINK@ -5%\n\
         bindsym --locked XF86AudioMute exec pactl set-sink-mute @DEFAULT_SINK@ toggle\n\
         bindsym --locked XF86AudioMicMute exec pactl set-source-mute @DEFAULT_SOURCE@ toggle\n",
    );
    if let Some(output) = preferred_output
        .map(str::trim)
        .filter(|s| valid_output_connector(s))
    {
        config.push_str(&format!("workspace 1 output {output}\n"));
        config.push_str(&format!("focus output {output}\n"));
    }
    if suspend_on_power_key {
        config.push_str("bindsym --locked XF86PowerOff exec systemctl suspend\n");
    }
    config.push_str("include /etc/sway/config.d/*\n");
    config.push_str(&format!(
        "exec sh -c {}\n",
        shell_quote(&format!("{client}; swaymsg exit"))
    ));
    config
}

/// Split an argument string (e.g. `IRORI_GAMESCOPE_ARGS`) respecting single
/// and double quotes and backslash escapes.
pub fn split_words(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                cur.push(ch);
            }
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        cur.push(escaped);
                    }
                }
                _ => cur.push(ch),
            }
            continue;
        }
        match ch {
            '\'' => in_single = true,
            '"' => in_double = true,
            '\\' => {
                if let Some(escaped) = chars.next() {
                    cur.push(escaped);
                }
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            other => cur.push(other),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}

/// Options for constructing the `gamescope` compositor argument vector.
#[derive(Debug, Clone, Copy, Default)]
pub struct GamescopeLaunchOptions<'a> {
    pub user_args: Option<&'a str>,
    pub vulkan_adapter: Option<&'a str>,
    pub preferred_output: Option<&'a str>,
    pub supports_hide_cursor_delay: bool,
    pub integration_mode: bool,
    pub has_mangoapp: bool,
    pub hdr: bool,
    pub vrr: bool,
    pub refresh_hz: Option<u32>,
}

fn env_bool(env: &BTreeMap<String, String>, key: &str) -> bool {
    env.get(key).is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// Build [`GamescopeLaunchOptions`] directly from the merged session environment.
pub fn gamescope_launch_options<'a>(
    env: &'a BTreeMap<String, String>,
    supports_hide_cursor_delay: bool,
    has_mangoapp: bool,
) -> GamescopeLaunchOptions<'a> {
    let refresh_hz = env
        .get("IRORI_GAMESCOPE_REFRESH")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|hz| (24..=500).contains(hz));
    GamescopeLaunchOptions {
        user_args: env.get("IRORI_GAMESCOPE_ARGS").map(String::as_str),
        vulkan_adapter: env.get("VULKAN_ADAPTER").map(String::as_str),
        preferred_output: env.get("IRORI_SESSION_OUTPUT").map(String::as_str),
        supports_hide_cursor_delay,
        integration_mode: gamescope_integration_enabled(env),
        has_mangoapp,
        hdr: env_bool(env, "IRORI_GAMESCOPE_HDR"),
        vrr: env_bool(env, "IRORI_GAMESCOPE_VRR"),
        refresh_hz,
    }
}

/// Build the argument vector passed to `gamescope` before `-- <self> --run-client`.
pub fn gamescope_args(opts: GamescopeLaunchOptions<'_>) -> Vec<String> {
    let mut args = match opts.user_args.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => split_words(custom),
        None => {
            let mut defaults = vec!["-f".to_string()];
            if opts.supports_hide_cursor_delay {
                defaults.push("--hide-cursor-delay".to_string());
                defaults.push("3000".to_string());
            }
            defaults
        }
    };
    if opts.integration_mode {
        if !args.iter().any(|a| a == "-e" || a == "--steam") {
            args.push("-e".to_string());
        }
        if opts.has_mangoapp && !args.iter().any(|a| a == "--mangoapp") {
            args.push("--mangoapp".to_string());
        }
    }
    if opts.hdr && !args.iter().any(|a| a == "--hdr-enabled") {
        args.push("--hdr-enabled".to_string());
    }
    if opts.vrr && !args.iter().any(|a| a == "--adaptive-sync") {
        args.push("--adaptive-sync".to_string());
    }
    if let Some(hz) = opts.refresh_hz.filter(|hz| (24..=500).contains(hz))
        && !args
            .iter()
            .any(|a| a == "-r" || a == "--nested-refresh" || a.starts_with("--nested-refresh="))
    {
        args.push("-r".to_string());
        args.push(hz.to_string());
    }
    if let Some(output) = opts
        .preferred_output
        .map(str::trim)
        .filter(|s| valid_output_connector(s))
        && !args
            .iter()
            .any(|a| a == "-O" || a == "--prefer-output" || a.starts_with("--prefer-output="))
    {
        args.push("-O".to_string());
        args.push(output.to_string());
    }
    if let Some(adapter) = opts.vulkan_adapter.map(str::trim).filter(|s| !s.is_empty())
        && !args.iter().any(|a| a == "--prefer-vk-device")
    {
        args.push("--prefer-vk-device".to_string());
        args.push(adapter.to_string());
    }
    args
}

/// Whether `IRORI_GAMESCOPE_INTEGRATION` opts into `gamescope -e` integration mode.
pub fn gamescope_integration_enabled(env: &BTreeMap<String, String>) -> bool {
    env_bool(env, "IRORI_GAMESCOPE_INTEGRATION")
}

/// Probe `gamescope --help` for `--hide-cursor-delay` support.
pub fn probe_gamescope_hide_cursor_delay(gamescope_bin: &Path) -> bool {
    std::process::Command::new(gamescope_bin)
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .is_some_and(|out| {
            String::from_utf8_lossy(&out.stdout).contains("--hide-cursor-delay")
                || String::from_utf8_lossy(&out.stderr).contains("--hide-cursor-delay")
        })
}

/// Extra environment variables injected for `compositor`.
pub fn compositor_env(compositor: Compositor) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("XDG_SESSION_TYPE".into(), "wayland".into());
    env.insert(
        "XDG_CURRENT_DESKTOP".into(),
        compositor.xdg_current_desktop().into(),
    );
    if compositor == Compositor::Kwin {
        env.insert("PLASMA_INTEGRATION_USE_PORTAL".into(), "1".into());
    }
    env
}

/// Whether `IRORI_POWER_BUTTON` requests suspend on short power-button press.
pub fn suspend_on_power_key(env: &BTreeMap<String, String>) -> bool {
    env.get("IRORI_POWER_BUTTON")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("suspend"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_compositors_in_priority_order_and_honors_override() {
        let all = |bin: &str| Some(PathBuf::from(format!("/usr/bin/{bin}")));
        assert_eq!(resolve_compositor(None, all).unwrap().0, Compositor::Kwin);

        let sway_and_gs = |bin: &str| {
            matches!(bin, "sway" | "gamescope").then(|| PathBuf::from(format!("/usr/bin/{bin}")))
        };
        assert_eq!(
            resolve_compositor(None, sway_and_gs).unwrap().0,
            Compositor::Sway
        );
        assert_eq!(
            resolve_compositor(Some("gamescope"), sway_and_gs)
                .unwrap()
                .0,
            Compositor::Gamescope
        );

        let only_gs = |bin: &str| (bin == "gamescope").then(|| PathBuf::from("/usr/bin/gamescope"));
        assert_eq!(
            resolve_compositor(None, only_gs).unwrap().0,
            Compositor::Gamescope
        );

        assert!(resolve_compositor(None, |_| None).is_err());
        assert!(resolve_compositor(Some("labwc"), all).is_err());
        assert!(resolve_compositor(Some("kwin"), sway_and_gs).is_err());
    }

    #[test]
    fn generates_sway_config_with_media_keys_and_optional_power_suspend() {
        let normal = sway_config(Path::new("/usr/bin/irori-session"), false, None);
        assert!(normal.contains("xwayland enable"));
        assert!(normal.contains("seat * hide_cursor 3000"));
        assert!(normal.contains("seat * hide_cursor when-typing enable"));
        assert!(normal.contains("XF86AudioRaiseVolume"));
        assert!(normal.contains("XF86AudioMute"));
        assert!(!normal.contains("XF86PowerOff"));
        assert!(!normal.contains("workspace 1 output"));
        assert!(normal.contains("swaymsg exit"));

        let handheld = sway_config(Path::new("/usr/bin/irori-session"), true, Some("DP-1"));
        assert!(handheld.contains("bindsym --locked XF86PowerOff exec systemctl suspend"));
        assert!(handheld.contains("workspace 1 output DP-1"));
        assert!(handheld.contains("focus output DP-1"));

        let invalid = sway_config(
            Path::new("/usr/bin/irori-session"),
            false,
            Some("DP-1\nexec evil"),
        );
        assert!(!invalid.contains("workspace 1 output"));
    }

    #[test]
    fn builds_gamescope_args_with_cursor_hide_probe_and_vulkan_adapter() {
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions {
                supports_hide_cursor_delay: true,
                ..Default::default()
            }),
            vec!["-f", "--hide-cursor-delay", "3000"]
        );
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions::default()),
            vec!["-f"]
        );
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions {
                user_args: Some("-W 1920 -H 1080 -f"),
                vulkan_adapter: Some("1002:744c"),
                preferred_output: Some("HDMI-A-1"),
                supports_hide_cursor_delay: true,
                ..Default::default()
            }),
            vec![
                "-W",
                "1920",
                "-H",
                "1080",
                "-f",
                "-O",
                "HDMI-A-1",
                "--prefer-vk-device",
                "1002:744c"
            ]
        );
        // Does not duplicate -O/--prefer-output or --prefer-vk-device if user already set them.
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions {
                user_args: Some("-f -O DP-2 --prefer-vk-device 8086:1234"),
                vulkan_adapter: Some("1002:744c"),
                preferred_output: Some("HDMI-A-1"),
                supports_hide_cursor_delay: true,
                ..Default::default()
            }),
            vec!["-f", "-O", "DP-2", "--prefer-vk-device", "8086:1234"]
        );
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions {
                user_args: Some("-f --prefer-output=DP-3"),
                preferred_output: Some("DP-1"),
                supports_hide_cursor_delay: true,
                ..Default::default()
            }),
            vec!["-f", "--prefer-output=DP-3"]
        );
    }

    #[test]
    fn gamescope_integration_mode_adds_steam_flag_and_optional_mangoapp_without_duplicates() {
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions {
                integration_mode: true,
                has_mangoapp: true,
                ..Default::default()
            }),
            vec!["-f", "-e", "--mangoapp"]
        );
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions {
                integration_mode: true,
                has_mangoapp: false,
                ..Default::default()
            }),
            vec!["-f", "-e"]
        );
        assert_eq!(
            gamescope_args(GamescopeLaunchOptions {
                user_args: Some("-f --steam --mangoapp"),
                integration_mode: true,
                has_mangoapp: true,
                ..Default::default()
            }),
            vec!["-f", "--steam", "--mangoapp"]
        );

        let mut env = BTreeMap::new();
        assert!(!gamescope_integration_enabled(&env));
        env.insert("IRORI_GAMESCOPE_INTEGRATION".into(), "1".into());
        assert!(gamescope_integration_enabled(&env));
        env.insert("IRORI_GAMESCOPE_INTEGRATION".into(), "0".into());
        assert!(!gamescope_integration_enabled(&env));
    }

    #[test]
    fn kwin_and_gamescope_env_export_expected_desktop_names() {
        let env = compositor_env(Compositor::Kwin);
        assert_eq!(
            env.get("XDG_CURRENT_DESKTOP").map(String::as_str),
            Some("Irori:KDE")
        );
        assert_eq!(
            env.get("PLASMA_INTEGRATION_USE_PORTAL").map(String::as_str),
            Some("1")
        );
        let gs_env = compositor_env(Compositor::Gamescope);
        assert_eq!(
            gs_env.get("XDG_CURRENT_DESKTOP").map(String::as_str),
            Some("Irori:gamescope")
        );
    }

    #[test]
    fn custom_gamescope_bin_and_hdr_vrr_refresh_flags() {
        let lookup = |bin: &str| {
            (bin == "/opt/anatase/bin/gamescope")
                .then(|| PathBuf::from("/opt/anatase/bin/gamescope"))
        };
        assert_eq!(
            resolve_compositor_with_gamescope_bin(
                Some("gamescope"),
                Some("/opt/anatase/bin/gamescope"),
                lookup
            )
            .unwrap(),
            (
                Compositor::Gamescope,
                PathBuf::from("/opt/anatase/bin/gamescope")
            )
        );
        assert!(
            resolve_compositor_with_gamescope_bin(
                Some("gamescope"),
                Some("/missing/gamescope"),
                lookup
            )
            .is_err()
        );
        assert!(
            resolve_compositor_with_gamescope_bin(Some("gamescope"), Some("-bad"), lookup).is_err()
        );

        let mut env = BTreeMap::new();
        env.insert("IRORI_GAMESCOPE_HDR".into(), "1".into());
        env.insert("IRORI_GAMESCOPE_VRR".into(), "true".into());
        env.insert("IRORI_GAMESCOPE_REFRESH".into(), "90".into());
        let opts = gamescope_launch_options(&env, false, false);
        assert_eq!(
            gamescope_args(opts),
            vec!["-f", "--hdr-enabled", "--adaptive-sync", "-r", "90"]
        );

        // User args already specifying -r / --hdr-enabled are not duplicated.
        env.insert(
            "IRORI_GAMESCOPE_ARGS".into(),
            "-f --hdr-enabled -r 120".into(),
        );
        let opts = gamescope_launch_options(&env, false, false);
        assert_eq!(
            gamescope_args(opts),
            vec!["-f", "--hdr-enabled", "-r", "120", "--adaptive-sync"]
        );
    }
}
