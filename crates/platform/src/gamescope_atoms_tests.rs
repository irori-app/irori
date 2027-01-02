use super::*;

#[test]
fn scaling_filter_atom_values_round_trip_and_step() {
    for filter in GamescopeScalingFilter::ALL {
        assert_eq!(
            GamescopeScalingFilter::from_atom_value(filter.to_atom_value()),
            filter
        );
    }
    assert_eq!(
        GamescopeScalingFilter::from_atom_value(99),
        GamescopeScalingFilter::Linear
    );
    assert!(GamescopeScalingFilter::Fsr.supports_sharpness());
    assert!(GamescopeScalingFilter::Nis.supports_sharpness());
    assert!(!GamescopeScalingFilter::Linear.supports_sharpness());
    assert_eq!(
        GamescopeScalingFilter::Linear.step(-1),
        GamescopeScalingFilter::Pixel
    );
    assert_eq!(
        GamescopeScalingFilter::Pixel.step(1),
        GamescopeScalingFilter::Linear
    );
}

#[test]
fn live_update_clamps_values_and_encodes_expected_atoms() {
    let writes = GamescopeLiveUpdate {
        fps_limit: Some(120),
        dynamic_refresh: Some(90),
        scaling_filter: Some(GamescopeScalingFilter::Fsr),
        scaling_sharpness: Some(99),
        allow_tearing: Some(true),
        hdr_enabled: Some(false),
        vrr_enabled: Some(true),
    }
    .into_atom_writes();
    assert_eq!(
        writes,
        vec![
            (ATOM_GAMESCOPE_FPS_LIMIT, 120),
            (ATOM_GAMESCOPE_DYNAMIC_REFRESH, 90),
            (ATOM_GAMESCOPE_SCALING_FILTER, 2),
            (ATOM_GAMESCOPE_SCALING_SHARPNESS, MAX_SHARPNESS),
            (ATOM_GAMESCOPE_ALLOW_TEARING, 1),
            (ATOM_GAMESCOPE_HDR_ENABLED, 0),
            (ATOM_GAMESCOPE_VRR_ENABLED, 1),
        ]
    );

    let clamped = GamescopeLiveUpdate {
        dynamic_refresh: Some(10),
        ..Default::default()
    }
    .into_atom_writes();
    assert_eq!(
        clamped,
        vec![(ATOM_GAMESCOPE_DYNAMIC_REFRESH, MIN_DYNAMIC_REFRESH)]
    );
}

#[test]
fn parses_proc_environ_display_and_validates_x11_names() {
    let raw = b"HOME=/home/u\0GAMESCOPE_WAYLAND_DISPLAY=gamescope-0\0DISPLAY=:1\0";
    assert_eq!(
        parse_proc_environ_display(raw),
        Some((":1".to_owned(), true))
    );
    let plain = b"DISPLAY=:0.0\0PATH=/usr/bin\0";
    assert_eq!(
        parse_proc_environ_display(plain),
        Some((":0.0".to_owned(), false))
    );
    let evil = b"DISPLAY=evil:0\0GAMESCOPE_WAYLAND_DISPLAY=gamescope-0\0";
    assert_eq!(parse_proc_environ_display(evil), None);
    assert!(is_valid_x11_display(":0"));
    assert!(is_valid_x11_display(":12.0"));
    assert!(!is_valid_x11_display(""));
    assert!(!is_valid_x11_display("localhost:0"));
}

#[test]
fn decodes_cardinal_u32_bytes() {
    let raw = 60u32.to_ne_bytes();
    assert_eq!(decode_cardinal_u32(&raw), Some(60));
    assert_eq!(decode_cardinal_u32(&[1, 2]), None);
    assert_eq!(overlay_plane_target_window(None), None);
    assert_eq!(overlay_plane_target_window(Some(0)), None);
    assert_eq!(
        overlay_plane_target_window(Some(0x0040_0001)),
        Some(0x0040_0001)
    );
}
