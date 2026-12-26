//! The displays in Settings › System info, and the hints the HDR and
//! gamescope settings take from them (`irori_services::displays`).

use gpui_kit::SharedString;
use irori_services::displays::{Display, DisplayMode, DisplayReport, HdrSummary, refresh_texts};
use irori_ui::i18n::{t, t_args};

/// Visual emphasis of a display capability badge (HDR or VRR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CapabilityTone {
    Active,
    Capable,
    Muted,
}

/// `2560 × 1440 at 165 Hz`, or `2560 × 1440` without a rate.
pub(crate) fn mode_text(mode: &DisplayMode) -> SharedString {
    let (w, h) = (mode.width.to_string(), mode.height.to_string());
    match mode.refresh_text() {
        Some(hz) => t_args(
            "settings.display.mode_refresh",
            &[("width", &w), ("height", &h), ("refresh", &hz)],
        ),
        None => t_args(
            "settings.display.mode_size",
            &[("width", &w), ("height", &h)],
        ),
    }
}

/// Compact badge form: `3440 × 1440 · 180 Hz`, or `3440 × 1440` without a rate.
pub(crate) fn mode_compact(mode: &DisplayMode) -> SharedString {
    match mode.refresh_text() {
        Some(hz) => format!("{} × {} · {hz} Hz", mode.width, mode.height).into(),
        None => format!("{} × {}", mode.width, mode.height).into(),
    }
}

/// HDR badge label and semantic tone for an enabled display.
pub(crate) fn hdr_badge(d: &Display) -> Option<(SharedString, CapabilityTone)> {
    let (key, tone) = match (d.enabled, d.hdr_on, d.hdr_capable) {
        (true, Some(true), _) => ("settings.display.hdr_on", CapabilityTone::Active),
        (true, _, Some(false)) => ("settings.display.hdr_unsupported", CapabilityTone::Muted),
        (true, Some(false), _) => ("settings.display.hdr_off", CapabilityTone::Muted),
        (true, None, Some(true)) => ("settings.display.hdr_supported", CapabilityTone::Capable),
        _ => return None,
    };
    Some((t(key), tone))
}

/// VRR badge label and semantic tone for an enabled display.
pub(crate) fn vrr_badge(d: &Display) -> Option<(SharedString, CapabilityTone)> {
    let (key, args) = vrr(d).filter(|_| d.enabled)?;
    let tone = match (d.vrr_on, d.vrr_capable) {
        (Some(true), ..) => CapabilityTone::Active,
        (None, Some(true)) => CapabilityTone::Capable,
        _ => CapabilityTone::Muted,
    };
    let arg_refs: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
    Some((t_args(key, &arg_refs), tone))
}

/// Every resolution group offered by a display: `(size_label, hz_list, is_current)`.
pub(crate) fn mode_size_entries(d: &Display) -> Vec<(SharedString, SharedString, bool)> {
    let active = d.current.map(|m| (m.width, m.height));
    d.sizes()
        .into_iter()
        .map(|((w, h), rates)| {
            let hz = refresh_texts(&rates);
            let rates_text = if hz.is_empty() {
                SharedString::default()
            } else {
                format!("{} Hz", hz.join(", ")).into()
            };
            (
                format!("{w} × {h}").into(),
                rates_text,
                active == Some((w, h)),
            )
        })
        .collect()
}

/// What to say about variable refresh: its state when the system says,
/// else whether (and over which range) the display can; nothing when
/// neither is known.
fn vrr(d: &Display) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    match (d.vrr_on, d.vrr_capable, d.vrr_range) {
        (Some(true), ..) => Some(("settings.display.vrr_on", vec![])),
        (_, Some(false), _) => Some(("settings.display.vrr_unsupported", vec![])),
        (Some(false), ..) => Some(("settings.display.vrr_off", vec![])),
        (None, Some(true), Some((min, max))) => Some((
            "settings.display.vrr_range",
            vec![("min", min.to_string()), ("max", max.to_string())],
        )),
        (None, Some(true), None) => Some(("settings.display.vrr_supported", vec![])),
        (None, None, _) => None,
    }
}

/// What a settings field says about the displays, as a translation key and
/// its arguments; `None` when there's nothing useful to say.
pub(crate) fn hint(
    path: &str,
    report: &DisplayReport,
) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    match path {
        "enableHDR" | "gamescope.enableHdr" => match report.hdr() {
            HdrSummary::On(display) => {
                Some(("settings.display.hint_hdr_on", vec![("display", display)]))
            }
            HdrSummary::Capable { display, off: true } => {
                Some(("settings.display.hint_hdr_off", vec![("display", display)]))
            }
            HdrSummary::Capable {
                display,
                off: false,
            } => Some((
                "settings.display.hint_hdr_capable",
                vec![("display", display)],
            )),
            HdrSummary::Unsupported => Some(("settings.display.hint_hdr_unsupported", vec![])),
            HdrSummary::Unknown => None,
        },
        "gamescope.upscaleWidth"
        | "gamescope.upscaleHeight"
        | "gamescope.fpsLimiter"
        | "DXVKFpsCap" => {
            let main = report.main()?;
            let mode = main.current?;
            let display = main.label();
            (!display.is_empty()).then(|| {
                (
                    "settings.display.hint_mode",
                    vec![("display", display), ("mode", mode_text(&mode).to_string())],
                )
            })
        }
        _ => None,
    }
}

/// [`hint`] in the interface language.
pub(crate) fn hint_text(path: &str, report: &DisplayReport) -> Option<SharedString> {
    let (key, args) = hint(path, report)?;
    let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
    Some(t_args(key, &args))
}

#[cfg(test)]
#[path = "displays_tests.rs"]
mod tests;
