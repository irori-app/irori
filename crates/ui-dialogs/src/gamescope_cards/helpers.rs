//! Pure Gamescope Studio formatting, status, and resolution-preset helpers.

use gpui_kit::SharedString;
use irori_services::displays::Display;
use irori_settings_schema::GamescopeSettings;
use irori_ui::i18n::{t, t_args};

/// Probed Gamescope binary installation state shown in Gamescope Studio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamescopeStatus {
    Pending,
    Version(String),
    InstalledUnknownVersion,
    MissingInFlatpak,
    NotInstalled,
}

/// Classify a probed Gamescope binary version result for UI display.
pub fn gamescope_status(probed: Option<&Option<String>>, flatpak: bool) -> GamescopeStatus {
    use GamescopeStatus as S;
    match probed {
        None => S::Pending,
        Some(Some(ver)) if ver.trim().is_empty() => S::InstalledUnknownVersion,
        Some(Some(ver)) => S::Version(ver.clone()),
        Some(None) if flatpak => S::MissingInFlatpak,
        Some(None) => S::NotInstalled,
    }
}

/// Human-readable aspect ratio tag for a Gamescope resolution preview.
pub fn aspect_tag(w: u32, h: u32) -> SharedString {
    if w == 0 || h == 0 {
        return t("settings.gamescope.auto_short");
    }
    let r = w as f32 / h as f32;
    for (target, tol, label) in [
        (21.0 / 9.0, 0.14, "21:9"),
        (32.0 / 9.0, 0.22, "32:9"),
        (16.0 / 9.0, 0.08, "16:9"),
        (16.0 / 10.0, 0.08, "16:10"),
        (4.0 / 3.0, 0.08, "4:3"),
    ] {
        if (r - target).abs() < tol {
            return label.into();
        }
    }
    format!("{r:.1}:1").into()
}

/// Format an Anatase frame-generation quality level as `"8/10 (80%)"`.
pub fn format_frame_gen_quality(quality: u8) -> SharedString {
    let q = quality.clamp(1, 10);
    let pct = u16::from(q) * 10;
    format!("{q}/10 ({pct}%)").into()
}

/// Resolution presets offered by Gamescope Studio's game and output pickers.
pub fn resolution_presets(
    output: bool,
    gs: &GamescopeSettings,
    display: Option<&Display>,
) -> Vec<(SharedString, u32, u32)> {
    let parse_dim = |s: &str| s.trim().parse::<u32>().ok().filter(|&v| v > 0);
    let mode = display.and_then(|d| d.current);
    let mut sizes = Vec::new();
    if output {
        if let Some(m) = mode
            && m.width >= 640
            && m.height >= 480
        {
            sizes.push((
                t_args(
                    "settings.gamescope.match_display",
                    &[("display", &format!("{} × {}", m.width, m.height))],
                ),
                m.width,
                m.height,
            ));
        }
    } else {
        let width = parse_dim(&gs.upscale_width)
            .or(mode.map(|m| m.width))
            .unwrap_or(1920);
        let height = parse_dim(&gs.upscale_height)
            .or(mode.map(|m| m.height))
            .unwrap_or(1080);
        for (label, factor) in [
            (t("settings.gamescope.scale_quality"), 0.77),
            (t("settings.gamescope.scale_balanced"), 0.67),
            (t("settings.gamescope.scale_perf"), 0.59),
        ] {
            let size = |value: u32| ((value as f64 * factor / 2.).round() as u32).saturating_mul(2);
            let (w, h) = (size(width).max(640), size(height).max(360));
            sizes.push((format!("{label} · {w} × {h}").into(), w, h));
        }
    }
    for (w, h) in [
        (1280, 720),
        (1280, 800),
        (1600, 900),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
    ] {
        if !sizes.iter().any(|(_, x, y)| (*x, *y) == (w, h)) {
            sizes.push((format!("{w} × {h}").into(), w, h));
        }
    }
    sizes
}

/// Localized horizontal scaling factor string for Gamescope Studio's pipeline preview.
pub fn format_scale_factor(input_w: u32, output_w: u32) -> String {
    if input_w > 0 && output_w > 0 {
        let mut n = format!("{:.2}", output_w as f64 / input_w as f64);
        if matches!(
            irori_ui::i18n::language().as_str(),
            "pt_BR"
                | "pt"
                | "fr"
                | "es"
                | "de"
                | "it"
                | "nl"
                | "cs"
                | "sv"
                | "tr"
                | "pl"
                | "ru"
                | "uk"
                | "ro"
        ) {
            n = n.replace('.', ",");
        }
        t_args(
            "settings.gamescope.horizontal",
            &[(
                "scale",
                n.trim_end_matches('0').trim_end_matches(['.', ',']),
            )],
        )
        .to_string()
    } else {
        t("settings.gamescope.auto_short").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_frame_gen_quality_clamps_and_formats_percent() {
        assert_eq!(format_frame_gen_quality(0).as_ref(), "1/10 (10%)");
        assert_eq!(format_frame_gen_quality(8).as_ref(), "8/10 (80%)");
        assert_eq!(format_frame_gen_quality(10).as_ref(), "10/10 (100%)");
        assert_eq!(format_frame_gen_quality(99).as_ref(), "10/10 (100%)");
    }
}
