//! Linux's displays: the kernel's connectors, then the compositor's tool.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::host;
use irori_core_io::process::probe_with_timeout as run_with_timeout;

use super::{Display, DisplayMode, DisplayModeApply, DisplayReport, merge, parse};

/// How long a tool may take; a hung compositor mustn't hold the page.
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) async fn probe() -> DisplayReport {
    let kernel = irori_core::task::spawn_blocking(|| connectors(Path::new("/sys/class/drm")))
        .await
        .unwrap_or_default();
    let (source, tool, kernel_names) = match compositor().await {
        Some((source, displays, kernel_names)) => (source, displays, kernel_names),
        None => ("sysfs", Vec::new(), true),
    };
    DisplayReport::new(source, merge(tool, kernel, kernel_names), true)
}

/// The compositor's own answer: which tool gave it, the displays, and
/// whether it names connectors the kernel's way.
async fn compositor() -> Option<(&'static str, Vec<Display>, bool)> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let desktop = var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_uppercase();
    let wayland =
        var("WAYLAND_DISPLAY").is_some() || var("XDG_SESSION_TYPE").is_some_and(|t| t == "wayland");
    if desktop.split(':').any(|d| d == "KDE")
        && let Some(text) = run("kscreen-doctor", &["-j"]).await
        && let Some(displays) = parse::kscreen(&text)
    {
        return Some(("kscreen-doctor", displays, true));
    }
    if var("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && let Some(text) = run("hyprctl", &["-j", "monitors", "all"]).await
        && let Some(displays) = parse::hyprctl(&text)
    {
        return Some(("hyprctl", displays, true));
    }
    if wayland {
        // Only wlroots compositors answer; GNOME's and KDE's refuse.
        if let Some(text) = run("wlr-randr", &["--json"]).await
            && let Some(displays) = parse::wlr_randr(&text)
        {
            return Some(("wlr-randr", displays, true));
        }
        return None;
    }
    // On X11 only: under Wayland, xrandr sees Xwayland's outputs.
    if var("DISPLAY").is_some()
        && let Some(text) = run("xrandr", &["--query", "--props"]).await
    {
        let displays = parse::xrandr(&text);
        if !displays.is_empty() {
            return Some(("xrandr", displays, false));
        }
    }
    None
}

/// Linux compositor backend capable of switching resolution and refresh rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinuxModeBackend {
    Kde,
    Hyprland,
    WlrRandr,
    Sway,
    X11,
}

/// Format refresh rate for compositor CLI flags (whole integer when within
/// 0.06 Hz, otherwise two decimal places).
fn mode_hz_arg(mode: DisplayMode) -> Option<String> {
    mode.refresh_text()
}

/// Detect which writable Linux mode-switching backend applies to the given
/// environment variables (`None` on GNOME Wayland or `gamescope`).
pub(crate) fn detect_mode_backend_from(
    desktop: Option<&str>,
    wayland: bool,
    x11_display: bool,
    hyprland: bool,
    sway: bool,
    in_gamescope: bool,
) -> Option<LinuxModeBackend> {
    if in_gamescope {
        return None;
    }
    let upper = desktop.unwrap_or_default().to_uppercase();
    if upper.split(':').any(|d| d == "KDE") {
        return Some(LinuxModeBackend::Kde);
    }
    if hyprland {
        return Some(LinuxModeBackend::Hyprland);
    }
    if sway {
        return Some(LinuxModeBackend::Sway);
    }
    if wayland {
        // GNOME Wayland does not expose wlr-output-management; disable rather
        // than presenting a broken button.
        if upper.split(':').any(|d| d == "GNOME") {
            return None;
        }
        return Some(LinuxModeBackend::WlrRandr);
    }
    if x11_display {
        return Some(LinuxModeBackend::X11);
    }
    None
}

fn current_mode_backend() -> Option<LinuxModeBackend> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let desktop = var("XDG_CURRENT_DESKTOP");
    let wayland =
        var("WAYLAND_DISPLAY").is_some() || var("XDG_SESSION_TYPE").is_some_and(|t| t == "wayland");
    detect_mode_backend_from(
        desktop.as_deref(),
        wayland,
        var("DISPLAY").is_some(),
        var("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
        var("SWAYSOCK").is_some(),
        irori_core::platform::in_gamescope_session(),
    )
}

pub(super) fn supports_mode_switch() -> bool {
    current_mode_backend().is_some()
}

/// Build `(program, args)` for applying `mode` to `connector` under `backend`.
/// Validates `connector` strictly so shell/CLI metacharacters are rejected.
pub(crate) fn build_linux_mode_command(
    backend: LinuxModeBackend,
    connector: &str,
    mode: DisplayMode,
) -> Result<(&'static str, Vec<String>)> {
    ensure!(
        irori_core_io::session_config::is_valid_output_name(connector),
        "invalid display connector identifier: '{connector}'"
    );
    ensure!(
        mode.width > 0 && mode.height > 0,
        "invalid display mode dimensions"
    );
    let w = mode.width;
    let h = mode.height;
    let hz = mode_hz_arg(mode);
    match backend {
        LinuxModeBackend::Kde => {
            let spec = match hz {
                Some(rate) => format!("output.{connector}.mode.{w}x{h}@{rate}"),
                None => format!("output.{connector}.mode.{w}x{h}"),
            };
            Ok(("kscreen-doctor", vec![spec]))
        }
        LinuxModeBackend::Hyprland => {
            let spec = match hz {
                Some(rate) => format!("{connector},{w}x{h}@{rate},auto,auto"),
                None => format!("{connector},{w}x{h},auto,auto"),
            };
            Ok(("hyprctl", vec!["keyword".into(), "monitor".into(), spec]))
        }
        LinuxModeBackend::WlrRandr => {
            let spec = match hz {
                Some(rate) => format!("{w}x{h}@{rate}Hz"),
                None => format!("{w}x{h}"),
            };
            Ok((
                "wlr-randr",
                vec!["--output".into(), connector.into(), "--mode".into(), spec],
            ))
        }
        LinuxModeBackend::Sway => {
            let spec = match hz {
                Some(rate) => format!("{w}x{h}@{rate}Hz"),
                None => format!("{w}x{h}"),
            };
            Ok((
                "swaymsg",
                vec!["output".into(), connector.into(), "mode".into(), spec],
            ))
        }
        LinuxModeBackend::X11 => {
            let mut args = vec![
                "--output".into(),
                connector.into(),
                "--mode".into(),
                format!("{w}x{h}"),
            ];
            if let Some(rate) = hz {
                args.push("--rate".into());
                args.push(rate);
            }
            Ok(("xrandr", args))
        }
    }
}

async fn run_mode_backend(
    backend: LinuxModeBackend,
    connector: &str,
    mode: DisplayMode,
) -> Result<()> {
    // On Sway, try wlr-randr first and fall back to swaymsg if unavailable.
    let candidates: &[LinuxModeBackend] = match backend {
        LinuxModeBackend::Sway => &[LinuxModeBackend::WlrRandr, LinuxModeBackend::Sway],
        other => std::slice::from_ref(match other {
            LinuxModeBackend::Kde => &LinuxModeBackend::Kde,
            LinuxModeBackend::Hyprland => &LinuxModeBackend::Hyprland,
            LinuxModeBackend::WlrRandr => &LinuxModeBackend::WlrRandr,
            LinuxModeBackend::X11 => &LinuxModeBackend::X11,
            LinuxModeBackend::Sway => &LinuxModeBackend::Sway,
        }),
    };
    let mut last_err = None;
    for &candidate in candidates {
        let (program, args) = build_linux_mode_command(candidate, connector, mode)?;
        let Some(path) = host::find_program(program).await else {
            last_err = Some(anyhow::anyhow!("{program} is not installed"));
            continue;
        };
        let spec = host::command(CommandSpec::new(path).args(args));
        let Some(out) = run_with_timeout(&spec, TOOL_TIMEOUT).await else {
            last_err = Some(anyhow::anyhow!("{program} timed out"));
            continue;
        };
        if out.success() {
            return Ok(());
        }
        last_err = Some(anyhow::anyhow!("{program}: {}", out.error_summary()));
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no display mode tool available")))
}

pub(super) async fn apply_mode(connector: &str, mode: DisplayMode) -> Result<DisplayModeApply> {
    let Some(backend) = current_mode_backend() else {
        bail!("Display mode switching is not supported on this compositor");
    };
    let report = probe().await;
    let previous = report
        .displays
        .iter()
        .find(|d| d.connector == connector)
        .and_then(|d| d.current)
        .context("Could not determine the current display mode for revert")?;
    run_mode_backend(backend, connector, mode).await?;
    Ok(DisplayModeApply {
        connector: connector.to_owned(),
        previous,
        applied: mode,
        persist_required: false,
    })
}

pub(super) async fn revert_mode(connector: &str, previous: DisplayMode) -> Result<()> {
    let Some(backend) = current_mode_backend() else {
        bail!("Display mode switching is not supported on this compositor");
    };
    run_mode_backend(backend, connector, previous).await
}

/// A tool's output, run on the host inside Irori's Flatpak.
async fn run(program: &str, args: &[&str]) -> Option<String> {
    let path = host::find_program(program).await?;
    let spec = host::command(CommandSpec::new(path).args(args.iter().copied()));
    let out = run_with_timeout(&spec, TOOL_TIMEOUT).await?;
    if !out.success() {
        tracing::debug!("{program}: {}", out.error_summary());
        return None;
    }
    Some(out.stdout)
}

/// The connected connectors under a `/sys/class/drm`-like folder
/// (`card1-DP-1`): their modes, and the EDID's name and HDR support.
pub(super) fn connectors(drm: &Path) -> Vec<Display> {
    let Ok(entries) = std::fs::read_dir(drm) else {
        return Vec::new();
    };
    let mut found: Vec<(String, Display)> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let (card, connector) = file.split_once('-')?;
            card.strip_prefix("card")?.parse::<u32>().ok()?;
            let dir = e.path();
            let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
            if read("status")?.trim() != "connected" {
                return None;
            }
            let edid = std::fs::read(dir.join("edid"))
                .ok()
                .and_then(|b| parse::edid(&b));
            let name = edid
                .as_ref()
                .and_then(|e| e.name.clone().or_else(|| e.manufacturer.clone()));
            Some((
                file.clone(),
                Display {
                    connector: connector.to_string(),
                    name,
                    primary: false,
                    enabled: read("enabled").is_none_or(|v| v.trim() != "disabled"),
                    current: None,
                    modes: read("modes")
                        .map(|m| parse::sysfs_modes(&m))
                        .unwrap_or_default(),
                    hdr_on: None,
                    hdr_capable: edid.as_ref().map(|e| e.hdr),
                    vrr_on: None,
                    vrr_capable: edid.as_ref().and_then(parse::Edid::vrr),
                    vrr_range: edid.and_then(|e| e.refresh_range),
                },
            ))
        })
        .collect();
    irori_core::util::sort_by(&mut found, |a, b| a.0.cmp(&b.0));
    found.into_iter().map(|(_, d)| d).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_connectors() {
        let dir = tempfile::tempdir().unwrap();
        let drm = dir.path();
        let add = |name: &str, status: &str, enabled: &str, modes: &str| {
            let d = drm.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("status"), format!("{status}\n")).unwrap();
            std::fs::write(d.join("enabled"), format!("{enabled}\n")).unwrap();
            std::fs::write(d.join("modes"), modes).unwrap();
        };
        add(
            "card1-DP-1",
            "connected",
            "enabled",
            "2560x1440\n1920x1080\n",
        );
        add("card1-HDMI-A-1", "disconnected", "disabled", "");
        add("card0-eDP-1", "connected", "disabled", "1920x1200\n");
        std::fs::create_dir_all(drm.join("card1")).unwrap();
        std::fs::create_dir_all(drm.join("renderD128")).unwrap();
        let mut edid = vec![0u8; 128];
        edid[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        std::fs::write(drm.join("card1-DP-1/edid"), &edid).unwrap();

        let found = connectors(drm);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].connector, "eDP-1");
        assert!(!found[0].enabled);
        assert_eq!(found[0].hdr_capable, None, "no EDID");
        assert_eq!(found[1].connector, "DP-1");
        assert!(found[1].enabled);
        assert_eq!(found[1].modes.len(), 2);
        assert_eq!(found[1].hdr_capable, Some(false));
        assert!(connectors(&drm.join("missing")).is_empty());
    }

    #[test]
    fn builds_mode_switch_commands_for_every_supported_compositor() {
        let mode_4k120 = DisplayMode {
            width: 3840,
            height: 2160,
            refresh_mhz: Some(119_980),
        };
        let mode_5994 = DisplayMode {
            width: 1920,
            height: 1080,
            refresh_mhz: Some(59_940),
        };
        assert_eq!(
            build_linux_mode_command(LinuxModeBackend::Kde, "HDMI-A-1", mode_4k120).unwrap(),
            (
                "kscreen-doctor",
                vec!["output.HDMI-A-1.mode.3840x2160@120".into()]
            )
        );
        assert_eq!(
            build_linux_mode_command(LinuxModeBackend::Hyprland, "DP-1", mode_5994).unwrap(),
            (
                "hyprctl",
                vec![
                    "keyword".into(),
                    "monitor".into(),
                    "DP-1,1920x1080@59.94,auto,auto".into()
                ]
            )
        );
        assert_eq!(
            build_linux_mode_command(LinuxModeBackend::WlrRandr, "DP-2", mode_4k120).unwrap(),
            (
                "wlr-randr",
                vec![
                    "--output".into(),
                    "DP-2".into(),
                    "--mode".into(),
                    "3840x2160@120Hz".into()
                ]
            )
        );
        assert_eq!(
            build_linux_mode_command(LinuxModeBackend::Sway, "DP-2", mode_4k120).unwrap(),
            (
                "swaymsg",
                vec![
                    "output".into(),
                    "DP-2".into(),
                    "mode".into(),
                    "3840x2160@120Hz".into()
                ]
            )
        );
        assert_eq!(
            build_linux_mode_command(LinuxModeBackend::X11, "HDMI-0", mode_5994).unwrap(),
            (
                "xrandr",
                vec![
                    "--output".into(),
                    "HDMI-0".into(),
                    "--mode".into(),
                    "1920x1080".into(),
                    "--rate".into(),
                    "59.94".into()
                ]
            )
        );
        assert!(
            build_linux_mode_command(LinuxModeBackend::Kde, "DP-1; rm -rf /", mode_4k120).is_err()
        );
    }

    #[test]
    fn disables_mode_switching_on_gnome_wayland_and_gamescope() {
        assert_eq!(
            detect_mode_backend_from(Some("GNOME"), true, false, false, false, false),
            None
        );
        assert_eq!(
            detect_mode_backend_from(Some("Irori:gamescope"), true, true, false, false, true),
            None
        );
        assert_eq!(
            detect_mode_backend_from(Some("KDE"), true, false, false, false, false),
            Some(LinuxModeBackend::Kde)
        );
        assert_eq!(
            detect_mode_backend_from(Some("Hyprland"), true, false, true, false, false),
            Some(LinuxModeBackend::Hyprland)
        );
        assert_eq!(
            detect_mode_backend_from(Some("sway"), true, false, false, true, false),
            Some(LinuxModeBackend::Sway)
        );
        assert_eq!(
            detect_mode_backend_from(Some("XFCE"), false, true, false, false, false),
            Some(LinuxModeBackend::X11)
        );
    }
}
