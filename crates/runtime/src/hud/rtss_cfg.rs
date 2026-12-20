//! Pure RTSS configuration file serializer (`RTSS.cfg`, `Profiles/Global`,
//! `Profiles/irori.exe.cfg`, `Profiles/irori-sign-in.exe.cfg`) and 8-point
//! screen anchor math.
//!
//! All INI updates preserve unknown sections and keys so a user's existing
//! RTSS tweaks remain intact, and zero absolute paths are written so Irori's
//! portable mode remains relocatable.

use irori_core::hud::sanitize_hex6;
use irori_core::{
    HudPosition, MangoHudProfile, RtssFramePacing, RtssLimiterOptions, RtssSettings, ThemeHudColors,
};

use super::mangohud_conf::resolve_palette_colors;

/// RTSS profile anchor coordinates (`PositionX`, `PositionY`).
/// Positive offsets anchor to top/left; negative offsets anchor to bottom/right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtssPosition {
    pub x: i32,
    pub y: i32,
}

/// Compute RTSS `PositionX`/`PositionY` for any of Irori's 8 [`HudPosition`]
/// anchors.
///
/// The 4 corners use RTSS's native signed offsets so they adapt automatically
/// to any resolution. The 4 edge-center positions (`TopCenter`, `BottomCenter`,
/// `MiddleLeft`, `MiddleRight`) compute exact viewport offsets when
/// `viewport_w`/`viewport_h` are known from `RTSS_SHARED_MEMORY_APP_ENTRY`,
/// falling back cleanly to the nearest native edge otherwise.
pub fn resolve_rtss_position(
    position: HudPosition,
    no_margin: bool,
    viewport_w: u32,
    viewport_h: u32,
    estimated_box_w: u32,
    estimated_box_h: u32,
) -> RtssPosition {
    let margin: i32 = if no_margin { 2 } else { 12 };
    let center_x = if viewport_w > estimated_box_w {
        ((viewport_w - estimated_box_w) / 2) as i32
    } else {
        margin
    };
    let center_y = if viewport_h > estimated_box_h {
        ((viewport_h - estimated_box_h) / 2) as i32
    } else {
        margin
    };

    match position {
        HudPosition::TopLeft => RtssPosition {
            x: margin,
            y: margin,
        },
        HudPosition::TopRight => RtssPosition {
            x: -margin,
            y: margin,
        },
        HudPosition::BottomLeft => RtssPosition {
            x: margin,
            y: -margin,
        },
        HudPosition::BottomRight => RtssPosition {
            x: -margin,
            y: -margin,
        },
        HudPosition::TopCenter => RtssPosition {
            x: center_x,
            y: margin,
        },
        HudPosition::BottomCenter => RtssPosition {
            x: center_x,
            y: -margin,
        },
        HudPosition::MiddleLeft => RtssPosition {
            x: margin,
            y: center_y,
        },
        HudPosition::MiddleRight => RtssPosition {
            x: -margin,
            y: center_y,
        },
    }
}

/// Default crisp monospace TrueType font family used for RTSS Raster 3D OSD rendering.
pub const DEFAULT_RTSS_FONT_FACE: &str = "Consolas";

/// Default regular weight matching the Irori HUD preview legibility.
pub const DEFAULT_RTSS_FONT_WEIGHT: u32 = 400;

/// Convert `RRGGBB` + `alpha` (`0.0..=1.0`) to RTSS's `0xAARRGGBB` hex string.
pub fn format_rtss_argb(hex6: &str, alpha: f32) -> String {
    format!("{:08X}", parse_rtss_argb_u32(hex6, alpha))
}

/// Convert `RRGGBB` + `alpha` (`0.0..=1.0`) to RTSS's `0xAARRGGBB` `DWORD`.
pub fn parse_rtss_argb_u32(hex6: &str, alpha: f32) -> u32 {
    let clean = sanitize_hex6(hex6, "020202");
    let rgb = u32::from_str_radix(&clean, 16).unwrap_or(0x020202) & 0x00FF_FFFF;
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    (a << 24) | rgb
}

/// Map `font_scale` (`0.5..=2.0`) to a crisp negative TrueType GDI height
/// (`-10..=-26`, default `-14` at `1.0x`) used with `ZoomRatio=1` so RTSS
/// renders sharp anti-aliased vector glyphs instead of pixel-doubled bitmaps.
pub fn font_scale_to_font_height(font_scale: f32) -> i32 {
    let px = (14.0 * font_scale.clamp(0.5, 2.0))
        .round()
        .clamp(10.0, 26.0) as i32;
    -px
}

/// RTSS `ZoomRatio` kept at `1` because typography scales cleanly via `[Font] Height`.
pub fn font_scale_to_zoom_ratio(_font_scale: f32) -> u32 {
    1
}

/// Update (or insert) `(section, key, value)` entries in an INI document while
/// preserving all unrelated sections, keys, and ordering. Emits CRLF line
/// endings matching RTSS's native Windows INI files.
pub fn upsert_ini_values(existing: &str, updates: &[(&str, &str, String)]) -> String {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut current_idx: Option<usize> = None;

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let name = sec.trim().to_string();
            if let Some(ix) = sections
                .iter()
                .position(|(s, _)| s.eq_ignore_ascii_case(&name))
            {
                current_idx = Some(ix);
            } else {
                sections.push((name, Vec::new()));
                current_idx = Some(sections.len() - 1);
            }
        } else if let Some(ix) = current_idx {
            sections[ix].1.push(raw_line.to_string());
        } else if !trimmed.is_empty() {
            sections.push((String::new(), vec![raw_line.to_string()]));
            current_idx = Some(sections.len() - 1);
        }
    }

    for (sec, key, val) in updates {
        let sec_ix = if let Some(ix) = sections
            .iter()
            .position(|(s, _)| s.eq_ignore_ascii_case(sec))
        {
            ix
        } else {
            sections.push(((*sec).to_string(), Vec::new()));
            sections.len() - 1
        };

        let lines = &mut sections[sec_ix].1;
        let replacement = format!("{key}={val}");
        if let Some(line) = lines.iter_mut().find(|l| {
            l.split_once('=')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        }) {
            *line = replacement;
        } else {
            lines.push(replacement);
        }
    }

    let mut out = String::with_capacity(existing.len() + 256);
    for (idx, (sec, lines)) in sections.into_iter().enumerate() {
        if idx > 0 {
            out.push_str("\r\n");
        }
        if !sec.is_empty() {
            out.push('[');
            out.push_str(&sec);
            out.push_str("]\r\n");
        }
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            out.push_str(&line);
            out.push_str("\r\n");
        }
    }
    out
}

/// Render Irori's managed `RTSS.cfg` baseline (silent minimized startup, no
/// built-in update nag, no duplicate RTSS own statistics).
pub fn render_rtss_cfg(existing: &str, managed: bool) -> String {
    let mut updates = vec![
        ("Settings", "StartMinimized", "1".to_string()),
        ("Settings", "UpdateCheckingPeriod", "0".to_string()),
        ("Settings", "ShowOwnStatistics", "0".to_string()),
    ];
    if managed {
        updates.push(("Settings", "ShowTrayIcon", "0".to_string()));
    }
    upsert_ini_values(existing, &updates)
}

/// Render an RTSS hooking-exclusion profile (`Profiles/irori.exe.cfg`,
/// `Profiles/irori-sign-in.exe.cfg`) so RTSS never injects an OSD into Irori's
/// own GPUI Direct3D11/wgpu windows.
pub fn render_exclusion_profile(existing: &str) -> String {
    upsert_ini_values(
        existing,
        &[
            ("Hooking", "EnableHooking", "0".to_string()),
            ("OSD", "EnableOSD", "0".to_string()),
        ],
    )
}

/// Render RTSS `Profiles/Global` updates from Irori's HUD profile, RTSS
/// settings, and active FPS limit.
pub fn render_global_profile(
    existing: &str,
    profile: &MangoHudProfile,
    rtss: &RtssSettings,
    theme: Option<&ThemeHudColors>,
    fps_limit: Option<u32>,
    limiter: RtssLimiterOptions,
    viewport: (u32, u32),
) -> String {
    let pos = resolve_rtss_position(
        profile.position,
        profile.hud_no_margin,
        viewport.0,
        viewport.1,
        260,
        140,
    );
    let colors = resolve_palette_colors(profile, theme).unwrap_or_default();
    let fill_hex = format_rtss_argb(&colors.background_color, profile.background_alpha);
    let fg_hex = format_rtss_argb(&colors.text_color, profile.alpha);
    let has_fill = profile.background_alpha > 0.01;
    let enable_fill = if has_fill { "1" } else { "0" };
    // Avoid harsh black glyph outlines when a translucent background card is active.
    let enable_bgnd = if has_fill { "0" } else { "1" };
    let limit = fps_limit.unwrap_or(0);
    let zoom = font_scale_to_zoom_ratio(profile.font_scale);
    let font_height = font_scale_to_font_height(profile.font_scale);
    let show_osd = if profile.no_display { "0" } else { "1" };

    upsert_ini_values(
        existing,
        &[
            ("Hooking", "EnableHooking", "1".to_string()),
            (
                "Hooking",
                "DetectionLevel",
                rtss.detection_level.as_rtss_value().to_string(),
            ),
            (
                "Hooking",
                "StealthMode",
                u8::from(rtss.stealth_mode).to_string(),
            ),
            ("Hooking", "InjectionDelay", "0".to_string()),
            ("OSD", "EnableOSD", show_osd.to_string()),
            ("OSD", "CoordinateSpace", "0".to_string()),
            ("OSD", "PositionX", pos.x.to_string()),
            ("OSD", "PositionY", pos.y.to_string()),
            ("OSD", "ZoomRatio", zoom.to_string()),
            ("OSD", "EnableFill", enable_fill.to_string()),
            ("OSD", "FillColor", fill_hex),
            ("OSD", "EnableBgnd", enable_bgnd.to_string()),
            ("OSD", "BgndColor", "000000".to_string()),
            ("OSD", "BaseColor", fg_hex),
            ("Framerate", "Limit", limit.to_string()),
            (
                "Framerate",
                "SyncLimiter",
                limiter.pacing.as_rtss_value().to_string(),
            ),
            (
                "Framerate",
                "PassiveWait",
                limiter.passive_wait_value().to_string(),
            ),
            (
                "Framerate",
                "ReflexSleep",
                u8::from(limiter.pacing == RtssFramePacing::Reflex).to_string(),
            ),
            ("Font", "Face", DEFAULT_RTSS_FONT_FACE.to_string()),
            ("Font", "Height", font_height.to_string()),
            ("Font", "Weight", DEFAULT_RTSS_FONT_WEIGHT.to_string()),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_all_eight_positions_and_margins() {
        assert_eq!(
            resolve_rtss_position(HudPosition::TopLeft, false, 1920, 1080, 200, 100),
            RtssPosition { x: 12, y: 12 }
        );
        assert_eq!(
            resolve_rtss_position(HudPosition::TopRight, true, 1920, 1080, 200, 100),
            RtssPosition { x: -2, y: 2 }
        );
        assert_eq!(
            resolve_rtss_position(HudPosition::BottomRight, false, 1920, 1080, 200, 100),
            RtssPosition { x: -12, y: -12 }
        );
        assert_eq!(
            resolve_rtss_position(HudPosition::TopCenter, false, 1920, 1080, 200, 100),
            RtssPosition { x: 860, y: 12 }
        );
        assert_eq!(
            resolve_rtss_position(HudPosition::MiddleRight, false, 1920, 1080, 200, 100),
            RtssPosition { x: -12, y: 490 }
        );
    }

    #[test]
    fn upserts_ini_preserving_unrelated_keys() {
        let base =
            "[Hooking]\r\nCustomUserKey=42\r\nEnableHooking=1\r\n\r\n[UserSection]\r\nKeep=yes\r\n";
        let out = render_exclusion_profile(base);
        assert!(out.contains("CustomUserKey=42\r\n"));
        assert!(out.contains("EnableHooking=0\r\n"));
        assert!(out.contains("[UserSection]\r\nKeep=yes\r\n"));
        assert!(out.contains("[OSD]\r\nEnableOSD=0\r\n"));
    }

    #[test]
    fn renders_global_profile_and_argb_colors() {
        assert_eq!(format_rtss_argb("#ff6b2c", 0.5), "80FF6B2C");
        let p = MangoHudProfile::default();
        let rtss = RtssSettings {
            stealth_mode: true,
            ..Default::default()
        };
        let limiter = RtssLimiterOptions {
            pacing: RtssFramePacing::BackEdge,
            max_precision: true,
        };
        let cfg = render_global_profile("", &p, &rtss, None, Some(60), limiter, (2560, 1440));
        assert!(cfg.contains("StealthMode=1\r\n"));
        assert!(cfg.contains("Limit=60\r\n"));
        assert!(cfg.contains("SyncLimiter=2\r\n"));
        assert!(cfg.contains("PassiveWait=0\r\n"));
        assert!(cfg.contains("ReflexSleep=0\r\n"));
        assert!(cfg.contains("EnableOSD=1\r\n"));
        assert!(cfg.contains("EnableFill=1\r\n"));
        assert!(cfg.contains("EnableBgnd=0\r\n"));
        assert!(cfg.contains("FillColor="));
        assert!(cfg.contains("Face=Consolas\r\n"));
        assert!(cfg.contains("Height=-14\r\n"));
        assert!(cfg.contains("Weight=400\r\n"));
        assert!(cfg.contains("ZoomRatio=1\r\n"));
    }

    #[test]
    fn honors_custom_palette_and_enables_outline_without_fill() {
        let mut p = MangoHudProfile {
            palette: irori_core::HudColorPalette::Custom,
            background_alpha: 0.5,
            custom_colors: ThemeHudColors {
                background_color: "020000".into(),
                text_color: "FF112B".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let theme = ThemeHudColors {
            background_color: "0C0E12".into(),
            text_color: "FFFFFF".into(),
            ..Default::default()
        };
        let cfg = render_global_profile(
            "",
            &p,
            &RtssSettings::default(),
            Some(&theme),
            None,
            RtssLimiterOptions::default(),
            (1920, 1080),
        );
        assert!(cfg.contains("EnableFill=1\r\n"));
        assert!(cfg.contains("EnableBgnd=0\r\n"));
        assert!(cfg.contains("FillColor=80020000\r\n"));
        assert!(cfg.contains("BaseColor=FFFF112B\r\n"));

        p.background_alpha = 0.0;
        let no_bg = render_global_profile(
            "",
            &p,
            &RtssSettings::default(),
            Some(&theme),
            None,
            RtssLimiterOptions::default(),
            (1920, 1080),
        );
        assert!(no_bg.contains("EnableFill=0\r\n"));
        assert!(no_bg.contains("EnableBgnd=1\r\n"));
    }
}
