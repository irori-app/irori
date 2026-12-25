//! Wine/Proton HiDPI scaling via Windows Registry `LogPixels` (`user.reg` and
//! `system.reg`) plus an opt-in scale-factor helper for Chromium/Electron
//! Windows clients.
//!
//! `0` leaves the prefix untouched so legacy games and manual `winecfg`
//! setups see zero changes and zero extra Wine subprocesses.

use std::path::Path;

use anyhow::Result;
use irori_core::{AppSettings, GameSettings, OpContext, WineKind};

use crate::prefix::WineContext;

/// Windows' standard 100% DPI baseline (`LogPixels = 96`).
pub const BASELINE_WINE_DPI: u32 = 96;

/// Lowest non-zero DPI accepted (100% scale, matching `winecfg`).
pub const MIN_WINE_DPI: u32 = 96;

/// Highest non-zero DPI accepted (500% scale, matching `winecfg`).
pub const MAX_WINE_DPI: u32 = 480;

/// Standard 25%-increment DPI steps from 100% (`96`) to 250% (`240`).
pub const WINE_DPI_STEPS: &[u32] = &[96, 120, 144, 168, 192, 216, 240];

/// Chromium/Electron command-line flag overriding device scale factor.
pub const CHROMIUM_SCALE_FACTOR_FLAG: &str = "--force-device-scale-factor";

const USER_DESKTOP_SECTION: &str = r"[Control Panel\\Desktop";
const SYSTEM_FONTS_SECTION: &str =
    r"[System\\CurrentControlSet\\Hardware Profiles\\Current\\Software\\Fonts";

/// Normalize a configured Wine DPI setting: `0` means untouched prefix default
/// (`None`), while any non-zero value is clamped to `MIN_WINE_DPI..=MAX_WINE_DPI`.
pub fn normalize_dpi(dpi: u32) -> Option<u32> {
    (dpi != 0).then(|| dpi.clamp(MIN_WINE_DPI, MAX_WINE_DPI))
}

/// Convert a configured Wine DPI into a fractional scale factor relative to
/// Windows' 96 DPI baseline (`144` -> `Some(1.5)`, `192` -> `Some(2.0)`).
/// Returns `None` when `dpi == 0`.
pub fn scale_factor_for_dpi(dpi: u32) -> Option<f64> {
    normalize_dpi(dpi).map(|target| f64::from(target) / f64::from(BASELINE_WINE_DPI))
}

/// Build `--force-device-scale-factor=<scale>` for Chromium/Electron Windows
/// clients when scaling is active (`dpi > 0`). Returns `None` for `dpi == 0`.
pub fn chromium_scale_factor_arg(dpi: u32) -> Option<String> {
    let factor = scale_factor_for_dpi(dpi)?;
    let formatted = format!("{factor:.2}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{CHROMIUM_SCALE_FACTOR_FLAG}={trimmed}"))
}

/// Whether `args` already contains `--force-device-scale-factor` (either as
/// `--force-device-scale-factor=<value>` or as a standalone flag token).
fn has_chromium_scale_factor_arg(args: &[String]) -> bool {
    args.iter().any(|arg| {
        let (flag, _) = arg.split_once('=').unwrap_or((arg.as_str(), ""));
        flag.eq_ignore_ascii_case(CHROMIUM_SCALE_FACTOR_FLAG)
    })
}

/// Append `--force-device-scale-factor=<dpi/96>` to `args` when `dpi > 0` and
/// no scale-factor flag is already present.
///
/// Only invoke this for known Chromium/Electron Windows clients (such as
/// TapTap or CEF-based launchers); never inject unknown flags into arbitrary
/// Windows games. Returns `true` when the flag was appended.
pub fn append_chromium_scale_factor_arg(args: &mut Vec<String>, dpi: u32) -> bool {
    let Some(flag) = chromium_scale_factor_arg(dpi) else {
        return false;
    };
    if has_chromium_scale_factor_arg(args) {
        return false;
    }
    args.push(flag);
    true
}

fn is_system_fonts_section(head: &str) -> bool {
    if head.eq_ignore_ascii_case(SYSTEM_FONTS_SECTION) {
        return true;
    }
    const PREFIX: &str = r"[System\\ControlSet";
    const SUFFIX: &str = r"\\Hardware Profiles\\Current\\Software\\Fonts";
    let Some(prefix_slice) = head.get(..PREFIX.len()) else {
        return false;
    };
    if !prefix_slice.eq_ignore_ascii_case(PREFIX) {
        return false;
    }
    let Some(rest) = head.get(PREFIX.len()..) else {
        return false;
    };
    let Some(split) = rest.len().checked_sub(SUFFIX.len()) else {
        return false;
    };
    let Some((digits, suffix_slice)) = rest.split_at_checked(split) else {
        return false;
    };
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && suffix_slice.eq_ignore_ascii_case(SUFFIX)
}

fn section_log_pixels(reg_text: &str, matches_section: impl Fn(&str) -> bool) -> Option<u32> {
    let mut in_section = false;
    let mut found = None;
    for raw_line in reg_text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            in_section = line.split(']').next().is_some_and(&matches_section);
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("\"LogPixels\"")
            && let Some((kind, hex)) = value.trim().split_once(':')
            && kind.eq_ignore_ascii_case("dword")
            && let Ok(parsed) = u32::from_str_radix(hex.trim(), 16)
        {
            found = Some(parsed);
        }
    }
    found
}

/// Read `"LogPixels"=dword:<hex>` from `[Control Panel\\Desktop]` in `user.reg`.
pub fn user_log_pixels_in(user_reg: &str) -> Option<u32> {
    section_log_pixels(user_reg, |head| {
        head.eq_ignore_ascii_case(USER_DESKTOP_SECTION)
    })
}

/// Read `"LogPixels"=dword:<hex>` from the `Fonts` key of `system.reg`,
/// matching both `ControlSetNNN` (which Wine writes on disk when resolving the
/// `CurrentControlSet` registry symlink) and `CurrentControlSet`.
pub fn system_log_pixels_in(system_reg: &str) -> Option<u32> {
    section_log_pixels(system_reg, is_system_fonts_section)
}

async fn read_reg_lossy(path: &Path) -> Option<String> {
    let bytes = tokio::fs::read(path).await.ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Build a `REGEDIT4` document setting `LogPixels` in both `HKCU` and `HKLM`
/// so Wine, Proton, and `winecfg` observe the same DPI in a single import.
pub fn dpi_reg_document(dpi: u32) -> String {
    let target = dpi.clamp(MIN_WINE_DPI, MAX_WINE_DPI);
    format!(
        "REGEDIT4\n\n\
         [HKEY_CURRENT_USER\\Control Panel\\Desktop]\n\
         \"LogPixels\"=dword:{target:08x}\n\n\
         [HKEY_LOCAL_MACHINE\\System\\CurrentControlSet\\Hardware Profiles\\Current\\Software\\Fonts]\n\
         \"LogPixels\"=dword:{target:08x}\n"
    )
}

/// Apply `dpi` to the prefix's `user.reg` and `system.reg` via `regedit /S`
/// when `dpi > 0` and either registry file does not already match.
///
/// Idempotent: returns `Ok(())` with zero Wine subprocess spawns when `dpi == 0`,
/// on CrossOver bottles, or when both registry files already record the target
/// `LogPixels` DWORD.
pub async fn apply_wine_dpi(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    dpi: u32,
    ctx: &OpContext,
) -> Result<()> {
    let Some(target) = normalize_dpi(dpi) else {
        return Ok(());
    };
    if wc.wine.kind == WineKind::Crossover {
        return Ok(());
    }
    let pfx = wc.wine_prefix_dir();
    let user_current = read_reg_lossy(&pfx.join("user.reg"))
        .await
        .and_then(|text| user_log_pixels_in(&text));
    let system_current = read_reg_lossy(&pfx.join("system.reg"))
        .await
        .and_then(|text| system_log_pixels_in(&text));
    if user_current == Some(target) && system_current == Some(target) {
        return Ok(());
    }
    let doc = dpi_reg_document(target);
    Box::pin(crate::tools::import_reg(app, settings, wc, &doc, ctx)).await?;
    tracing::info!("Applied Wine DPI {} in {}", target, pfx.display());
    Ok(())
}

/// Best-effort Linux Wine DPI application for launch and prefix-op call sites:
/// no-ops off Linux or when `wine_dpi == 0`, surfaces cancellation, and logs
/// other failures through `crate::note` without blocking the launch.
pub(crate) async fn apply_wine_dpi_best_effort(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    ctx: &OpContext,
) -> Result<()> {
    if !cfg!(target_os = "linux") || settings.wine_dpi == 0 {
        return Ok(());
    }
    if let Err(e) = apply_wine_dpi(app, settings, wc, settings.wine_dpi, ctx).await {
        if crate::is_cancelled(&e) {
            return Err(e);
        }
        crate::note(ctx, &format!("Could not set Wine DPI: {e:#}"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "dpi_tests.rs"]
mod tests;
