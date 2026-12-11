//! The displays in Settings › System info, and the hints the HDR and
//! gamescope settings take from them (`irori_services::displays`).

use gpui_kit::SharedString;
use irori_services::displays::{Display, DisplayMode, DisplayReport, HdrSummary, refresh_texts};
use irori_ui::i18n::{t, t_args};

/// Sizes listed per display before "and N more" in plain-row summaries.
#[cfg(test)]
const SIZES_SHOWN: usize = 6;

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

/// The System info rows of every display: what it is and runs at, then the
/// modes it offers.
#[cfg(test)]
pub(crate) fn rows(report: &DisplayReport) -> Vec<(SharedString, SharedString)> {
    if report.displays.is_empty() {
        return vec![(t("settings.display.label"), t("settings.display.none"))];
    }
    let several = report.displays.len() > 1;
    let mut rows = Vec::new();
    for (i, d) in report.displays.iter().enumerate() {
        let number = (i + 1).to_string();
        let (label, modes_label) = if several {
            (
                t_args("settings.display.numbered", &[("number", &number)]),
                t_args("settings.display.modes_numbered", &[("number", &number)]),
            )
        } else {
            (t("settings.display.label"), t("settings.display.modes"))
        };
        rows.push((label, summary(d)));
        let modes = if !report.lists_modes {
            Some(t("settings.display.modes_unlisted"))
        } else if d.modes.is_empty() {
            None
        } else {
            Some(sizes(d))
        };
        if let Some(modes) = modes {
            rows.push((modes_label, modes));
        }
    }
    rows
}

/// `M32QC (HDMI-A-2) · main · 2560 × 1440 at 144 Hz · HDR on · VRR on`.
#[cfg(test)]
fn summary(d: &Display) -> SharedString {
    let mut parts: Vec<SharedString> = Vec::new();
    let mut title = d.label();
    if d.name.is_some() && !d.connector.is_empty() {
        title = format!("{title} ({})", d.connector);
    }
    if !title.is_empty() {
        parts.push(title.into());
    }
    if d.primary {
        parts.push(t("settings.display.main"));
    }
    if !d.enabled {
        parts.push(t("settings.display.off"));
    } else {
        parts.push(match &d.current {
            Some(m) => mode_text(m),
            None => t("settings.display.mode_unknown"),
        });
    }
    let hdr = match (d.hdr_on, d.hdr_capable) {
        (Some(true), _) => Some("settings.display.hdr_on"),
        (_, Some(false)) => Some("settings.display.hdr_unsupported"),
        (Some(false), _) => Some("settings.display.hdr_off"),
        (None, Some(true)) => Some("settings.display.hdr_supported"),
        (None, None) => None,
    };
    if let Some(key) = hdr.filter(|_| d.enabled) {
        parts.push(t(key));
    }
    if let Some((key, args)) = vrr(d).filter(|_| d.enabled) {
        let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
        parts.push(t_args(key, &args));
    }
    parts.join(" · ").into()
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

/// The sizes a display offers with their refresh rates, the largest first.
#[cfg(test)]
fn sizes(d: &Display) -> SharedString {
    let all = d.sizes();
    let mut shown: Vec<String> = all
        .iter()
        .take(SIZES_SHOWN)
        .map(|((w, h), rates)| {
            let (w, h) = (w.to_string(), h.to_string());
            let hz = refresh_texts(rates);
            if hz.is_empty() {
                t_args(
                    "settings.display.mode_size",
                    &[("width", &w), ("height", &h)],
                )
            } else {
                t_args(
                    "settings.display.mode_rates",
                    &[("width", &w), ("height", &h), ("rates", &hz.join(", "))],
                )
            }
            .to_string()
        })
        .collect();
    let more = all.len().saturating_sub(SIZES_SHOWN);
    if more > 0 {
        let key = if more == 1 {
            "settings.display.more_one"
        } else {
            "settings.display.more_other"
        };
        shown.push(t_args(key, &[("count", &more.to_string())]).to_string());
    }
    shown.join(", ").into()
}

/// What a settings field says about the displays, as a translation key and
/// its arguments; `None` when there's nothing useful to say.
pub(crate) fn hint(
    path: &str,
    report: &DisplayReport,
) -> Option<(&'static str, Vec<(&'static str, String)>)> {
    match path {
        "enableHDR" | "gamescope.additionalOptions" => match report.hdr() {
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
mod tests {
    use super::*;

    fn display(name: &str) -> Display {
        Display {
            connector: "DP-1".into(),
            name: Some(name.into()),
            enabled: true,
            primary: true,
            current: Some(DisplayMode {
                width: 2560,
                height: 1440,
                refresh_mhz: Some(164_958),
            }),
            ..Default::default()
        }
    }

    fn report(displays: Vec<Display>) -> DisplayReport {
        DisplayReport {
            displays,
            source: "test".into(),
            lists_modes: true,
        }
    }

    #[test]
    fn hdr_hints_follow_the_displays() {
        let mut d = display("M32QC");
        d.hdr_on = Some(true);
        let (key, args) = hint("enableHDR", &report(vec![d.clone()])).unwrap();
        assert_eq!(key, "settings.display.hint_hdr_on");
        assert_eq!(args, [("display", "M32QC".to_string())]);

        d.hdr_on = Some(false);
        d.hdr_capable = Some(true);
        assert_eq!(
            hint("gamescope.additionalOptions", &report(vec![d.clone()]))
                .unwrap()
                .0,
            "settings.display.hint_hdr_off"
        );
        d.hdr_on = None;
        assert_eq!(
            hint("enableHDR", &report(vec![d.clone()])).unwrap().0,
            "settings.display.hint_hdr_capable"
        );
        d.hdr_capable = Some(false);
        assert_eq!(
            hint("enableHDR", &report(vec![d.clone()])).unwrap().0,
            "settings.display.hint_hdr_unsupported"
        );
        // Unknown says nothing rather than guess.
        d.hdr_capable = None;
        assert!(hint("enableHDR", &report(vec![d])).is_none());
        assert!(hint("enableHDR", &report(vec![])).is_none());
    }

    #[test]
    fn vrr_follows_what_is_known() {
        let mut d = display("M32QC");
        assert!(vrr(&d).is_none());
        d.vrr_capable = Some(true);
        assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_supported");
        d.vrr_range = Some((48, 144));
        let (key, args) = vrr(&d).unwrap();
        assert_eq!(key, "settings.display.vrr_range");
        assert_eq!(args[1], ("max", "144".to_string()));
        d.vrr_on = Some(false);
        assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_off");
        d.vrr_on = Some(true);
        assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_on");
        d.vrr_on = None;
        d.vrr_capable = Some(false);
        assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_unsupported");
    }

    #[test]
    fn gamescope_hints_name_the_main_display() {
        let (key, args) = hint("gamescope.upscaleWidth", &report(vec![display("M32QC")])).unwrap();
        assert_eq!(key, "settings.display.hint_mode");
        assert_eq!(args[0], ("display", "M32QC".to_string()));
        assert!(hint("gamescope.fpsLimiter", &report(vec![display("M32QC")])).is_some());
        let mut unknown = display("M32QC");
        unknown.current = None;
        assert!(hint("gamescope.upscaleWidth", &report(vec![unknown])).is_none());
        assert!(hint("wineVersion", &report(vec![display("M32QC")])).is_none());
    }
}
