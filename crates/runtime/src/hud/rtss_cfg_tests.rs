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
